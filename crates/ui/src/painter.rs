//! Draws egui's output with Vulkan.
//!
//! Per frame, in this order:
//!
//! 0. `update_textures`: for every egui frame, drawn or not.
//! 1. `prepare`: upload mesh data. Does the work that has to happen outside a
//!    render pass.
//! 2. `Target::begin_rendering`, then whatever draws below the UI.
//! 3. `draw`: record the egui draw calls.
//! 4. `Target::end_rendering`.

use egui::{ClippedPrimitive, TextureId, TexturesDelta, epaint::Primitive};
use gpu::{
    Buffer, Context, FRAMES_IN_FLIGHT, MemoryLocation, Result,
    ash::{self, vk},
};

use crate::{
    pipeline::EguiPipeline,
    textures::Textures,
};

/// A buffer never shrinks below this, so a small UI does not make it regrow
/// over and over.
const MIN_BUFFER_SIZE: u64 = 64 * 1024;

/// One draw call: a slice of the index buffer, drawn with one texture inside
/// one clip rectangle.
struct DrawCall {
    texture: TextureId,
    /// Scissor in pixels, already clamped to the target.
    scissor: vk::Rect2D,
    first_index: u32,
    index_count: u32,
    /// Added to every index, so each mesh can keep its own 0-based indices.
    vertex_offset: i32,
}

/// The vertex and index buffer of one frame in flight. The GPU may be reading
/// last frame's buffers while we write this frame's, so each frame has its
/// own pair.
#[derive(Default)]
struct FrameBuffers {
    vertex: Option<Buffer>,
    index: Option<Buffer>,
}

pub struct Painter {
    device: ash::Device,
    pipeline: EguiPipeline,
    textures: Textures,
    buffers: [FrameBuffers; FRAMES_IN_FLIGHT],
    /// Scratch space, kept between frames so it stops allocating.
    vertex_bytes: Vec<u8>,
    index_bytes: Vec<u8>,
    calls: Vec<DrawCall>,
    /// Size of the target in points, from the last `prepare`.
    screen_points: [f32; 2],
    /// Which frame's buffers `draw` should bind, from the last `prepare`.
    frame: usize,
    warned_callback: bool,
}

impl Painter {
    pub fn new(ctx: &Context, color_format: vk::Format) -> Result<Self> {
        let textures = Textures::new(ctx)?;
        let pipeline = EguiPipeline::new(ctx, textures.layout(), color_format)?;
        Ok(Self {
            device: ctx.device.clone(),
            pipeline,
            textures,
            buffers: Default::default(),
            vertex_bytes: Vec::new(),
            index_bytes: Vec::new(),
            calls: Vec::new(),
            screen_points: [1.0, 1.0],
            frame: 0,
            warned_callback: false,
        })
    }

    /// Applies the texture changes egui asked for. This has to happen for
    /// every egui frame, even one that never gets drawn, or egui and the GPU
    /// disagree about which textures exist.
    pub fn update_textures(&mut self, ctx: &Context, delta: &TexturesDelta) -> Result<()> {
        self.textures.update(ctx, delta)
    }

    /// See `Textures::add_external`.
    pub fn add_external(&mut self, view: vk::ImageView) -> Result<TextureId> {
        self.textures.add_external(view)
    }

    /// See `Textures::replace_external`.
    pub fn replace_external(
        &mut self,
        ctx: &Context,
        id: TextureId,
        view: vk::ImageView,
    ) -> Result<()> {
        self.textures.replace_external(ctx, id, view)
    }

    /// See `Textures::remove_external`.
    pub fn remove_external(&mut self, ctx: &Context, id: TextureId) {
        self.textures.remove_external(ctx, id);
    }

    /// Uploads this frame's mesh data.
    ///
    /// `frame` and `extent` come from the `Target` of this frame.
    /// `pixels_per_point` is the scale egui ran with.
    pub fn prepare(
        &mut self,
        ctx: &Context,
        frame: usize,
        extent: vk::Extent2D,
        pixels_per_point: f32,
        primitives: &[ClippedPrimitive],
    ) -> Result<()> {
        self.frame = frame;
        self.screen_points = [
            extent.width as f32 / pixels_per_point,
            extent.height as f32 / pixels_per_point,
        ];
        self.vertex_bytes.clear();
        self.index_bytes.clear();
        self.calls.clear();

        let mut vertex_count = 0u32;
        let mut index_count = 0u32;
        for clipped in primitives {
            let mesh = match &clipped.primitive {
                Primitive::Mesh(mesh) => mesh,
                Primitive::Callback(_) => {
                    if !self.warned_callback {
                        self.warned_callback = true;
                        log::warn!("egui paint callbacks are not supported, skipping them");
                    }
                    continue;
                }
                // Other primitives (clearing a rect) are not used by us.
                _ => continue,
            };
            if mesh.indices.is_empty() {
                continue;
            }
            let Some(scissor) = scissor_for(clipped.clip_rect, pixels_per_point, extent) else {
                continue;
            };

            for v in &mesh.vertices {
                self.vertex_bytes.extend_from_slice(&v.pos.x.to_ne_bytes());
                self.vertex_bytes.extend_from_slice(&v.pos.y.to_ne_bytes());
                self.vertex_bytes.extend_from_slice(&v.uv.x.to_ne_bytes());
                self.vertex_bytes.extend_from_slice(&v.uv.y.to_ne_bytes());
                self.vertex_bytes.extend_from_slice(&v.color.to_array());
            }
            for index in &mesh.indices {
                self.index_bytes.extend_from_slice(&index.to_ne_bytes());
            }

            self.calls.push(DrawCall {
                texture: mesh.texture_id,
                scissor,
                first_index: index_count,
                index_count: mesh.indices.len() as u32,
                vertex_offset: vertex_count as i32,
            });
            vertex_count += mesh.vertices.len() as u32;
            index_count += mesh.indices.len() as u32;
        }

        if self.calls.is_empty() {
            return Ok(());
        }

        let slot = &mut self.buffers[frame];
        upload(
            ctx,
            &mut slot.vertex,
            &self.vertex_bytes,
            vk::BufferUsageFlags::VERTEX_BUFFER,
            "egui vertices",
        )?;
        upload(
            ctx,
            &mut slot.index,
            &self.index_bytes,
            vk::BufferUsageFlags::INDEX_BUFFER,
            "egui indices",
        )?;
        Ok(())
    }

    /// Records the draw calls prepared by `prepare`. Call between
    /// `begin_rendering` and `end_rendering`.
    pub fn draw(&self, device: &ash::Device, cmd: vk::CommandBuffer, extent: vk::Extent2D) {
        let slot = &self.buffers[self.frame];
        let (Some(vertex), Some(index)) = (&slot.vertex, &slot.index) else {
            return;
        };
        if self.calls.is_empty() {
            return;
        }

        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline.handle());
            device.cmd_bind_vertex_buffers(cmd, 0, &[vertex.handle], &[0]);
            device.cmd_bind_index_buffer(cmd, index.handle, 0, vk::IndexType::UINT32);
            device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: extent.width as f32,
                    height: extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );

            let mut push = [0u8; 8];
            push[..4].copy_from_slice(&self.screen_points[0].to_ne_bytes());
            push[4..].copy_from_slice(&self.screen_points[1].to_ne_bytes());
            device.cmd_push_constants(
                cmd,
                self.pipeline.layout(),
                vk::ShaderStageFlags::VERTEX,
                0,
                &push,
            );
        }

        let mut bound: Option<TextureId> = None;
        for call in &self.calls {
            if bound != Some(call.texture) {
                let Some(set) = self.textures.descriptor_set(call.texture) else {
                    log::warn!("egui drew with unknown texture {:?}", call.texture);
                    continue;
                };
                unsafe {
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline.layout(),
                        0,
                        &[set],
                        &[],
                    );
                }
                bound = Some(call.texture);
            }
            unsafe {
                device.cmd_set_scissor(cmd, 0, &[call.scissor]);
                device.cmd_draw_indexed(
                    cmd,
                    call.index_count,
                    1,
                    call.first_index,
                    call.vertex_offset,
                    0,
                );
            }
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // The buffers and pipeline may still be in use by a frame in flight.
        if let Err(err) = unsafe { self.device.device_wait_idle() } {
            log::warn!("device_wait_idle failed: {err}");
        }
    }
}

/// Writes `bytes` into `slot`, replacing the buffer with a bigger one if it
/// does not fit.
fn upload(
    ctx: &Context,
    slot: &mut Option<Buffer>,
    bytes: &[u8],
    usage: vk::BufferUsageFlags,
    name: &str,
) -> Result<()> {
    let needed = bytes.len() as u64;
    let fits = slot.as_ref().is_some_and(|buffer| buffer.size >= needed);
    if !fits {
        // Dropping the old buffer is safe: this frame's fence was waited on
        // before we got here, so the GPU is done with it.
        *slot = None;
        let size = needed.next_power_of_two().max(MIN_BUFFER_SIZE);
        *slot = Some(Buffer::new(
            ctx,
            size,
            usage,
            MemoryLocation::CpuToGpu,
            name,
        )?);
    }
    if let Some(buffer) = slot {
        buffer.write(0, bytes)?;
    }
    Ok(())
}

/// A clip rectangle in points to a scissor in pixels, clamped to the target.
/// `None` when nothing is left.
fn scissor_for(
    clip: egui::Rect,
    pixels_per_point: f32,
    extent: vk::Extent2D,
) -> Option<vk::Rect2D> {
    let (w, h) = (extent.width as f32, extent.height as f32);
    let min_x = (clip.min.x * pixels_per_point).round().clamp(0.0, w);
    let min_y = (clip.min.y * pixels_per_point).round().clamp(0.0, h);
    let max_x = (clip.max.x * pixels_per_point).round().clamp(min_x, w);
    let max_y = (clip.max.y * pixels_per_point).round().clamp(min_y, h);
    if max_x - min_x < 1.0 || max_y - min_y < 1.0 {
        return None;
    }
    Some(vk::Rect2D {
        offset: vk::Offset2D {
            x: min_x as i32,
            y: min_y as i32,
        },
        extent: vk::Extent2D {
            width: (max_x - min_x) as u32,
            height: (max_y - min_y) as u32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::VERTEX_SIZE;

    fn extent(width: u32, height: u32) -> vk::Extent2D {
        vk::Extent2D { width, height }
    }

    #[test]
    fn scissor_scales_points_to_pixels() {
        let clip = egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(110.0, 70.0));
        let s = scissor_for(clip, 2.0, extent(1000, 1000)).unwrap();
        assert_eq!((s.offset.x, s.offset.y), (20, 40));
        assert_eq!((s.extent.width, s.extent.height), (200, 100));
    }

    #[test]
    fn scissor_is_clamped_to_the_target() {
        let clip = egui::Rect::from_min_max(egui::pos2(-50.0, -50.0), egui::pos2(5000.0, 5000.0));
        let s = scissor_for(clip, 1.0, extent(800, 600)).unwrap();
        assert_eq!((s.offset.x, s.offset.y), (0, 0));
        assert_eq!((s.extent.width, s.extent.height), (800, 600));
    }

    #[test]
    fn empty_or_offscreen_clip_is_skipped() {
        let off = egui::Rect::from_min_max(egui::pos2(900.0, 0.0), egui::pos2(1000.0, 50.0));
        assert!(scissor_for(off, 1.0, extent(800, 600)).is_none());
        let empty = egui::Rect::from_min_max(egui::pos2(5.0, 5.0), egui::pos2(5.2, 50.0));
        assert!(scissor_for(empty, 1.0, extent(800, 600)).is_none());
    }

    #[test]
    fn vertex_size_matches_what_we_write() {
        // pos (2 x f32) + uv (2 x f32) + colour (4 x u8)
        assert_eq!(VERTEX_SIZE, 8 + 8 + 4);
    }
}