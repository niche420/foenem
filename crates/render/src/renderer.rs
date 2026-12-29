use gpu::{
    Context, Result, Target,
    ash::{self, vk},
};

/// What a renderer is told about the frame it is drawing.
#[derive(Debug, Clone, Copy)]
pub struct FrameInfo {
    /// Seconds since the app started.
    pub time: f32,
    /// How many frames have been drawn.
    pub frame: u64,
    /// The camera's view and projection multiplied together, column-major.
    /// The viewport fills this in from its camera.
    pub view_proj: [[f32; 4]; 4],
}

impl FrameInfo {
    pub fn new(time: f32, frame: u64) -> Self {
        Self {
            time,
            frame,
            view_proj: crate::math::IDENTITY,
        }
    }
}

/// One way of drawing the viewport.
pub trait Renderer {
    fn name(&self) -> &str;

    /// The viewport image changed size. Rebuild anything that depends on it.
    fn resize(&mut self, _ctx: &Context, _extent: vk::Extent2D) -> Result<()> {
        Ok(())
    }

    /// `true` if the picture changes by itself, so the window must keep
    /// redrawing. Still renderers say `false` and draw only when asked.
    fn animated(&self) -> bool {
        false
    }

    /// Records the drawing commands into `cmd`.
    ///
    /// `target` is the viewport image, already in `COLOR_ATTACHMENT_OPTIMAL`.
    /// Use `target.begin_rendering` and `end_rendering`, or compute work that
    /// ends with a write into `target.image`, as long as it is back in that
    /// layout when `render` returns.
    fn render(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        target: &Target,
        info: &FrameInfo,
    );
}