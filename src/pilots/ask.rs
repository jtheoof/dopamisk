//! Asks EVE's public API and zKillboard about pilots, one at a time, and
//! remembers the answers, on disk as well: the same pilots come up again
//! and again, and zKillboard is a volunteer's server.
//!
//! Everything here waits for the network: call it from a worker thread.

use super::now;
use super::stats::{self, Stats};
use crate::eve_api::Api;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The most asked of zKillboard in a minute.
const PER_MINUTE: usize = 240;
const MINUTE: Duration = Duration::from_secs(60);
/// How long an answer is good for, in seconds.
const SHEET_AGE: i64 = 24 * 3600;
const RECORD_AGE: i64 = 6 * 3600;
/// How many times a pilot is asked about.
const TRIES: usize = 2;

/// From the pilot's public sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Details {
    /// Seconds since 1970.
    pub born: i64,
    pub security: f32,
}

/// Asks until it's told to stop.
pub struct Asker<'a> {
    pub api: &'a Api,
    pub memory: &'a Memory,
    pub stopped: &'a AtomicBool,
}

impl<'a> Asker<'a> {
    pub fn new(stopped: &'a AtomicBool) -> Self {
        Asker {
            api: Api::shared(),
            memory: Memory::shared(),
            stopped,
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// The pilot's public sheet, from EVE. None: no answer.
    pub fn details(&self, id: u64) -> Option<Details> {
        #[derive(Deserialize)]
        struct Sheet {
            birthday: String,
            security_status: Option<f32>,
        }
        self.memory.details(id, now()).or_else(|| {
            let sheet: Sheet = self.insist(|| self.api.get(&format!("characters/{id}")))?;
            let details = Details {
                born: stats::date(&sheet.birthday)?,
                security: sheet.security_status.unwrap_or(0.),
            };
            self.memory.keep_details(id, details, now());
            Some(details)
        })
    }

    /// What zKillboard makes of the pilot. None: no answer.
    pub fn stats(&self, id: u64) -> Option<Stats> {
        self.memory.stats(id, now()).or_else(|| {
            let answer: Value = self.insist(|| {
                if !self.wait_turn() {
                    return None;
                }
                self.api
                    .zkillboard(&format!("stats/characterID/{id}/kills/"))
            })?;
            let stats = Stats::read(&answer, now());
            self.memory.keep_stats(id, &stats, now());
            Some(stats)
        })
    }

    /// Ask again after a failure, once the servers are ready to hear it.
    pub fn insist<T>(&self, ask: impl Fn() -> Option<T>) -> Option<T> {
        for _ in 0..TRIES {
            while let Some(wait) = self.api.quiet_for() {
                if !self.sleep(wait) {
                    return None;
                }
            }
            if self.is_stopped() {
                return None;
            }
            if let Some(answer) = ask() {
                return Some(answer);
            }
        }
        None
    }

    /// Wait until zKillboard may be asked again. False: stopped.
    fn wait_turn(&self) -> bool {
        static ASKED: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
        loop {
            let wait = turn(&mut ASKED.lock().unwrap(), Instant::now());
            match wait {
                None => return true,
                Some(wait) if !self.sleep(wait) => return false,
                Some(_) => {}
            }
        }
    }

    /// In short naps, so that it stops when it's told to. False: it was.
    fn sleep(&self, time: Duration) -> bool {
        let until = Instant::now() + time;
        while Instant::now() < until {
            if self.is_stopped() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100).min(time));
        }
        !self.is_stopped()
    }
}

/// Take a turn now if fewer than `PER_MINUTE` were in the last minute,
/// else how long to wait before trying again.
fn turn(asked: &mut VecDeque<Instant>, now: Instant) -> Option<Duration> {
    while asked
        .front()
        .is_some_and(|&t| now.saturating_duration_since(t) >= MINUTE)
    {
        asked.pop_front();
    }
    if asked.len() < PER_MINUTE {
        asked.push_back(now);
        return None;
    }
    Some(MINUTE - now.saturating_duration_since(asked[0]))
}

/// What's remembered of a pilot, with when it was asked, in seconds since
/// 1970.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Known {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet: Option<(i64, i64, f32)>,
    /// It was under `record` while the tags had rules of our own: those
    /// are asked for again.
    #[serde(
        rename = "zkillboard",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    record: Option<(i64, Stats)>,
}

pub struct Memory {
    path: PathBuf,
    /// Held while the file is written: two who asked may end together.
    saving: Mutex<()>,
    pilots: Mutex<HashMap<u64, Known>>,
}

impl Memory {
    pub fn shared() -> &'static Memory {
        static MEMORY: OnceLock<Memory> = OnceLock::new();
        MEMORY.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Memory::open(&dir.join("dopamisk").join("scanner.json"))
        })
    }

    /// Nothing if the file isn't there or can't be read: it's only a cache.
    fn open(path: &Path) -> Memory {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Memory {
            path: path.to_path_buf(),
            saving: Mutex::default(),
            pilots: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    pub fn details(&self, id: u64, now: i64) -> Option<Details> {
        let (asked, born, security) = self.pilots.lock().unwrap().get(&id)?.sheet?;
        (now - asked < SHEET_AGE).then_some(Details { born, security })
    }

    fn keep_details(&self, id: u64, details: Details, now: i64) {
        let mut pilots = self.pilots.lock().unwrap();
        pilots.entry(id).or_default().sheet = Some((now, details.born, details.security));
    }

    pub fn stats(&self, id: u64, now: i64) -> Option<Stats> {
        let pilots = self.pilots.lock().unwrap();
        let (asked, stats) = pilots.get(&id)?.record.as_ref()?;
        (now - asked < RECORD_AGE).then(|| stats.clone())
    }

    fn keep_stats(&self, id: u64, stats: &Stats, now: i64) {
        let mut pilots = self.pilots.lock().unwrap();
        pilots.entry(id).or_default().record = Some((now, stats.clone()));
    }

    /// Forget what's too old, and write the rest.
    pub fn save(&self) {
        let _saving = self.saving.lock().unwrap();
        let now = now();
        let text = {
            let mut pilots = self.pilots.lock().unwrap();
            pilots.retain(|_, k| {
                k.sheet = k.sheet.filter(|s| now - s.0 < SHEET_AGE);
                k.record = k.record.take().filter(|r| now - r.0 < RECORD_AGE);
                k.sheet.is_some() || k.record.is_some()
            });
            serde_json::to_string(&*pilots)
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, text?)?;
            std::fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            eprintln!("Couldn't remember the pilots: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_turns() {
        let mut asked = VecDeque::new();
        let start = Instant::now();
        for _ in 0..PER_MINUTE {
            assert_eq!(turn(&mut asked, start), None);
        }
        let later = start + Duration::from_secs(20);
        assert_eq!(turn(&mut asked, later), Some(Duration::from_secs(40)));
        assert_eq!(turn(&mut asked, start + MINUTE), None);
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn remembers_for_a_while() {
        let dir = std::env::temp_dir().join(format!("dopamisk-scanner-{}", std::process::id()));
        let path = dir.join("scanner.json");
        let memory = Memory::open(&path);
        let details = Details {
            born: 1000,
            security: -2.5,
        };
        let stats = Stats {
            kills: 12,
            ..Stats::default()
        };
        let now = now();
        memory.keep_details(7, details, now);
        memory.keep_stats(7, &stats, now);
        memory.keep_stats(8, &stats, now - 2 * RECORD_AGE);
        memory.save();
        let memory = Memory::open(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(memory.details(7, now), Some(details));
        assert_eq!(memory.stats(7, now), Some(stats));
        assert_eq!(memory.stats(7, now + RECORD_AGE), None);
        assert!(!memory.pilots.lock().unwrap().contains_key(&8));
    }

    #[test]
    fn older_records_are_asked_for_again() {
        let dir = std::env::temp_dir().join(format!("dopamisk-older-{}", std::process::id()));
        let path = dir.join("scanner.json");
        let now = now();
        std::fs::create_dir_all(&dir).unwrap();
        let older = format!(
            r#"{{"7": {{"sheet": [{now}, 1000, -2.5], "record": [{now}, {{"tags": ["Cyno"]}}]}}}}"#
        );
        std::fs::write(&path, older).unwrap();
        let memory = Memory::open(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(memory.details(7, now).is_some());
        assert_eq!(memory.stats(7, now), None);
    }
}
