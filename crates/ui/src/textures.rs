//! egui's textures on the GPU: the font atlas and anything else egui asks for.

use std::collections::HashMap;

use egui::{ImageData, TextureFilter, TextureId, TextureWrapMode, epaint::ImageDelta};
use gpu::{
    Buffer, Context, GpuError, Image, MemoryLocation, Result,
    ash::{self, vk},
};

/// Room for this many textures. egui normally needs one (the fonts), plus
/// one for each image the UI shows.
const MAX_TEXTURES: u32 = 256;

struct Texture {
    image: Image,
    set: vk::DescriptorSet,
}

type SamplerKey = (vk::Filter, vk::Filter, vk::SamplerAddressMode);

/// Owns every texture egui uses, and the descriptor set for each.
///
/// Must be dropped before the `Gpu` it was made from.
pub struct Textures {
    device: ash::Device,
    pool: vk::DescriptorPool,
    layout: vk::DescriptorSetLayout,
    samplers: HashMap<SamplerKey, vk::Sampler>,
    textures: HashMap<TextureId, Texture>,
    /// Textures egui is done with. They are freed on the next update rather
    /// than at once, because this frame's commands may still point at them.
    pending_free: Vec<TextureId>,
    /// Images owned by someone else (a 3D viewport, say) that egui shows as
    /// `TextureId::User`. Only the descriptor set lives here, not the image.
    external: HashMap<u64, vk::DescriptorSet>,
    next_external: u64,
}

impl Textures {
    pub fn new(ctx: &Context) -> Result<Self> {
        let device = ctx.device.clone();

        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?
        };

        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(MAX_TEXTURES)];
        let pool = match unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    // Sets are freed one by one when egui frees a texture.
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .max_sets(MAX_TEXTURES)
                    .pool_sizes(&sizes),
                None,
            )
        } {
            Ok(pool) => pool,
            Err(err) => {
                unsafe { device.destroy_descriptor_set_layout(layout, None) };
                return Err(err.into());
            }
        };

        Ok(Self {
            device,
            pool,
            layout,
            samplers: HashMap::new(),
            textures: HashMap::new(),
            pending_free: Vec::new(),
            external: HashMap::new(),
            next_external: 0,
        })
    }

    /// Layout of the one descriptor set the egui pipeline samples from.
    pub fn layout(&self) -> vk::DescriptorSetLayout {
        self.layout
    }

    /// The descriptor set to bind when drawing with `id`.
    pub fn descriptor_set(&self, id: TextureId) -> Option<vk::DescriptorSet> {
        match id {
            TextureId::User(n) => self.external.get(&n).copied(),
            TextureId::Managed(_) => self.textures.get(&id).map(|texture| texture.set),
        }
    }

    /// Lets egui show an image that someone else owns. `view` must be in
    /// `SHADER_READ_ONLY_OPTIMAL` whenever egui draws, and must outlive its
    /// registration (call `remove_external` before destroying the image).
    pub fn add_external(&mut self, view: vk::ImageView) -> Result<TextureId> {
        let sampler = self.sampler(&egui::TextureOptions::LINEAR)?;
        let set = self.make_set(view, sampler)?;
        let n = self.next_external;
        self.next_external += 1;
        self.external.insert(n, set);
        Ok(TextureId::User(n))
    }

    /// Points an external texture at a new image view, for when the image was
    /// recreated (a resized viewport). The id stays the same.
    pub fn replace_external(
        &mut self,
        ctx: &Context,
        id: TextureId,
        view: vk::ImageView,
    ) -> Result<()> {
        let TextureId::User(n) = id else {
            return Err(GpuError::InvalidUse("not an external texture id"));
        };
        let sampler = self.sampler(&egui::TextureOptions::LINEAR)?;
        // Commands in flight may still use the old set.
        ctx.wait_idle();
        let set = self.make_set(view, sampler)?;
        if let Some(old) = self.external.insert(n, set) {
            self.release_set(old);
        }
        Ok(())
    }

    /// Forgets an external texture. Call before destroying its image.
    pub fn remove_external(&mut self, ctx: &Context, id: TextureId) {
        if let TextureId::User(n) = id {
            if let Some(set) = self.external.remove(&n) {
                ctx.wait_idle();
                self.release_set(set);
            }
        }
    }

    /// Applies the texture changes egui asked for this frame. Call before
    /// recording the frame's draw commands.
    ///
    /// Changes are rare (the font atlas grows when new glyphs show up), so
    /// this waits for the GPU to go idle first. That keeps it correct without
    /// tracking which frame in flight still uses which texture.
    pub fn update(&mut self, ctx: &Context, delta: &egui::TexturesDelta) -> Result<()> {
        if self.pending_free.is_empty() && delta.set.is_empty() && delta.free.is_empty() {
            return Ok(());
        }
        ctx.wait_idle();

        // The frames that used these are done now.
        for id in std::mem::take(&mut self.pending_free) {
            if let Some(texture) = self.textures.remove(&id) {
                self.release_set(texture.set);
            }
        }

        // Several deltas can queue up for one texture; they must be applied in
        // order, so a patch never lands before the image it patches.
        for (id, deltas) in &delta.set {
            for image_delta in deltas {
                self.set_texture(ctx, *id, image_delta)?;
            }
        }
        self.pending_free.extend(delta.free.iter().copied());
        Ok(())
    }

    fn set_texture(&mut self, ctx: &Context, id: TextureId, delta: &ImageDelta) -> Result<()> {
        // Colour is the only kind of image egui 0.38 has.
        let ImageData::Color(image) = &delta.image;
        let [width, height] = image.resolution();
        if width == 0 || height == 0 {
            return Ok(());
        }

        // egui's colours are premultiplied RGBA, four bytes per pixel.
        let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
        let mut staging = Buffer::new(
            ctx,
            bytes.len() as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "egui texture staging",
        )?;
        staging.write(0, &bytes)?;

        let extent = vk::Extent3D {
            width: width as u32,
            height: height as u32,
            depth: 1,
        };

        match delta.pos {
            // A whole new image. If the id already had one, it is replaced.
            None => {
                let image = Image::new_2d(
                    ctx,
                    vk::Extent2D {
                        width: extent.width,
                        height: extent.height,
                    },
                    vk::Format::R8G8B8A8_UNORM,
                    vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                    "egui texture",
                )?;
                ctx.submit_once(|device, cmd| {
                    barrier(device, cmd, image.handle, Barrier::UNDEFINED_TO_COPY);
                    copy_to_image(device, cmd, staging.handle, image.handle, [0, 0], extent);
                    barrier(device, cmd, image.handle, Barrier::COPY_TO_SAMPLED);
                })?;

                let sampler = self.sampler(&delta.options)?;
                let set = self.make_set(image.view, sampler)?;
                if let Some(old) = self.textures.insert(id, Texture { image, set }) {
                    self.release_set(old.set);
                }
            }
            // A patch into an existing image, such as new glyphs in the atlas.
            Some([x, y]) => {
                let Some(texture) = self.textures.get(&id) else {
                    log::warn!("egui patched texture {id:?}, which does not exist");
                    return Ok(());
                };
                let fits = x + width <= texture.image.extent.width as usize
                    && y + height <= texture.image.extent.height as usize;
                if !fits {
                    log::warn!("egui texture patch for {id:?} falls outside the image");
                    return Ok(());
                }
                let handle = texture.image.handle;
                ctx.submit_once(|device, cmd| {
                    barrier(device, cmd, handle, Barrier::SAMPLED_TO_COPY);
                    copy_to_image(
                        device,
                        cmd,
                        staging.handle,
                        handle,
                        [x as i32, y as i32],
                        extent,
                    );
                    barrier(device, cmd, handle, Barrier::COPY_TO_SAMPLED);
                })?;
            }
        }
        Ok(())
    }

    /// One sampler per distinct filter and wrap setting, made on first use.
    fn sampler(&mut self, options: &egui::TextureOptions) -> Result<vk::Sampler> {
        let filter = |f: TextureFilter| match f {
            TextureFilter::Nearest => vk::Filter::NEAREST,
            TextureFilter::Linear => vk::Filter::LINEAR,
        };
        let wrap = match options.wrap_mode {
            TextureWrapMode::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            TextureWrapMode::Repeat => vk::SamplerAddressMode::REPEAT,
            TextureWrapMode::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
        };
        let key = (
            filter(options.magnification),
            filter(options.minification),
            wrap,
        );
        if let Some(&sampler) = self.samplers.get(&key) {
            return Ok(sampler);
        }
        let info = vk::SamplerCreateInfo::default()
            .mag_filter(key.0)
            .min_filter(key.1)
            .address_mode_u(wrap)
            .address_mode_v(wrap)
            .address_mode_w(wrap)
            .max_lod(vk::LOD_CLAMP_NONE);
        let sampler = unsafe { self.device.create_sampler(&info, None)? };
        self.samplers.insert(key, sampler);
        Ok(sampler)
    }

    fn make_set(&self, view: vk::ImageView, sampler: vk::Sampler) -> Result<vk::DescriptorSet> {
        let layouts = [self.layout];
        let set = unsafe {
            self.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&layouts),
            )
        }
            .map_err(|err| match err {
                vk::Result::ERROR_OUT_OF_POOL_MEMORY => {
                    GpuError::InvalidUse("too many egui textures at once")
                }
                other => GpuError::Vulkan(other),
            })?[0];

        let image_info = [vk::DescriptorImageInfo::default()
            .sampler(sampler)
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info);
        unsafe { self.device.update_descriptor_sets(&[write], &[]) };
        Ok(set)
    }

    fn release_set(&self, set: vk::DescriptorSet) {
        if let Err(err) = unsafe { self.device.free_descriptor_sets(self.pool, &[set]) } {
            log::warn!("could not free an egui descriptor set: {err}");
        }
    }
}

impl Drop for Textures {
    fn drop(&mut self) {
        unsafe {
            if let Err(err) = self.device.device_wait_idle() {
                log::warn!("device_wait_idle failed: {err}");
            }
            // Destroying the pool frees every set made from it. The images
            // are destroyed afterwards, when the map drops.
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device.destroy_descriptor_set_layout(self.layout, None);
            for &sampler in self.samplers.values() {
                self.device.destroy_sampler(sampler, None);
            }
        }
    }
}

/// The three layout changes an egui texture goes through.
struct Barrier {
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
}

impl Barrier {
    const UNDEFINED_TO_COPY: Barrier = Barrier {
        old: vk::ImageLayout::UNDEFINED,
        new: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        src_stage: vk::PipelineStageFlags2::NONE,
        src_access: vk::AccessFlags2::NONE,
        dst_stage: vk::PipelineStageFlags2::COPY,
        dst_access: vk::AccessFlags2::TRANSFER_WRITE,
    };
    const SAMPLED_TO_COPY: Barrier = Barrier {
        old: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        new: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        src_stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
        src_access: vk::AccessFlags2::NONE,
        dst_stage: vk::PipelineStageFlags2::COPY,
        dst_access: vk::AccessFlags2::TRANSFER_WRITE,
    };
    const COPY_TO_SAMPLED: Barrier = Barrier {
        old: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        new: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        src_stage: vk::PipelineStageFlags2::COPY,
        src_access: vk::AccessFlags2::TRANSFER_WRITE,
        dst_stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
        dst_access: vk::AccessFlags2::SHADER_SAMPLED_READ,
    };
}

fn barrier(device: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, b: Barrier) {
    let barriers = [vk::ImageMemoryBarrier2::default()
        .src_stage_mask(b.src_stage)
        .src_access_mask(b.src_access)
        .dst_stage_mask(b.dst_stage)
        .dst_access_mask(b.dst_access)
        .old_layout(b.old)
        .new_layout(b.new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })];
    let dependency = vk::DependencyInfo::default().image_memory_barriers(&barriers);
    unsafe { device.cmd_pipeline_barrier2(cmd, &dependency) };
}

fn copy_to_image(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    buffer: vk::Buffer,
    image: vk::Image,
    offset: [i32; 2],
    extent: vk::Extent3D,
) {
    let region = vk::BufferImageCopy::default()
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_offset(vk::Offset3D {
            x: offset[0],
            y: offset[1],
            z: 0,
        })
        .image_extent(extent);
    unsafe {
        device.cmd_copy_buffer_to_image(
            cmd,
            buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &[region],
        )
    };
}