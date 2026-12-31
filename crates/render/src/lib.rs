//! What draws into the 3D viewport.
//!
//! A `Renderer` is one way of making a picture: a test pattern today, then a
//! rasterizer, the path tracer, the splat renderer. The `Viewport` owns the
//! image they draw into and the window shows that image.

mod camera;
mod grid_mesh;
mod mesh;
mod renderer;
mod scene;
mod shaders;
mod test_pattern;
mod viewport;
mod pass;

pub use camera::{CameraInput, OrbitCamera};
pub use mesh::{Mesh, MeshVertex};
pub use renderer::{FrameInfo, Renderer};
pub use scene::SceneRenderer;
pub use test_pattern::TestPattern;
pub use viewport::{FORMAT as VIEWPORT_FORMAT, Viewport};