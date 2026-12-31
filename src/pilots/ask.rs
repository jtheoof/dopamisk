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

/// From one question to zKillboard to the next: 8 a second, and never many at
/// once, which it asks not to be sent.
const APART: Duration = Duration::from_millis(125);
/// The most asked of it in any minute, when one Local follows another.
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
                if !sleep(wait, self.stopped) {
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
        static TURNS: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
        let wait = turn(&mut TURNS.lock().unwrap(), Instant::now());
        sleep(wait, self.stopped)
    }
}

/// In short naps, so that it stops when it's told to. False: it was.
fn sleep(time: Duration, stopped: &AtomicBool) -> bool {
    let until = Instant::now() + time;
    while !stopped.load(Ordering::Relaxed) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        // No longer than what's left: turns are 125 ms apart.
        std::thread::sleep(Duration::from_millis(100).min(left));
    }
    false
}

/// Take the next turn there is: how long until then. `turns` are the last
/// `PER_MINUTE` taken, some of them still to come.
fn turn(turns: &mut VecDeque<Instant>, now: Instant) -> Duration {
    let mut mine = turns.back().map_or(now, |&last| now.max(last + APART));
    if turns.len() == PER_MINUTE {
        mine = mine.max(turns[0] + MINUTE);
        turns.pop_front();
    }
    turns.push_back(mine);
    mine - now
}

/// What's remembered of a pilot, with when it was asked, in seconds since
/// 1970.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Known {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet: Option<(i64, i64, f32)>,
    /// It was under `record` while the tags had rules of our own, and under
    /// `zkillboard` without the sizes of groups: those are asked for again.
    #[serde(rename = "stats", default, skip_serializing_if = "Option::is_none")]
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
        let mut turns = VecDeque::new();
        let start = Instant::now();
        // 25 seconds for a full Local.
        for n in 0..200 {
            assert_eq!(turn(&mut turns, start), APART * n);
        }
        // A second one straight after it gets what's left of the minute, and
        // goes on when the first one's turns are a minute ago.
        let after = Duration::from_secs(25);
        for n in 0..200 {
            let at = match n {
                0..40 => after + APART * n,
                _ => MINUTE + APART * (n - 40),
            };
            assert_eq!(turn(&mut turns, start + after), at - after, "{n}");
        }
        assert_eq!(turns.len(), PER_MINUTE);
        // No turns are saved up while nobody asks.
        let later = start + MINUTE * 5;
        assert_eq!(turn(&mut turns, later), Duration::ZERO);
        assert_eq!(turn(&mut turns, later), APART);
    }

    #[test]
    fn wakes_when_its_time() {
        let stopped = AtomicBool::new(false);
        let time = Duration::from_millis(110);
        // A busy computer may be late, but not every time.
        let in_time = || {
            let start = Instant::now();
            assert!(sleep(time, &stopped) && start.elapsed() >= time);
            start.elapsed() < Duration::from_millis(160)
        };
        assert!((0..10).any(|_| in_time()));
    }

    #[test]
    fn stops_while_it_waits() {
        let stopped = AtomicBool::new(false);
        let start = Instant::now();
        std::thread::scope(|s| {
            let waits = s.spawn(|| sleep(MINUTE, &stopped));
            std::thread::sleep(Duration::from_millis(50));
            stopped.store(true, Ordering::Relaxed);
            assert!(!waits.join().unwrap());
        });
        assert!(start.elapsed() < MINUTE / 2);
    }

    #[test]
    fn remembers_for_a_while() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("cache/scanner.json");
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
        assert_eq!(memory.details(7, now), Some(details));
        assert_eq!(memory.stats(7, now), Some(stats));
        assert_eq!(memory.stats(7, now + RECORD_AGE), None);
        assert!(!memory.pilots.lock().unwrap().contains_key(&8));
    }

    #[test]
    fn older_records_are_asked_for_again() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("scanner.json");
        let now = now();
        for key in ["record", "zkillboard"] {
            let older = format!(
                r#"{{"7": {{"sheet": [{now}, 1000, -2.5], "{key}": [{now}, {{"kills": 3}}]}}}}"#
            );
            std::fs::write(&path, older).unwrap();
            let memory = Memory::open(&path);
            assert!(memory.details(7, now).is_some());
            assert_eq!(memory.stats(7, now), None, "{key}");
        }
    }
}
