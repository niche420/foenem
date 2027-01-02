//! The list of recently opened projects, kept between runs.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// How many projects the list remembers.
pub const MAX_RECENT: usize = 8;

/// Where the list lives: the user's config folder, e.g.
/// `%APPDATA%\foenem\recent.json` on Windows.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("foenem").join("recent.json"))
}

/// Reads the list. A missing or unreadable file is an empty list, and
/// projects that no longer exist are left out.
pub fn load(path: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut list: Vec<PathBuf> = serde_json::from_str(&text).unwrap_or_else(|err| {
        log::warn!("ignoring unreadable recent list {}: {err}", path.display());
        Vec::new()
    });
    list.retain(|project| project.exists());
    list.truncate(MAX_RECENT);
    list
}

pub fn save(path: &Path, list: &[PathBuf]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let json = serde_json::to_string_pretty(list).map_err(std::io::Error::other)?;
    fs::write(path, json)
}

/// Puts `project` first, removing any earlier entry for it.
pub fn push(list: &mut Vec<PathBuf>, project: PathBuf) {
    list.retain(|existing| *existing != project);
    list.insert(0, project);
    list.truncate(MAX_RECENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("foenem-recent-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn newest_goes_first_without_duplicates() {
        let mut list = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        push(&mut list, PathBuf::from("b"));
        assert_eq!(list, ["b", "a", "c"].map(PathBuf::from));
    }

    #[test]
    fn the_list_is_capped() {
        let mut list = Vec::new();
        for i in 0..20 {
            push(&mut list, PathBuf::from(format!("p{i}")));
        }
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0], PathBuf::from("p19"));
    }

    #[test]
    fn save_then_load_keeps_existing_projects_only() {
        let dir = temp_dir("round-trip");
        let kept = dir.join("kept.foenem");
        fs::write(&kept, "{}").unwrap();
        let gone = dir.join("gone.foenem");
        let list_file = dir.join("nested").join("recent.json");

        save(&list_file, &[kept.clone(), gone]).unwrap();
        let loaded = load(&list_file);
        fs::remove_dir_all(&dir).ok();

        assert_eq!(loaded, vec![kept]);
    }

    #[test]
    fn missing_or_garbage_file_is_an_empty_list() {
        let dir = temp_dir("garbage");
        assert!(load(&dir.join("nothing.json")).is_empty());
        let bad = dir.join("bad.json");
        fs::write(&bad, "not json").unwrap();
        assert!(load(&bad).is_empty());
        fs::remove_dir_all(&dir).ok();
    }
}