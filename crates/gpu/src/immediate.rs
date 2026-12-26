use ash::vk;

use crate::{Context, Result};

impl Context {
    /// Records commands, submits them, and blocks until the GPU has run them.
    ///
    /// For rare setup work such as uploading a texture. It stalls on purpose,
    /// so never call it from a hot loop.
    ///
    /// Submits to the context's one queue, and Vulkan needs queue access to be
    /// externally synchronized, so call it from the same thread that renders.
    pub fn submit_once(&self, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> Result<()> {
        let device = &self.device;
        let pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(self.queue_family)
                    .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                None,
            )?
        };
        // The pool owns the command buffer, so destroying it cleans up
        // whatever happened below.
        let result = self.submit_once_in(pool, record);
        unsafe { device.destroy_command_pool(pool, None) };
        result
    }

    fn submit_once_in(
        &self,
        pool: vk::CommandPool,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer),
    ) -> Result<()> {
        let device = &self.device;
        unsafe {
            let cmd = device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )?[0];

            device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            record(device, cmd);
            device.end_command_buffer(cmd)?;

            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let commands = [cmd];
            let submit = vk::SubmitInfo::default().command_buffers(&commands);
            let result = device
                .queue_submit(self.queue, &[submit], fence)
                .and_then(|()| device.wait_for_fences(&[fence], true, u64::MAX));
            device.destroy_fence(fence, None);
            Ok(result?)
        }
    }
}