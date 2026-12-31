use glam::Mat4;
use gpu::ash;
use gpu::ash::vk;

mod grid;
mod mesh;

pub use grid::GridPass;
pub use mesh::MeshPass;

pub trait Pass {
    fn draw(&self, device: &ash::Device, cmd: vk::CommandBuffer, view_proj: &Mat4);
}