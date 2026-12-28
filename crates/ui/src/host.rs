//! Runs egui inside a winit window and draws it with our Vulkan painter.

use std::time::Duration;

use egui::{ClippedPrimitive, TextureId, TexturesDelta, ViewportId};
use gpu::{
    Context, Result, Target,
    ash::{self, vk},
};
use winit::{event::WindowEvent, window::Window};

use crate::Painter;

/// What egui produced for one frame, ready to draw.
pub struct UiFrame {
    textures_delta: TexturesDelta,
    primitives: Vec<ClippedPrimitive>,
    pixels_per_point: f32,
    /// How soon egui wants another frame. Zero means right away, which is
    /// what animations ask for.
    pub repaint_delay: Duration,
}

/// egui, its winit glue and the Vulkan painter, in one place.
///
/// Must be dropped before the `Gpu` it draws with.
pub struct UiHost {
    egui_ctx: egui::Context,
    winit_state: egui_winit::State,
    painter: Painter,
}

impl UiHost {
    pub fn new(ctx: &Context, color_format: vk::Format, window: &Window) -> Result<Self> {
        let egui_ctx = egui::Context::default();
        // A studio app lives in the dark, whatever the system theme says.
        egui_ctx.set_theme(egui::Theme::Dark);

        let winit_state = egui_winit::State::new(
            egui_ctx.clone(),
            ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let painter = Painter::new(ctx, color_format)?;
        Ok(Self {
            egui_ctx,
            winit_state,
            painter,
        })
    }

    /// Feeds a window event to egui. Returns whether egui used it up (a click
    /// on a button, a key typed into a text field) and whether it wants a
    /// redraw because of it.
    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> egui_winit::EventResponse {
        self.winit_state.on_window_event(window, event)
    }

    /// Runs one egui frame. `run_ui` builds the interface.
    pub fn run(&mut self, window: &Window, run_ui: impl FnMut(&mut egui::Ui)) -> UiFrame {
        let input = self.winit_state.take_egui_input(window);
        let output = self.egui_ctx.run_ui(input, run_ui);

        self.winit_state
            .handle_platform_output(window, output.platform_output);

        let repaint_delay = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);

        UiFrame {
            primitives: self
                .egui_ctx
                .tessellate(output.shapes, output.pixels_per_point),
            textures_delta: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
            repaint_delay,
        }
    }

    /// Makes an image owned by someone else usable in egui, as
    /// `ui.image(SizedTexture::new(id, size))`. The image has to be in
    /// `SHADER_READ_ONLY_OPTIMAL` by the time the UI is drawn.
    pub fn register_image(&mut self, view: vk::ImageView) -> Result<TextureId> {
        self.painter.add_external(view)
    }

    /// Points a registered image at its replacement, after a resize.
    pub fn replace_image(
        &mut self,
        ctx: &Context,
        id: TextureId,
        view: vk::ImageView,
    ) -> Result<()> {
        self.painter.replace_external(ctx, id, view)
    }

    /// Stops showing a registered image. Do this before destroying it.
    pub fn remove_image(&mut self, ctx: &Context, id: TextureId) {
        self.painter.remove_external(ctx, id);
    }

    /// Applies the frame's texture changes. Call this for every frame from
    /// `run`, even one you end up not drawing: egui hands each texture change
    /// out only once, and panics if it is dropped unapplied.
    pub fn upload_textures(&mut self, ctx: &Context, frame: &mut UiFrame) -> Result<()> {
        let mut delta = std::mem::take(&mut frame.textures_delta);
        let result = self.painter.update_textures(ctx, &delta);
        // Handled, or failed past saving. Either way egui must not see it
        // dropped with changes still inside.
        delta.clear();
        result
    }

    /// Uploads what the frame needs. Call before `Target::begin_rendering`.
    pub fn prepare(&mut self, ctx: &Context, target: &Target, frame: &UiFrame) -> Result<()> {
        self.painter.prepare(
            ctx,
            target.frame,
            target.extent,
            frame.pixels_per_point,
            &frame.primitives,
        )
    }

    /// Records the UI draw calls. Call between `begin_rendering` and
    /// `end_rendering`, after anything the UI should sit on top of.
    pub fn draw(&self, device: &ash::Device, cmd: vk::CommandBuffer, target: &Target) {
        self.painter.draw(device, cmd, target.extent);
    }
}