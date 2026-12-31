//! The 3D scene: a ground grid and a lit cube, with a depth buffer.

use crate::pass::Pass;
use crate::pass::GridPass;
use crate::pass::MeshPass;
use gpu::{
    Context, Image, Result, Target,
    ash::{self, vk},
};

use crate::{FrameInfo, Renderer, mesh::Mesh};

/// The colour behind everything.
const BACKGROUND: [f32; 4] = [0.075, 0.082, 0.095, 1.0];

pub struct SceneRenderer {
    grid: GridPass,
    cube: MeshPass,
    /// Same size as the viewport image. Made in `resize`, which the viewport
    /// calls before the first frame.
    depth: Option<Image>,
}

impl SceneRenderer {
    /// `color_format` is the format of the image it will draw into.
    pub fn new(ctx: &Context, color_format: vk::Format) -> Result<Self> {
        Ok(Self {
            grid: GridPass::new(ctx, color_format)?,
            cube: MeshPass::new(ctx, color_format, &Mesh::cube(1.0))?,
            depth: None,
        })
    }
}

impl Renderer for SceneRenderer {
    fn name(&self) -> &str {
        "Scene"
    }

    fn resize(&mut self, ctx: &Context, extent: vk::Extent2D) -> Result<()> {
        // The viewport has already waited for the GPU to go idle.
        self.depth = Some(Image::new_depth(ctx, extent, "viewport depth")?);
        Ok(())
    }

    fn render(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        target: &Target,
        info: &FrameInfo,
    ) {
        let Some(depth) = &self.depth else {
            return;
        };

        // The depth buffer starts every frame empty, so its old contents do
        // not matter.
        depth_barrier(device, cmd, depth.handle);

        target.begin_rendering_with_depth(device, cmd, BACKGROUND, depth.view);
        unsafe {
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
        }
        self.grid.draw(device, cmd, &info.view_proj);
        self.cube.draw(device, cmd, &info.view_proj);
        target.end_rendering(device, cmd);
    }
}

fn depth_barrier(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    let tests = vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS;
    let barriers = [vk::ImageMemoryBarrier2::default()
        // Wait for last frame's use of the depth buffer to finish first.
        .src_stage_mask(tests)
        .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
        .dst_stage_mask(tests)
        .dst_access_mask(
            vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
        )
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })];
    let dependency = vk::DependencyInfo::default().image_memory_barriers(&barriers);
    unsafe { device.cmd_pipeline_barrier2(cmd, &dependency) };
}