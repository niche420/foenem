//! Disk and file dialogs for the project commands.
//!
//! Each function reports back by sending a command, so the result goes
//! through `AppState::update` like everything else.

use std::path::{Path, PathBuf};

use crate::{command::Command, event::EventSender, project::Project, recent};

/// The extension project files use.
pub const EXTENSION: &str = "foenem";

/// Reads a project file and reports `ProjectLoaded`, or `ShowError`.
pub fn load_project(events: &EventSender, path: PathBuf) {
    match Project::load(&path) {
        Ok(project) => events.command(Command::ProjectLoaded { project, path }),
        Err(err) => events.command(Command::ShowError(format!(
            "Could not open {}: {err}",
            path.display()
        ))),
    }
}

/// Writes a project file and reports `ProjectSaved`, or `ShowError`.
pub fn save_project(events: &EventSender, project: &Project, path: PathBuf) {
    match project.save(&path) {
        Ok(()) => events.command(Command::ProjectSaved(path)),
        Err(err) => events.command(Command::ShowError(format!(
            "Could not save {}: {err}",
            path.display()
        ))),
    }
}

/// Asks which project to open. The dialog runs on its own thread so the
/// window keeps drawing, and sends `OpenProject` if the user picks a file.
pub fn pick_open_path(events: &EventSender) {
    let events = events.clone();
    std::thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title("Open project")
            .add_filter("foenem project", &[EXTENSION])
            .pick_file();
        if let Some(path) = picked {
            events.command(Command::OpenProject(path));
        }
    });
}

/// Asks where to save, and sends `SaveProjectTo` if the user picks a place.
pub fn pick_save_path(events: &EventSender, project_name: &str) {
    let events = events.clone();
    let file_name = format!("{project_name}.{EXTENSION}");
    std::thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title("Save project")
            .add_filter("foenem project", &[EXTENSION])
            .set_file_name(file_name)
            .save_file();
        if let Some(path) = picked {
            events.command(Command::SaveProjectTo(with_extension(path)));
        }
    });
}

/// Adds the project extension if the user typed a name without one.
fn with_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension(EXTENSION)
    }
}

/// Stores the recent list. Failing is not worth bothering the user about.
pub fn store_recent(list: &[PathBuf]) {
    let Some(path) = recent::default_path() else {
        return;
    };
    if let Err(err) = recent::save(&path, list) {
        log::warn!(
            "could not store the recent list at {}: {err}",
            path.display()
        );
    }
}

/// The recent list from the last run.
pub fn load_recent() -> Vec<PathBuf> {
    recent::default_path().map_or_else(Vec::new, |path: PathBuf| recent::load(Path::new(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_extension_gets_one() {
        assert_eq!(
            with_extension(PathBuf::from("kitchen")),
            PathBuf::from("kitchen.foenem")
        );
    }

    #[test]
    fn a_name_with_an_extension_is_left_alone() {
        assert_eq!(
            with_extension(PathBuf::from("kitchen.scan")),
            PathBuf::from("kitchen.scan")
        );
    }
}