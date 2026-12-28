//! Follows the intel channels on a thread of its own: reads the logs,
//! says what's new. Looking up pilots waits for the network, so a
//! message comes out up to a second or two after it's written.

use super::chat_log::{ChatLogs, EVE_SYSTEM};
use super::kills::{Kill, Watch};
use super::lookback::{self, OfWormhole};
use super::positions::{self, now};
use super::read::{self, Kind};
use super::scans::Scans;
use super::state::{Earlier, Flown, Known, Report, Sense, State};
use crate::config::IntelSettings;
use crate::dscan_site::Link;
use crate::eve_api::Api;
use crate::eve_data;
use crate::eve_settings::layout::Layout;
use crate::local_scan::systems::SystemTracker;
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(500);
/// How often to look for EVE's logs where there were none.
const RETRY: Duration = Duration::from_secs(10);
/// How far back to read the channels to begin with, in seconds: further for
/// the wormholes alone.
pub const HISTORY: i64 = 3600;
/// How long intel counts at most, in seconds: kills keep coming.
pub const MAX_EXPIRE: u32 = 24 * 3600;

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
    /// Those zKillboard got, which `known` has too.
    pub kills: Vec<Kill>,
    /// All of it, if it changed.
    pub known: Option<Known>,
    /// What newer reports replaced, if that changed.
    pub earlier: Option<Earlier>,
    /// The last ship each pilot was seen in, if that changed.
    pub flown: Option<Flown>,
    /// Where each character is, if one moved.
    pub positions: Option<Vec<(String, usize)>>,
    /// The channels there are logs of, if there are others.
    pub channels: Option<Vec<String>>,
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
                    // What was read of the scans stays so.
                    let scans = follower.take().map(|f| f.scans).unwrap_or_default();
                    follower = Some(Follower::new(logs, wanted.clone(), scans));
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
            update.wormholes = follower.look_back(now(), ask);
            update.restart = restart;
            update.kills = kills;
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
    tracker: SystemTracker,
    /// The kills, if they count as intel.
    watch: Option<Watch>,
    state: State,
    /// The last reports, for what comes after them.
    reports: Vec<Report>,
    scans: Scans,
    /// Those with a link to a scan that wasn't read yet.
    linking: Vec<Heard>,
    /// As given last.
    known: Known,
    earlier: Earlier,
    flown: Flown,
    positions: Vec<(String, usize)>,
    channels: Vec<String>,
}

impl Follower {
    fn new(logs: PathBuf, settings: Settings, scans: Scans) -> Self {
        Follower {
            settings,
            logs: ChatLogs::new(logs.clone()),
            dir: logs.clone(),
            looked_back: 0,
            looking: None,
            tracker: SystemTracker::new(logs),
            watch: None,
            state: State::default(),
            reports: Vec::new(),
            scans,
            linking: Vec::new(),
            known: Known::new(),
            earlier: Earlier::new(),
            flown: Flown::new(),
            positions: Vec::new(),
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
        let watch = self.watch.get_or_insert_with(|| Watch::start(past));
        watch.new_kills()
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

    fn expire_secs(&self) -> u32 {
        self.settings.intel.expire_secs.clamp(1, MAX_EXPIRE)
    }

    fn poll(&mut self, now: i64, kills: &[Kill], ask: impl Fn(&[String]) -> read::Names) -> Update {
        let mut update = Update::default();
        let ships = ships_secs(self.settings.intel.ships_secs, self.expire_secs());
        self.state.remember_ships_for(ships.into());
        let intel = &self.settings.intel;
        let mut messages = self.logs.poll(now - HISTORY, now);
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
                let (sense, system) = self.state.report(&report, &self.reports);
                self.reports.push(report.clone());
                let heard = Heard::new(report, sense, system);
                if links(&heard.report).any(|(_, read)| !read) {
                    self.linking.push(heard.clone());
                }
                update.heard.push(heard);
            }
            // The state looks at the last ten of a channel.
            let old = self.reports.partition_point(|r| r.time < now - HISTORY);
            self.reports.drain(..old);
        }
        update.scanned = self.read_scans(now);
        for kill in kills {
            self.state.kill(kill);
        }
        self.state.forget(now - i64::from(self.expire_secs()));
        if *self.state.known() != self.known {
            self.known = self.state.known().clone();
            update.known = Some(self.known.clone());
        }
        if *self.state.earlier() != self.earlier {
            self.earlier = self.state.earlier().clone();
            update.earlier = Some(self.earlier.clone());
        }
        if *self.state.flown() != self.flown {
            self.flown = self.state.flown().clone();
            update.flown = Some(self.flown.clone());
        }
        let universe = eve_data::universe();
        let positions: Vec<(String, usize)> = positions::current(&mut self.tracker)
            .into_iter()
            .filter_map(|(name, system)| Some((name, universe.find(&system)?)))
            .collect();
        if positions != self.positions {
            self.positions = positions;
            update.positions = Some(self.positions.clone());
        }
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
        assert_eq!(systems(looked_back(&mut follower, now)), ["GE-8JV"]);
        assert!(looked_back(&mut follower, now).is_empty(), "once");
        // Kept for longer now, then for less.
        follower.settings.intel.wormhole_secs = 24 * 3600;
        let all = systems(looked_back(&mut follower, now));
        assert_eq!(all, ["HED-GP", "GE-8JV"]);
        follower.settings.intel.wormhole_secs = 4 * 3600;
        assert!(looked_back(&mut follower, now).is_empty());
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
        assert_eq!(looked_back(&mut follower, now + 3).len(), 1);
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
                for told in looked_back(follower, now) {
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
    fn looked_back(follower: &mut Follower, now: i64) -> Vec<OfWormhole> {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let told = follower.look_back(now, |_: &[String]| read::Names::new());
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
}
