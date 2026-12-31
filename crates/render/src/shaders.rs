//! Loading compiled shaders.

use std::io::Cursor;

use gpu::{
    GpuError, Result,
    ash::{self, vk},
};

/// Makes a shader module from the bytes of a `.spv` file. The caller
/// destroys it once the pipeline is built.
pub fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    // `read_spv` copies the bytes into an aligned buffer; a `&[u8]` has no
    // alignment guarantee and SPIR-V is made of 32-bit words.
    let code = ash::util::read_spv(&mut Cursor::new(bytes))
        .map_err(|_| GpuError::InvalidUse("shader file is not valid SPIR-V"))?;
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    Ok(unsafe { device.create_shader_module(&info, None)? })
}