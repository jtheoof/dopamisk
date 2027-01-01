//! Follows the intel channels on a thread of its own: reads the logs,
//! says what's new. Looking up pilots waits for the network, so a
//! message comes out up to a second or two after it's written.

use super::chat_log::{ChatLogs, EVE_SYSTEM};
use super::jumps::Jumps;
use super::kills::{Kill, Source, Watch};
use super::lookback::{self, OfWormhole};
use super::positions::{self, now, Clients, InGame};
use super::read::{self, Kind};
use super::scans::Scans;
use super::state::{Earlier, Flown, Known, Report, Said, Sense, State, CONTEXT_WITHIN};
use crate::clones::{self, Clones};
use crate::config::IntelSettings;
use crate::dscan_site::Link;
use crate::eve_api::Api;
use crate::eve_data;
use crate::eve_settings::layout::Layout;
use crate::local_scan::systems::SystemTracker;
use crate::waypoint;
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(500);
/// How often to look for EVE's logs where there were none.
const RETRY: Duration = Duration::from_secs(10);
/// How far back to read the channels to begin with, in seconds: further for
/// the wormholes alone.
pub const HISTORY: i64 = 3600;
/// And at most, for what's known of the systems: who each pilot is has to be
/// asked, so not for a day.
const MOST_HISTORY: i64 = 2 * HISTORY;
/// How long intel counts at most, in seconds: kills keep coming.
pub const MAX_EXPIRE: u32 = 24 * 3600;
/// How long after it happened zKillboard has a kill, more or less, in seconds.
const KILL_KNOWN_AFTER: i64 = 90;
/// How long the kills from before the start may take to come, in seconds. Until
/// then all is kept, and taken in again with each of them. Not later: zKillboard
/// has some only after hours, and what's kept by then is less than what's known.
const STARTING: i64 = 900;

/// What to follow.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    pub intel: IntelSettings,
    pub eve_settings_dir: Option<PathBuf>,
}

impl Settings {
    /// Whether `other` reads other logs, or other channels in them.
    pub fn reads_others(&self, other: &Settings) -> bool {
        self.intel.channels != other.intel.channels
            || self.eve_settings_dir != other.eve_settings_dir
    }
}

/// A message of an intel channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// Its own, which it keeps when a scan it links to is read.
    pub id: u64,
    pub report: Report,
    /// What it means, with what was asked before it.
    pub sense: Sense,
    /// The system it's about.
    pub system: Option<usize>,
}

impl Heard {
    pub fn new(report: Report, sense: Sense, system: Option<usize>) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Heard {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            report,
            sense,
            system,
        }
    }
}

/// A message heard before, now with what's in the scan it links to.
#[derive(Debug, Clone, PartialEq)]
pub struct Scanned {
    pub heard: Heard,
    /// The ships are there, as far as anyone said: nothing newer was.
    pub counts: bool,
}

/// What's new, all of it at once.
#[derive(Debug, Default, PartialEq)]
pub struct Update {
    /// The channels were changed: what was heard before is void.
    pub restart: bool,
    /// EVE's logs weren't found: nothing else is known.
    pub no_logs: bool,
    /// The oldest first.
    pub heard: Vec<Heard>,
    /// Those of before whose links to scans were read since.
    pub scanned: Vec<Scanned>,
    /// What was said of wormholes as far back as they're kept, the oldest
    /// first: once they're read, which may be long after the first of `heard`.
    pub wormholes: Vec<OfWormhole>,
    /// The wormholes that the player's characters went through, the oldest
    /// first. They come before what's said of them.
    pub jumped: Vec<OfWormhole>,
    /// Those zKillboard got, which `known` has too.
    pub kills: Vec<Kill>,
    /// When zKillboard is asked again, or None if it answers, if that
    /// changed: it hasn't answered for minutes, so kills are missing.
    pub kills_next_try: Option<Option<Instant>>,
    /// All of it, if it changed.
    pub known: Option<Known>,
    /// What newer reports replaced, if that changed.
    pub earlier: Option<Earlier>,
    /// What was last said of systems and pilots, if that changed.
    pub said: Option<Said>,
    /// The last ship each pilot was seen in, if that changed.
    pub flown: Option<Flown>,
    /// Where the characters are, if one moved, logged in or logged out.
    pub places: Option<Places>,
    /// The channels there are logs of, if there are others.
    pub channels: Option<Vec<String>>,
}

/// Where the characters are, by name: the index of the system.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    /// Those in the game now.
    pub in_game: Vec<(String, usize)>,
    /// All who were since the last downtime: who logged out is where they
    /// did.
    pub last: Vec<(String, usize)>,
}

/// How long a pilot's last ship is remembered, in seconds, if it's `set`
/// so: never shorter than intel counts, so that it's there as long as the
/// report it's from, unless it's not at all.
pub fn ships_secs(set: u32, expire_secs: u32) -> u32 {
    match set {
        0 => 0,
        set => set.max(expire_secs),
    }
}

/// How long a wormhole counts, in seconds, if it's `set` so: never shorter
/// than the rest of the intel.
pub fn wormhole_secs(set: u32, expire_secs: u32) -> u32 {
    set.max(expire_secs).clamp(1, MAX_EXPIRE)
}

/// Start following. `settings` may change at any time; the thread ends
/// once nobody receives.
pub fn start(settings: Arc<Mutex<Settings>>) -> UnboundedReceiver<Update> {
    let (updates, receiver) = unbounded();
    let spawned = std::thread::Builder::new()
        .name("intel".into())
        .spawn(move || run(&settings, &updates));
    if let Err(e) = spawned {
        eprintln!("Intel: couldn't start: {e}");
    }
    receiver
}

fn run(settings: &Mutex<Settings>, updates: &UnboundedSender<Update>) {
    let mut follower: Option<Follower> = None;
    while !updates.is_closed() {
        let wanted = settings.lock().map(|s| s.clone()).unwrap_or_default();
        let same = |f: &Follower| !f.settings.reads_others(&wanted);
        let restart = !follower.as_ref().is_some_and(same);
        if restart {
            match Layout::discover(wanted.eve_settings_dir.as_deref()) {
                Ok(layout) => {
                    let logs = SystemTracker::chatlogs_dir(&layout.logs);
                    follower = Some(Follower::after(follower.take(), logs, wanted.clone()));
                }
                Err(_) => {
                    let update = Update {
                        no_logs: true,
                        ..Default::default()
                    };
                    if updates.unbounded_send(update).is_err() {
                        return;
                    }
                    std::thread::sleep(RETRY);
                    continue;
                }
            }
        }
        if let Some(follower) = &mut follower {
            follower.settings.intel.expire_secs = wanted.intel.expire_secs;
            follower.settings.intel.ships_secs = wanted.intel.ships_secs;
            follower.settings.intel.wormhole_secs = wanted.intel.wormhole_secs;
            let ask = |names: &[String]| Api::shared().pilots(names);
            let kills = follower.kills(wanted.intel.kills);
            let mut update = follower.poll(now(), &kills, ask);
            update.places = follower.moved(Instant::now(), waypoint::seen_clients);
            update.wormholes = follower.look_back(now(), ask);
            update.jumped = follower.jumped(now(), || clones::Disk::shared().kept());
            update.restart = restart;
            update.kills = kills;
            update.kills_next_try = follower.next_try();
            if update != Update::default() && updates.unbounded_send(update).is_err() {
                return;
            }
        }
        std::thread::sleep(POLL);
    }
}

struct Follower {
    settings: Settings,
    logs: ChatLogs,
    dir: PathBuf,
    /// How far back the wormholes were read, in seconds.
    looked_back: u32,
    /// They're being read. Dropped with the follower: they'd be of the
    /// channels there were.
    looking: Option<Receiver<Vec<OfWormhole>>>,
    /// When it began, Unix time.
    started: Option<i64>,
    tracker: SystemTracker,
    /// None until the sessions that are over were read.
    jumps: Option<Jumps>,
    /// The kills, if they count as intel.
    watch: Option<Watch>,
    kills_from: Source,
    /// As given last: when it's asked for them again, as it doesn't answer.
    next_try: Option<Instant>,
    state: State,
    /// The last reports, for what comes after them.
    reports: Vec<Report>,
    /// The kills of the same time.
    kills: Vec<Kill>,
    scans: Scans,
    /// Those with a link to a scan that wasn't read yet.
    linking: Vec<Heard>,
    /// As given last.
    known: Known,
    earlier: Earlier,
    said: Said,
    flown: Flown,
    places: Option<Places>,
    in_game: InGame,
    channels: Vec<String>,
}

impl Follower {
    /// In place of `before`, for other channels. What was read of the scans
    /// stays so, and zKillboard is still left alone if it asked for that, be it
    /// before Dopamisk started.
    fn after(before: Option<Follower>, logs: PathBuf, settings: Settings) -> Self {
        let (scans, kills_from) = match before {
            Some(before) => (before.scans, before.kills_from),
            None => (Scans::default(), Source::kept()),
        };
        Follower {
            kills_from,
            ..Follower::new(logs, settings, scans)
        }
    }

    fn new(logs: PathBuf, settings: Settings, scans: Scans) -> Self {
        Follower {
            settings,
            logs: ChatLogs::new(logs.clone()),
            dir: logs.clone(),
            looked_back: 0,
            looking: None,
            started: None,
            tracker: SystemTracker::new(logs),
            jumps: None,
            watch: None,
            kills_from: Source::default(),
            next_try: None,
            state: State::default(),
            reports: Vec::new(),
            kills: Vec::new(),
            scans,
            linking: Vec::new(),
            known: Known::new(),
            earlier: Earlier::new(),
            said: Said::default(),
            flown: Flown::new(),
            places: None,
            in_game: InGame::default(),
            channels: Vec::new(),
        }
    }

    /// The new kills, if they're wanted. Without intel channels nobody
    /// asked for intel, so nothing is asked of zKillboard.
    fn kills(&mut self, wanted: bool) -> Vec<Kill> {
        if !wanted || self.settings.intel.channels.is_empty() {
            self.watch = None;
            return Vec::new();
        }
        let past = i64::from(self.expire_secs());
        let from = &self.kills_from;
        let watch = (self.watch).get_or_insert_with(|| Watch::start(past, from.clone()));
        watch.new_kills()
    }

    /// When zKillboard is asked again, if that changed.
    fn next_try(&mut self) -> Option<Option<Instant>> {
        let next = self.watch.as_ref().and_then(Watch::next_try);
        let changed = next != self.next_try;
        self.next_try = next;
        changed.then_some(next)
    }

    /// What was said of wormholes for as long as they're kept: to begin with,
    /// and when that becomes longer. On a thread of its own, as it may have to
    /// wait for who the pilots are, and nothing new may wait for that.
    fn look_back(
        &mut self,
        now: i64,
        ask: impl Fn(&[String]) -> read::Names + Send + 'static,
    ) -> Vec<OfWormhole> {
        let secs = wormhole_secs(self.settings.intel.wormhole_secs, self.expire_secs());
        if secs > self.looked_back {
            self.looked_back = secs;
            // What's newer was just read.
            if i64::from(secs) > HISTORY {
                self.start_looking(now - i64::from(secs), now, ask);
            }
        }
        let told = self.looking.as_ref().and_then(|told| told.try_recv().ok());
        if told.is_some() {
            self.looking = None;
        }
        told.unwrap_or_default()
    }

    fn start_looking(
        &mut self,
        since: i64,
        now: i64,
        ask: impl Fn(&[String]) -> read::Names + Send + 'static,
    ) {
        let (dir, intel) = (self.dir.clone(), self.settings.intel.clone());
        let (sender, told) = channel();
        let spawned = std::thread::Builder::new()
            .name("wormholes".into())
            .spawn(move || {
                let _ = sender.send(lookback::wormholes(&dir, &intel, since, now, ask));
            });
        match spawned {
            Ok(_) => self.looking = Some(told),
            Err(e) => eprintln!("Intel: couldn't read back: {e}"),
        }
    }

    /// The wormholes the characters went through, by what `poll` just read of
    /// Local's logs: to begin with, for as long as wormholes are kept.
    fn jumped(&mut self, now: i64, clones: impl Fn() -> Vec<Clones>) -> Vec<OfWormhole> {
        let since = now - i64::from(MAX_EXPIRE);
        let mut moves = self.tracker.moves().to_vec();
        let first = self.jumps.is_none();
        if first {
            moves.extend(self.tracker.earlier_moves(since));
        }
        let jumps = self.jumps.get_or_insert_default();
        if moves.is_empty() {
            return Vec::new();
        }
        let clones = clones();
        let home = |character: &str| {
            let theirs = clones.iter().find(|c| c.name == character)?;
            Some(theirs.place(theirs.home?)?.1)
        };
        jumps.wormholes(moves, since, now, first, home)
    }

    /// Where the characters are, by what `poll` just read of Local's logs, if
    /// that changed. `clients`: those open, if they can be seen.
    fn moved(&mut self, at: Instant, clients: impl FnOnce() -> Option<Clients>) -> Option<Places> {
        let universe = eve_data::universe();
        let last: Vec<(String, usize)> = positions::since_downtime(&self.tracker)
            .into_iter()
            .filter_map(|(name, system)| Some((name, universe.find(&system)?)))
            .collect();
        if !last.is_empty() {
            self.in_game.look(at, clients);
        }
        let there = last.iter().filter(|(name, _)| self.in_game.has(name, at));
        let places = Places {
            in_game: there.cloned().collect(),
            last,
        };
        if self.places.as_ref() == Some(&places) {
            return None;
        }
        self.places = Some(places.clone());
        Some(places)
    }

    fn expire_secs(&self) -> u32 {
        self.settings.intel.expire_secs.clamp(1, MAX_EXPIRE)
    }

    /// How far back what's known of the systems comes from, in seconds: what
    /// a report means may depend on what was known when it was written.
    fn history(&self) -> i64 {
        let expire = i64::from(self.expire_secs());
        let ships = ships_secs(self.settings.intel.ships_secs, self.expire_secs());
        let shown = HISTORY.max(expire).max(ships.into());
        (shown + expire).min(MOST_HISTORY)
    }

    fn is_starting(&self, now: i64) -> bool {
        self.started.is_none_or(|started| now - started < STARTING)
    }

    /// From when on the reports and kills are kept.
    fn kept_since(&self, now: i64) -> i64 {
        let started = self.started.filter(|_| self.is_starting(now));
        started.unwrap_or(now) - self.history()
    }

    /// Take in a report, as if it had just been written.
    fn report(&mut self, report: &Report, before: usize) -> (Sense, Option<usize>) {
        let before = &self.reports[..before];
        // The state looks no further back.
        let near = before.partition_point(|r| r.time <= report.time - CONTEXT_WITHIN);
        (self.state).forget(report.time - i64::from(self.expire_secs()));
        self.state.report(report, &before[near..])
    }

    /// Take in new kills. Those from before it began come one by one, the
    /// last first: then all is taken in again, each when it was known.
    fn take_kills(&mut self, kills: &[Kill], now: i64) {
        let started = self.started.unwrap_or(now);
        let (since, starting) = (self.kept_since(now), self.is_starting(now));
        self.kills.retain(|k| starting || k.time >= since);
        let new = |k: &&Kill| !self.kills.iter().any(|known| known.id == k.id);
        let new: Vec<Kill> = kills.iter().filter(new).cloned().collect();
        let before = |k: &Kill| k.time >= since && k.time + KILL_KNOWN_AFTER < started;
        let past = starting && new.iter().any(before);
        self.kills.extend(new.iter().cloned());
        if !past {
            new.iter().for_each(|kill| self.state.kill(kill));
            return;
        }
        self.kills.sort_by_key(|k| (k.time, k.id));
        self.state = State::default();
        let ships = ships_secs(self.settings.intel.ships_secs, self.expire_secs());
        self.state.remember_ships_for(ships.into());
        let kills = std::mem::take(&mut self.kills);
        let mut left = kills.iter().peekable();
        for i in 0..=self.reports.len() {
            let report = self.reports.get(i).cloned();
            let until = report.as_ref().map_or(i64::MAX, |r| r.time);
            while let Some(kill) = left.next_if(|k| k.time + KILL_KNOWN_AFTER < until) {
                let known = kill.time + KILL_KNOWN_AFTER;
                (self.state).forget(known - i64::from(self.expire_secs()));
                self.state.kill(kill);
            }
            if let Some(report) = report {
                self.report(&report, i);
            }
        }
        self.kills = kills;
    }

    fn poll(&mut self, now: i64, kills: &[Kill], ask: impl Fn(&[String]) -> read::Names) -> Update {
        let mut update = Update::default();
        let ships = ships_secs(self.settings.intel.ships_secs, self.expire_secs());
        self.state.remember_ships_for(ships.into());
        let intel = self.settings.intel.clone();
        self.started.get_or_insert(now);
        let mut messages = self.logs.poll(self.kept_since(now), now);
        messages.retain(|m| {
            m.author != EVE_SYSTEM && intel.channels.iter().any(|c| c.name == m.channel)
        });
        if !messages.is_empty() {
            let mut names: Vec<String> = (messages.iter())
                .flat_map(|m| read::possible_names(&m.text))
                .collect();
            names.sort();
            names.dedup();
            let names = ask(&names);
            for m in messages {
                let mut tokens = read::read(&m.text, &intel.regions_of(&m.channel), &names);
                for token in &mut tokens {
                    if let Some(Kind::DScan { link, scan }) = &mut token.kind {
                        *scan = self.scans.get(link, &m.author, now);
                    }
                }
                let report = Report::new(m.time, m.channel, m.author, tokens);
                let (sense, system) = self.report(&report, self.reports.len());
                self.reports.push(report.clone());
                if report.time < now - HISTORY {
                    // Only for what's known.
                    continue;
                }
                let heard = Heard::new(report, sense, system);
                if links(&heard.report).any(|(_, read)| !read) {
                    self.linking.push(heard.clone());
                }
                update.heard.push(heard);
            }
            let since = self.kept_since(now);
            let old = self.reports.partition_point(|r| r.time < since);
            self.reports.drain(..old);
        }
        update.scanned = self.read_scans(now);
        self.take_kills(kills, now);
        self.state.forget(now - i64::from(self.expire_secs()));
        if *self.state.known() != self.known {
            self.known = self.state.known().clone();
            update.known = Some(self.known.clone());
        }
        if *self.state.earlier() != self.earlier {
            self.earlier = self.state.earlier().clone();
            update.earlier = Some(self.earlier.clone());
        }
        if *self.state.said() != self.said {
            self.said = self.state.said().clone();
            update.said = Some(self.said.clone());
        }
        if *self.state.flown() != self.flown {
            self.flown = self.state.flown().clone();
            update.flown = Some(self.flown.clone());
        }
        self.tracker.poll();
        let channels = self.logs.channels();
        if channels != self.channels {
            self.channels = channels;
            update.channels = Some(self.channels.clone());
        }
        update
    }
}

impl Follower {
    /// Put what's in the scans read since in the messages that link to them.
    fn read_scans(&mut self, now: i64) -> Vec<Scanned> {
        let read = self.scans.poll(now);
        self.linking.retain(|h| h.report.time >= now - HISTORY);
        let mut scanned = Vec::new();
        for heard in &mut self.linking {
            let report = &mut heard.report;
            let mut tokens = report.tokens.clone();
            for token in &mut tokens {
                if let Some(Kind::DScan { link, scan }) = &mut token.kind {
                    let found = read.iter().find(|(l, _)| l == link);
                    *scan = scan.take().or_else(|| Some(found?.1.clone()));
                }
            }
            if tokens == report.tokens {
                continue;
            }
            let Some(at) = self.reports.iter().position(|r| r.is_same(report)) else {
                continue;
            };
            let Report {
                time,
                channel,
                author,
                ..
            } = report.clone();
            *report = Report::new(time, channel, author, tokens);
            self.reports[at] = report.clone();
            let (sense, system, counts) = self.state.scanned(&self.reports, at, heard.system);
            (heard.sense, heard.system) = (sense, system);
            scanned.push(Scanned {
                heard: heard.clone(),
                counts,
            });
        }
        (self.linking).retain(|h| links(&h.report).any(|(_, read)| !read));
        scanned
    }
}

/// The scans a message links to, and whether they were read.
fn links(report: &Report) -> impl Iterator<Item = (&Link, bool)> {
    report.tokens.iter().filter_map(|t| match &t.kind {
        Some(Kind::DScan { link, scan }) => Some((link, scan.is_some())),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IntelChannel;
    use crate::intel::state::Found;

    fn log(dir: &std::path::Path, channel: &str, character: u64, lines: &str) {
        let text = format!(
            "\u{feff}\n  Channel Name:    {channel}\n  Listener:        Main{character}\n{lines}"
        );
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let name = format!("{channel}_20261218_100000_{character}.txt");
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    #[test]
    fn ships_are_remembered_as_long_as_intel_counts_at_least() {
        let intel = IntelSettings::default();
        assert_eq!(ships_secs(intel.ships_secs, intel.expire_secs), 3600);
        assert_eq!(ships_secs(0, 300), 0, "off");
        assert_eq!(ships_secs(900, 7200), 7200);
        assert_eq!(ships_secs(7200, 900), 7200);
    }

    #[test]
    fn says_what_is_new() {
        let dir = crate::test_dir::TestDir::new();
        let lines = "[ 2026.12.18 10:00:00 ] EVE System > Channel MOTD: HED-GP clr\n\
                     [ 2026.12.18 10:00:01 ] Scout > 36N  +3\n";
        log(&dir, "some intel", 1, lines);
        log(&dir, "some intel", 2, lines);
        log(
            &dir,
            "Corp",
            1,
            "[ 2026.12.18 10:00:02 ] Scout > HED-GP  +5\n",
        );
        let channel = IntelChannel {
            name: "some intel".into(),
            region: Some("Catch".into()),
        };
        let mut intel = IntelSettings::default();
        intel.channels = vec![channel];
        let settings = Settings {
            intel,
            eve_settings_dir: None,
        };
        let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
        // 2026-12-18 10:01:00 UTC
        let now = 1_797_588_060;
        let nobody = |_: &[String]| read::Names::new();
        let update = follower.poll(now, &[], nobody);
        let system = eve_data::universe().find("36N-HZ").unwrap();
        assert_eq!(update.heard.len(), 1, "once, not the topic nor the corp");
        assert_eq!(update.heard[0].system, Some(system));
        let known = update.known.unwrap();
        assert_eq!(known.keys().copied().collect::<Vec<_>>(), [system]);
        assert_eq!(update.channels.unwrap(), ["Corp", "some intel"]);

        assert_eq!(follower.poll(now + 1, &[], nobody), Update::default());
        let update = follower.poll(now + 600, &[], nobody);
        assert_eq!(update.known, Some(Known::new()), "expired");
        assert!(update.heard.is_empty());
    }

    #[test]
    fn jumps_are_read_back_from_each_login() {
        let dir = crate::test_dir::TestDir::new();
        let local = |started: &str, lines: &[(&str, &str)]| {
            let mut text =
                "\r\n  Channel Name:    Local\r\n  Listener:        Ana Prime\r\n".into();
            for (time, system) in lines {
                text = format!(
                    "{text}\u{feff}[ 2026.12.18 {time} ] EVE System > Channel changed to Local : \
                     {system}\r\n"
                );
            }
            let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            std::fs::write(dir.join(format!("Local_20261218_{started}_1.txt")), bytes).unwrap();
        };
        let mut last = vec![("08:00:00", "J105934"), ("08:30:00", "J105443")];
        local("060000", &[("06:00:00", "HED-GP"), ("07:00:00", "J105443")]);
        // Logged out in wormhole space or not: they woke up here.
        local("075000", &[("07:50:00", "SV5-8N")]);
        local("080000", &last);
        let settings = Settings::default();
        let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
        // 2026-12-18 10:01:00 UTC
        let now = 1_797_588_060;
        let mut jumped = |now| {
            follower.poll(now, &[], |_: &[String]| read::Names::new());
            let told = follower.jumped(now, Vec::new);
            let name = |s: usize| eve_data::universe().systems[s].name.clone();
            let told = told.into_iter().map(|w| (name(w.system), w.said.time));
            told.collect::<Vec<_>>()
        };
        assert_eq!(jumped(now), [("HED-GP".to_string(), now - 3 * 3600 - 60)]);
        assert_eq!(jumped(now + 1), []);
        last.push(("10:01:30", "HED-GP"));
        local("080000", &last);
        assert_eq!(jumped(now + 60), [("HED-GP".to_string(), now + 30)]);
    }

    #[test]
    fn whoever_logs_in_again_is_where_the_new_log_says() {
        let dir = crate::test_dir::TestDir::new();
        // Later than any downtime there was.
        let local = |day: u32, system: &str| {
            let text = format!(
                "\r\n  Channel Name:    Local\r\n  Listener:        Ana Prime\r\n\u{feff}[ \
                 2099.01.0{day} 12:00:00 ] EVE System > Channel changed to Local : {system}\r\n"
            );
            let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            std::fs::write(dir.join(format!("Local_2099010{day}_120000_1.txt")), bytes).unwrap();
        };
        let settings = Settings::default();
        let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
        let start = Instant::now();
        let mut look = |secs, open: bool| {
            follower.poll(now(), &[], |_: &[String]| read::Names::new());
            let characters = open.then(|| "Ana Prime".to_string()).into_iter().collect();
            let clients = Clients {
                characters,
                hidden: false,
            };
            let places = follower.moved(start + Duration::from_secs(secs), || Some(clients))?;
            let names = |all: Vec<(String, usize)>| -> Vec<&str> {
                let name = |(_, s): (String, usize)| &*eve_data::universe().systems[s].name;
                all.into_iter().map(name).collect()
            };
            Some((names(places.in_game), names(places.last)))
        };
        assert_eq!(
            look(0, false),
            Some((vec![], vec![])),
            "nobody, to begin with"
        );
        local(1, "Jita");
        assert_eq!(look(2, true), Some((vec!["Jita"], vec!["Jita"])));
        assert_eq!(look(4, false), None);
        assert_eq!(look(8, false), Some((vec![], vec!["Jita"])));
        assert_eq!(look(10, false), None);
        local(2, "HED-GP");
        assert_eq!(look(12, true), Some((vec!["HED-GP"], vec!["HED-GP"])));
    }

    #[test]
    fn only_wormholes_are_read_further_back() {
        let dir = crate::test_dir::TestDir::new();
        let lines = "[ 2026.12.18 02:00:00 ] Scout > HED-GP wh\n\
                     [ 2026.12.18 02:01:00 ] Scout > SV5-8N  +3\n\
                     [ 2026.12.18 05:00:00 ] Scout > GE-8JV wh\n";
        log(&dir, "some intel", 1, lines);
        let mut intel = IntelSettings::default();
        intel.wormhole_secs = 6 * 3600;
        intel.channels = vec![IntelChannel {
            name: "some intel".into(),
            region: None,
        }];
        let settings = Settings {
            intel,
            eve_settings_dir: None,
        };
        let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
        // 2026-12-18 10:01:00 UTC
        let now = 1_797_588_060;
        let nobody = |_: &[String]| read::Names::new();
        let update = follower.poll(now, &[], nobody);
        assert!(update.heard.is_empty() && update.known.is_none());
        let systems = |told: Vec<OfWormhole>| -> Vec<String> {
            let name = |s: usize| eve_data::universe().systems[s].name.clone();
            told.into_iter().map(|w| name(w.system)).collect()
        };
        assert_eq!(systems(looked_back(&mut follower, now, nobody)), ["GE-8JV"]);
        assert!(looked_back(&mut follower, now, nobody).is_empty(), "once");
        // Kept for longer now, then for less.
        follower.settings.intel.wormhole_secs = 24 * 3600;
        let all = systems(looked_back(&mut follower, now, nobody));
        assert_eq!(all, ["HED-GP", "GE-8JV"]);
        follower.settings.intel.wormhole_secs = 4 * 3600;
        assert!(looked_back(&mut follower, now, nobody).is_empty());
        assert_eq!(follower.poll(now + 1, &[], nobody), Update::default());
    }

    #[test]
    fn nothing_new_waits_for_what_is_read_back() {
        let dir = crate::test_dir::TestDir::new();
        let before = "[ 2026.12.18 02:00:00 ] Scout > HED-GP  Mira Testpilot  wh\n";
        log(&dir, "some intel", 1, before);
        let mut intel = IntelSettings::default();
        intel.channels = vec![IntelChannel {
            name: "some intel".into(),
            region: None,
        }];
        let settings = Settings {
            intel,
            eve_settings_dir: None,
        };
        let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
        // 2026-12-18 10:01:00 UTC
        let now = 1_797_588_060;
        let nobody = |_: &[String]| read::Names::new();
        follower.poll(now, &[], nobody);
        // EVE's servers don't answer until they're let.
        let (answer, answers) = channel::<()>();
        let (asked, is_asked) = channel::<()>();
        let slow = move |_: &[String]| {
            let _ = asked.send(());
            let _ = answers.recv();
            read::Names::new()
        };
        assert!(follower.look_back(now, slow).is_empty());
        is_asked.recv_timeout(Duration::from_secs(10)).unwrap();
        let new = "[ 2026.12.18 10:01:01 ] Scout > SV5-8N  +3\n";
        log(&dir, "some intel", 1, &format!("{before}{new}"));
        let update = follower.poll(now + 2, &[], nobody);
        assert_eq!(update.heard.len(), 1, "meanwhile");
        assert!(follower.look_back(now + 2, nobody).is_empty());
        answer.send(()).unwrap();
        assert_eq!(looked_back(&mut follower, now + 3, nobody).len(), 1);
    }

    /// With another system on the same computer it may be hours off.
    #[test]
    fn a_clock_that_is_behind_costs_no_intel() {
        use crate::alerts::engine::Engine;
        use crate::alerts::rules::{AlertSettings, BuiltIn, Intel, Near, Reported, Rule, When};
        use crate::intel::wormholes::Wormholes;

        // 2026-12-18 10:00:00 UTC, as EVE has it.
        const EVE: i64 = 1_797_588_000;
        let hed = eve_data::universe().find("HED-GP").unwrap();
        for behind in [600, 5 * 3600] {
            let dir = crate::test_dir::TestDir::new();
            let mut lines = "[ 2026.12.18 09:58:00 ] Scout > HED-GP  +2\n\
                             [ 2026.12.18 09:58:01 ] Scout > SV5-8N wh\n\
                             [ 2026.12.18 09:58:02 ] Scout > SV5-8N wh closed\n\
                             [ 2026.12.18 09:58:03 ] Scout > GE-8JV wh closed\n\
                             [ 2026.12.18 09:58:04 ] Scout > GE-8JV wh\n\
                             [ 2099.01.01 00:00:00 ] Scout > HED-GP  +9\n"
                .to_string();
            log(&dir, "some intel", 1, &lines);
            let mut intel = IntelSettings::default();
            intel.channels = vec![IntelChannel {
                name: "some intel".into(),
                region: None,
            }];
            let settings = Settings {
                intel,
                eve_settings_dir: None,
            };
            let mut follower = Follower::new(dir.to_path_buf(), settings, Scans::default());
            let start = EVE - behind;
            let mut engine = Engine::new(start);
            let mut rule = Rule::new(
                When::Intel(Intel {
                    of: vec![Reported::Pilots],
                    near: Near::System("HED-GP".into()),
                    from: 0,
                    to: 0,
                    ..Default::default()
                }),
                BuiltIn::Chime,
            );
            rule.repeat_secs = 0;
            engine.set_rules(&AlertSettings {
                rules: vec![rule],
                ..Default::default()
            });
            let nobody = |_: &[String]| read::Names::new();
            let mut holes = Wormholes::default();
            // As `panel::intel` has it: how many came, and how many alerts.
            let mut poll = |follower: &mut Follower, now: i64| {
                let update = follower.poll(now, &[], nobody);
                let mut alerts = 0;
                for heard in &update.heard {
                    assert!(heard.report.time <= now, "in the future");
                    alerts += usize::from(engine.heard(heard, now).is_some());
                    if let Some((system, says)) = heard.sense.wormhole_in(heard.system) {
                        let by = crate::intel::source::Source::channel("some intel");
                        let said = crate::intel::source::Mention::new(by, heard.report.time);
                        holes.said(system, says, &said);
                    }
                }
                for told in looked_back(follower, now, nobody) {
                    holes.said(told.system, told.says, &told.said);
                }
                let name = |s: usize| eve_data::universe().systems[s].name.as_str();
                let mut open: Vec<&str> = holes.open(0).map(|(s, _)| name(s)).collect();
                open.sort_unstable();
                (update.heard.len(), alerts, open.join(" "))
            };
            // It was said before the start: there, but no news.
            assert_eq!(poll(&mut follower, start), (5, 0, "GE-8JV".into()));
            assert!(follower.known.contains_key(&hed), "{behind}");
            lines += "[ 2026.12.18 10:00:10 ] Scout > HED-GP  +3\n\
                      [ 2026.12.18 10:00:10 ] Scout > HED-GP wh\n";
            log(&dir, "some intel", 1, &lines);
            assert_eq!(
                poll(&mut follower, start + 10),
                (2, 1, "GE-8JV HED-GP".into())
            );
            lines += "[ 2026.12.18 10:00:20 ] Scout > HED-GP wh closed\n";
            log(&dir, "some intel", 1, &lines);
            assert_eq!(poll(&mut follower, start + 20), (1, 0, "GE-8JV".into()));
        }
    }

    /// What's read back, once it's there.
    fn looked_back(
        follower: &mut Follower,
        now: i64,
        ask: fn(&[String]) -> read::Names,
    ) -> Vec<OfWormhole> {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let told = follower.look_back(now, ask);
            if follower.looking.is_none() {
                return told;
            }
            assert!(std::time::Instant::now() < end, "never read");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_scan_comes_after_the_message_that_links_to_it() {
        let dir = crate::test_dir::TestDir::new();
        let link = "https://dscan.info/v/0123456789ab";
        let lines = format!(
            "[ 2026.12.18 10:00:00 ] Scout > HED-GP  {link}\n\
             [ 2026.12.18 10:00:05 ] Scout > V-3YG7  {link}\n\
             [ 2026.12.18 10:00:06 ] Scout > V-3YG7  clr\n"
        );
        log(&dir, "some intel", 1, &lines);
        let mut intel = IntelSettings::default();
        intel.channels = vec![IntelChannel {
            name: "some intel".into(),
            region: None,
        }];
        let settings = Settings {
            intel,
            eve_settings_dir: None,
        };
        let sabre = eve_data::types().ship("Sabre").unwrap().id;
        let scans = Scans::reading(|_| {
            let sabre = eve_data::types().ship("Sabre").unwrap().id;
            Ok(crate::dscan_site::Scan {
                ships: vec![(sabre, 3)],
                others: 0,
            })
        });
        let mut follower = Follower::new(dir.to_path_buf(), settings, scans);
        let now = 1_797_588_060;
        let nobody = |_: &[String]| read::Names::new();
        let update = follower.poll(now, &[], nobody);
        // At once, whatever the website does.
        assert_eq!((update.heard.len(), update.scanned.len()), (3, 0));
        let ids: Vec<u64> = update.heard.iter().map(|h| h.id).collect();
        assert!(update.known.is_none_or(|known| known.is_empty()));
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let update = loop {
            let update = follower.poll(now, &[], nobody);
            if !update.scanned.is_empty() || std::time::Instant::now() > end {
                break update;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let ships = Found::Ship {
            ship: sabre,
            count: 3,
        };
        let [first, second] = &update.scanned[..] else {
            panic!("{:?}", update.scanned)
        };
        assert!(first.counts && !second.counts, "one is clear since");
        assert!(first.heard.report.is_same(&follower.reports[0]));
        assert_eq!(first.heard.sense.found, std::slice::from_ref(&ships));
        assert_eq!(second.heard.sense.found, std::slice::from_ref(&ships));
        assert_eq!(first.heard.id, ids[0]);
        let known = update.known.unwrap();
        let hed = eve_data::universe().find("HED-GP").unwrap();
        assert_eq!(known.keys().copied().collect::<Vec<_>>(), [hed]);
        assert_eq!(known[&hed][0].found, ships);
        assert!(follower.linking.is_empty());
        assert_eq!(follower.poll(now, &[], nobody), Update::default());
    }

    #[test]
    fn zkillboard_is_left_alone_whoever_begins_again() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let mut settings = Settings::default();
        let channel = |name: &str| IntelChannel {
            name: name.into(),
            region: None,
        };
        settings.intel.channels = vec![channel("north")];
        let dir = std::env::temp_dir().join("dopamisk-no-such-logs");
        let mut follower = Follower::new(dir.clone(), settings.clone(), Scans::default());
        follower.kills_from = Source::at(&url);
        follower.kills(true);
        // It's asked at once, and refuses.
        let mut asked = BufReader::new(server.accept().unwrap().0);
        let _ = std::io::Read::by_ref(&mut asked)
            .lines()
            .map_while(Result::ok)
            .find(|l| l.is_empty());
        // Closed, or it would be asked again without a new connection.
        let refusal = "HTTP/1.1 429 No\r\nRetry-After: 900\r\nConnection: close\r\n\r\n";
        asked.get_mut().write_all(refusal.as_bytes()).unwrap();
        drop(asked);
        while follower.kills_from.quiet_until().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // The same without the kills for a while, and with other channels.
        server.set_nonblocking(true).unwrap();
        let is_asked = || {
            std::thread::sleep(Duration::from_millis(300));
            server.accept().is_ok()
        };
        follower.kills(false);
        follower.kills(true);
        assert!(!is_asked(), "turned off and on");
        settings.intel.channels.push(channel("south"));
        let mut follower = Follower::after(Some(follower), dir, settings);
        follower.kills(true);
        assert!(!is_asked(), "another channel");
    }

    #[test]
    fn that_zkillboard_does_not_answer_is_still_known_after_beginning_again() {
        let mut settings = Settings::default();
        let channel = |name: &str| IntelChannel {
            name: name.into(),
            region: None,
        };
        settings.intel.channels = vec![channel("north")];
        let dir = std::env::temp_dir().join("dopamisk-no-such-logs");
        let mut follower = Follower::new(dir.clone(), settings.clone(), Scans::default());
        let now = Instant::now();
        let until = now + Duration::from_secs(900);
        follower.kills_from = Source::silent(now - Duration::from_secs(200), until);
        follower.kills(true);
        assert_eq!(follower.next_try(), Some(Some(until)));
        assert_eq!(follower.next_try(), None, "told once");
        follower.kills(false);
        assert_eq!(follower.next_try(), Some(None), "nobody misses them");
        follower.kills(true);
        assert_eq!(follower.next_try(), Some(Some(until)));
        settings.intel.channels.push(channel("south"));
        let mut follower = Follower::after(Some(follower), dir, settings);
        follower.kills(true);
        assert_eq!(follower.next_try(), Some(Some(until)));
    }

    /// A made-up evening: what's said, by whom, and kills. One follower was
    /// there all along; the other is started at its end, and has to know the
    /// same.
    mod after_a_start {
        use super::*;
        use crate::eve_api::{Activity, Pilot};
        use crate::intel::chat_log::parse_time;
        use crate::intel::kills;
        use crate::intel::wormholes::Wormholes;
        use std::io::Write;

        const SYSTEMS: [&str; 4] = ["HED-GP", "SV5-8N", "GE-8JV", "36N-HZ"];
        const PILOTS: [&str; 4] = ["Ana Prime", "Rook Mockup", "Zia Notreal", "Odo Example"];
        /// zKillboard has a kill so long after it happened, in seconds.
        const LATE: i64 = KILL_KNOWN_AFTER;

        enum Event {
            /// In a channel, by its number.
            Said(usize, String),
            Kill(Kill),
        }

        /// The same numbers every time.
        struct Dice(u64);

        impl Dice {
            fn roll(&mut self, sides: usize) -> usize {
                self.0 = self
                    .0
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (self.0 >> 33) as usize % sides
            }
        }

        fn who(name: &str) -> u64 {
            1 + PILOTS.iter().position(|p| *p == name).unwrap() as u64
        }

        fn names(asked: &[String]) -> read::Names {
            let known = asked.iter().filter(|n| PILOTS.contains(&n.as_str()));
            let pilot = |name: &String| Pilot {
                id: who(name),
                name: name.clone(),
                activity: Activity::Active,
            };
            known.map(|n| (n.clone(), Some(pilot(n)))).collect()
        }

        fn made_up(seed: u64, from: i64, to: i64) -> Vec<(i64, Event)> {
            let mut dice = Dice(seed * 7919 + 1);
            let mut events = Vec::new();
            let mut time = from;
            let ship = |name| eve_data::types().ship(name).unwrap().id;
            let ships = [ship("Sabre"), ship("Loki")];
            loop {
                time += 5 + dice.roll(170) as i64;
                if time >= to {
                    break;
                }
                let system = SYSTEMS[dice.roll(4)];
                let (first, second) = (PILOTS[dice.roll(4)], PILOTS[dice.roll(4)]);
                if dice.roll(5) == 0 {
                    let pilot = |name: &str, ship| kills::Pilot {
                        id: who(name),
                        name: name.into(),
                        corporation: None,
                        alliance: None,
                        ship: Some(ship),
                    };
                    let (lost, flown) = (ships[dice.roll(2)], ships[dice.roll(2)]);
                    let attackers = (first != second).then(|| pilot(second, flown));
                    let kill = Kill {
                        id: events.len() as u64 + 1,
                        time: time - LATE,
                        system: eve_data::universe().find(system).unwrap(),
                        lost,
                        victim: Some(pilot(first, lost)),
                        ships: attackers.iter().map(|_| (flown, 1)).collect(),
                        attackers: attackers.into_iter().collect(),
                    };
                    events.push((time, Event::Kill(kill)));
                    continue;
                }
                let said = match dice.roll(14) {
                    0 | 1 => format!("{system}  {first}"),
                    2 => format!("{system}  {first}  Sabre"),
                    3 => format!("{system}  {first}  {second}  Loki  +2"),
                    4 => format!("{first}  Loki"),
                    5 => first.to_string(),
                    6 => format!("{system} clr"),
                    7 => "clr".into(),
                    8 => format!("{system} wh"),
                    9 => format!("{system} wh closed"),
                    10 => "wh rolled".into(),
                    11 => format!("{system}  gate camp"),
                    12 => format!("{system}?"),
                    _ => format!("{system}  +3 nv"),
                };
                events.push((time, Event::Said(dice.roll(2), said)));
            }
            events
        }

        /// The logs of two characters: the first logged in again at `again`.
        fn write(dir: &std::path::Path, again: i64, time: i64, channel: usize, said: &str) {
            let of = |character: u64, started: i64| {
                let channel = ["north", "south"][channel];
                let at = crate::clock::LocalTime::from_secs(started);
                let name = format!(
                    "{channel}_{:04}{:02}{:02}_{:02}{:02}{:02}_{character}.txt",
                    at.year, at.month, at.day, at.hour, at.minute, at.second
                );
                let mut text = String::new();
                if !dir.join(&name).exists() {
                    text = format!(
                        "\u{feff}\n  Channel Name:    {channel}\n  Listener:        Main{character}\n"
                    );
                }
                let at = crate::clock::LocalTime::from_secs(time);
                text += &format!(
                    "[ {:04}.{:02}.{:02} {:02}:{:02}:{:02} ] Scout > {said}\n",
                    at.year, at.month, at.day, at.hour, at.minute, at.second
                );
                let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                let mut open = std::fs::OpenOptions::new();
                let mut file = open.create(true).append(true).open(dir.join(name)).unwrap();
                file.write_all(&bytes).unwrap();
            };
            of(
                1,
                if time < again {
                    again - 6 * 3600
                } else {
                    again
                },
            );
            // The other closed their client a while before that.
            if time < again - 600 {
                of(2, again - 6 * 3600 + 60);
            }
        }

        fn follower(dir: &std::path::Path, expire_secs: u32) -> Follower {
            let mut intel = IntelSettings::default();
            intel.expire_secs = expire_secs;
            let channel = |name: &str| IntelChannel {
                name: name.into(),
                region: None,
            };
            intel.channels = vec![channel("north"), channel("south")];
            let settings = Settings {
                intel,
                eve_settings_dir: None,
            };
            Follower::new(dir.to_path_buf(), settings, Scans::default())
        }

        /// As `panel::intel` has it.
        fn take(wormholes: &mut Wormholes, update: &Update, back: &[OfWormhole]) {
            for heard in &update.heard {
                if let Some((system, says)) = heard.sense.wormhole_in(heard.system) {
                    let by = crate::intel::source::Source::channel(&heard.report.channel);
                    let said = crate::intel::source::Mention::new(by, heard.report.time);
                    wormholes.said(system, says, &said);
                }
            }
            for told in back {
                wormholes.said(told.system, told.says, &told.said);
            }
        }

        /// What differs: how many times of `runs`, by what it is.
        fn differ(expire: u32, runs: u64) -> std::collections::BTreeMap<&'static str, Vec<u64>> {
            let now = parse_time("2026.12.18 21:00:00").unwrap();
            // No more is read back, however long it counts.
            let long = MOST_HISTORY;
            let mut differs = std::collections::BTreeMap::<_, Vec<u64>>::new();
            for seed in 0..runs {
                let dir = crate::test_dir::TestDir::new();
                let mut events = made_up(seed, now - long, now);
                // One from before all that's read back isn't known.
                events.retain(|(_, e)| !matches!(e, Event::Kill(k) if k.time < now - long));
                let mut live = follower(&dir, expire);
                let mut live_holes = Wormholes::default();
                live.poll(now - long, &[], names);
                for (time, event) in &events {
                    // It looks twice a second.
                    live.poll(*time, &[], names);
                    let update = match event {
                        Event::Said(channel, said) => {
                            write(&dir, now - 1500, *time, *channel, said);
                            live.poll(*time, &[], names)
                        }
                        Event::Kill(kill) => live.poll(*time, std::slice::from_ref(kill), names),
                    };
                    take(&mut live_holes, &update, &[]);
                }
                live.poll(now, &[], names);

                let mut started = follower(&dir, expire);
                let mut holes = Wormholes::default();
                let update = started.poll(now, &[], names);
                let back = looked_back(&mut started, now, names);
                take(&mut holes, &update, &back);
                // The past comes from the last on.
                for (_, event) in events.iter().rev() {
                    if let Event::Kill(kill) = event {
                        if now - kill.time < started.history() {
                            started.poll(now, std::slice::from_ref(kill), names);
                        }
                    }
                }
                let mut check = |what, same: bool| {
                    if !same {
                        differs.entry(what).or_default().push(seed);
                    }
                };
                check("known", live.known == started.known);
                check("earlier", live.earlier == started.earlier);
                check("said", live.said == started.said);
                check("flown", live.flown == started.flown);
                let since = now - 24 * 3600;
                let open = |all: &Wormholes| -> Vec<(usize, i64)> {
                    all.open(since).map(|(s, hole)| (s, hole.time)).collect()
                };
                check("wormholes", open(&live_holes) == open(&holes));
            }
            differs
        }

        /// zKillboard gets some kills hours after they happened.
        #[test]
        fn a_late_kill_undoes_nothing() {
            let start = parse_time("2026.12.18 09:00:00").unwrap();
            let hed = eve_data::universe().find("HED-GP").unwrap();
            let kill = |id, time| Kill {
                id,
                time,
                system: eve_data::universe().find("36N-HZ").unwrap(),
                lost: eve_data::types().ship("Loki").unwrap().id,
                victim: None,
                ships: Vec::new(),
                attackers: Vec::new(),
            };
            let dir = crate::test_dir::TestDir::new();
            write(&dir, start - 9000, start - 3000, 0, "HED-GP  +3");
            let mut follower = follower(&dir, 86_400);
            follower.poll(start, &[], names);
            write(&dir, start - 9000, start + 60, 0, "SV5-8N  Ana Prime  Loki");
            follower.poll(start + 60, &[], names);
            // One from before the start, while those are read: in order.
            follower.poll(start + 120, &[kill(1, start - 4000)], names);
            assert_eq!(follower.known.len(), 3);
            for (id, hours) in [(2, 2), (3, 5), (4, 20)] {
                let now = start + hours * 3600;
                follower.poll(now, &[], names);
                let late = [kill(10 * id, start - 600), kill(10 * id + 1, now - 7000)];
                follower.poll(now + 1, &late, names);
                assert!(follower.known.contains_key(&hed), "{hours} h");
                assert_eq!(follower.known.len(), 3, "{hours} h");
                assert_eq!(follower.flown.len(), 1, "{hours} h");
            }
        }

        #[test]
        fn all_is_as_if_it_had_been_running() {
            let mut all_same = true;
            for (expire, runs) in [(600, 60), (3600, 30), (86_400, 30)] {
                let differs = differ(expire, runs);
                println!("{expire}: {differs:?}");
                all_same &= differs.is_empty();
            }
            assert!(all_same);
        }
    }
}
