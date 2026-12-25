// Per-character preview window positions, persisted to disk so previews
// come back where the user left them across daemon restarts. Schema is
// platform-agnostic; both the Windows DWM thumbnail manager and the
// Linux preview managers share this file at
// `~/.config/dopamisk/preview_positions.toml`.

use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(unix)]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::panel::store::write_atomic;
use crate::preview_layout::{self, Spots};

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
pub struct PreviewPositions {
    /// Whether Forward and Backward go through the previews as they're laid
    /// out, instead of in the order of `characters` in config.toml. Unset
    /// until Dopamisk first ran with it: see [`PreviewPositions::settle`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_by_layout: Option<bool>,
    #[serde(default)]
    pub positions: Spots,
    /// Last-known position of the single list-view window (Display Mode =
    /// List). Saved on drag-end, restored on window (re)create. Without
    /// this, toggling display mode would reset the list window to its
    /// default spawn position every time.
    #[serde(default)]
    pub list_position: Option<(i32, i32)>,
    /// When the file was written that this was read from, or saved to.
    #[serde(skip)]
    stamp: Option<SystemTime>,
    /// It couldn't be read: what's here isn't what's in it.
    #[serde(skip)]
    broken: bool,
}

/// Counts the changes made by the panel, or by hand in the file, for the
/// managers to look when there's one.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// How many changes there were.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// Have the managers move the previews to where they are now.
pub fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// The positions, the same for the panel, the daemon and the previews.
#[cfg(unix)]
pub fn shared() -> Arc<Mutex<PreviewPositions>> {
    static SHARED: OnceLock<Arc<Mutex<PreviewPositions>>> = OnceLock::new();
    SHARED
        .get_or_init(|| Arc::new(Mutex::new(PreviewPositions::load())))
        .clone()
}

impl PreviewPositions {
    fn config_path() -> PathBuf {
        Config::config_dir().join("preview_positions.toml")
    }

    fn written(path: &Path) -> Option<SystemTime> {
        std::fs::metadata(path).ok()?.modified().ok()
    }

    pub fn load() -> Self {
        let mut positions = Self::default();
        positions.read(&Self::config_path());
        positions
    }

    /// Take what's in the file. If it can't be read, what's here stays, and
    /// so does the file: see [`PreviewPositions::save`].
    fn read(&mut self, path: &Path) {
        let stamp = Self::written(path);
        let read = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        };
        match read {
            Ok(read) => *self = read,
            Err(e) => {
                eprintln!(
                    "Can't read {}, so it's left as it is: {}",
                    path.display(),
                    e.trim_end()
                );
                self.broken = true;
            }
        }
        self.stamp = stamp;
    }

    /// Read the file again if another Dopamisk wrote it, or somebody by hand:
    /// `dopamisk panel` may run beside a daemon.
    #[cfg(unix)]
    pub fn refresh(&mut self) {
        if self.reread(&Self::config_path()) {
            changed();
        }
    }

    /// Whether it was written since, and is read now.
    fn reread(&mut self, path: &Path) -> bool {
        let written = Self::written(path);
        let new = written.is_some() && written != self.stamp;
        if new {
            self.read(path);
        }
        new && !self.broken
    }

    /// Write what the player changed. A file that can't be read is kept beside
    /// it first, as `preview_positions.toml.broken`.
    pub fn save(&mut self) {
        self.write(&Self::config_path(), true);
    }

    /// Write what Dopamisk settled by itself, unless the file can't be read:
    /// then it waits for the player to mend it, or to change something here.
    pub fn save_own(&mut self) {
        self.write(&Self::config_path(), false);
    }

    fn write(&mut self, path: &Path, by_player: bool) {
        // Somebody may have broken it since it was read.
        if Self::written(path) != self.stamp {
            let mut there = Self::default();
            there.read(path);
            self.broken = there.broken;
        }
        if self.broken {
            if !by_player {
                return;
            }
            let kept = path.with_extension("toml.broken");
            if let Err(e) = std::fs::copy(path, &kept) {
                eprintln!("Can't keep {} as it is: {e}", path.display());
                return;
            }
        }
        let Ok(text) = toml::to_string_pretty(self) else {
            return;
        };
        match write_atomic(path, &text) {
            Ok(()) => (self.stamp, self.broken) = (Self::written(path), false),
            Err(e) => eprintln!("Can't save {}: {e}", path.display()),
        }
    }

    pub fn get(&self, name: &str) -> Option<(i32, i32)> {
        self.positions.get(name).copied()
    }

    pub fn set(&mut self, name: String, x: i32, y: i32) {
        self.positions.insert(name, (x, y));
    }

    /// Whether the cycle order follows the layout. The first time, only if
    /// that changes nothing: who has an order of their own keeps it.
    pub fn settle(&mut self, characters: &[String], height: u32, accounts: &Accounts) -> bool {
        if let Some(follows) = self.cycle_by_layout {
            return follows;
        }
        // The file may say.
        if self.broken {
            return false;
        }
        let spots = &self.positions;
        let follows = preview_layout::follows_at_first(characters, height as i32, spots, accounts);
        self.cycle_by_layout = Some(follows);
        self.save_own();
        follows
    }

    /// The order Forward and Backward go in, of the config's `characters`.
    pub fn cycle_order(
        &self,
        characters: &[String],
        height: u32,
        accounts: &Accounts,
    ) -> Vec<String> {
        if self.cycle_by_layout != Some(true) {
            return characters.to_vec();
        }
        preview_layout::by_layout(characters, height as i32, &self.positions, accounts)
    }
}

/// The cycle order as it is now, for the daemon. None while nobody is in it.
#[cfg(unix)]
pub fn cycle_order(config: &Config) -> Option<Vec<String>> {
    let accounts = Accounts::load().unwrap_or_default();
    let shared = shared();
    let mut positions = shared.lock().unwrap_or_else(|e| e.into_inner());
    positions.refresh();
    positions.settle(&config.characters, config.preview_height, &accounts);
    let order = positions.cycle_order(&config.characters, config.preview_height, &accounts);
    (!order.is_empty()).then_some(order)
}

#[cfg(windows)]
pub fn cycle_order(config: &Config) -> Option<Vec<String>> {
    (!config.characters.is_empty()).then(|| config.characters.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const TYPO: &str = "[positions]\n\"Ana Prime\" = [10, 20\n";

    fn at(positions: &PreviewPositions) -> Option<(i32, i32)> {
        positions.get("Ana Prime")
    }

    #[test]
    fn a_typo_doesnt_lose_the_layout() {
        let dir = TestDir::new();
        let path = dir.join("preview_positions.toml");
        let mut p = PreviewPositions::default();
        p.set("Ana Prime".into(), 10, 20);
        p.write(&path, false);

        std::fs::write(&path, TYPO).unwrap();
        p.stamp = None;
        assert!(!p.reread(&path));
        assert_eq!(at(&p), Some((10, 20)));
        // Only the player's own changes are written, and the file is kept.
        p.write(&path, false);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TYPO);
        p.set("Ana Prime".into(), 30, 40);
        p.write(&path, true);
        let kept = dir.join("preview_positions.toml.broken");
        assert_eq!(std::fs::read_to_string(kept).unwrap(), TYPO);
        let mut now = PreviewPositions::default();
        now.read(&path);
        assert!(!now.broken);
        assert_eq!(at(&now), Some((30, 40)));
    }

    #[test]
    fn a_broken_file_at_the_start_stays_until_its_mended() {
        let dir = TestDir::new();
        let path = dir.join("preview_positions.toml");
        std::fs::write(&path, TYPO).unwrap();
        let mut p = PreviewPositions::default();
        p.read(&path);
        assert!(!p.settle(&["Ana Prime".into()], 270, &Accounts::default()));
        assert_eq!(p.cycle_by_layout, None);
        p.write(&path, false);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TYPO);

        std::fs::write(&path, TYPO.replace("20", "20]")).unwrap();
        p.stamp = None;
        assert!(p.reread(&path));
        assert_eq!(at(&p), Some((10, 20)));
    }

    #[test]
    fn one_broken_since_it_was_read_isnt_written_over() {
        let dir = TestDir::new();
        let path = dir.join("preview_positions.toml");
        let mut p = PreviewPositions::default();
        p.set("Ana Prime".into(), 10, 20);
        p.write(&path, false);
        std::fs::write(&path, TYPO).unwrap();
        p.stamp = None;
        p.write(&path, false);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TYPO);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_one() {
        let dir = TestDir::new();
        let (path, real) = (dir.join("preview_positions.toml"), dir.join("dotfile"));
        std::fs::write(&real, "").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        let mut p = PreviewPositions::default();
        p.set("Ana Prime".into(), 10, 20);
        p.write(&path, true);
        assert!(path.symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("Ana"));
    }

    #[test]
    fn a_file_from_before_layouts_still_loads() {
        let old = "[positions]\n\"Ana Prime\" = [10, 20]\n";
        let read: PreviewPositions = toml::from_str(old).unwrap();
        assert_eq!(read.get("Ana Prime"), Some((10, 20)));
        assert_eq!(read.cycle_by_layout, None);
    }

    #[test]
    fn writes_what_it_reads() {
        let mut p = PreviewPositions {
            cycle_by_layout: Some(true),
            list_position: Some((5, 6)),
            ..PreviewPositions::default()
        };
        p.set("Ana Prime".into(), -10, 20);
        let text = toml::to_string_pretty(&p).unwrap();
        let read: PreviewPositions = toml::from_str(&text).unwrap();
        assert_eq!(read.positions, p.positions);
        assert_eq!(read.list_position, p.list_position);
        assert_eq!(read.cycle_by_layout, Some(true));
    }

    #[test]
    fn order_is_the_configs_unless_it_follows() {
        let names: Vec<String> = ["Ana Prime", "Cleo Prime"].map(String::from).into();
        let mut p = PreviewPositions::default();
        p.set("Ana Prime".into(), 500, 0);
        p.set("Cleo Prime".into(), 0, 0);
        let none = Accounts::default();
        assert_eq!(p.cycle_order(&names, 270, &none), names);
        p.cycle_by_layout = Some(true);
        assert_eq!(
            p.cycle_order(&names, 270, &none),
            ["Cleo Prime", "Ana Prime"]
        );
    }
}
