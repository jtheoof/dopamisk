//! What's said in every chat channel, from EVE's chat logs.
//!
//! With "Log chat to file" on (the default), every client writes one
//! `Chatlogs/<channel>_<date>_<time>_<characterID>.txt` per channel and
//! session, in UTF-16LE: a header that names the channel and the
//! character, then the messages, in EVE time (UTC):
//!
//! ```text
//!           Channel Name:    Some Intel
//!           Listener:        Mira Testpilot
//! [ 2026.11.28 01:12:08 ] Some Pilot > HED-GP clr
//! ```
//!
//! Clients in the same channel each log the same message: it's given
//! once.

use crate::log_tail::LogTail;
use std::collections::{HashMap, VecDeque};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The same message in two characters' logs: each client writes the time
/// it got it, so they can differ by a little.
const SAME_WITHIN: i64 = 4;

/// How far ahead of this computer's clock EVE's may be, in seconds: it may be
/// hours off with another system on the same computer. A line from later than
/// that isn't true, and would make all others old.
pub const AHEAD: i64 = 86_400;

/// What was in the logs already and is dated ahead counts as said so long
/// ago, in seconds: enough to set off no alert.
const NO_NEWS: i64 = 180;

/// EVE's clock may be ahead of this computer's: what's dated later than `now`
/// was said now, at the latest. `all` is in order and stays so, as "closed"
/// only counts for what's from before. `first`: it was there before.
pub fn not_ahead<T>(all: &mut [T], now: i64, first: bool, time: impl Fn(&mut T) -> &mut i64) {
    /// How far back that may move them, in seconds.
    const MOST: i64 = 600;
    let Some(last) = all.last_mut().map(|one| *time(one)) else {
        return;
    };
    let was_there = first && last > now.saturating_add(SAME_WITHIN);
    let latest = now - if was_there { NO_NEWS } else { 0 };
    let mut limit = latest;
    for one in all.iter_mut().rev() {
        let time = time(one);
        if *time > limit {
            *time = limit;
            limit = (limit - 1).max(latest - MOST);
        } else {
            limit = *time;
        }
    }
}

/// How many messages are remembered to tell the same one again.
const REMEMBERED: usize = 500;

/// The author of the game's own lines, such as a channel's topic.
pub const EVE_SYSTEM: &str = "EVE System";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Unix time.
    pub time: i64,
    pub channel: String,
    pub author: String,
    pub text: String,
    /// The character whose log it's from, the first that had it.
    pub listener: String,
}

/// What a file's name says.
#[derive(Debug, PartialEq, Eq)]
struct FileName<'a> {
    channel: &'a str,
    /// `YYYYmmdd_HHMMSS`, EVE time: sorts by time.
    started: &'a str,
    character: u64,
}

fn parse_file_name(name: &str) -> Option<FileName<'_>> {
    let (rest, character) = name.strip_suffix(".txt")?.rsplit_once('_')?;
    let split = rest.len().checked_sub("_YYYYmmdd_HHMMSS".len())?;
    let (channel, started) = (rest.get(..split)?, rest.get(split + 1..)?);
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (date, time) = started.split_once('_')?;
    let ok = rest.as_bytes()[split] == b'_' && date.len() == 8 && digits(date) && digits(time);
    ok.then_some(FileName {
        channel,
        started,
        character: character.parse().ok()?,
    })
}

/// `[ <date> <time> ] <author> > <text>`
fn parse_message(line: &str) -> Option<(i64, &str, &str)> {
    let (stamp, rest) = line.strip_prefix("[ ")?.split_once(" ] ")?;
    let (author, text) = rest.split_once(" > ")?;
    Some((parse_time(stamp)?, author, text.trim_end()))
}

/// `2026.11.28 01:12:08`, as Unix time.
pub(crate) fn parse_time(stamp: &str) -> Option<i64> {
    let mut n = stamp
        .trim_end_matches('Z')
        .split(['.', ' ', ':', '-', 'T'])
        .map(|p| p.parse::<i64>().ok());
    let mut next = || n.next().flatten();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's algorithm).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

impl Message {
    /// Whether `other` is the same message in another character's log.
    fn is_copy_of(&self, other: &Message) -> bool {
        self.listener != other.listener
            && (self.time - other.time).abs() <= SAME_WITHIN
            && (&self.channel, &self.author, &self.text)
                == (&other.channel, &other.author, &other.text)
    }
}

/// All that was said in the `wanted` channels from `since` to `now` (Unix
/// time), the oldest first. That's in many logs: there's a new one for each
/// client and each login.
pub fn said_since(dir: &Path, since: i64, now: i64, wanted: impl Fn(&str) -> bool) -> Vec<Message> {
    let mut read = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str().and_then(parse_file_name) else {
            continue;
        };
        let path = entry.path();
        if !written_since(&path, since) {
            continue;
        }
        if !channel_of(&path).is_some_and(|channel| wanted(&channel)) {
            continue;
        }
        let mut follow = Follow::new(path, &name);
        if let Err(e) = follow.read_new(&mut read) {
            eprintln!("Intel: could not read {}: {e}", follow.log.path().display());
        }
    }
    read.retain(|m| m.time >= since && m.time <= now.saturating_add(AHEAD));
    read.sort_by(|a, b| (a.time, &a.listener).cmp(&(b.time, &b.listener)));
    let mut said: Vec<Message> = Vec::new();
    for m in read {
        let near = said.iter().rev();
        let mut near = near.take_while(|r| m.time - r.time <= SAME_WITHIN);
        if !near.any(|r| m.is_copy_of(r)) {
            said.push(m);
        }
    }
    not_ahead(&mut said, now, true, |m| &mut m.time);
    said
}

/// Whether something may have been said in a log since `since`.
pub(crate) fn written_since(path: &Path, since: i64) -> bool {
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let written = written.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
    written.is_none_or(|at| at.as_secs() as i64 >= since)
}

/// The channel a log is of, from its first lines: its file's name may have
/// other letters.
fn channel_of(path: &Path) -> Option<String> {
    /// Bytes: more than what comes before the channel's name.
    const HEAD: u64 = 2048;
    let mut head = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(HEAD).read_to_end(&mut head).ok()?;
    let units = head.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&b| u16::from_le_bytes(b)).collect();
    let head = String::from_utf16_lossy(&units);
    let mut names = head.lines().filter_map(|l| l.trim().strip_prefix(CHANNEL));
    names.next().map(|name| name.trim().to_string())
}

/// What's before the channel's name in a log.
const CHANNEL: &str = "Channel Name:";

struct Follow {
    log: LogTail,
    started: String,
    channel: Option<String>,
    listener: Option<String>,
}

impl Follow {
    fn new(path: PathBuf, name: &FileName) -> Self {
        Follow {
            log: LogTail::new(path),
            started: name.started.to_string(),
            channel: None,
            listener: None,
        }
    }

    fn read_new(&mut self, out: &mut Vec<Message>) -> std::io::Result<()> {
        for line in self.log.read_new()? {
            if let (Some(channel), Some(listener)) = (&self.channel, &self.listener) {
                if let Some((time, author, text)) = parse_message(&line) {
                    out.push(Message {
                        time,
                        channel: channel.clone(),
                        author: author.to_string(),
                        text: text.to_string(),
                        listener: listener.clone(),
                    });
                }
                continue;
            }
            let line = line.trim();
            if let Some(name) = line.strip_prefix(CHANNEL) {
                self.channel = Some(name.trim().to_string());
            } else if let Some(name) = line.strip_prefix("Listener:") {
                self.listener = Some(name.trim().to_string());
            }
        }
        Ok(())
    }
}

/// Follows the newest log of each channel of each character.
pub struct ChatLogs {
    dir: PathBuf,
    /// Channel (as in the file's name) and character ID.
    logs: HashMap<(String, u64), Follow>,
    /// The last messages given, oldest first.
    recent: VecDeque<Message>,
    /// When the folder last changed, as of the last look in it.
    looked: Option<SystemTime>,
    /// To begin with, those of earlier logins too: until they were read.
    earlier: Vec<Follow>,
    begun: bool,
}

impl ChatLogs {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            logs: HashMap::new(),
            recent: VecDeque::new(),
            looked: None,
            earlier: Vec::new(),
            begun: false,
        }
    }

    /// The messages sent from `since` to `now` (Unix time) that the logs
    /// gained since the last call, oldest first.
    pub fn poll(&mut self, since: i64, now: i64) -> Vec<Message> {
        let first = !self.begun;
        self.look(since);
        let mut read = Vec::new();
        for mut follow in std::mem::take(&mut self.earlier) {
            if let Err(e) = follow.read_new(&mut read) {
                eprintln!("Intel: could not read {}: {e}", follow.log.path().display());
            }
        }
        self.logs
            .retain(|_, follow| match follow.read_new(&mut read) {
                // It was deleted.
                Err(e) if e.kind() == ErrorKind::NotFound => false,
                Err(e) => {
                    eprintln!("Intel: could not read {}: {e}", follow.log.path().display());
                    true
                }
                Ok(()) => true,
            });
        read.retain(|m| m.time >= since && m.time <= now.saturating_add(AHEAD));
        read.sort_by(|a, b| (a.time, &a.listener).cmp(&(b.time, &b.listener)));
        read.retain(|m| self.is_new(m));
        not_ahead(&mut read, now, first, |m| &mut m.time);
        read
    }

    /// Find the newest log of each channel of each character, if a file
    /// came since the last time: there can be thousands. The first time also
    /// the others written to since `since`.
    fn look(&mut self, since: i64) {
        let changed = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        // Another may come within the time's precision.
        let just_now = |at: SystemTime| at.elapsed().is_ok_and(|e| e < Duration::from_secs(2));
        if changed.is_some() && changed == self.looked && !changed.is_some_and(just_now) {
            return;
        }
        self.looked = changed;
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let file = entry.file_name();
            let Some(name) = file.to_str().and_then(parse_file_name) else {
                continue;
            };
            let key = (name.channel.to_string(), name.character);
            let newer = |f: &Follow| f.started.as_str() < name.started;
            let newest = self.logs.get(&key).is_none_or(newer);
            let old = match newest {
                true => self.logs.insert(key, Follow::new(entry.path(), &name)),
                false => Some(Follow::new(entry.path(), &name)),
            };
            // Later it was read while it was the newest.
            let old = old.filter(|f| !self.begun && written_since(f.log.path(), since));
            self.earlier.extend(old);
        }
        self.begun = true;
    }

    /// Whether `m` isn't another character's copy of a message already
    /// given. Someone who repeats themselves is heard each time: the
    /// same log has it twice.
    fn is_new(&mut self, m: &Message) -> bool {
        if self.recent.iter().any(|r| m.is_copy_of(r)) {
            return false;
        }
        self.recent.push_back(m.clone());
        if self.recent.len() > REMEMBERED {
            self.recent.pop_front();
        }
        true
    }

    /// The channels followed, by name, to choose the intel ones from.
    pub fn channels(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .logs
            .values()
            .filter_map(|f| f.channel.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// The end of 2026-11-28.
    const NOW: i64 = 1_795_910_399;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn header(channel: &str, listener: &str) -> String {
        format!(
            "\u{feff}\r\n\r\n        ----\r\n\r\n          Channel ID:      player_1\r\n          \
             Channel Name:    {channel}\r\n          Listener:        {listener}\r\n          \
             Session started: 2026.11.28 01:12:07\r\n        ----\r\n\r\n"
        )
    }

    fn line(time: &str, author: &str, text: &str) -> String {
        format!("\u{feff}[ 2026.11.28 {time} ] {author} > {text}\r\n")
    }

    fn append(path: &PathBuf, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(&utf16(text)).unwrap();
    }

    #[test]
    fn reads_file_names() {
        let name = parse_file_name("my_intel.Some+Place_20261128_011207_42.txt").unwrap();
        assert_eq!(name.channel, "my_intel.Some+Place");
        assert_eq!(name.started, "20261128_011207");
        assert_eq!(name.character, 42);
        for bad in ["Local_20261128_011207.txt", "é_1.txt", "_.txt", "a.log"] {
            assert_eq!(parse_file_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_messages() {
        let (time, author, text) =
            parse_message("[ 2026.11.28 01:12:08 ] Some Pilot > 1DQ1-A > gate [ x ] ").unwrap();
        assert_eq!(time, 1_795_828_328);
        assert_eq!((author, text), ("Some Pilot", "1DQ1-A > gate [ x ]"));
        assert_eq!(parse_time("1970.01.01 00:00:00"), Some(0));
        assert_eq!(parse_time("2028.02.29 00:00:00"), Some(1_835_395_200));
        assert_eq!(parse_message("          Listener:        Bob"), None);
    }

    #[test]
    fn a_message_two_characters_saw_is_given_once() {
        let dir = crate::test_dir::TestDir::new();
        let (a, b) = (
            dir.join("Intel_20261128_011207_1.txt"),
            dir.join("Intel_20261128_011210_2.txt"),
        );
        append(&a, &header("Intel", "Ann"));
        append(&b, &header("Intel", "Ben"));
        let mut logs = ChatLogs::new(dir.to_path_buf());
        assert!(logs.poll(0, NOW).is_empty());
        append(&a, &line("01:13:00", "Cat", "Jita clr"));
        append(&b, &line("01:13:01", "Cat", "Jita clr"));
        let got = logs.poll(0, NOW);
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].author.as_str(), got[0].listener.as_str()),
            ("Cat", "Ann")
        );
        // Said again, right away.
        append(&a, &line("01:13:02", "Cat", "Jita clr"));
        assert_eq!(logs.poll(0, NOW).len(), 1);
        // Ben's client is late: still Ann's message.
        append(&b, &line("01:13:03", "Cat", "Jita clr"));
        assert!(logs.poll(0, NOW).is_empty());
        assert_eq!(logs.channels(), ["Intel"]);
    }

    #[test]
    fn old_messages_and_sessions_are_left_out() {
        let dir = crate::test_dir::TestDir::new();
        let old = header("Intel", "Ann") + &line("01:13:00", "Cat", "old session");
        append(&dir.join("Intel_20261127_011207_1.txt"), &old);
        let new = header("Intel", "Ann")
            + &line("01:13:00", "Cat", "too old")
            + &line("02:00:00", "Cat", "recent");
        append(&dir.join("Intel_20261128_011207_1.txt"), &new);
        let mut logs = ChatLogs::new(dir.to_path_buf());
        let got = logs.poll(parse_time("2026.11.28 01:50:00").unwrap(), NOW);
        let texts: Vec<_> = got.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["recent"]);
    }

    #[test]
    fn lines_from_the_future_are_left_out() {
        let dir = crate::test_dir::TestDir::new();
        let text = header("Intel", "Ann")
            + &line("01:13:00", "Cat", "true")
            + "\u{feff}[ 2099.01.01 00:00:00 ] Cat > not true\r\n"
            + &line("06:20:00", "Cat", "a clock behind");
        append(&dir.join("Intel_20261128_011207_1.txt"), &text);
        let now = parse_time("2026.11.28 01:16:00").unwrap();
        let mut logs = ChatLogs::new(dir.to_path_buf());
        let got = logs.poll(0, now);
        let texts: Vec<_> = got.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["true", "a clock behind"]);
        let said = said_since(&dir, 0, now, |_| true);
        assert_eq!(said.len(), 2);
    }

    /// The real logs, if there are any: prints counts, not messages.
    #[test]
    #[ignore = "reads this computer's chat logs"]
    fn real_logs() {
        let layout = crate::eve_settings::layout::Layout::discover(None).unwrap();
        let dir = crate::local_scan::systems::SystemTracker::chatlogs_dir(&layout.logs);
        let mut logs = ChatLogs::new(dir);
        let start = std::time::Instant::now();
        let got = logs.poll(0, i64::MAX);
        println!(
            "{} messages, {} logs, {:?}",
            got.len(),
            logs.logs.len(),
            start.elapsed()
        );
        let start = std::time::Instant::now();
        let more = logs.poll(0, i64::MAX).len();
        println!("{more} more, {:?}", start.elapsed());
        let mut by: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
        for m in &got {
            *by.entry(&m.channel)
                .or_default()
                .entry(&m.listener)
                .or_default() += 1;
        }
        for (channel, listeners) in by {
            let mut n: Vec<usize> = listeners.into_values().collect();
            n.sort_unstable();
            println!("{channel}: first heard by each character: {n:?}");
        }
    }
}
