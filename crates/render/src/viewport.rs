use gpu::{
    Context, Image, Result, Target,
    ash::{self, vk},
};

use crate::{FrameInfo, OrbitCamera, Renderer};

/// The viewport image is a plain 8-bit image in display colours, like the
/// swapchain, so egui can show it as it is.
pub const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// The image a renderer draws into, and the renderer itself.
///
/// Must be dropped before the `Gpu` it was made from, and only after egui has
/// stopped showing its image.
pub struct Viewport {
    device: ash::Device,
    image: Image,
    renderer: Box<dyn Renderer>,
    camera: OrbitCamera,
    /// False until the first frame, when the image has no contents to keep.
    written: bool,
}

impl Viewport {
    pub fn new(
        ctx: &Context,
        extent: vk::Extent2D,
        mut renderer: Box<dyn Renderer>,
    ) -> Result<Self> {
        let image = create_image(ctx, extent)?;
        renderer.resize(ctx, extent)?;
        Ok(Self {
            device: ctx.device.clone(),
            image,
            renderer,
            camera: OrbitCamera::default(),
            written: false,
        })
    }

    pub fn camera_mut(&mut self) -> &mut OrbitCamera {
        &mut self.camera
    }

    /// The view egui samples from. Changes when `resize` returns `true`.
    pub fn view(&self) -> vk::ImageView {
        self.image.view
    }

    pub fn extent(&self) -> vk::Extent2D {
        self.image.extent
    }

    pub fn renderer_name(&self) -> &str {
        self.renderer.name()
    }

    pub fn animated(&self) -> bool {
        self.renderer.animated()
    }

    /// Makes the image `extent` pixels big. Returns `true` if it was
    /// recreated, in which case the caller must point egui at the new
    /// `view()`.
    pub fn resize(&mut self, ctx: &Context, extent: vk::Extent2D) -> Result<bool> {
        let current = self.image.extent;
        if current.width == extent.width && current.height == extent.height {
            return Ok(false);
        }
        // The old image may still be in use by a frame in flight.
        ctx.wait_idle();
        self.image = create_image(ctx, extent)?;
        self.written = false;
        self.renderer.resize(ctx, extent)?;
        Ok(true)
    }

    /// Draws one frame into the image and leaves it ready for egui to sample.
    /// Call outside any render pass. `frame` is `Target::frame` of the
    /// swapchain frame this is part of.
    pub fn render(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        frame: usize,
        info: &FrameInfo,
    ) {
        // Renderers get the camera as a matrix for this image's shape.
        let aspect = self.image.extent.width as f32 / self.image.extent.height as f32;
        let info = FrameInfo {
            view_proj: self.camera.view_proj(aspect),
            ..*info
        };
        let target = Target {
            frame,
            image: self.image.handle,
            view: self.image.view,
            format: self.image.format,
            extent: self.image.extent,
        };

        // Keep the old picture for renderers that build on it, but only once
        // there is one.
        let old = if self.written {
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        } else {
            vk::ImageLayout::UNDEFINED
        };
        barrier(
            device,
            cmd,
            target.image,
            Barrier {
                old,
                new: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
                src_access: vk::AccessFlags2::NONE,
                dst_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                dst_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
                    | vk::AccessFlags2::COLOR_ATTACHMENT_READ,
            },
        );

        self.renderer.render(device, cmd, &target, &info);

        barrier(
            device,
            cmd,
            target.image,
            Barrier {
                old: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                new: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                dst_stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
                dst_access: vk::AccessFlags2::SHADER_SAMPLED_READ,
            },
        );
        self.written = true;
    }
}

fn create_image(ctx: &Context, extent: vk::Extent2D) -> Result<Image> {
    // A zero-sized image is not allowed.
    let extent = vk::Extent2D {
        width: extent.width.max(1),
        height: extent.height.max(1),
    };
    Image::new_2d(
        ctx,
        extent,
        FORMAT,
        vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
        "viewport",
    )
}

struct Barrier {
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
}

fn barrier(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, b: Barrier) {
    let barriers = [vk::ImageMemoryBarrier2::default()
        .src_stage_mask(b.src_stage)
        .src_access_mask(b.src_access)
        .dst_stage_mask(b.dst_stage)
        .dst_access_mask(b.dst_access)
        .old_layout(b.old)
        .new_layout(b.new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })];
    let dependency = vk::DependencyInfo::default().image_memory_barriers(&barriers);
    unsafe { device.cmd_pipeline_barrier2(cmd, &dependency) };
}

impl Drop for Viewport {
    fn drop(&mut self) {
        // The last frames may still be drawing into the image or sampling it
        // through egui. Destroying it under them is invalid.
        if let Err(err) = unsafe { self.device.device_wait_idle() } {
            log::warn!("device_wait_idle failed: {err}");
        }
    }
}