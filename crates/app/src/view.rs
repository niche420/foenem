//! What the window shows. Reads `AppState` and returns commands; it never
//! changes state itself.

use crate::{
    command::Command,
    stage::Stage,
    state::{AppState, JobStatus},
};

/// Draws the whole window and returns what the user asked for this frame.
pub fn show(ui: &mut egui::Ui, state: &AppState) -> Vec<Command> {
    let mut commands = Vec::new();

    egui::Panel::top("stepper").show(ui, |ui| {
        stepper(ui, state, &mut commands);
    });
    egui::Panel::bottom("status").show(ui, |ui| {
        status_bar(ui, state, &mut commands);
    });
    egui::CentralPanel::default().show(ui, |ui| {
        screen(ui, state.stage);
    });

    commands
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