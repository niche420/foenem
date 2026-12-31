//! GPU buffers and images, with their memory managed by `gpu-allocator`.

use std::sync::{Arc, Mutex, MutexGuard};

use ash::vk;
use gpu_allocator::{
    MemoryLocation,
    vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc},
};

use crate::{Context, GpuError, Result};

/// One allocator shared by everything that needs GPU memory.
pub type SharedAllocator = Arc<Mutex<Allocator>>;

pub(crate) fn create_allocator(
    instance: &ash::Instance,
    device: &ash::Device,
    physical_device: vk::PhysicalDevice,
) -> Result<SharedAllocator> {
    let allocator = Allocator::new(&AllocatorCreateDesc {
        instance: instance.clone(),
        device: device.clone(),
        physical_device,
        debug_settings: Default::default(),
        buffer_device_address: false,
        allocation_sizes: Default::default(),
    })?;
    Ok(Arc::new(Mutex::new(allocator)))
}

/// A poisoned lock only means another thread panicked while holding it. The
/// allocator itself is still usable, so carry on.
fn lock(allocator: &SharedAllocator) -> MutexGuard<'_, Allocator> {
    allocator
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A `vk::Buffer` with its memory. Freed on drop, which must happen before
/// the `Context` it came from is dropped.
pub struct Buffer {
    device: ash::Device,
    allocator: SharedAllocator,
    pub handle: vk::Buffer,
    allocation: Option<Allocation>,
    pub size: vk::DeviceSize,
}

impl Buffer {
    /// `location` decides where the memory lives:
    /// - `CpuToGpu`: CPU-writable, for per-frame data (vertices, uniforms)
    /// - `GpuOnly`: fastest for the GPU, filled through a staging buffer
    /// - `GpuToCpu`: for reading results back
    pub fn new(
        ctx: &Context,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
        name: &str,
    ) -> Result<Self> {
        let device = ctx.device.clone();
        let allocator = ctx.allocator().clone();

        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let handle = unsafe { device.create_buffer(&info, None)? };
        let requirements = unsafe { device.get_buffer_memory_requirements(handle) };

        let allocation = match lock(&allocator).allocate(&AllocationCreateDesc {
            name,
            requirements,
            location,
            linear: true,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        }) {
            Ok(allocation) => allocation,
            Err(err) => {
                unsafe { device.destroy_buffer(handle, None) };
                return Err(err.into());
            }
        };

        if let Err(err) =
            unsafe { device.bind_buffer_memory(handle, allocation.memory(), allocation.offset()) }
        {
            unsafe { device.destroy_buffer(handle, None) };
            if let Err(free_err) = lock(&allocator).free(allocation) {
                log::warn!("could not free allocation '{name}': {free_err}");
            }
            return Err(err.into());
        }

        Ok(Self {
            device,
            allocator,
            handle,
            allocation: Some(allocation),
            size,
        })
    }

    /// The whole buffer as bytes, if its memory is CPU-visible.
    pub fn mapped(&mut self) -> Option<&mut [u8]> {
        self.allocation.as_mut()?.mapped_slice_mut()
    }

    /// Copies `data` into the buffer at byte `offset`. Only for CPU-visible
    /// memory.
    pub fn write(&mut self, offset: usize, data: &[u8]) -> Result<()> {
        let bytes = self.mapped().ok_or(GpuError::InvalidUse(
            "buffer memory is not CPU-visible, use a staging buffer",
        ))?;
        let end = offset
            .checked_add(data.len())
            .filter(|&end| end <= bytes.len())
            .ok_or(GpuError::InvalidUse(
                "write goes past the end of the buffer",
            ))?;
        bytes[offset..end].copy_from_slice(data);
        Ok(())
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { self.device.destroy_buffer(self.handle, None) };
        if let Some(allocation) = self.allocation.take() {
            if let Err(err) = lock(&self.allocator).free(allocation) {
                log::warn!("could not free a buffer allocation: {err}");
            }
        }
    }
}

/// A 2D `vk::Image` with its memory and a view over all of it (colour or
/// depth, depending on how it was made).
/// Freed on drop, which must happen before the `Context` is dropped.
pub struct Image {
    device: ash::Device,
    allocator: SharedAllocator,
    pub handle: vk::Image,
    pub view: vk::ImageView,
    allocation: Option<Allocation>,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
}

impl Image {
    /// A single-mip, single-sample image in GPU-only memory, in the
    /// `UNDEFINED` layout. Move it to a usable layout with a barrier before
    /// first use.
    pub fn new_2d(
        ctx: &Context,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        name: &str,
    ) -> Result<Self> {
        Self::create(
            ctx,
            extent,
            format,
            usage,
            vk::ImageAspectFlags::COLOR,
            name,
        )
    }

    /// The format `new_depth` uses. Pipelines that test against a depth image
    /// need to be told this.
    pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;

    /// A depth buffer: `DEPTH_FORMAT`, usable as a depth attachment, in the
    /// `UNDEFINED` layout.
    pub fn new_depth(ctx: &Context, extent: vk::Extent2D, name: &str) -> Result<Self> {
        Self::create(
            ctx,
            extent,
            Self::DEPTH_FORMAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            name,
        )
    }

    fn create(
        ctx: &Context,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
    ) -> Result<Self> {
        let device = ctx.device.clone();
        let allocator = ctx.allocator().clone();

        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: extent.width,
                height: extent.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let handle = unsafe { device.create_image(&info, None)? };
        let requirements = unsafe { device.get_image_memory_requirements(handle) };

        let allocation = match lock(&allocator).allocate(&AllocationCreateDesc {
            name,
            requirements,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        }) {
            Ok(allocation) => allocation,
            Err(err) => {
                unsafe { device.destroy_image(handle, None) };
                return Err(err.into());
            }
        };

        let free = |allocation| {
            if let Err(err) = lock(&allocator).free(allocation) {
                log::warn!("could not free allocation '{name}': {err}");
            }
        };

        if let Err(err) =
            unsafe { device.bind_image_memory(handle, allocation.memory(), allocation.offset()) }
        {
            unsafe { device.destroy_image(handle, None) };
            free(allocation);
            return Err(err.into());
        }

        let view_info = vk::ImageViewCreateInfo::default()
            .image(handle)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: aspect,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = match unsafe { device.create_image_view(&view_info, None) } {
            Ok(view) => view,
            Err(err) => {
                unsafe { device.destroy_image(handle, None) };
                free(allocation);
                return Err(err.into());
            }
        };

        Ok(Self {
            device,
            allocator,
            handle,
            view,
            allocation: Some(allocation),
            format,
            extent,
        })
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_image_view(self.view, None);
            self.device.destroy_image(self.handle, None);
        }
        if let Some(allocation) = self.allocation.take() {
            if let Err(err) = lock(&self.allocator).free(allocation) {
                log::warn!("could not free an image allocation: {err}");
            }
        }
    }
}