//! Vulkan plumbing for the studio: instance, device, swapchain, frames.
//!
//! Nothing in here knows about winit or egui. Windows come in as raw handles,
//! so the app crate never has to call `ash` itself.

mod context;

pub use ash;
pub use context::{Context, ContextOptions};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("could not load the Vulkan library: {0}")]
    Load(#[from] ash::LoadingError),

    #[error("vulkan call failed: {0}")]
    Vulkan(#[from] ash::vk::Result),

    #[error("window handle unavailable: {0}")]
    Handle(#[from] raw_window_handle::HandleError),

    #[error("no suitable GPU: {0}")]
    NoSuitableDevice(String),
}

pub type Result<T> = std::result::Result<T, GpuError>;