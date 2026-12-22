//! The project file: what the user captured and how the app should treat it.
//!
//! A project is saved as pretty-printed JSON so it can be read, diffed and
//! fixed by hand. The convention is a `.foenem` extension, but nothing here
//! depends on it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::error::{Result, StudioError};

/// Bump when the file layout changes in a way old builds cannot read.
/// Adding an optional field does not need a bump, give it `#[serde(default)]`.
pub const FORMAT_VERSION: u32 = 1;

/// What kind of thing is being captured. Picks sensible defaults in Capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CaptureMode {
    Object,
    #[default]
    Room,
    Outdoor,
    GameScene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    Video,
    PhotoFolder,
    /// An existing scene file (PLY, SPZ, glTF).
    Scene,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSource {
    pub kind: InputKind,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub mode: CaptureMode,
    #[serde(default)]
    pub inputs: Vec<InputSource>,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            version: FORMAT_VERSION,
            name: name.into(),
            mode: CaptureMode::default(),
            inputs: Vec::new(),
        }
    }

    /// Writes to `<path>.tmp` first and renames it over `path`, so a crash
    /// while saving cannot leave a half-written project behind.
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        let tmp = tmp_path(path);
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        log::info!("saved project '{}' to {}", self.name, path.display());
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)?;
        let project: Project = serde_json::from_str(&text)?;
        if project.version > FORMAT_VERSION {
            return Err(StudioError::UnsupportedProjectVersion {
                found: project.version,
                supported: FORMAT_VERSION,
            });
        }
        log::info!("loaded project '{}' from {}", project.name, path.display());
        Ok(project)
    }
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique file path in the system temp dir. No `tempfile` crate needed.
    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("foenem-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn save_then_load_round_trips() {
        let path = temp_file("round-trip.foenem");
        let mut project = Project::new("Kitchen scan");
        project.mode = CaptureMode::Room;
        project.inputs.push(InputSource {
            kind: InputKind::Video,
            path: PathBuf::from("kitchen_walkthrough.mp4"),
        });

        project.save(&path).unwrap();
        let loaded = Project::load(&path).unwrap();
        fs::remove_file(&path).ok();

        assert_eq!(loaded, project);
    }

    #[test]
    fn save_leaves_no_temp_file_behind() {
        let path = temp_file("no-tmp.foenem");
        Project::new("x").save(&path).unwrap();
        let tmp_exists = tmp_path(&path).exists();
        fs::remove_file(&path).ok();

        assert!(!tmp_exists);
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let path = temp_file("does-not-exist.foenem");
        assert!(matches!(Project::load(&path), Err(StudioError::Io(_))));
    }

    #[test]
    fn garbage_is_a_json_error() {
        let path = temp_file("garbage.foenem");
        fs::write(&path, "not json").unwrap();
        let result = Project::load(&path);
        fs::remove_file(&path).ok();

        assert!(matches!(result, Err(StudioError::Json(_))));
    }

    #[test]
    fn newer_format_is_rejected() {
        let path = temp_file("newer.foenem");
        let text = format!(
            r#"{{"version": {}, "name": "x", "mode": "Room"}}"#,
            FORMAT_VERSION + 1
        );
        fs::write(&path, text).unwrap();
        let result = Project::load(&path);
        fs::remove_file(&path).ok();

        assert!(matches!(
            result,
            Err(StudioError::UnsupportedProjectVersion { .. })
        ));
    }

    #[test]
    fn missing_inputs_default_to_empty() {
        let path = temp_file("no-inputs.foenem");
        fs::write(&path, r#"{"version": 1, "name": "x", "mode": "Object"}"#).unwrap();
        let result = Project::load(&path);
        fs::remove_file(&path).ok();

        let project = result.unwrap();
        assert!(project.inputs.is_empty());
        assert_eq!(project.mode, CaptureMode::Object);
    }
}