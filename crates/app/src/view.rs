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
    shortcuts(ui, commands);

    egui::Panel::top("stepper").show(ui, |ui| {
        stepper(ui, state, commands);
    });
    egui::Panel::bottom("status").show(ui, |ui| {
        status_bar(ui, state, commands);
    });
    let viewport_size = &mut out.viewport_size;
    let camera_input = &mut out.camera_input;
    egui::CentralPanel::default().show(ui, |ui| match state.stage {
        Stage::Home => home(ui, state, commands),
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
        if let Some(open) = &state.project {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Save").clicked() {
                    commands.push(Command::RequestSave);
                }
                ui.weak(&open.project.name);
            });
        }
    });
}

/// Ctrl+N, Ctrl+O and Ctrl+S (Cmd on a Mac).
fn shortcuts(ui: &mut egui::Ui, commands: &mut Vec<Command>) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let shortcut = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
    let save_as = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    ui.input_mut(|input| {
        // The most specific shortcut first: Ctrl+Shift+S must not also save.
        if input.consume_shortcut(&save_as) {
            commands.push(Command::RequestSaveAs);
        } else if input.consume_shortcut(&shortcut(Key::S)) {
            commands.push(Command::RequestSave);
        }
        if input.consume_shortcut(&shortcut(Key::O)) {
            commands.push(Command::RequestOpen);
        }
        if input.consume_shortcut(&shortcut(Key::N)) {
            commands.push(Command::NewProject);
        }
    });
}

/// The start page: new, open, continue, and the recent projects.
fn home(ui: &mut egui::Ui, state: &AppState, commands: &mut Vec<Command>) {
    ui.vertical_centered(|ui| {
        ui.set_max_width(420.0);
        ui.add_space(ui.available_height() * 0.15);
        ui.heading("foenem");
        ui.weak("A studio for neural rendering");
        ui.add_space(20.0);

        if let Some(open) = &state.project {
            if ui
                .add_sized(
                    [260.0, 32.0],
                    egui::Button::new(format!("Continue: {}", open.project.name)),
                )
                .clicked()
            {
                commands.push(Command::SetStage(Stage::Capture));
            }
            ui.horizontal(|ui| {
                if ui.button("Save as...").clicked() {
                    commands.push(Command::RequestSaveAs);
                }
                if ui.button("Close project").clicked() {
                    commands.push(Command::CloseProject);
                }
            });
            ui.add_space(12.0);
        }

        if ui
            .add_sized([260.0, 32.0], egui::Button::new("New project   Ctrl+N"))
            .clicked()
        {
            commands.push(Command::NewProject);
        }
        if ui
            .add_sized([260.0, 32.0], egui::Button::new("Open project...   Ctrl+O"))
            .clicked()
        {
            commands.push(Command::RequestOpen);
        }

        if !state.recent.is_empty() {
            ui.add_space(24.0);
            ui.label("Recent");
            ui.separator();
            for path in &state.recent {
                let name = path.file_stem().map_or_else(
                    || path.display().to_string(),
                    |s| s.to_string_lossy().into_owned(),
                );
                if ui
                    .add(egui::Button::new(name).frame(false))
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    commands.push(Command::OpenProject(path.clone()));
                }
            }
        }
    });
}

fn status_bar(ui: &mut egui::Ui, state: &AppState, commands: &mut Vec<Command>) {
    if let Some(notice) = &state.notice {
        ui.horizontal(|ui| {
            ui.colored_label(egui::Color32::from_rgb(230, 110, 100), notice);
            if ui.button("Dismiss").clicked() {
                commands.push(Command::DismissNotice);
            }
        });
    }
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