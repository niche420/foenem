//! The graphics pipeline that draws egui's triangles.

use std::io::Cursor;

use gpu::{
    Context, GpuError, Result,
    ash::{self, vk},
};

static VERT_SPV: &[u8] = include_bytes!("../shaders/egui.vert.spv");
static FRAG_SPV: &[u8] = include_bytes!("../shaders/egui.frag.spv");

/// Bytes in one `egui::epaint::Vertex`: position (2 x f32), uv (2 x f32) and
/// colour (4 x u8).
pub const VERTEX_SIZE: u32 = 20;

/// Bytes of push constants: the screen size in points, as two `f32`.
pub const PUSH_CONSTANT_SIZE: u32 = 8;

/// Pipeline and layout for drawing egui meshes into a colour image of
/// `color_format`.
///
/// Must be dropped before the `Gpu` it was made from, and only once the GPU
/// is done with any command buffer that used it.
pub struct EguiPipeline {
    device: ash::Device,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
}

impl EguiPipeline {
    /// `texture_layout` is the descriptor set layout from `Textures::layout`.
    pub fn new(
        ctx: &Context,
        texture_layout: vk::DescriptorSetLayout,
        color_format: vk::Format,
    ) -> Result<Self> {
        let device = ctx.device.clone();

        let vert = shader_module(&device, VERT_SPV)?;
        let frag = match shader_module(&device, FRAG_SPV) {
            Ok(frag) => frag,
            Err(err) => {
                unsafe { device.destroy_shader_module(vert, None) };
                return Err(err);
            }
        };

        let result = Self::build(&device, texture_layout, color_format, vert, frag);

        // Pipelines keep their own copy of the shader code.
        unsafe {
            device.destroy_shader_module(vert, None);
            device.destroy_shader_module(frag, None);
        }

        let (layout, pipeline) = result?;
        Ok(Self {
            device,
            layout,
            pipeline,
        })
    }

    fn build(
        device: &ash::Device,
        texture_layout: vk::DescriptorSetLayout,
        color_format: vk::Format,
        vert: vk::ShaderModule,
        frag: vk::ShaderModule,
    ) -> Result<(vk::PipelineLayout, vk::Pipeline)> {
        let set_layouts = [texture_layout];
        let push_ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX)
            .offset(0)
            .size(PUSH_CONSTANT_SIZE)];
        let layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(&push_ranges),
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
            .stride(VERTEX_SIZE)
            .input_rate(vk::VertexInputRate::VERTEX)];
        let attributes = [
            vk::VertexInputAttributeDescription::default()
                .location(0)
                .binding(0)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(0),
            vk::VertexInputAttributeDescription::default()
                .location(1)
                .binding(0)
                .format(vk::Format::R32G32_SFLOAT)
                .offset(8),
            // Four bytes arrive in the shader as floats from 0 to 1.
            vk::VertexInputAttributeDescription::default()
                .location(2)
                .binding(0)
                .format(vk::Format::R8G8B8A8_UNORM)
                .offset(16),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);

        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);

        // Viewport and scissor are set when drawing. Only the counts are
        // fixed here.
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        // egui's triangles come in both windings, so nothing is culled.
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);

        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);

        // Colours are premultiplied alpha, so the source is added as it is
        // and the destination is scaled by what is left over.
        let blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_DST_ALPHA)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

        // Dynamic rendering: the target format is part of the pipeline, and
        // there is no render pass object.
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

    pub fn handle(&self) -> vk::Pipeline {
        self.pipeline
    }

    pub fn layout(&self) -> vk::PipelineLayout {
        self.layout
    }
}

impl Drop for EguiPipeline {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);
        }
    }
}

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    // SPIR-V is 32-bit words, and `read_spv` copies the bytes into a properly
    // aligned buffer (a `&[u8]` has no alignment guarantee).
    let code = ash::util::read_spv(&mut Cursor::new(bytes))
        .map_err(|_| GpuError::InvalidUse("shader file is not valid SPIR-V"))?;
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    Ok(unsafe { device.create_shader_module(&info, None)? })
}