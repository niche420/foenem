use ash::{khr, vk};
use crate::GpuError;

/// Best GPU that does Vulkan 1.3, dynamic rendering, synchronization2,
/// swapchains, and has a queue family for graphics and presenting.
/// Discrete beats integrated.
pub unsafe fn pick_physical_device(
    instance: &ash::Instance,
    surface_loader: &khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> crate::Result<PickedDevice> {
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

pub struct PickedDevice {
    pub device: vk::PhysicalDevice,
    pub queue_family: u32,
    pub name: String,
}

impl PickedDevice {
    pub unsafe fn create_device(&self, instance: &ash::Instance) -> crate::Result<ash::Device> {
        let priorities = [1.0_f32];
        let queue_infos = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(self.queue_family)
            .queue_priorities(&priorities)];

        let extensions = [khr::swapchain::NAME.as_ptr()];
        let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);

        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_infos)
            .enabled_extension_names(&extensions)
            .push_next(&mut features13);
        Ok(unsafe { instance.create_device(self.device, &info, None)? })
    }
}