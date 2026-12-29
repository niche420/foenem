//! Draws the ground grid and axes through the camera: the first renderer
//! that shows a real 3D view.

use std::io::Cursor;

use gpu::{
    Buffer, Context, GpuError, MemoryLocation, Result, Target,
    ash::{self, vk},
};

use crate::{
    FrameInfo, Renderer,
    grid_mesh::{self, VERTEX_SIZE},
};

static VERT_SPV: &[u8] = include_bytes!("../shaders/grid.vert.spv");
static FRAG_SPV: &[u8] = include_bytes!("../shaders/grid.frag.spv");

/// The colour behind the grid.
const BACKGROUND: [f32; 4] = [0.075, 0.082, 0.095, 1.0];

/// How far the grid reaches from the origin, in units.
const GRID_HALF: i32 = 20;

pub struct GridRenderer {
    device: ash::Device,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    vertices: Buffer,
    vertex_count: u32,
}

impl GridRenderer {
    /// `color_format` is the format of the image it will draw into.
    pub fn new(ctx: &Context, color_format: vk::Format) -> Result<Self> {
        let device = ctx.device.clone();

        let mesh = grid_mesh::grid_vertices(GRID_HALF);
        let bytes = grid_mesh::to_bytes(&mesh);
        let mut vertices = Buffer::new(
            ctx,
            bytes.len() as u64,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            MemoryLocation::CpuToGpu,
            "grid vertices",
        )?;
        vertices.write(0, &bytes)?;

        let vert = shader_module(&device, VERT_SPV)?;
        let frag = match shader_module(&device, FRAG_SPV) {
            Ok(frag) => frag,
            Err(err) => {
                unsafe { device.destroy_shader_module(vert, None) };
                return Err(err);
            }
        };
        let built = build_pipeline(&device, color_format, vert, frag);
        unsafe {
            device.destroy_shader_module(vert, None);
            device.destroy_shader_module(frag, None);
        }
        let (layout, pipeline) = built?;

        Ok(Self {
            device,
            layout,
            pipeline,
            vertices,
            vertex_count: mesh.len() as u32,
        })
    }
}

impl Renderer for GridRenderer {
    fn name(&self) -> &str {
        "Grid"
    }

    fn render(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        target: &Target,
        info: &FrameInfo,
    ) {
        target.begin_rendering(device, cmd, BACKGROUND);

        let mut push = [0u8; 64];
        for (i, value) in info.view_proj.iter().flatten().enumerate() {
            push[i * 4..i * 4 + 4].copy_from_slice(&value.to_ne_bytes());
        }

        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: target.extent.width as f32,
                    height: target.extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            device.cmd_set_scissor(
                cmd,
                0,
                &[vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: target.extent,
                }],
            );
            device.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::VERTEX, 0, &push);
            device.cmd_bind_vertex_buffers(cmd, 0, &[self.vertices.handle], &[0]);
            device.cmd_draw(cmd, self.vertex_count, 1, 0, 0);
        }

        target.end_rendering(device, cmd);
    }
}

impl Drop for GridRenderer {
    fn drop(&mut self) {
        unsafe {
            // A frame in flight may still be using the pipeline or buffer.
            if let Err(err) = self.device.device_wait_idle() {
                log::warn!("device_wait_idle failed: {err}");
            }
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);
        }
    }
}

fn build_pipeline(
    device: &ash::Device,
    color_format: vk::Format,
    vert: vk::ShaderModule,
    frag: vk::ShaderModule,
) -> Result<(vk::PipelineLayout, vk::Pipeline)> {
    let push_ranges = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::VERTEX)
        .offset(0)
        .size(64)];
    let layout = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&push_ranges),
            None,
        )?
    };

    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert)
            .name(c"main"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag)
            .name(c"main"),
    ];

    let bindings = [vk::VertexInputBindingDescription::default()
        .binding(0)
        .stride(VERTEX_SIZE as u32)
        .input_rate(vk::VertexInputRate::VERTEX)];
    let attributes = [
        vk::VertexInputAttributeDescription::default()
            .location(0)
            .binding(0)
            .format(vk::Format::R32G32B32_SFLOAT)
            .offset(0),
        vk::VertexInputAttributeDescription::default()
            .location(1)
            .binding(0)
            .format(vk::Format::R32G32B32_SFLOAT)
            .offset(12),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);

    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::LINE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    // No depth test yet: lines on a flat plane, drawn in order. Meshes will
    // bring a depth buffer.
    let blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(false)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

    let color_formats = [color_format];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);

    let pipelines =
        unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
    match pipelines {
        Ok(pipelines) => Ok((layout, pipelines[0])),
        Err((_, err)) => {
            unsafe { device.destroy_pipeline_layout(layout, None) };
            Err(err.into())
        }
    }
}

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    let code = ash::util::read_spv(&mut Cursor::new(bytes))
        .map_err(|_| GpuError::InvalidUse("shader file is not valid SPIR-V"))?;
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    Ok(unsafe { device.create_shader_module(&info, None)? })
}