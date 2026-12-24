//! Follows the intel channels on a thread of its own: reads the logs,
//! says what's new. Looking up pilots waits for the network, so a
//! message comes out up to a second or two after it's written.

use super::chat_log::{ChatLogs, EVE_SYSTEM};
use super::kills::{Kill, Watch};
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
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(500);
/// How often to look for EVE's logs where there were none.
const RETRY: Duration = Duration::from_secs(10);
/// How far back to read the channels to begin with, in seconds.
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
            let ask = |names: &[String]| Api::shared().pilots(names);
            let kills = follower.kills(wanted.intel.kills);
            let mut update = follower.poll(now(), &kills, ask);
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

    fn expire_secs(&self) -> u32 {
        self.settings.intel.expire_secs.clamp(1, MAX_EXPIRE)
    }

    fn poll(&mut self, now: i64, kills: &[Kill], ask: impl Fn(&[String]) -> read::Names) -> Update {
        let mut update = Update::default();
        let ships = ships_secs(self.settings.intel.ships_secs, self.expire_secs());
        self.state.remember_ships_for(ships.into());
        let intel = &self.settings.intel;
        let mut messages = self.logs.poll(now - HISTORY);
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
                let regions: Vec<String> = (intel.channels.iter())
                    .filter(|c| c.name == m.channel)
                    .filter_map(|c| c.region.clone())
                    .collect();
                let mut tokens = read::read(&m.text, &regions, &names);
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
