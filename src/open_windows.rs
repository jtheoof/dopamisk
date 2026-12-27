//! Which of Dopamisk's windows are open and, on Hyprland, where: kept in a
//! file while it runs, as it's often killed (`dopamisk restart` does), so
//! there's no saving it at exit. The next start opens them again: see
//! `Panel::reopen`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A window that's open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenWindow {
    /// `Own::key`, or the feature's.
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// Where a window is on Hyprland.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// By name.
    pub workspace: String,
    /// By the name of its connector, as "DP-1".
    pub monitor: String,
    /// None for a tiled one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floating: Option<Floating>,
}

/// A floating window's place on its monitor, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Floating {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    #[serde(default)]
    pub pinned: bool,
}

/// `$XDG_STATE_HOME/dopamisk/open-windows.json`.
pub fn path() -> PathBuf {
    #[cfg(unix)]
    let dir = crate::paths::log_dir();
    #[cfg(not(unix))]
    let dir = std::env::temp_dir().join("dopamisk");
    dir.join("open-windows.json")
}

/// The windows that were open. None if that was never kept, or can't be
/// read.
pub fn load(path: &Path) -> Option<Vec<OpenWindow>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("Panel: can't read {}: {e}", path.display());
            return None;
        }
    };
    serde_json::from_str(&text)
        .inspect_err(|e| eprintln!("Panel: {} isn't a list of windows: {e}", path.display()))
        .ok()
}

/// Whole or not at all, as Dopamisk may be killed meanwhile.
pub fn save(path: &Path, open: &[OpenWindow]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let half = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&half, serde_json::to_string(open)?)?;
    std::fs::rename(&half, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn what_was_open_is_read_back() {
        let dir = TestDir::new();
        let path = dir.join("state/open-windows.json");
        assert_eq!(load(&path), None);
        let place = Place {
            workspace: "3".into(),
            monitor: "DP-1".into(),
            floating: Some(Floating {
                x: 40,
                y: 50,
                w: 600,
                h: 400,
                pinned: false,
            }),
        };
        let window = |key: &str, place| OpenWindow {
            key: key.into(),
            place,
        };
        let open = [window("main", None), window("map", Some(place))];
        save(&path, &open).unwrap();
        assert_eq!(load(&path).unwrap(), open);
        save(&path, &[]).unwrap();
        assert_eq!(load(&path), Some(Vec::new()));
        assert_eq!(std::fs::read_dir(dir.join("state")).unwrap().count(), 1);
    }

    #[test]
    fn a_broken_file_opens_nothing() {
        let dir = TestDir::new();
        let path = dir.join("open-windows.json");
        std::fs::write(&path, "[{\"key\":\"map\"}, ").unwrap();
        assert_eq!(load(&path), None);
    }
}
