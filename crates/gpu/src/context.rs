use std::{
    borrow::Cow,
    ffi::{CStr, c_char, c_void},
};

use ash::{ext, khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::{GpuError, Result};

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

#[derive(Debug, Clone, Copy)]
pub struct ContextOptions {
    /// Turn on the Khronos validation layer. It is slow, but it is how you
    /// find synchronization and lifetime bugs. On by default in debug builds.
    pub validation: bool,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            validation: cfg!(debug_assertions),
        }
    }
}

/// Instance, surface, physical device, logical device and one queue.
///
/// Requires Vulkan 1.3 with `dynamic_rendering` and `synchronization2`, and
/// one queue family that can do both graphics and presenting. Later features
/// (ray tracing, a separate compute queue) are added here.
pub struct Context {
    // Kept alive for as long as the instance. Dropping the entry unloads the
    // Vulkan library.
    _entry: ash::Entry,
    pub instance: ash::Instance,
    debug: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub surface_loader: khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
    pub physical_device: vk::PhysicalDevice,
    pub device_name: String,
    pub device: ash::Device,
    pub queue_family: u32,
    pub queue: vk::Queue,
}

impl Context {
    /// # Safety
    /// `window` must stay alive for as long as the returned `Context`, since
    /// the surface is created from its native handles.
    pub unsafe fn new<W>(window: &W, options: ContextOptions) -> Result<Self>
    where
        W: HasDisplayHandle + HasWindowHandle,
    {
        let display = window.display_handle()?.as_raw();
        let window_handle = window.window_handle()?.as_raw();

        let entry = unsafe { ash::Entry::load()? };

        let validation = options.validation && validation_available(&entry);
        if options.validation && !validation {
            log::warn!("validation requested but {VALIDATION_LAYER:?} is not installed");
        }

        let instance = create_instance(&entry, display, validation)?;

        // From here on, an early return must clean up what exists so far,
        // so each failure path destroys the pieces created before it.
        let debug = if validation {
            let loader = ext::debug_utils::Instance::new(&entry, &instance);
            match unsafe { loader.create_debug_utils_messenger(&messenger_info(), None) } {
                Ok(messenger) => Some((loader, messenger)),
                Err(err) => {
                    unsafe { instance.destroy_instance(None) };
                    return Err(err.into());
                }
            }
        } else {
            None
        };

        let surface_loader = khr::surface::Instance::new(&entry, &instance);
        let surface = match unsafe {
            ash_window::create_surface(&entry, &instance, display, window_handle, None)
        } {
            Ok(surface) => surface,
            Err(err) => {
                unsafe { destroy_instance_parts(&instance, &debug, None, &surface_loader) };
                return Err(err.into());
            }
        };

        let picked = match unsafe { pick_physical_device(&instance, &surface_loader, surface) } {
            Ok(picked) => picked,
            Err(err) => {
                unsafe {
                    destroy_instance_parts(&instance, &debug, Some(surface), &surface_loader)
                };
                return Err(err);
            }
        };
        log::info!("using GPU: {}", picked.name);

        let device = match unsafe { create_device(&instance, picked.device, picked.queue_family) } {
            Ok(device) => device,
            Err(err) => {
                unsafe {
                    destroy_instance_parts(&instance, &debug, Some(surface), &surface_loader)
                };
                return Err(err);
            }
        };
        let queue = unsafe { device.get_device_queue(picked.queue_family, 0) };

        Ok(Self {
            _entry: entry,
            instance,
            debug,
            surface_loader,
            surface,
            physical_device: picked.device,
            device_name: picked.name,
            device,
            queue_family: picked.queue_family,
            queue,
        })
    }

    /// Blocks until the GPU has finished everything submitted so far.
    /// Call before destroying anything the GPU might still be using.
    pub fn wait_idle(&self) {
        if let Err(err) = unsafe { self.device.device_wait_idle() } {
            log::warn!("device_wait_idle failed: {err}");
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // Anything that was created from the device (swapchain, images,
        // pipelines) must already be gone. Owners drop before the Context.
        unsafe {
            self.wait_idle();
            self.device.destroy_device(None);
            destroy_instance_parts(
                &self.instance,
                &self.debug,
                Some(self.surface),
                &self.surface_loader,
            );
        }
    }
}

/// Destroys the surface, the debug messenger and the instance, in that order.
unsafe fn destroy_instance_parts(
    instance: &ash::Instance,
    debug: &Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    surface: Option<vk::SurfaceKHR>,
    surface_loader: &khr::surface::Instance,
) {
    unsafe {
        if let Some(surface) = surface {
            surface_loader.destroy_surface(surface, None);
        }
        if let Some((loader, messenger)) = debug {
            loader.destroy_debug_utils_messenger(*messenger, None);
        }
        instance.destroy_instance(None);
    }
}

fn validation_available(entry: &ash::Entry) -> bool {
    let layers = unsafe { entry.enumerate_instance_layer_properties() }.unwrap_or_default();
    layers.iter().any(|layer| {
        layer
            .layer_name_as_c_str()
            .is_ok_and(|name| name == VALIDATION_LAYER)
    })
}

fn create_instance(
    entry: &ash::Entry,
    display: raw_window_handle::RawDisplayHandle,
    validation: bool,
) -> Result<ash::Instance> {
    let app_info = vk::ApplicationInfo::default()
        .application_name(c"foenem")
        .application_version(vk::make_api_version(0, 0, 1, 0))
        .engine_name(c"foenem")
        .api_version(vk::API_VERSION_1_3);

    // Whatever the platform needs to make a surface (VK_KHR_surface plus
    // the Win32, Xlib, Wayland... one).
    let mut extensions: Vec<*const c_char> =
        ash_window::enumerate_required_extensions(display)?.to_vec();
    let mut layers: Vec<*const c_char> = Vec::new();
    if validation {
        extensions.push(ext::debug_utils::NAME.as_ptr());
        layers.push(VALIDATION_LAYER.as_ptr());
    }

    let info = vk::InstanceCreateInfo::default()
        .application_info(&app_info)
        .enabled_extension_names(&extensions)
        .enabled_layer_names(&layers);
    Ok(unsafe { entry.create_instance(&info, None)? })
}

fn messenger_info() -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
    vk::DebugUtilsMessengerCreateInfoEXT::default()
        .message_severity(
            vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
        )
        .message_type(
            vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
        )
        .pfn_user_callback(Some(debug_callback))
}

/// Routes validation messages into the `log` crate.
unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    kind: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user_data: *mut c_void,
) -> vk::Bool32 {
    let message: Cow<'_, str> = if data.is_null() {
        Cow::Borrowed("(no message)")
    } else {
        unsafe { CStr::from_ptr((*data).p_message) }.to_string_lossy()
    };
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        log::error!("[vulkan {kind:?}] {message}");
    } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        log::warn!("[vulkan {kind:?}] {message}");
    } else {
        log::debug!("[vulkan {kind:?}] {message}");
    }
    // FALSE means: do not abort the call that triggered the message.
    vk::FALSE
}

struct PickedDevice {
    device: vk::PhysicalDevice,
    queue_family: u32,
    name: String,
}

/// Best GPU that does Vulkan 1.3, dynamic rendering, synchronization2,
/// swapchains, and has a queue family for graphics and presenting.
/// Discrete beats integrated.
unsafe fn pick_physical_device(
    instance: &ash::Instance,
    surface_loader: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> Result<PickedDevice> {
    let devices = unsafe { instance.enumerate_physical_devices()? };
    let mut best: Option<(u32, PickedDevice)> = None;
    let mut rejected = Vec::new();

    for device in devices {
        let props = unsafe { instance.get_physical_device_properties(device) };
        let name = props
            .device_name_as_c_str()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "unknown GPU".into());

        match unsafe { check_device(instance, surface_loader, surface, device, &props) } {
            Ok(queue_family) => {
                let score = match props.device_type {
                    vk::PhysicalDeviceType::DISCRETE_GPU => 2,
                    vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
                    _ => 0,
                };
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((
                        score,
                        PickedDevice {
                            device,
                            queue_family,
                            name,
                        },
                    ));
                }
            }
            Err(reason) => rejected.push(format!("{name}: {reason}")),
        }
    }

    best.map(|(_, picked)| picked).ok_or_else(|| {
        GpuError::NoSuitableDevice(if rejected.is_empty() {
            "no Vulkan devices found".into()
        } else {
            rejected.join("; ")
        })
    })
}

/// `Ok(queue family)` if the device qualifies, otherwise why not.
unsafe fn check_device(
    instance: &ash::Instance,
    surface_loader: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
    device: vk::PhysicalDevice,
    props: &vk::PhysicalDeviceProperties,
) -> std::result::Result<u32, String> {
    if props.api_version < vk::API_VERSION_1_3 {
        return Err("needs Vulkan 1.3".into());
    }

    let extensions = unsafe { instance.enumerate_device_extension_properties(device) }
        .map_err(|e| e.to_string())?;
    let has_swapchain = extensions.iter().any(|e| {
        e.extension_name_as_c_str()
            .is_ok_and(|name| name == khr::swapchain::NAME)
    });
    if !has_swapchain {
        return Err("no swapchain support".into());
    }

    let mut features13 = vk::PhysicalDeviceVulkan13Features::default();
    {
        let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut features13);
        unsafe { instance.get_physical_device_features2(device, &mut features2) };
    }
    if features13.dynamic_rendering == vk::FALSE || features13.synchronization2 == vk::FALSE {
        return Err("needs dynamic rendering and synchronization2".into());
    }

    let families = unsafe { instance.get_physical_device_queue_family_properties(device) };
    for (index, family) in families.iter().enumerate() {
        let index = index as u32;
        let can_present =
            unsafe { surface_loader.get_physical_device_surface_support(device, index, surface) }
                .map_err(|e| e.to_string())?;
        if family.queue_flags.contains(vk::QueueFlags::GRAPHICS) && can_present {
            return Ok(index);
        }
    }
    Err("no queue family for graphics and presenting".into())
}

unsafe fn create_device(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    queue_family: u32,
) -> Result<ash::Device> {
    let priorities = [1.0_f32];
    let queue_infos = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(queue_family)
        .queue_priorities(&priorities)];

    let extensions = [khr::swapchain::NAME.as_ptr()];
    let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
        .dynamic_rendering(true)
        .synchronization2(true);

    let info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_extension_names(&extensions)
        .push_next(&mut features13);
    Ok(unsafe { instance.create_device(physical_device, &info, None)? })
}