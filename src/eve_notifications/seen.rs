//! Up to when the player has seen what each of their characters was told. Only
//! a time per character's ID is kept in a file: nothing of what was told.

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

use super::message::Message;
use crate::assets::load::{read, write};

/// The time of the last one seen, by the character's ID.
type Times = BTreeMap<u64, i64>;

#[derive(Default)]
pub struct Seen {
    until: BTreeMap<u64, Until>,
    /// They logged out: what's kept of them goes.
    gone: HashSet<u64>,
    /// Unless it isn't kept.
    writer: Option<Writer>,
}

/// Up to when one was seen.
struct Until {
    time: i64,
    /// The IDs of those of that very second that were seen: another may still
    /// come. None as long as EVE hasn't answered.
    ids: Option<HashSet<u64>>,
}

impl Until {
    fn is_seen(&self, message: &Message) -> bool {
        let ids = self.ids.as_ref();
        message.time < self.time
            || message.time == self.time
                && ids.is_none_or(|ids| message.ids().any(|id| ids.contains(&id)))
    }

    /// Whether that's news.
    fn see(&mut self, message: &Message) -> bool {
        if self.is_seen(message) {
            return false;
        }
        if message.time > self.time {
            (self.time, self.ids) = (message.time, None);
        }
        self.ids.get_or_insert_default().extend(message.ids());
        true
    }
}

impl Seen {
    pub fn read(file: PathBuf) -> Self {
        let times: Times = read(&file).unwrap_or_default();
        let until = |(id, time)| (id, Until { time, ids: None });
        Seen {
            until: times.into_iter().map(until).collect(),
            gone: HashSet::new(),
            writer: Some(Writer::start(file)),
        }
    }

    /// EVE answered for this character: `all` is what it told of, the newest
    /// first. The first time all of that counts as seen: nobody wants weeks of
    /// it as news.
    pub fn begin(&mut self, character: u64, all: &[impl Borrow<Message>], now: i64) {
        let all = all.iter().map(Borrow::borrow);
        let mut told = all.filter(|m| m.to.iter().any(|(id, _)| *id == character));
        let until = match self.until.get_mut(&character) {
            Some(until) if until.ids.is_some() => return,
            Some(until) => until,
            None => {
                let mut told = told.clone();
                let time = told.next().map_or(now, |m| m.time);
                self.gone.remove(&character);
                let until = Until { time, ids: None };
                self.until.insert(character, until);
                self.keep();
                self.until.get_mut(&character).expect("it was put there")
            }
        };
        let last = told.by_ref().skip_while(|m| m.time > until.time);
        let last = last.take_while(|m| m.time == until.time);
        until.ids = Some(last.flat_map(Message::ids).collect());
    }

    /// Whether the player hasn't seen it, as whoever it was told to.
    pub fn is_new(&self, message: &Message) -> bool {
        let is_seen = |id| self.until.get(id).is_none_or(|u| u.is_seen(message));
        !message.to.iter().any(|(id, _)| is_seen(id))
    }

    /// The player saw these, and so whatever is older. Whether that's news.
    pub fn see<'a>(&mut self, messages: impl IntoIterator<Item = &'a Message>) -> bool {
        let (mut changed, mut later) = (false, false);
        for message in messages {
            for (id, _) in &message.to {
                let until = self.until.entry(*id).or_insert(Until {
                    time: i64::MIN,
                    ids: None,
                });
                later |= until.time < message.time;
                changed |= until.see(message);
            }
        }
        if later {
            self.keep();
        }
        changed
    }

    /// Nothing is kept of those who aren't logged in any more.
    pub fn keep_only(&mut self, logged_in: &HashSet<u64>) {
        let gone = self.until.keys().filter(|id| !logged_in.contains(id));
        let gone: Vec<u64> = gone.copied().collect();
        if gone.is_empty() {
            return;
        }
        self.until.retain(|id, _| logged_in.contains(id));
        self.gone.extend(gone);
        self.keep();
    }

    fn keep(&self) {
        if let Some(writer) = &self.writer {
            let times = self.until.iter().map(|(id, until)| (*id, until.time));
            writer.write(times.collect(), self.gone.clone());
        }
    }
}

/// Writes them on a thread of its own, one after the other.
struct Writer {
    jobs: Option<Sender<(Times, HashSet<u64>)>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    fn start(file: PathBuf) -> Writer {
        let (jobs, todo) = channel();
        let thread = std::thread::spawn(move || {
            for (times, gone) in todo {
                if let Err(e) = keep(&file, times, &gone) {
                    eprintln!("Couldn't keep which notifications were seen: {e}");
                }
            }
        });
        Writer {
            jobs: Some(jobs),
            thread: Some(thread),
        }
    }

    fn write(&self, times: Times, gone: HashSet<u64>) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((times, gone));
        }
    }
}

impl Drop for Writer {
    /// What was asked for is still written.
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A window that runs by itself may have seen more meanwhile: the later time
/// stays.
fn keep(file: &Path, times: Times, gone: &HashSet<u64>) -> std::io::Result<()> {
    let mut all: Times = read(file).unwrap_or_default();
    all.retain(|id, _| !gone.contains(id));
    for (id, time) in times {
        let kept = all.entry(id).or_insert(time);
        *kept = time.max(*kept);
    }
    let (Some(dir), Some(name)) = (file.parent(), file.file_stem()) else {
        return Ok(());
    };
    write(dir, &name.to_string_lossy(), &all)
}

#[cfg(test)]
mod tests {
    use super::super::examples;
    use super::super::kinds::Group;
    use super::*;

    const NONE: [Message; 0] = [];

    /// One with an ID that's its time.
    fn told(time: i64, to: &[u64]) -> Message {
        let mut message = examples::of(Group::Wars, 1_797_711_600).unwrap();
        (message.id, message.time) = (time as u64, time);
        message.to = to.iter().map(|id| (*id, format!("Pilot {id}"))).collect();
        message
    }

    #[test]
    fn what_was_there_at_first_is_no_news_and_what_comes_is() {
        let mut seen = Seen::default();
        assert!(!seen.is_new(&told(50, &[1])), "nobody asked yet");
        seen.begin(1, &[told(100, &[1]), told(90, &[1])], 500);
        seen.begin(1, &[told(700, &[1])], 800);
        assert!(!seen.is_new(&told(100, &[1])));
        assert!(seen.is_new(&told(101, &[1])));
        assert!(seen.see([&told(105, &[1]), &told(103, &[1])]));
        assert!(!seen.is_new(&told(104, &[1])) && seen.is_new(&told(106, &[1])));
        assert!(!seen.see([&told(103, &[1])]));
    }

    #[test]
    fn who_was_told_as_well_has_seen_it_too() {
        let mut seen = Seen::default();
        seen.begin(1, &NONE, 100);
        seen.begin(2, &NONE, 200);
        assert!(!seen.is_new(&told(150, &[1, 2])));
        assert!(seen.is_new(&told(150, &[1])));
        seen.see([&told(300, &[1, 2])]);
        assert!(!seen.is_new(&told(250, &[1])) && !seen.is_new(&told(250, &[2])));
    }

    #[test]
    fn another_of_the_same_second_is_new() {
        let mut other = told(100, &[1]);
        other.id = 7;
        let dir = crate::test_dir::TestDir::new();
        let file = dir.join("state/seen.json");
        let mut seen = Seen::read(file.clone());
        seen.begin(1, &[told(100, &[1])], 500);
        assert!(!seen.is_new(&told(100, &[1])) && seen.is_new(&other));
        assert!(seen.see([&other]) && !seen.is_new(&other));
        assert!(!seen.see([&other]));
        drop(seen);
        // The IDs aren't kept: what's there in the first answer was seen.
        let mut seen = Seen::read(file);
        assert!(!seen.is_new(&other));
        seen.begin(1, &[other.clone(), told(90, &[1])], 500);
        assert!(!seen.is_new(&other) && seen.is_new(&told(100, &[1])));
    }

    #[test]
    fn only_ids_and_times_are_kept() {
        let dir = crate::test_dir::TestDir::new();
        let file = dir.join("state/seen.json");
        let kept = || std::fs::read_to_string(&file).unwrap();
        let mut seen = Seen::read(file.clone());
        seen.begin(1, &NONE, 100);
        seen.see([&told(300, &[1, 2])]);
        drop(seen);
        assert_eq!(kept(), r#"{"1":300,"2":300}"#);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Two at the same time: the later time stays.
        let (mut one, mut two) = (Seen::read(file.clone()), Seen::read(file.clone()));
        one.see([&told(500, &[1])]);
        drop(one);
        two.see([&told(400, &[1, 2])]);
        drop(two);
        assert_eq!(kept(), r#"{"1":500,"2":400}"#);
        // They logged out while Dopamisk didn't run.
        let mut again = Seen::read(file.clone());
        assert!(!again.is_new(&told(500, &[1])));
        again.keep_only(&HashSet::from([2]));
        drop(again);
        assert_eq!(kept(), r#"{"2":400}"#);
        // What isn't one is as none.
        std::fs::write(&file, "[").unwrap();
        assert!(Seen::read(file.clone()).until.is_empty());
    }
}
