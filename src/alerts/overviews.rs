//! Whose overview shows more of others than their name. The game log calls
//! them as the overview does, so without that a rat looks like a pilot: see
//! [`Holder::read`].
//!
//! It's learned from the logs as they're followed, and kept, by the IDs of my
//! characters. For one that nothing is known of yet, their logs of the last 30
//! days are read once, on a thread of its own: a tackle can't wait for that.

use super::game_log;
use crate::tackled::Holder;
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// How old a log may be to learn from it.
const OLDEST: Duration = Duration::from_secs(30 * 24 * 3600);
/// The most that's read for one character: so many of their newest logs, and
/// so many bytes of each.
const LOGS: usize = 60;
const BYTES: u64 = 8 << 20;

#[derive(Debug, Default)]
struct Kept {
    /// By the character's ID. `false`: their logs were read, and don't show it.
    known: BTreeMap<u64, bool>,
    /// Those whose older logs are read, or were.
    asked: HashSet<u64>,
    /// None: it's never saved.
    path: Option<PathBuf>,
}

/// It's the same one for whoever has a clone of it.
#[derive(Debug, Clone, Default)]
pub struct Overviews(Arc<Mutex<Kept>>);

impl Overviews {
    /// Those kept in the file at `path`.
    pub fn load(path: &Path) -> Overviews {
        let known = match std::fs::read_to_string(path) {
            // What can't be made out is learned again.
            Ok(text) => Some(serde_json::from_str(&text).unwrap_or_default()),
            Err(e) if e.kind() == ErrorKind::NotFound => Some(BTreeMap::new()),
            Err(e) => {
                eprintln!("Alerts: {path:?} can't be read, nothing is saved there: {e}");
                None
            }
        };
        let path = known.is_some().then(|| path.to_path_buf());
        let known = known.unwrap_or_default();
        Overviews(Arc::new(Mutex::new(Kept {
            known,
            path,
            ..Kept::default()
        })))
    }

    pub fn shows_more(&self, character: u64) -> bool {
        let kept = self.0.lock();
        kept.is_ok_and(|k| k.known.get(&character) == Some(&true))
    }

    #[cfg(test)]
    fn is_known(&self, character: u64) -> bool {
        self.0
            .lock()
            .is_ok_and(|k| k.known.contains_key(&character))
    }

    /// Of `characters`, whether each one's overview `shows_more`. Once one did,
    /// it stays so.
    pub fn learned(&self, characters: impl IntoIterator<Item = (u64, bool)>) {
        let Ok(mut kept) = self.0.lock() else { return };
        let mut is_new = false;
        for (character, shows_more) in characters {
            let before = kept.known.get(&character).copied();
            if before.is_none() || (shows_more && before == Some(false)) {
                kept.known.insert(character, shows_more);
                is_new = true;
            }
        }
        let Some(path) = kept.path.as_ref().filter(|_| is_new) else {
            return;
        };
        if let Err(e) = save(path, &kept.known) {
            eprintln!("Alerts: {path:?} can't be written: {e}");
        }
    }

    /// Which of `characters` nothing is known of, each only once.
    fn ask(&self, characters: impl Iterator<Item = u64>) -> HashSet<u64> {
        let Ok(mut kept) = self.0.lock() else {
            return HashSet::new();
        };
        // Without a place to keep it, it would be read at each start.
        if kept.path.is_none() {
            return HashSet::new();
        }
        let kept = &mut *kept;
        characters
            .filter(|c| !kept.known.contains_key(c) && kept.asked.insert(*c))
            .collect()
    }

    /// Learn from the logs in `dir` what's not known of `characters`, without
    /// waiting for it.
    pub fn look_back(&self, dir: &Path, characters: impl Iterator<Item = u64>) {
        let unknown = self.ask(characters);
        if unknown.is_empty() {
            return;
        }
        let (dir, all) = (dir.to_path_buf(), self.clone());
        let learn = move || all.learned(read_back(&dir, &unknown, SystemTime::now()));
        let spawned = std::thread::Builder::new()
            .name("overviews".into())
            .spawn(learn);
        if let Err(e) = spawned {
            eprintln!("Alerts: couldn't read the older logs: {e}");
        }
    }
}

fn save(path: &Path, known: &BTreeMap<u64, bool>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let half = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&half, serde_json::to_string(known)?)?;
    std::fs::rename(&half, path)
}

/// Whether the overview of each of `characters` shows more, by the logs in
/// `dir` that are new enough.
fn read_back(dir: &Path, characters: &HashSet<u64>, now: SystemTime) -> Vec<(u64, bool)> {
    let mut logs: BTreeMap<u64, Vec<(String, PathBuf)>> = BTreeMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = entry.file_name();
        let named = file.to_str().and_then(game_log::parse_file_name);
        let Some((started, character)) = named.filter(|(_, c)| characters.contains(c)) else {
            continue;
        };
        let written = entry.metadata().and_then(|m| m.modified()).ok();
        let age = written.map(|at| now.duration_since(at).unwrap_or_default());
        if age.is_some_and(|age| age <= OLDEST) {
            let theirs = logs.entry(character).or_default();
            theirs.push((started.to_string(), entry.path()));
        }
    }
    let shows_more = |character: &u64| {
        let mut theirs = logs.remove(character).unwrap_or_default();
        theirs.sort_by(|a, b| b.cmp(a));
        let shown = theirs.iter().take(LOGS).any(|(_, path)| is_in(path));
        (*character, shown)
    };
    characters.iter().map(shows_more).collect()
}

/// Whether the log at `path` calls anybody by more than their name.
fn is_in(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut lines = BufReader::new(file.take(BYTES));
    let mut line = Vec::new();
    loop {
        line.clear();
        if !lines
            .read_until(b'\n', &mut line)
            .is_ok_and(|read| read > 0)
        {
            return false;
        }
        let text = String::from_utf8_lossy(&line);
        if game_log::opponent_in(text.trim_end()).is_some_and(|who| Holder::shows_more(&who)) {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: &str = "Loki [CORP] [Rook Dane]";
    const RAT: &str = "Guristas Arrogator";

    fn log(dir: &Path, name: &str, who: &str, days_old: u64) {
        let text =
            format!("  Listener: Ana\r\n[ 2026.11.28 01:12:08 ] (combat) 84 from {who} - Hits\r\n");
        std::fs::write(dir.join(name), text).unwrap();
        let file = std::fs::File::options().append(true).open(dir.join(name));
        let at = SystemTime::now() - Duration::from_secs(days_old * 24 * 3600);
        file.unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn older_logs_tell_what_an_overview_shows() {
        let dir = crate::test_dir::TestDir::new();
        log(&dir, "20261128_011200_1.txt", RAT, 1);
        log(&dir, "20261110_011200_1.txt", PLAYER, 20);
        log(&dir, "20261128_011200_2.txt", RAT, 1);
        // Too long ago: it may be another overview by now.
        log(&dir, "20261020_011200_2.txt", PLAYER, 31);
        // Nobody asked for this one.
        log(&dir, "20261128_011200_3.txt", PLAYER, 1);
        let mut read = read_back(&dir, &HashSet::from([1, 2, 4]), SystemTime::now());
        read.sort_unstable();
        assert_eq!(read, [(1, true), (2, false), (4, false)]);
    }

    #[test]
    fn it_is_known_after_a_restart() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("state/overviews.json");
        let overviews = Overviews::load(&path);
        assert!(!overviews.shows_more(1) && !overviews.is_known(1));
        // Read once, not at each look.
        assert_eq!(overviews.ask([1, 2].into_iter()), HashSet::from([1, 2]));
        assert_eq!(overviews.ask([1, 2, 3].into_iter()), HashSet::from([3]));
        overviews.learned([(1, false), (2, true)]);
        overviews.learned([(1, true), (2, false)]);
        let again = Overviews::load(&path);
        assert!(again.shows_more(1) && again.shows_more(2));
        assert!(again.ask([1, 2].into_iter()).is_empty());
        // It's learned again if it can't be made out.
        std::fs::write(&path, "{").unwrap();
        let again = Overviews::load(&path);
        assert!(!again.is_known(1));
        again.learned([(1, true)]);
        assert!(Overviews::load(&path).shows_more(1));
    }
}
