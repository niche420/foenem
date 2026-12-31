use ash::vk;

use crate::{Acquire, Context, Present, Result, Swapchain};

/// How many frames the CPU may record ahead of the GPU. Two keeps the GPU
/// fed without letting input lag pile up.
pub const FRAMES_IN_FLIGHT: usize = 2;

/// What `Frames::draw` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    Ok,
    /// Rebuild the swapchain before the next frame. Either nothing was drawn
    /// because the window changed, or the frame was drawn but the swapchain
    /// no longer fits the window exactly.
    Recreate,
}

/// The image a frame is drawing into.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// Which of the frames in flight this is, from 0 to `FRAMES_IN_FLIGHT - 1`.
    /// Per-frame resources (like UI vertex buffers) are indexed by it.
    pub frame: usize,
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
}

impl Target {
    /// Starts a render pass over the whole image, cleared to `clear`.
    /// The image is already in the right layout when `draw` hands it over.
    pub fn begin_rendering(&self, device: &ash::Device, cmd: vk::CommandBuffer, clear: [f32; 4]) {
        self.begin(device, cmd, clear, None);
    }

    /// Like `begin_rendering`, plus a depth buffer cleared to 1.0 (the far
    /// plane). `depth_view` must be in `DEPTH_ATTACHMENT_OPTIMAL`.
    pub fn begin_rendering_with_depth(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        clear: [f32; 4],
        depth_view: vk::ImageView,
    ) {
        self.begin(device, cmd, clear, Some(depth_view));
    }

    fn begin(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        clear: [f32; 4],
        depth_view: Option<vk::ImageView>,
    ) {
        let attachments = [vk::RenderingAttachmentInfo::default()
            .image_view(self.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: clear },
            })];
        let depth_attachment = depth_view.map(|view| {
            vk::RenderingAttachmentInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                // Nothing reads the depth afterwards.
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                .clear_value(vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                })
        });
        let mut info = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.extent,
            })
            .layer_count(1)
            .color_attachments(&attachments);
        if let Some(depth) = depth_attachment.as_ref() {
            info = info.depth_attachment(depth);
        }
        unsafe { device.cmd_begin_rendering(cmd, &info) };
    }

    pub fn end_rendering(&self, device: &ash::Device, cmd: vk::CommandBuffer) {
        unsafe { device.cmd_end_rendering(cmd) };
    }
}

/// Per-frame resources. One of these exists for each frame in flight.
struct Frame {
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    /// Signalled when the GPU has finished this frame's work.
    in_flight: vk::Fence,
    /// Signalled when the swapchain image is ready to be drawn into.
    image_available: vk::Semaphore,
}

/// Frames in flight: command recording, CPU-GPU sync, submit and present.
///
/// Dropping it waits for the GPU to be idle, then destroys everything, so it
/// must be dropped before the `Context`.
pub struct Frames {
    device: ash::Device,
    queue: vk::Queue,
    frames: Vec<Frame>,
    /// Signalled when drawing into a swapchain image is done. There is one
    /// per swapchain image rather than per frame, because presenting an
    /// image keeps waiting on its semaphore until that image comes back.
    render_finished: Vec<vk::Semaphore>,
    current: usize,
}

impl Frames {
    pub fn new(ctx: &Context, swapchain: &Swapchain) -> Result<Self> {
        let mut this = Self {
            device: ctx.device.clone(),
            queue: ctx.queue,
            frames: Vec::with_capacity(FRAMES_IN_FLIGHT),
            render_finished: Vec::new(),
            current: 0,
        };
        // If anything below fails, dropping `this` cleans up what exists.
        for _ in 0..FRAMES_IN_FLIGHT {
            let frame = unsafe { create_frame(&ctx.device, ctx.queue_family)? };
            this.frames.push(frame);
        }
        this.set_image_count(swapchain.images.len())?;
        Ok(this)
    }

    /// Call after the swapchain was recreated, since its image count can
    /// change. Waits for the GPU to be idle first.
    pub fn set_image_count(&mut self, count: usize) -> Result<()> {
        if self.render_finished.len() == count {
            return Ok(());
        }
        unsafe {
            self.device.device_wait_idle()?;
            for semaphore in self.render_finished.drain(..) {
                self.device.destroy_semaphore(semaphore, None);
            }
            for _ in 0..count {
                let semaphore = self
                    .device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
                self.render_finished.push(semaphore);
            }
        }
        Ok(())
    }

    /// Draws one frame. `record` adds commands to the frame's command buffer.
    /// The image is in `COLOR_ATTACHMENT_OPTIMAL` when it runs, and goes to
    /// the presentation layout afterwards, so `record` never deals with
    /// layouts for the swapchain image itself.
    ///
    /// Errors are treated as fatal. If one happens after the fence was
    /// reset, the next call would wait forever.
    pub fn draw(
        &mut self,
        swapchain: &Swapchain,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer, &Target),
    ) -> Result<FrameOutcome> {
        let device = &self.device;
        let frame = &self.frames[self.current];

        // Wait until the GPU is done with the frame that used these resources
        // last time around.
        unsafe { device.wait_for_fences(&[frame.in_flight], true, u64::MAX)? };

        let (index, suboptimal) = match swapchain.acquire(frame.image_available)? {
            Acquire::Image { index, suboptimal } => (index, suboptimal),
            // Nothing was submitted, so the fence is still signalled and the
            // next attempt will not block.
            Acquire::OutOfDate => return Ok(FrameOutcome::Recreate),
        };
        let slot = index as usize;
        let target = Target {
            frame: self.current,
            image: swapchain.images[slot],
            view: swapchain.views[slot],
            format: swapchain.format,
            extent: swapchain.extent,
        };

        unsafe {
            // Only reset the fence once we are certain to submit.
            device.reset_fences(&[frame.in_flight])?;
            device.reset_command_pool(frame.pool, vk::CommandPoolResetFlags::empty())?;
            device.begin_command_buffer(
                frame.cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
        }

        // The old contents are not needed, so UNDEFINED lets the driver skip
        // preserving them.
        transition(
            device,
            frame.cmd,
            target.image,
            Transition {
                old: vk::ImageLayout::UNDEFINED,
                new: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::NONE,
                dst_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                dst_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            },
        );

        record(device, frame.cmd, &target);

        transition(
            device,
            frame.cmd,
            target.image,
            Transition {
                old: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                new: vk::ImageLayout::PRESENT_SRC_KHR,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                dst_stage: vk::PipelineStageFlags2::NONE,
                dst_access: vk::AccessFlags2::NONE,
            },
        );

        let render_finished = self.render_finished[slot];
        unsafe {
            device.end_command_buffer(frame.cmd)?;

            let wait = [vk::SemaphoreSubmitInfo::default()
                .semaphore(frame.image_available)
                .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(frame.cmd)];
            let signal = [vk::SemaphoreSubmitInfo::default()
                .semaphore(render_finished)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&wait)
                .command_buffer_infos(&commands)
                .signal_semaphore_infos(&signal);
            device.queue_submit2(self.queue, &[submit], frame.in_flight)?;
        }

        let presented = swapchain.present(self.queue, render_finished, index)?;
        self.current = (self.current + 1) % FRAMES_IN_FLIGHT;

        Ok(if suboptimal || presented == Present::NeedsRecreate {
            FrameOutcome::Recreate
        } else {
            FrameOutcome::Ok
        })
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        unsafe {
            if let Err(err) = self.device.device_wait_idle() {
                log::warn!("device_wait_idle failed: {err}");
            }
            for semaphore in self.render_finished.drain(..) {
                self.device.destroy_semaphore(semaphore, None);
            }
            for frame in self.frames.drain(..) {
                destroy_frame(&self.device, &frame);
            }
        }
    }
}

unsafe fn create_frame(device: &ash::Device, queue_family: u32) -> Result<Frame> {
    unsafe {
        let pool = device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(queue_family)
                // Buffers are re-recorded every frame, which this hints at.
                .flags(vk::CommandPoolCreateFlags::TRANSIENT),
            None,
        )?;
        let cmd = match device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        ) {
            Ok(buffers) => buffers[0],
            Err(err) => {
                device.destroy_command_pool(pool, None);
                return Err(err.into());
            }
        };
        // Starts signalled, so the very first wait returns immediately.
        let in_flight = match device.create_fence(
            &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
            None,
        ) {
            Ok(fence) => fence,
            Err(err) => {
                device.destroy_command_pool(pool, None);
                return Err(err.into());
            }
        };
        let image_available =
            match device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) {
                Ok(semaphore) => semaphore,
                Err(err) => {
                    device.destroy_fence(in_flight, None);
                    device.destroy_command_pool(pool, None);
                    return Err(err.into());
                }
            };
        Ok(Frame {
            pool,
            cmd,
            in_flight,
            image_available,
        })
    }
}

unsafe fn destroy_frame(device: &ash::Device, frame: &Frame) {
    unsafe {
        device.destroy_semaphore(frame.image_available, None);
        device.destroy_fence(frame.in_flight, None);
        // Destroying the pool frees its command buffer too.
        device.destroy_command_pool(frame.pool, None);
    }
}

struct Transition {
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
}

/// Image layout change for a single-mip colour image, with the barrier that
/// makes it safe.
fn transition(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, t: Transition) {
    let barriers = [vk::ImageMemoryBarrier2::default()
        .src_stage_mask(t.src_stage)
        .src_access_mask(t.src_access)
        .dst_stage_mask(t.dst_stage)
        .dst_access_mask(t.dst_access)
        .old_layout(t.old)
        .new_layout(t.new)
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