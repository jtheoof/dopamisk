//! Backups of every settings profile: before Dopamisk writes a settings
//! file, it copies every file of every `settings_<profile>` folder (each
//! character's and each account's settings, the main's too, and the
//! graphics), so any of them can be put back as it was. The newest few
//! are kept.
//!
//! A backup is a folder `<root>/<YYYYmmdd-HHMMSS>/` holding a copy of
//! each `settings_<profile>` folder's files (not its subfolders, such as
//! the in-game browser's cache) and a `backup.toml` saying why it was
//! made and where from, written last: a folder without one is not a
//! finished backup. Folders without one (backups made by older
//! versions, which hold only the files a sync replaced) are left alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::sync::Staged;
use crate::clock::LocalTime;

/// How many backups are kept by default.
pub const DEFAULT_KEEP: usize = 10;
/// The most that can be kept.
pub const MAX_KEEP: usize = 100;

const MANIFEST: &str = "backup.toml";

/// Where backups go: `$XDG_STATE_HOME/dopamisk/settings-backups` on Linux,
/// `%LOCALAPPDATA%\dopamisk\settings-backups` on Windows.
pub fn root() -> PathBuf {
    #[cfg(unix)]
    let base = dirs::state_dir().or_else(dirs::data_local_dir);
    #[cfg(windows)]
    let base = dirs::data_local_dir();
    base.unwrap_or_else(std::env::temp_dir)
        .join("dopamisk")
        .join("settings-backups")
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    /// What was about to be written, as "copy settings".
    reason: String,
    /// The main character then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    main: Option<String>,
    /// The folder holding the `settings_<profile>` folders.
    settings: PathBuf,
    /// Files the write after the backup created (relative to
    /// `settings`): they didn't exist then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    created: Vec<PathBuf>,
}

/// One backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    pub dir: PathBuf,
    pub reason: String,
    /// The main character when it was made; `None` if not known.
    pub main: Option<String>,
    /// The folder holding the `settings_<profile>` folders it was made
    /// from, and is restored to.
    pub settings: PathBuf,
    /// Its files, as `settings_<profile>/<file>`: relative to `dir` and to
    /// `settings` alike.
    pub files: Vec<PathBuf>,
    /// Files the write after it created, relative to `settings`.
    pub created: Vec<PathBuf>,
}

impl Backup {
    fn load(dir: &Path) -> Option<Backup> {
        let text = std::fs::read_to_string(dir.join(MANIFEST)).ok()?;
        let m: Manifest = toml::from_str(&text).ok()?;
        // Backups made before the main was noted named it in the reason.
        let main = m.main.or_else(|| {
            let (_, rest) = m.reason.split_once("copy ")?;
            Some(rest.strip_suffix("'s settings")?.to_string())
        });
        Some(Backup {
            dir: dir.to_path_buf(),
            reason: m.reason,
            main,
            files: profile_files(dir),
            settings: m.settings,
            created: m.created,
        })
    }

    /// Its folder name.
    pub fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Its place among the others: the oldest is first.
    pub fn order(&self) -> (String, u32) {
        order(&self.name())
    }

    /// When it was made, if its folder still has the name it got.
    pub fn time(&self) -> Option<LocalTime> {
        LocalTime::of_compact(&self.name())
    }

    /// What it was made before, in Title Case: "Sync Overview".
    pub fn before(&self) -> String {
        let is = |start: &str| self.reason.starts_with(start);
        match self.reason.as_str() {
            "overview" => "Overview Change".into(),
            "import overview" => "Import".into(),
            "restore overviews" => "Restore for All".into(),
            _ if is("undo of: ") => "Undo".into(),
            _ if is("restore of ") => "Restore".into(),
            _ if is("copy graphics") => "Graphics Copy".into(),
            _ if is("copy ") => "Sync".into(),
            other => {
                let word = |word: &str| {
                    let mut rest = word.chars();
                    let first = rest.next().map(char::to_uppercase);
                    first.into_iter().flatten().chain(rest).collect::<String>()
                };
                other.split(' ').map(word).collect::<Vec<_>>().join(" ")
            }
        }
    }

    /// When it was made, as `YYYY-mm-dd HH:MM:SS` (from its folder name).
    pub fn when(&self) -> String {
        let n = self.name();
        let b = n.as_bytes();
        if b.len() < 15 || b[8] != b'-' {
            return n;
        }
        format!(
            "{}-{}-{} {}:{}:{}",
            &n[0..4],
            &n[4..6],
            &n[6..8],
            &n[9..11],
            &n[11..13],
            &n[13..15]
        )
    }
}

/// Every file directly in each `settings_*` folder of `settings`, as
/// `settings_<profile>/<file>`, sorted. Links to files count: a sync
/// replaces them too.
fn profile_files(settings: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for profile in std::fs::read_dir(settings).into_iter().flatten().flatten() {
        let name = profile.file_name();
        if !name.to_string_lossy().starts_with("settings_") || !profile.path().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(profile.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if std::fs::metadata(f.path()).is_ok_and(|m| m.is_file()) {
                out.push(PathBuf::from(&name).join(f.file_name()));
            }
        }
    }
    out.sort();
    out
}

/// A backup folder name's order: its time, then the number added when
/// two were made in the same second.
fn order(name: &str) -> (String, u32) {
    match name.get(15..).and_then(|s| s.strip_prefix('-')) {
        Some(n) => (name[..15].to_string(), n.parse().unwrap_or(0)),
        None => (name.to_string(), 1),
    }
}

/// The backups in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Backup> {
    let mut out: Vec<Backup> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| Backup::load(&e.path()))
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(order(&b.name())));
    out
}

/// Where backups go and how many are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub dir: PathBuf,
    pub keep: usize,
    /// The main character, noted in each backup.
    pub main: Option<String>,
    /// Where overviews are kept that wait to be saved: the backups that they
    /// can be undone with aren't removed.
    pub waiting: Option<PathBuf>,
    /// Nor these.
    pub spare: Vec<PathBuf>,
}

impl Store {
    /// The backups in [`root`], keeping `keep` of them.
    pub fn new(keep: usize) -> Store {
        Store {
            waiting: Some(super::later::file()),
            ..Store::at(root(), keep)
        }
    }

    pub fn at(dir: PathBuf, keep: usize) -> Store {
        Store {
            dir,
            keep: keep.clamp(1, MAX_KEEP),
            main: None,
            waiting: None,
            spare: Vec::new(),
        }
    }

    /// Back up every profile in `settings`, then remove the oldest
    /// backups past `keep`. `created` lists the files (relative to
    /// `settings`) the write that follows creates.
    pub fn take(
        &self,
        settings: &Path,
        reason: &str,
        created: Vec<PathBuf>,
    ) -> Result<Backup, String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("can't create {}: {e}", self.dir.display()))?;
        let stamp = crate::clock::LocalTime::now().compact();
        // After every backup of the same second, even one removed since:
        // names must keep their order.
        let last = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let (s, n) = order(name.trim_start_matches('.'));
                (s == stamp).then_some(n)
            })
            .max();
        let name = match last {
            None => stamp.clone(),
            Some(n) => format!("{stamp}-{}", n + 1),
        };
        // The manifest goes last: a backup that couldn't be finished is
        // never listed. (Not built elsewhere and renamed: on Windows a
        // virus scan of the new files can make renaming their folder
        // fail.)
        let dir = self.dir.join(&name);
        let fill = || -> Result<(), String> {
            for rel in profile_files(settings) {
                let to = dir.join(&rel);
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d)
                        .map_err(|e| format!("can't create {}: {e}", d.display()))?;
                }
                let from = settings.join(&rel);
                std::fs::copy(&from, &to)
                    .and_then(|_| std::fs::File::open(&to)?.sync_all())
                    .map_err(|e| format!("can't back up {}: {e}", from.display()))?;
            }
            let manifest = Manifest {
                reason: reason.to_string(),
                main: self.main.clone(),
                settings: settings.to_path_buf(),
                created,
            };
            let text = toml::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
            let file = dir.join(MANIFEST);
            std::fs::write(&file, text)
                .and_then(|()| std::fs::File::open(&file)?.sync_all())
                .map_err(|e| format!("can't write {}: {e}", dir.display()))?;
            // It has to be there before anything is written.
            for profile in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if profile.path().is_dir() {
                    super::sync::sync_dir(&profile.path());
                }
            }
            super::sync::sync_dir(&dir);
            super::sync::sync_dir(&self.dir);
            Ok(())
        };
        if let Err(e) = fill() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
        if let Err(e) = self.prune(&dir) {
            eprintln!("Couldn't remove old settings backups: {e}");
        }
        Backup::load(&dir).ok_or_else(|| format!("can't read back {}", dir.display()))
    }

    /// Remove the oldest backups past `keep`, never `newest` (the one
    /// just made, whatever the clock says), nor those that an overview
    /// that waits can be undone with.
    fn prune(&self, newest: &Path) -> Result<(), String> {
        let others: Vec<Backup> = list(&self.dir)
            .into_iter()
            .filter(|b| b.dir != newest)
            .collect();
        let spared = self.waiting.as_deref().map(super::later::backups);
        let mut spared = spared.unwrap_or_default();
        spared.extend(self.spare.iter().cloned());
        let old = others.iter().skip(self.keep.saturating_sub(1));
        for old in old.filter(|b| !spared.contains(&b.dir)) {
            std::fs::remove_dir_all(&old.dir)
                .map_err(|e| format!("can't remove {}: {e}", old.dir.display()))?;
        }
        Ok(())
    }
}

/// Putting a backup back: the files that differ now, built in memory.
#[derive(Debug, Clone)]
pub struct RestorePlan {
    /// Files written back as they were (relative to its settings).
    pub put_back: Vec<PathBuf>,
    /// Files the write after the backup created, removed.
    pub removed: Vec<PathBuf>,
    pub staged: Staged,
}

impl RestorePlan {
    pub fn is_empty(&self) -> bool {
        self.put_back.is_empty() && self.removed.is_empty()
    }
}

/// Plan putting `backup` back: every file of it that differs now, and
/// removing the files the write after it created. With `only`, just those
/// files (relative to its settings).
pub fn plan_restore(backup: &Backup, only: Option<&[PathBuf]>) -> Result<RestorePlan, String> {
    if !backup.settings.is_dir() {
        return Err(format!(
            "{} isn't there anymore; nothing to restore to",
            backup.settings.display()
        ));
    }
    let wanted = |rel: &PathBuf| only.is_none_or(|o| o.contains(rel));
    let mut staged = Staged::default();
    let mut put_back = Vec::new();
    for rel in backup.files.iter().filter(|r| wanted(r)) {
        let copy = backup.dir.join(rel);
        let data =
            std::fs::read(&copy).map_err(|e| format!("can't read {}: {e}", copy.display()))?;
        let target = backup.settings.join(rel);
        staged.watch(&target);
        if std::fs::read(&target).ok().as_ref() != Some(&data) {
            staged.write(target, data);
            put_back.push(rel.clone());
        }
    }
    let mut removed = Vec::new();
    for rel in backup.created.iter().filter(|r| wanted(r)) {
        let target = backup.settings.join(rel);
        if target.is_file() && !backup.files.contains(rel) {
            staged.remove(target);
            removed.push(rel.clone());
        }
    }
    Ok(RestorePlan {
        put_back,
        removed,
        staged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn settings(tmp: &Path) -> PathBuf {
        let s = tmp.join("c_ccp_eve_tq_tranquility");
        for (rel, data) in [
            ("settings_Default/core_char_1.dat", "main"),
            ("settings_Default/core_user_10.dat", "main account"),
            ("settings_Default/core_public__.yaml", "device: high"),
            ("settings_Potato/core_char_2.dat", "alt"),
            ("settings_Potato/Browser/cache", "not this"),
            ("cache/not-this", "nor this"),
        ] {
            let p = s.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, data).unwrap();
        }
        s
    }

    #[test]
    fn says_what_it_was_made_before() {
        let before = |reason: &str| {
            let backup = Backup {
                dir: PathBuf::from("20261226-103305-2"),
                reason: reason.into(),
                main: None,
                settings: PathBuf::new(),
                files: Vec::new(),
                created: Vec::new(),
            };
            assert_eq!(backup.time().unwrap().compact(), "20261226-103305");
            backup.before()
        };
        assert_eq!(before("sync overview"), "Sync Overview");
        assert_eq!(before("overview"), "Overview Change");
        assert_eq!(before("copy Ana Prime's settings"), "Sync");
        assert_eq!(before("copy graphics from A to B"), "Graphics Copy");
        assert_eq!(before("undo of: overview"), "Undo");
        assert_eq!(before("drone groups, overview"), "Drone Groups, Overview");
    }

    #[test]
    fn backs_up_every_profile() {
        let tmp = TestDir::new();
        let s = settings(&tmp);
        let store = Store {
            main: Some("Main".into()),
            ..Store::at(tmp.join("backups"), 10)
        };
        let b = store
            .take(&s, "copy settings", vec!["settings_Potato/new.dat".into()])
            .unwrap();
        assert_eq!(
            b.files,
            [
                "settings_Default/core_char_1.dat",
                "settings_Default/core_public__.yaml",
                "settings_Default/core_user_10.dat",
                "settings_Potato/core_char_2.dat",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(b.reason, "copy settings");
        assert_eq!(b.main.as_deref(), Some("Main"));
        assert_eq!(b.settings, s);
        assert_eq!(b.created, vec![PathBuf::from("settings_Potato/new.dat")]);
        assert_eq!(
            std::fs::read(b.dir.join("settings_Default/core_char_1.dat")).unwrap(),
            b"main"
        );
        assert_eq!(list(&store.dir), vec![b]);
    }

    #[cfg(unix)]
    #[test]
    fn backs_up_linked_files() {
        let tmp = TestDir::new();
        let s = settings(&tmp);
        let shared = tmp.join("shared.dat");
        std::fs::write(&shared, "shared").unwrap();
        std::os::unix::fs::symlink(&shared, s.join("settings_Potato/core_char_5.dat")).unwrap();
        let b = Store::at(tmp.join("backups"), 10)
            .take(&s, "copy", vec![])
            .unwrap();
        let rel = PathBuf::from("settings_Potato/core_char_5.dat");
        assert!(b.files.contains(&rel));
        assert_eq!(std::fs::read(b.dir.join(&rel)).unwrap(), b"shared");
    }

    #[test]
    fn keeps_the_newest() {
        let tmp = TestDir::new();
        let s = settings(&tmp);
        let store = Store::at(tmp.join("backups"), 3);
        // A backup from an older version: no manifest, never removed.
        let old = store.dir.join("20261127-225230");
        std::fs::create_dir_all(old.join("settings_Potato")).unwrap();
        std::fs::write(old.join("settings_Potato/core_char_2.dat"), "old").unwrap();
        let made: Vec<Backup> = (0..5)
            .map(|i| store.take(&s, &format!("number {i}"), vec![]).unwrap())
            .collect();
        let kept: Vec<String> = list(&store.dir).into_iter().map(|b| b.reason).collect();
        assert_eq!(kept, ["number 4", "number 3", "number 2"]);
        assert!(old.is_dir());
        assert!(!made[0].dir.exists() && !made[1].dir.exists());
    }

    #[test]
    fn notes_the_main() {
        let tmp = TestDir::new();
        let s = settings(&tmp);
        let dir = tmp.join("backups");
        // An older version's backup: not listed.
        let old = dir.join("20261216-234948");
        std::fs::create_dir_all(old.join("settings_Potato")).unwrap();
        std::fs::write(old.join("settings_Potato/core_char_2.dat"), "old").unwrap();
        // Made before the main was noted, but named in the reason.
        let store = Store::at(dir.clone(), 10);
        store
            .take(
                &s,
                "sync after Stop EVE clients: copy Main's settings",
                vec![],
            )
            .unwrap();
        let all = list(&dir);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].main.as_deref(), Some("Main"));
    }

    #[test]
    fn orders_same_second_backups() {
        let mut names = ["20261217-101010-10", "20261217-101010", "20261217-101010-2"];
        names.sort_by_key(|n| order(n));
        assert_eq!(
            names,
            ["20261217-101010", "20261217-101010-2", "20261217-101010-10"]
        );
    }

    #[test]
    fn plans_only_what_differs() {
        let tmp = TestDir::new();
        let s = settings(&tmp);
        let store = Store::at(tmp.join("backups"), 10);
        let b = store
            .take(&s, "copy", vec!["settings_Potato/core_char_3.dat".into()])
            .unwrap();
        std::fs::write(s.join("settings_Default/core_char_1.dat"), "broken").unwrap();
        std::fs::write(s.join("settings_Potato/core_char_3.dat"), "created").unwrap();
        std::fs::write(s.join("settings_Potato/core_char_4.dat"), "new login").unwrap();
        let plan = plan_restore(&b, None).unwrap();
        assert_eq!(
            plan.put_back,
            vec![PathBuf::from("settings_Default/core_char_1.dat")]
        );
        // What the copy created goes; a character's first login stays.
        assert_eq!(
            plan.removed,
            vec![PathBuf::from("settings_Potato/core_char_3.dat")]
        );
        assert_eq!(plan.staged.writes.len(), 1);
        assert_eq!(plan.staged.writes[0].1, b"main");
        let only = [PathBuf::from("settings_Potato/core_char_2.dat")];
        assert!(plan_restore(&b, Some(&only)).unwrap().is_empty());
    }

    #[test]
    fn shows_when() {
        let b = |name: &str| Backup {
            dir: PathBuf::from("/b").join(name),
            reason: String::new(),
            main: None,
            settings: PathBuf::new(),
            files: vec![],
            created: vec![],
        };
        assert_eq!(b("20261217-153002").when(), "2026-12-17 15:30:02");
        assert_eq!(b("20261217-153002-2").when(), "2026-12-17 15:30:02");
        assert_eq!(b("odd").when(), "odd");
    }
}
