//! Keeps the pictures the watchers save (see `scan_dir`) from filling the
//! disk, on a thread of its own: no alert waits for it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread::Thread;
use std::time::{Duration, SystemTime};

/// How long they're kept.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// How many bytes they take at most, all together.
const MOST: u64 = 100_000_000;
/// Those of the alert just saved stay, however much there is.
const JUST_SAVED: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 3600);

static CLEANER: OnceLock<Thread> = OnceLock::new();

/// Clean up now, once a day, and when one was [`saved`].
pub fn keep_clean(dir: PathBuf) {
    let clean = move || loop {
        prune(&dir, SystemTime::now(), MOST);
        std::thread::park_timeout(DAY);
    };
    match std::thread::Builder::new()
        .name("scans".into())
        .spawn(clean)
    {
        Ok(thread) => drop(CLEANER.set(thread.thread().clone())),
        Err(e) => eprintln!("Scan: old pictures aren't deleted: {e}"),
    }
}

pub fn saved() {
    if let Some(cleaner) = CLEANER.get() {
        cleaner.unpark();
    }
}

/// A picture and its `-raw` twin: they go together.
struct Scan {
    files: Vec<PathBuf>,
    size: u64,
    /// When the last of them was saved.
    saved: SystemTime,
}

/// Delete the scans (`scan-*.png`) in `dir` older than `KEEP`, then the oldest
/// until the rest takes `most` bytes. Anything else is left alone, and so is
/// what a symlink leads to.
fn prune(dir: &Path, now: SystemTime, most: u64) {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut scans: HashMap<String, Scan> = HashMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_str().and_then(|n| n.strip_suffix(".png"));
        let Some(name) = name.filter(|n| n.starts_with("scan-")) else {
            continue;
        };
        // Of a symlink, it's its own.
        let Some(file) = entry.metadata().ok().filter(|m| m.is_file()) else {
            continue;
        };
        let at = file.modified().unwrap_or(now);
        let name = name.strip_suffix("-raw").unwrap_or(name);
        let scan = scans.entry(name.to_string()).or_insert(Scan {
            files: Vec::new(),
            size: 0,
            saved: at,
        });
        scan.files.push(entry.path());
        scan.size += file.len();
        scan.saved = scan.saved.max(at);
    }
    let mut scans: Vec<Scan> = scans.into_values().collect();
    scans.sort_by_key(|s| s.saved);
    let mut size: u64 = scans.iter().map(|s| s.size).sum();
    for scan in scans {
        // One from the future is new, as the clock may be off by a little. By more
        // than a day it would be the newest for ever: it goes.
        let (age, ahead) = match now.duration_since(scan.saved) {
            Ok(age) => (age, Duration::ZERO),
            Err(e) => (Duration::ZERO, e.duration()),
        };
        if age > KEEP || ahead > DAY || (size > most && age > JUST_SAVED) {
            for file in &scan.files {
                let _ = std::fs::remove_file(file);
            }
            size -= scan.size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const HOUR: u64 = 3600;

    /// Files of 10 bytes, saved so many seconds before `now`.
    fn save(dir: &Path, now: SystemTime, files: &[(&str, u64)]) {
        for (name, ago) in files {
            let path = dir.join(name);
            std::fs::write(&path, [0; 10]).unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(now - Duration::from_secs(*ago)).unwrap();
        }
    }

    fn left(dir: &Path) -> Vec<String> {
        let files = std::fs::read_dir(dir).unwrap().flatten();
        let mut left: Vec<String> = files
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        left
    }

    #[test]
    fn old_scans_go_and_nothing_else_does() {
        let (dir, now) = (TestDir::new(), SystemTime::now());
        let old = 8 * 24 * HOUR;
        let files = [
            ("scan-grid-A-1-alert.png", old),
            ("scan-grid-A-1-alert-raw.png", old),
            ("scan-grid-A-2-alert.png", 6 * 24 * HOUR),
            ("other.png", old),
            ("scan-notes.txt", old),
        ];
        save(&dir, now, &files);
        std::fs::create_dir(dir.join("scan-folder.png")).unwrap();
        prune(&dir, now, MOST);
        let kept = [
            "other.png",
            "scan-folder.png",
            "scan-grid-A-2-alert.png",
            "scan-notes.txt",
        ];
        assert_eq!(left(&dir), kept);
    }

    #[test]
    fn the_oldest_go_when_there_are_too_many() {
        let (dir, now) = (TestDir::new(), SystemTime::now());
        let files = [
            // Its twin is the oldest of all, and goes with it.
            ("scan-grid-A-1-alert-raw.png", 9 * HOUR),
            ("scan-grid-A-1-alert.png", 3 * HOUR),
            ("scan-grid-A-2-alert-raw.png", 2 * HOUR),
            ("scan-grid-A-2-alert.png", 2 * HOUR),
            ("scan-local-B-3-alert.png", HOUR),
            // All of the last alert.
            ("scan-grid-A-4-alert.png", 1),
            ("scan-grid-B-4-alert.png", 0),
        ];
        save(&dir, now, &files);
        prune(&dir, now, 70);
        assert_eq!(left(&dir).len(), 7);
        prune(&dir, now, 69);
        assert_eq!(left(&dir).len(), 5);
        assert!(!left(&dir).iter().any(|name| name.contains("-1-")));
        prune(&dir, now, 0);
        let last = ["scan-grid-A-4-alert.png", "scan-grid-B-4-alert.png"];
        assert_eq!(left(&dir), last);
    }

    #[test]
    fn those_from_far_ahead_go() {
        let (dir, now) = (TestDir::new(), SystemTime::now());
        // Saved `now`, as seen from three days before, and from an hour before.
        save(&dir, now, &[("scan-grid-A-1-alert.png", 0)]);
        prune(&dir, now - Duration::from_secs(HOUR), 0);
        assert_eq!(left(&dir).len(), 1);
        prune(&dir, now - Duration::from_secs(72 * HOUR), MOST);
        assert!(left(&dir).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_left_alone() {
        use std::os::unix::fs::symlink;
        let (dir, now) = (TestDir::new(), SystemTime::now());
        let (scans, elsewhere) = (dir.join("scan"), dir.join("elsewhere"));
        for made in [&scans, &elsewhere] {
            std::fs::create_dir(made).unwrap();
        }
        save(&elsewhere, now, &[("scan-1.png", 9 * 24 * HOUR)]);
        symlink(elsewhere.join("scan-1.png"), scans.join("scan-2.png")).unwrap();
        prune(&scans, now, 0);
        symlink(&elsewhere, dir.join("link")).unwrap();
        prune(&dir.join("link"), now, 0);
        assert_eq!(left(&scans), ["scan-2.png"]);
        assert_eq!(left(&elsewhere), ["scan-1.png"]);
    }

    #[test]
    fn no_folder_is_made() {
        let dir = TestDir::new().join("scan");
        prune(&dir, SystemTime::now(), MOST);
        assert!(!dir.exists());
    }
}
