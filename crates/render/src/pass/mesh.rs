//! Lit triangle meshes: a directional light plus a little ambient.

use crate::pass::Pass;
use glam::{Mat4, Vec3};
use gpu::{
    Buffer, Context, Image, MemoryLocation, Result,
    ash::{self, vk},
};

use crate::{
    mesh::{Mesh, VERTEX_SIZE},
    shaders::shader_module,
};

static VERT_SPV: &[u8] = include_bytes!("../../shaders/mesh.vert.spv");
static FRAG_SPV: &[u8] = include_bytes!("../../shaders/mesh.frag.spv");

/// Matrix (64 bytes), light direction (16) and base colour (16).
const PUSH_SIZE: u32 = 96;

/// The direction light travels: from above, over the left shoulder.
const LIGHT_DIRECTION: Vec3 = Vec3::new(-0.5, -1.0, -0.35);

/// One mesh on the GPU, drawn in a single colour.
pub struct MeshPass {
    device: ash::Device,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    vertices: Buffer,
    indices: Buffer,
    index_count: u32,
    pub base_color: [f32; 4],
}

impl MeshPass {
    pub fn new(ctx: &Context, color_format: vk::Format, mesh: &Mesh) -> Result<Self> {
        let device = ctx.device.clone();

        let vertex_bytes = mesh.vertex_bytes();
        let mut vertices = Buffer::new(
            ctx,
            vertex_bytes.len() as u64,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            MemoryLocation::CpuToGpu,
            "mesh vertices",
        )?;
        vertices.write(0, &vertex_bytes)?;

        let index_bytes = mesh.index_bytes();
        let mut indices = Buffer::new(
            ctx,
            index_bytes.len() as u64,
            vk::BufferUsageFlags::INDEX_BUFFER,
            MemoryLocation::CpuToGpu,
            "mesh indices",
        )?;
        indices.write(0, &index_bytes)?;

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
            indices,
            index_count: mesh.indices.len() as u32,
            base_color: [0.80, 0.52, 0.30, 1.0],
        })
    }
}

impl Pass for MeshPass {
    fn draw(&self, device: &ash::Device, cmd: vk::CommandBuffer, view_proj: &Mat4) {
        let light = LIGHT_DIRECTION.normalize();
        let floats: Vec<f32> = view_proj
            .to_cols_array()
            .into_iter()
            .chain([light.x, light.y, light.z, 0.0])
            .chain(self.base_color)
            .collect();
        let mut push = [0u8; PUSH_SIZE as usize];
        for (i, value) in floats.iter().enumerate() {
            push[i * 4..i * 4 + 4].copy_from_slice(&value.to_ne_bytes());
        }
        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            device.cmd_push_constants(
                cmd,
                self.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                &push,
            );
            device.cmd_bind_vertex_buffers(cmd, 0, &[self.vertices.handle], &[0]);
            device.cmd_bind_index_buffer(cmd, self.indices.handle, 0, vk::IndexType::UINT32);
            device.cmd_draw_indexed(cmd, self.index_count, 1, 0, 0, 0);
        }
    }
}

impl Drop for MeshPass {
    fn drop(&mut self) {
        unsafe {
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
        .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
        .offset(0)
        .size(PUSH_SIZE)];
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
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    // With our Y-flipped projection, front faces come out counter-clockwise
    // in Vulkan's terms (a test in mesh.rs checks this).
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::BACK)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(false)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(Image::DEPTH_FORMAT);

    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth)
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