use ash::vk;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::{Context, ContextOptions, FrameOutcome, Frames, GpuError, Result, Swapchain, Target};

/// Everything needed to put pictures in a window: context, swapchain and
/// frames in flight, with resizing handled.
///
/// This is the one type the app crate talks to. Field order matters, since
/// Rust drops fields in order: frames, then swapchain, then the context.
pub struct Gpu {
    frames: Frames,
    swapchain: Swapchain,
    ctx: Context,
    /// Window size in physical pixels. Zero while minimized.
    size: (u32, u32),
    needs_recreate: bool,
}

impl Gpu {
    /// `size` is the window's current size in physical pixels, and it must
    /// not be zero.
    ///
    /// # Safety
    /// `window` must stay alive for as long as the returned `Gpu`.
    pub unsafe fn new<W>(window: &W, size: (u32, u32), options: ContextOptions) -> Result<Self>
    where
        W: HasDisplayHandle + HasWindowHandle,
    {
        let ctx = unsafe { Context::new(window, options)? };
        let swapchain = Swapchain::new(&ctx, size)?;
        let frames = Frames::new(&ctx, &swapchain)?;
        Ok(Self {
            frames,
            swapchain,
            ctx,
            size,
            needs_recreate: false,
        })
    }

    pub fn device_name(&self) -> &str {
        &self.ctx.device_name
    }

    /// Call when the window size changes. A zero size (minimized) pauses
    /// rendering until a real size comes back.
    pub fn resize(&mut self, size: (u32, u32)) {
        if size != self.size {
            self.size = size;
            self.needs_recreate = true;
        }
    }

    /// Draws one frame, see `Frames::draw` for what `record` gets.
    ///
    /// Returns `true` when the swapchain is out of date and nothing may have
    /// been drawn. The caller should ask for another redraw.
    pub fn render(
        &mut self,
        record: impl FnOnce(&Context, &ash::Device, vk::CommandBuffer, &Target),
    ) -> Result<bool> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(false);
        }
        if self.needs_recreate && !self.recreate_swapchain()? {
            return Ok(false);
        }
        let ctx = &self.ctx;
        let outcome = self.frames.draw(&self.swapchain, |device, cmd, target| {
            record(ctx, device, cmd, target)
        })?;
        match outcome {
            FrameOutcome::Ok => Ok(false),
            FrameOutcome::Recreate => {
                self.needs_recreate = true;
                Ok(true)
            }
        }
    }

    /// Fills the window with one color. Handy until there is real content.
    pub fn clear(&mut self, color: [f32; 4]) -> Result<bool> {
        self.render(|_, device, cmd, target| {
            target.begin_rendering(device, cmd, color);
            target.end_rendering(device, cmd);
        })
    }

    /// `false` if the window turned out to have no area.
    fn recreate_swapchain(&mut self) -> Result<bool> {
        self.ctx.wait_idle();
        match self.swapchain.recreate(&self.ctx, self.size) {
            Ok(()) => {
                self.frames.set_image_count(self.swapchain.images.len())?;
                self.needs_recreate = false;
                Ok(true)
            }
            Err(GpuError::ZeroSize) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// The Vulkan context, for code that creates its own GPU resources.
    pub fn context(&self) -> &Context {
        &self.ctx
    }

    /// Color format of the window's images. UI and scene passes must use it.
    pub fn color_format(&self) -> vk::Format {
        self.swapchain.format
    }
}