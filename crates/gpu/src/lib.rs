//! Vulkan plumbing for the studio: instance, device, swapchain, frames.
//!
//! Nothing in here knows about winit or egui. Windows come in as raw handles,
//! so the app crate never has to call `ash` itself.

mod context;
mod device;
mod frames;
mod gpu;
mod immediate;
mod swapchain;
mod resources;

pub use ash;
pub use context::{Context, ContextOptions};
pub use frames::{FRAMES_IN_FLIGHT, FrameOutcome, Frames, Target};
pub use gpu::Gpu;
pub use gpu_allocator::MemoryLocation;
pub use resources::{Buffer, Image, SharedAllocator};
pub use swapchain::{Acquire, Present, Swapchain};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("could not load the Vulkan library: {0}")]
    Load(#[from] ash::LoadingError),

    #[error("vulkan call failed: {0}")]
    Vulkan(#[from] ash::vk::Result),

    #[error("handle unavailable: {0}")]
    Handle(#[from] raw_window_handle::HandleError),

    #[error("no suitable GPU: {0}")]
    NoSuitableDevice(String),

    /// Happens while the window is minimized. Skip rendering until it is back.
    #[error("the window has no area to draw into")]
    ZeroSize,

    #[error("GPU memory allocation failed: {0}")]
    Allocation(#[from] gpu_allocator::AllocationError),

    #[error("{0}")]
    InvalidUse(&'static str),
}

pub type Result<T> = std::result::Result<T, GpuError>;