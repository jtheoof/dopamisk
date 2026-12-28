//! Which solar system each character is in, from EVE's Local chat logs.
//!
//! With "Log chat to file" on (the default), every client writes one
//! `Chatlogs/Local_<date>_<time>_<characterID>.txt` per session, in
//! UTF-16LE. The header names the character, and EVE adds a line every
//! time the character enters a system, even if nobody talks:
//!
//! ```text
//!           Listener:        Mira Testpilot
//! [ 2026.11.28 01:12:08 ] EVE System > Channel changed to Local : HED-GP
//! ```
//!
//! The newest file of each character is tailed; its last system change
//! is where the character is. The member list itself is never logged,
//! which is why the threat count comes from the screen.

use crate::intel::chat_log::{parse_time, written_since};
use crate::log_tail::LogTail;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SYSTEM_CHANGE: &str = "EVE System > Channel changed to Local : ";

/// What a Local log line says, as far as the tracker cares.
#[derive(Debug, PartialEq, Eq)]
enum Line<'a> {
    Listener(&'a str),
    System(&'a str),
    Other,
}

fn parse_line(line: &str) -> Line<'_> {
    let line = line.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace());
    if let Some(name) = line.strip_prefix("Listener:") {
        return Line::Listener(name.trim());
    }
    // `[ <date> <time> ] EVE System > Channel changed to Local : <system>`
    if line.starts_with('[') {
        if let Some((_, rest)) = line.split_once("] ") {
            if let Some(system) = rest.strip_prefix(SYSTEM_CHANGE) {
                return Line::System(system.trim());
            }
        }
    }
    Line::Other
}

/// When a line was written, Unix time.
fn time_of(line: &str) -> Option<i64> {
    let (stamp, _) = line.split_once("[ ")?.1.split_once(" ]")?;
    parse_time(stamp)
}

/// The character ID of a `Local_<date>_<time>_<characterID>.txt` name.
fn local_log_id(file_name: &str) -> Option<u64> {
    file_name
        .strip_prefix("Local_")?
        .strip_suffix(".txt")?
        .rsplit('_')
        .next()?
        .parse()
        .ok()
}

/// When the session of a `Local_<date>_<time>_<characterID>.txt` began,
/// as `YYYYmmdd_HHMMSS` in EVE time (UTC), which sorts by time.
fn session_start(file_name: &str) -> Option<&str> {
    let stamp = file_name.strip_prefix("Local_")?.get(..15)?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (stamp.as_bytes()[8] == b'_' && digits(&stamp[..8]) && digits(&stamp[9..])).then_some(stamp)
}

/// A character's Local log, and what it said so far.
#[derive(Debug)]
struct Tail {
    log: LogTail,
    listener: Option<String>,
    system: Option<String>,
    /// From one system to another, since they were taken.
    moves: Vec<(i64, String, String)>,
}

impl Tail {
    fn new(path: PathBuf) -> Self {
        Self {
            log: LogTail::new(path),
            listener: None,
            system: None,
            moves: Vec::new(),
        }
    }

    fn read_new(&mut self) -> std::io::Result<()> {
        for line in self.log.read_new()? {
            match parse_line(&line) {
                Line::Listener(name) => self.listener = Some(name.to_string()),
                Line::System(system) => {
                    let from = self.system.replace(system.to_string());
                    let from = from.filter(|from| from != system);
                    if let (Some(from), Some(time)) = (from, time_of(&line)) {
                        self.moves.push((time, from, system.to_string()));
                    }
                }
                Line::Other => {}
            }
        }
        Ok(())
    }

    fn take_moves(&mut self) -> Vec<Moved> {
        let moves = std::mem::take(&mut self.moves);
        let Some(character) = &self.listener else {
            return Vec::new();
        };
        let moved = |(time, from, to)| Moved {
            time,
            character: character.clone(),
            from,
            to,
        };
        moves.into_iter().map(moved).collect()
    }
}

/// A character went from one system to another without logging out: each
/// login has a log of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// Unix time.
    pub time: i64,
    pub character: String,
    pub from: String,
    pub to: String,
}

/// A character entered a system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub character: String,
    pub system: String,
}

/// Tracks every character's current system from a `Chatlogs` folder.
pub struct SystemTracker {
    dir: PathBuf,
    /// Character ID -> its newest Local log.
    tails: HashMap<u64, Tail>,
    /// Character name -> system.
    systems: HashMap<String, String>,
    /// What the last `poll` read.
    moves: Vec<Moved>,
}

impl SystemTracker {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            tails: HashMap::new(),
            systems: HashMap::new(),
            moves: Vec::new(),
        }
    }

    /// The `Chatlogs` folder next to the game logs of the EVE settings
    /// (`Documents/EVE/logs/Gamelogs`).
    pub fn chatlogs_dir(game_logs: &Path) -> PathBuf {
        game_logs
            .parent()
            .map(|logs| logs.join("Chatlogs"))
            .unwrap_or_else(|| game_logs.join("Chatlogs"))
    }

    /// Read what the logs gained since the last call. Returns the
    /// characters whose system changed.
    pub fn poll(&mut self) -> Vec<Change> {
        let mut newest: HashMap<u64, PathBuf> = HashMap::new();
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(local_log_id) else {
                continue;
            };
            // `<date>_<time>` sorts by time, so the greatest name is the
            // newest session.
            let path = entry.path();
            if newest
                .get(&id)
                .is_none_or(|p| p.file_name() < path.file_name())
            {
                newest.insert(id, path);
            }
        }
        let mut changes = Vec::new();
        self.moves.clear();
        for (id, path) in newest {
            let tail = self
                .tails
                .entry(id)
                .or_insert_with(|| Tail::new(path.clone()));
            if tail.log.path() != path {
                *tail = Tail::new(path);
            }
            if let Err(e) = tail.read_new() {
                eprintln!(
                    "Local scan: could not read {}: {e}",
                    tail.log.path().display()
                );
                continue;
            }
            self.moves.extend(tail.take_moves());
            let (Some(character), Some(system)) = (&tail.listener, &tail.system) else {
                continue;
            };
            if self.systems.get(character) != Some(system) {
                self.systems.insert(character.clone(), system.clone());
                changes.push(Change {
                    character: character.clone(),
                    system: system.clone(),
                });
            }
        }
        changes
    }

    /// Where the characters went, by what the last `poll` read.
    pub fn moves(&self) -> &[Moved] {
        &self.moves
    }

    /// The same since `since` (Unix time), by the logs of sessions that are
    /// over: `poll` only reads each character's last one.
    pub fn earlier_moves(&self, since: i64) -> Vec<Moved> {
        let mut moves = Vec::new();
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(local_log_id) else {
                continue;
            };
            let path = entry.path();
            let is_last = self.tails.get(&id).is_some_and(|t| t.log.path() == path);
            if is_last || !written_since(&path, since) {
                continue;
            }
            let mut tail = Tail::new(path);
            if tail.read_new().is_ok() {
                moves.extend(tail.take_moves());
            }
        }
        moves
    }

    /// Everyone who has a Local log: they were played on this computer.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn characters(&self) -> impl Iterator<Item = &String> {
        self.tails.values().filter_map(|t| t.listener.as_ref())
    }

    /// The system `character` was last seen entering.
    pub fn system_of(&self, character: &str) -> Option<&str> {
        self.systems.get(character).map(String::as_str)
    }

    /// Each character whose newest session began at or after `since`
    /// (`YYYYmmdd_HHMMSS`, EVE time), with its system. Sessions from
    /// before the last downtime belong to clients that have since closed.
    pub fn sessions_since(&self, since: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .tails
            .values()
            .filter(|tail| {
                tail.log
                    .path()
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(session_start)
                    .is_some_and(|start| start >= since)
            })
            .filter_map(|tail| Some((tail.listener.clone()?, tail.system.clone()?)))
            .collect();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    const HEADER: &str = "\u{feff}\r\n\r\n        ---------------------------------------------------------------\r\n\r\n          Channel ID:      local\r\n          Channel Name:    Local\r\n          Listener:        Mira Testpilot\r\n          Session started: 2026.11.28 01:12:07\r\n        ---------------------------------------------------------------\r\n\r\n";

    fn change(system: &str) -> String {
        format!(
            "\u{feff}[ 2026.11.28 01:12:08 ] EVE System > Channel changed to Local : {system}\r\n"
        )
    }

    #[test]
    fn parses_lines() {
        assert_eq!(
            parse_line("          Listener:        Mira Testpilot"),
            Line::Listener("Mira Testpilot")
        );
        assert_eq!(parse_line(&change("HED-GP")), Line::System("HED-GP"));
        // A pilot can't fake a system change: the author must be EVE System.
        assert_eq!(
            parse_line(
                "[ 2026.11.28 01:12:08 ] Bob > EVE System > Channel changed to Local : Jita"
            ),
            Line::Other
        );
        assert_eq!(parse_line("[ 2026.11.28 01:12:08 ] Bob > o7"), Line::Other);
    }

    #[test]
    fn reads_character_id_from_name() {
        assert_eq!(
            local_log_id("Local_20261128_011207_2124287637.txt"),
            Some(2124287637)
        );
        assert_eq!(local_log_id("Fleet_20261128_011207_2124287637.txt"), None);
        assert_eq!(local_log_id("Local_20261128_011207_x.txt"), None);
    }

    #[test]
    fn tracks_systems_and_appends() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("Local_20261128_011207_42.txt");
        std::fs::write(&path, utf16(&(HEADER.to_string() + &change("HED-GP")))).unwrap();

        let mut tracker = SystemTracker::new(dir.to_path_buf());
        let first = tracker.poll();
        assert_eq!(
            first,
            vec![Change {
                character: "Mira Testpilot".into(),
                system: "HED-GP".into()
            }]
        );
        assert!(tracker.poll().is_empty());

        // Half a line, then the rest: the change lands once it is complete.
        let line = utf16(&change("SV5-8N"));
        let (a, b) = line.split_at(line.len() / 2 + 1);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(a).unwrap();
        assert!(tracker.poll().is_empty());
        f.write_all(b).unwrap();
        assert_eq!(tracker.poll()[0].system, "SV5-8N");
        assert_eq!(tracker.system_of("Mira Testpilot"), Some("SV5-8N"));
    }

    #[test]
    fn follows_the_newest_session() {
        let dir = crate::test_dir::TestDir::new();
        let old = dir.join("Local_20261127_200000_42.txt");
        std::fs::write(&old, utf16(&(HEADER.to_string() + &change("Jita")))).unwrap();
        let mut tracker = SystemTracker::new(dir.to_path_buf());
        tracker.poll();
        assert_eq!(tracker.system_of("Mira Testpilot"), Some("Jita"));

        let new = dir.join("Local_20261128_011207_42.txt");
        std::fs::write(&new, utf16(&(HEADER.to_string() + &change("WD-VTV")))).unwrap();
        tracker.poll();
        assert_eq!(tracker.system_of("Mira Testpilot"), Some("WD-VTV"));
    }

    #[test]
    fn reads_session_start_from_name() {
        assert_eq!(
            session_start("Local_20261128_011207_2124287637.txt"),
            Some("20261128_011207")
        );
        assert_eq!(session_start("Local_2026112_011207_1.txt"), None);
        assert_eq!(session_start("Fleet_20261128_011207_1.txt"), None);
    }

    #[test]
    fn lists_only_sessions_since_a_time() {
        let dir = crate::test_dir::TestDir::new();
        let header = |name: &str| HEADER.replace("Mira Testpilot", name);
        let old = dir.join("Local_20261127_200000_1.txt");
        std::fs::write(&old, utf16(&(header("Old Alt") + &change("Jita")))).unwrap();
        let new = dir.join("Local_20261128_113000_2.txt");
        std::fs::write(&new, utf16(&(header("Main") + &change("HED-GP")))).unwrap();
        let mut tracker = SystemTracker::new(dir.to_path_buf());
        tracker.poll();
        assert_eq!(
            tracker.sessions_since("20261128_110000"),
            vec![("Main".to_string(), "HED-GP".to_string())]
        );
        assert_eq!(tracker.sessions_since("20261127_000000").len(), 2);
    }
}
