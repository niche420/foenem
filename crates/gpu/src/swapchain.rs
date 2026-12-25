use ash::{khr, vk};

use crate::{Context, GpuError, Result};

/// The images we draw into and hand to the window system.
///
/// Dropping it destroys the image views and the swapchain, so it must be
/// dropped before the `Context` it came from, and only once the GPU is done
/// with its images.
pub struct Swapchain {
    device: ash::Device,
    loader: khr::swapchain::Device,
    handle: vk::SwapchainKHR,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    pub images: Vec<vk::Image>,
    pub views: Vec<vk::ImageView>,
}

/// Result of asking for the next image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acquire {
    /// Draw into `images[index]`. `suboptimal` still works but the swapchain
    /// no longer matches the window exactly, so recreate it soon.
    Image { index: u32, suboptimal: bool },
    /// The window changed under us. Recreate the swapchain and try again.
    OutOfDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Present {
    Ok,
    /// Recreate the swapchain before the next frame.
    NeedsRecreate,
}

impl Swapchain {
    /// `size` is the window's size in physical pixels.
    /// Fails with `GpuError::ZeroSize` while the window is minimized.
    pub fn new(ctx: &Context, size: (u32, u32)) -> Result<Self> {
        Self::build(ctx, size, vk::SwapchainKHR::null())
    }

    /// Rebuilds for a new window size, reusing the old swapchain's resources
    /// where the driver can. Wait for the GPU to be idle first, with
    /// `ctx.wait_idle()`, because the old images are destroyed here.
    ///
    /// If this fails, `self` is left as it was.
    pub fn recreate(&mut self, ctx: &Context, size: (u32, u32)) -> Result<()> {
        let new = Self::build(ctx, size, self.handle)?;
        // Dropping the old value destroys its views and swapchain.
        *self = new;
        Ok(())
    }

    fn build(ctx: &Context, size: (u32, u32), old: vk::SwapchainKHR) -> Result<Self> {
        let caps = unsafe {
            ctx.surface_loader
                .get_physical_device_surface_capabilities(ctx.physical_device, ctx.surface)?
        };
        let formats = unsafe {
            ctx.surface_loader
                .get_physical_device_surface_formats(ctx.physical_device, ctx.surface)?
        };

        let surface_format = choose_format(&formats)?;
        let extent = choose_extent(&caps, size);
        if extent.width == 0 || extent.height == 0 {
            return Err(GpuError::ZeroSize);
        }

        // One more than the minimum, so we are not waiting on the driver.
        // `max_image_count == 0` means there is no upper limit.
        let mut image_count = caps.min_image_count + 1;
        if caps.max_image_count > 0 {
            image_count = image_count.min(caps.max_image_count);
        }

        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(ctx.surface)
            .min_image_count(image_count)
            .image_format(surface_format.format)
            .image_color_space(surface_format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
            // FIFO is the only mode every driver must support. It is vsync.
            .present_mode(vk::PresentModeKHR::FIFO)
            .clipped(true)
            .old_swapchain(old);

        let loader = khr::swapchain::Device::new(&ctx.instance, &ctx.device);
        let handle = unsafe { loader.create_swapchain(&info, None)? };

        // From here on, failures have to destroy the swapchain we just made.
        let images = match unsafe { loader.get_swapchain_images(handle) } {
            Ok(images) => images,
            Err(err) => {
                unsafe { loader.destroy_swapchain(handle, None) };
                return Err(err.into());
            }
        };

        let mut views = Vec::with_capacity(images.len());
        for &image in &images {
            match unsafe { create_view(&ctx.device, image, surface_format.format) } {
                Ok(view) => views.push(view),
                Err(err) => {
                    unsafe {
                        for view in views {
                            ctx.device.destroy_image_view(view, None);
                        }
                        loader.destroy_swapchain(handle, None);
                    }
                    return Err(err.into());
                }
            }
        }

        log::info!(
            "swapchain: {}x{}, {:?}, {} images",
            extent.width,
            extent.height,
            surface_format.format,
            images.len()
        );

        Ok(Self {
            device: ctx.device.clone(),
            loader,
            handle,
            format: surface_format.format,
            extent,
            images,
            views,
        })
    }

    /// Asks for the next image to draw into. `signal` is signalled when the
    /// image is actually ready, so the first GPU work that touches it must
    /// wait on that semaphore.
    pub fn acquire(&self, signal: vk::Semaphore) -> Result<Acquire> {
        let result = unsafe {
            self.loader
                .acquire_next_image(self.handle, u64::MAX, signal, vk::Fence::null())
        };
        match result {
            Ok((index, suboptimal)) => Ok(Acquire::Image { index, suboptimal }),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(Acquire::OutOfDate),
            Err(err) => Err(err.into()),
        }
    }

    /// Queues `index` for display once `wait` is signalled.
    pub fn present(&self, queue: vk::Queue, wait: vk::Semaphore, index: u32) -> Result<Present> {
        let wait = [wait];
        let swapchains = [self.handle];
        let indices = [index];
        let info = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        match unsafe { self.loader.queue_present(queue, &info) } {
            Ok(false) => Ok(Present::Ok),
            Ok(true) => Ok(Present::NeedsRecreate),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(Present::NeedsRecreate),
            Err(err) => Err(err.into()),
        }
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        unsafe {
            for &view in &self.views {
                self.device.destroy_image_view(view, None);
            }
            self.loader.destroy_swapchain(self.handle, None);
        }
    }
}

/// Prefers a UNORM format. egui expects to write gamma-encoded values
/// straight to the framebuffer, and Gaussian splatting blends in that space
/// too, so an sRGB format (which would encode a second time) is wrong here.
fn choose_format(formats: &[vk::SurfaceFormatKHR]) -> Result<vk::SurfaceFormatKHR> {
    formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f.format,
                vk::Format::B8G8R8A8_UNORM | vk::Format::R8G8B8A8_UNORM
            ) && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .or_else(|| formats.first().copied())
        .ok_or_else(|| GpuError::NoSuitableDevice("the surface reports no formats".into()))
}

/// The surface usually dictates the size. `u32::MAX` means "your choice",
/// so then the window size is used, clamped to what the driver allows.
fn choose_extent(caps: &vk::SurfaceCapabilitiesKHR, size: (u32, u32)) -> vk::Extent2D {
    if caps.current_extent.width != u32::MAX {
        return caps.current_extent;
    }
    vk::Extent2D {
        width: size
            .0
            .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
        height: size
            .1
            .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
    }
}

unsafe fn create_view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
) -> std::result::Result<vk::ImageView, vk::Result> {
    let info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        });
    unsafe { device.create_image_view(&info, None) }
}