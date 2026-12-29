//! What the window shows. Reads `AppState` and returns commands; it never
//! changes state itself.

use render::CameraInput;

use crate::{
    command::Command,
    stage::Stage,
    state::{AppState, JobStatus},
};

/// What the window wants this frame.
#[derive(Default)]
pub struct Output {
    /// What the user asked for.
    pub commands: Vec<Command>,
    /// The viewport is on screen and wants an image this many pixels big.
    pub viewport_size: Option<[u32; 2]>,
    /// What the user did to the viewport camera.
    pub camera_input: CameraInput,
}

/// Draws the whole window. `viewport` is the egui texture of the viewport
/// image, once it exists.
pub fn show(ui: &mut egui::Ui, state: &AppState, viewport: Option<egui::TextureId>) -> Output {
    let mut out = Output::default();
    let commands = &mut out.commands;

    egui::Panel::top("stepper").show(ui, |ui| {
        stepper(ui, state, commands);
    });
    egui::Panel::bottom("status").show(ui, |ui| {
        status_bar(ui, state, commands);
    });
    let viewport_size = &mut out.viewport_size;
    let camera_input = &mut out.camera_input;
    egui::CentralPanel::default().show(ui, |ui| match state.stage {
        Stage::Compose => *viewport_size = viewport_area(ui, viewport, camera_input),
        stage => screen(ui, stage),
    });

    out
}

/// Fills the panel with the viewport image and reads the mouse over it:
/// left drag orbits, middle or right drag (or shift + left drag) pans, and
/// the wheel zooms. Returns the size in pixels the image should have to match
/// the panel.
fn viewport_area(
    ui: &mut egui::Ui,
    texture: Option<egui::TextureId>,
    camera: &mut CameraInput,
) -> Option<[u32; 2]> {
    let size = ui.available_size();
    let ppp = ui.pixels_per_point();
    let pixels = [
        (size.x * ppp).round().max(0.0) as u32,
        (size.y * ppp).round().max(0.0) as u32,
    ];
    if pixels[0] < 1 || pixels[1] < 1 {
        return None;
    }
    match texture {
        Some(id) => {
            let image = egui::Image::new(egui::load::SizedTexture::new(id, size))
                .sense(egui::Sense::click_and_drag());
            let response = ui.add(image);

            let drag = response.drag_delta();
            let drag = [drag.x, drag.y];
            let shift = ui.input(|i| i.modifiers.shift);
            if response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary)
                || (shift && response.dragged_by(egui::PointerButton::Primary))
            {
                camera.pan = drag;
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.orbit = drag;
            }
            if response.hovered() {
                camera.zoom = ui.input(|i| i.smooth_scroll_delta.y);
            }
        }
        None => {
            ui.label("Starting viewport...");
        }
    }
    Some(pixels)
}

/// Home, then the six pipeline steps. The current one is highlighted.
fn stepper(ui: &mut egui::Ui, state: &AppState, commands: &mut Vec<Command>) {
    ui.horizontal(|ui| {
        if ui
            .selectable_label(state.stage == Stage::Home, "Home")
            .clicked()
        {
            commands.push(Command::SetStage(Stage::Home));
        }
        ui.separator();
        for stage in Stage::PIPELINE {
            let number = stage.number().unwrap_or(0);
            let label = format!("{number}  {}", stage.label());
            if ui.selectable_label(state.stage == stage, label).clicked() {
                commands.push(Command::SetStage(stage));
            }
        }
    });
}

fn status_bar(ui: &mut egui::Ui, state: &AppState, commands: &mut Vec<Command>) {
    ui.horizontal(|ui| match state.latest_running_job() {
        Some(job) => {
            let progress = match job.status {
                JobStatus::Running(fraction) => fraction,
                _ => 0.0,
            };
            ui.label(&job.name);
            ui.add(egui::ProgressBar::new(progress).desired_width(220.0));
            if ui.button("Cancel").clicked() {
                commands.push(Command::CancelJob(job.id));
            }
        }
        None => {
            ui.weak("Ready");
        }
    });
}

/// Placeholder for each screen until the real ones exist.
fn screen(ui: &mut egui::Ui, stage: Stage) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.35);
        ui.heading(stage.label());
        if let Some(number) = stage.number() {
            ui.weak(format!("Step {number} of {}", Stage::PIPELINE.len()));
        }
    });
}