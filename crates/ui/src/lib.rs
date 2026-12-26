//! egui on Vulkan: our own backend, so the UI does not depend on a
//! third-party renderer crate.

mod pipeline;
mod textures;

pub use pipeline::EguiPipeline;
pub use textures::Textures;