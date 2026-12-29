//! What draws into the 3D viewport.
//!
//! A `Renderer` is one way of making a picture: a test pattern today, then a
//! rasterizer, the path tracer, the splat renderer. The `Viewport` owns the
//! image they draw into and the window shows that image.

mod camera;
mod grid_mesh;
mod grid_renderer;
mod math;
mod renderer;
mod test_pattern;
mod viewport;

pub use camera::{CameraInput, OrbitCamera};
pub use grid_renderer::GridRenderer;
pub use renderer::{FrameInfo, Renderer};
pub use test_pattern::TestPattern;
pub use viewport::{FORMAT as VIEWPORT_FORMAT, Viewport};