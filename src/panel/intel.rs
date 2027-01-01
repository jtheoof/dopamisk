//! Intel for the screens: what the follower (`crate::intel::follow`)
//! says, kept on the UI thread for as long as the app runs. Screens
//! observe the entity; each change notifies once. What's new in it comes
//! as an event, [`News`].

use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, EventEmitter, Task};

use super::lineup::Order;
use super::store::Store;
use crate::config::Config;
use crate::eve_data;
use crate::intel::finds::{self, Finds};
use crate::intel::follow::{self, wormhole_secs, Heard, Settings, Update, HISTORY, MAX_EXPIRE};
use crate::intel::kills::Kill;
use crate::intel::positions::now;
use crate::intel::source::{Mention, Source};
use crate::intel::state::{Earlier, Flown, Known, Said};
use crate::intel::wormholes::{Closed, Wormhole, Wormholes};
use crate::scanner::dscan::DScan;
use crate::scanner::probes::Found;

/// How many messages of each channel are kept: a busy one pushes out none of
/// the others'.
const HEARD: usize = 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reading {
    /// Being read: who the pilots are may take a few seconds.
    #[default]
    Started,
    NoLogs,
    Done,
}

type Placed = (Rc<Vec<(String, usize)>>, Rc<HashMap<usize, u32>>);

#[derive(Default)]
pub struct Intel {
    /// The intel channels' messages, the oldest first.
    pub heard: Rc<Vec<Rc<Heard>>>,
    /// What's known of each system now.
    pub known: Rc<Known>,
    /// The wormholes, which count for longer: see `wormholes_since`.
    pub wormholes: Rc<Wormholes>,
    /// What newer reports replaced there: only to be shown as it was.
    pub earlier: Rc<Earlier>,
    /// What was last said of systems and pilots, for old reads of Local.
    pub said: Rc<Said>,
    /// The last ship each pilot was seen in: only a hint of what they fly.
    pub flown: Rc<Flown>,
    /// Where each character in the game is, in the order of the Characters
    /// page.
    pub positions: Rc<Vec<(String, usize)>>,
    /// The same for all who were in the game since the last downtime: who
    /// logged out is where they did. For what isn't about now.
    pub last_places: Rc<Vec<(String, usize)>>,
    order: Order,
    /// Jumps from the nearest character to each system it can reach.
    pub jumps: Rc<HashMap<usize, u32>>,
    /// The same from `last_places`.
    pub last_jumps: Rc<HashMap<usize, u32>>,
    /// The channels there are logs of, to choose from.
    pub channels: Rc<Vec<String>>,
    /// Whether the channels were read.
    pub reading: Reading,
    /// When zKillboard is asked again: it hasn't answered for minutes.
    kills_next_try: Option<Instant>,
    _countdown: Option<Task<()>>,
    /// What's known as the follower has it, with the wormholes that were
    /// closed since.
    reported: Known,
    /// The wormholes as the channels have them.
    told: Wormholes,
    /// Those the player found.
    finds: Arc<Mutex<Finds>>,
    settings: Arc<Mutex<Settings>>,
    _subs: Vec<gpui::Subscription>,
}

/// What just came, for the alerts. It may be from a while ago: the
/// channels are read from an hour back.
#[derive(Clone)]
pub struct News {
    /// The channels are read from the start, maybe others: what was heard
    /// before comes again.
    pub restart: bool,
    pub heard: Vec<Rc<Heard>>,
    /// Those of before with a scan that was only read now, whose ships count.
    pub scanned: Vec<Rc<Heard>>,
    pub kills: Vec<Kill>,
}

impl EventEmitter<News> for Intel {}

/// Some of the news is what alerts ask for, whether they alerted or were
/// resting. It comes after the [`News`] it's from.
pub struct AskedFor {
    pub what: Told,
    /// The alerts' sentences.
    pub alerts: Vec<String>,
}

pub enum Told {
    Heard(Rc<Heard>),
    Kill(Kill),
}

impl EventEmitter<AskedFor> for Intel {}

impl Intel {
    /// Start following the channels set in the config.
    pub fn start(store: &Entity<Store>, cx: &mut App) -> Entity<Intel> {
        cx.new(|cx| {
            let settings = Arc::new(Mutex::new(wanted(store.read(cx).config())));
            let mut updates = follow::start(Arc::clone(&settings));
            cx.spawn(async move |this, cx| {
                while let Some(update) = updates.next().await {
                    let taken = this.update(cx, |intel: &mut Intel, cx| intel.take(update, cx));
                    if taken.is_err() {
                        break;
                    }
                }
            })
            .detach();
            let follow_config = cx.observe(store, |intel: &mut Intel, store, cx| {
                let wanted = wanted(store.read(cx).config());
                if let Ok(mut settings) = intel.settings.lock() {
                    if settings.reads_others(&wanted) {
                        intel.reading = Reading::Started;
                        cx.notify();
                    }
                    if *settings != wanted {
                        *settings = wanted;
                    }
                }
            });
            let kept = cx.background_spawn(async { finds::load(finds_dir().as_deref()) });
            cx.spawn(async move |this, cx| {
                let kept = kept.await;
                let _ = this.update(cx, |intel: &mut Intel, cx| intel.found_before(kept, cx));
            })
            .detach();
            Intel {
                settings,
                _subs: vec![follow_config],
                ..Default::default()
            }
        })
    }

    fn take(&mut self, update: Update, cx: &mut Context<Self>) {
        self.reading = if update.no_logs {
            Reading::NoLogs
        } else if update.restart || self.reading == Reading::Done {
            Reading::Done
        } else {
            // Of the channels there were before.
            self.reading
        };
        if update.restart {
            self.heard = Rc::default();
            self.known = Rc::default();
            self.reported = Known::new();
            self.earlier = Rc::default();
            self.said = Rc::default();
            self.flown = Rc::default();
            // They're read back from these channels.
            self.told = Wormholes::default();
        }
        if update.restart || update.no_logs {
            self.count_down(None, cx);
        }
        if let Some(next_try) = update.kills_next_try {
            self.count_down(next_try, cx);
        }
        let mut scanned = Vec::new();
        for one in update.scanned {
            let heard = Rc::new(one.heard);
            let same = |h: &Rc<Heard>| h.id == heard.id;
            if let Some(at) = self.heard.iter().rposition(same) {
                Rc::make_mut(&mut self.heard)[at] = heard.clone();
            }
            if one.counts {
                scanned.push(heard);
            }
        }
        let news = News {
            restart: update.restart,
            heard: update.heard.into_iter().map(Rc::new).collect(),
            scanned,
            kills: update.kills,
        };
        if !news.heard.is_empty() {
            let heard = Rc::make_mut(&mut self.heard);
            heard.extend(news.heard.iter().cloned());
            keep_last(heard, HEARD, |h| &h.report.channel);
        }
        let since = now() - HISTORY;
        if self.heard.first().is_some_and(|h| h.report.time < since) {
            Rc::make_mut(&mut self.heard).retain(|h| h.report.time >= since);
        }
        // Before what's said of them: "closed" is for those too.
        for jumped in &update.jumped {
            (self.told).said(jumped.system, jumped.says, &jumped.said);
        }
        // From hours ago: nothing else is told of it, so it's no news.
        for told in &update.wormholes {
            self.told.said(told.system, told.says, &told.said);
        }
        for heard in &news.heard {
            if let Some((system, says)) = heard.sense.wormhole_in(heard.system) {
                let by = Source::channel(&heard.report.channel);
                (self.told).said(system, says, &Mention::new(by, heard.report.time));
            }
        }
        let known = update.known.is_some();
        if let Some(known) = update.known {
            self.reported = known;
        }
        self.set_wormholes(known);
        if let Some(earlier) = update.earlier {
            self.earlier = Rc::new(earlier);
        }
        if let Some(said) = update.said {
            self.said = Rc::new(said);
        }
        if let Some(flown) = update.flown {
            self.flown = Rc::new(flown);
        }
        if let Some(places) = update.places {
            (self.positions, self.jumps) = self.placed(places.in_game);
            (self.last_places, self.last_jumps) = self.placed(places.last);
        }
        if let Some(channels) = update.channels {
            self.channels = Rc::new(channels);
        }
        let came = !news.heard.is_empty() || !news.scanned.is_empty() || !news.kills.is_empty();
        if news.restart || came {
            cx.emit(news);
        }
        cx.notify();
    }

    pub fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        self.order = order;
        let mut changed = false;
        for places in [&mut self.positions, &mut self.last_places] {
            let mut sorted = places.to_vec();
            self.order.sort(&mut sorted, |(name, _)| name);
            if **places != sorted {
                *places = Rc::new(sorted);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// `places` in order, and the jumps from the nearest.
    fn placed(&self, mut places: Vec<(String, usize)>) -> Placed {
        self.order.sort(&mut places, |(name, _)| name);
        let from = places.iter().map(|&(_, system)| system);
        let jumps = eve_data::universe().jumps(from, u32::MAX);
        (Rc::new(places), Rc::new(jumps))
    }

    /// The character `jumps` to a system are counted from, and where they are:
    /// of some as near, the first in the order of the Characters page.
    pub fn nearest(&self, system: usize) -> Option<(&str, usize)> {
        let from = eve_data::universe().nearest(&self.jumps, system);
        let mut all = self.positions.iter();
        let (name, at) = all.find(|(_, at)| from.contains(at))?;
        Some((name, *at))
    }

    /// From when on a wormhole counts, in Unix time.
    pub fn wormholes_since(&self) -> i64 {
        let intel = self.settings.lock().map(|s| s.intel.clone());
        let intel = intel.unwrap_or_default();
        now() - i64::from(wormhole_secs(intel.wormhole_secs, intel.expire_secs))
    }

    /// Those that may still be there, and their systems.
    pub fn wormholes_there(&self) -> impl Iterator<Item = (usize, &Wormhole)> {
        self.wormholes.open(self.wormholes_since())
    }

    /// The wormhole in a system, if it's open or was closed lately.
    pub fn wormhole(&self, system: usize) -> Option<&Wormhole> {
        let hole = self.wormholes.at(system, self.wormholes_since())?;
        let lately = |c: &Closed| now() - c.time < CLOSED_LATELY;
        hole.closed.as_ref().is_none_or(lately).then_some(hole)
    }

    /// `character` copied the Probe Scanner's results.
    pub fn probed(&mut self, found: &[Found], character: &str, cx: &mut Context<Self>) {
        let there = self.positions.iter().find(|(name, _)| name == character);
        let Some(&(_, system)) = there else {
            return;
        };
        let system = eve_data::universe().systems[system].id;
        self.find(|finds| finds.listed(system, character, found, now()), cx);
    }

    /// `scan` was made by one of the characters, who's in `there`.
    pub fn dscanned(&mut self, scan: &DScan, there: usize, cx: &mut Context<Self>) {
        let there = &eve_data::universe().systems[there];
        // What's in it may say that it's of another system: an old one, or
        // somebody else's.
        if scan.has_wormhole() && scan.system == Some(there.name.as_str()) {
            self.find(|finds| finds.on_dscan(there.id, now()), cx);
        }
    }

    /// The player found something: show it, and keep it.
    fn find(&mut self, find: impl FnOnce(&mut Finds), cx: &mut Context<Self>) {
        if let Ok(mut finds) = self.finds.lock() {
            finds.forget(now());
            find(&mut finds);
        }
        self.set_wormholes(false);
        cx.notify();
        self.keep_finds(cx);
    }

    /// Write them to their file, off the UI thread.
    fn keep_finds(&self, cx: &mut Context<Self>) {
        let (finds, dir) = (Arc::clone(&self.finds), finds_dir());
        cx.background_spawn(async move {
            if let Err(e) = finds::save(&finds, dir.as_deref()) {
                eprintln!("Intel: the wormholes found can't be saved: {e}");
            }
        })
        .detach();
    }

    /// These were found before Dopamisk was started.
    fn found_before(&mut self, kept: Finds, cx: &mut Context<Self>) {
        let mut fresh = kept.clone();
        fresh.forget(now());
        let has_old = fresh != kept;
        if let Ok(mut finds) = self.finds.lock() {
            // Something may have been copied while they were read.
            finds.add(fresh);
        }
        // What's too old goes from the disk too.
        if has_old {
            self.keep_finds(cx);
        }
        self.set_wormholes(false);
        cx.notify();
    }

    /// `known`: what's reported changed too.
    fn set_wormholes(&mut self, known: bool) {
        // Not by the setting: a longer time brings them back.
        self.told.forget(now() - i64::from(MAX_EXPIRE));
        let mut wormholes = self.told.clone();
        if let Ok(finds) = self.finds.lock() {
            finds.tell(&mut wormholes, now());
        }
        let changed = wormholes != *self.wormholes;
        if changed {
            self.wormholes = Rc::new(wormholes);
        }
        if changed || known {
            let mut there = self.reported.clone();
            self.wormholes.strike(&mut there);
            if there != *self.known {
                self.known = Rc::new(there);
            }
        }
    }

    /// That kills are missing, and for how long at least, if zKillboard hasn't
    /// answered for minutes.
    pub fn kills_missing(&self) -> Option<String> {
        let wanted = self.settings.lock().is_ok_and(|s| s.intel.kills);
        let next_try = self.kills_next_try.filter(|_| wanted)?;
        let left = next_try.saturating_duration_since(Instant::now());
        let left = in_a_while(left);
        Some(format!(
            "zKillboard isn't answering: kills are missing. Next try in {left}."
        ))
    }

    /// Whoever shows `kills_missing` hears of each minute less.
    fn count_down(&mut self, next_try: Option<Instant>, cx: &mut Context<Self>) {
        self.kills_next_try = next_try;
        self._countdown = next_try.map(|next_try| {
            cx.spawn(async move |this, cx| loop {
                let left = next_try.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                cx.background_executor().timer(to_next_minute(left)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            })
        });
    }
}

/// "4 min", never less than what's left.
fn in_a_while(left: Duration) -> String {
    let minutes = left.as_secs_f64() / 60.;
    match minutes.ceil().max(1.) {
        minutes if minutes < 120. => format!("{minutes} min"),
        _ => format!("{} h", (minutes / 60.).ceil()),
    }
}

/// Until there's a minute less of it to tell.
fn to_next_minute(left: Duration) -> Duration {
    let over =
        Duration::from_secs(left.as_secs() % 60) + Duration::from_nanos(left.subsec_nanos().into());
    match over.is_zero() {
        true => Duration::from_secs(60),
        false => over,
    }
}

/// Where the wormholes found are kept.
fn finds_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|cache| cache.join("dopamisk").join("wormholes"))
}

/// How long a system's card tells that its wormhole was closed, in seconds.
const CLOSED_LATELY: i64 = 3600;

/// Keep the last `most` of each kind of what's in `all`, the oldest first.
fn keep_last<T, K: Eq + Hash>(all: &mut Vec<Rc<T>>, most: usize, kind: impl Fn(&T) -> &K) {
    if all.len() <= most {
        return;
    }
    let mut too_many: HashMap<&K, usize> = HashMap::new();
    for one in all.iter() {
        *too_many.entry(kind(one)).or_default() += 1;
    }
    let keep: Vec<bool> = (all.iter())
        .map(|one| match too_many.get_mut(kind(one)) {
            Some(left) if *left > most => {
                *left -= 1;
                false
            }
            _ => true,
        })
        .collect();
    let mut keep = keep.into_iter();
    all.retain(|_| keep.next() == Some(true));
}

fn wanted(config: &Config) -> Settings {
    Settings {
        intel: config.intel.clone(),
        eve_settings_dir: config.eve_settings_dir.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_in_minutes() {
        let secs = Duration::from_secs;
        let said = |s| in_a_while(secs(s));
        assert_eq!([0, 1, 60].map(said), ["1 min", "1 min", "1 min"]);
        assert_eq!([61, 240, 900].map(said), ["2 min", "4 min", "15 min"]);
        assert_eq!([7200, 7201, 86400].map(said), ["2 h", "3 h", "24 h"]);
        assert_eq!(to_next_minute(secs(200)), secs(20));
        assert_eq!(to_next_minute(secs(180)), secs(60));
        let left = Duration::from_millis(60_500);
        assert_eq!(to_next_minute(left), Duration::from_millis(500));
    }

    #[test]
    fn the_nearest_character_is_the_first_of_those_as_near() {
        let data = eve_data::universe();
        let at = |name| data.find(name).unwrap();
        let (hed, sv5) = (at("HED-GP"), at("SV5-8N"));
        let here = |name: &str, system| (name.to_string(), system);
        let mut intel = Intel::default();
        let all = vec![
            here("Ana Prime", at("Jita")),
            here("Bram Testpilot", hed),
            here("Cleo Sample", hed),
        ];
        (intel.positions, intel.jumps) = intel.placed(all);
        assert_eq!(intel.nearest(sv5), Some(("Bram Testpilot", hed)));
        assert_eq!(intel.nearest(at("Jita")), Some(("Ana Prime", at("Jita"))));
        (intel.positions, intel.jumps) = intel.placed(Vec::new());
        assert_eq!(intel.nearest(sv5), None);
    }

    #[test]
    fn a_busy_channel_pushes_out_no_other() {
        let mut all: Vec<Rc<(&str, u32)>> = vec![Rc::new(("quiet", 0))];
        all.extend((1..=5).map(|i| Rc::new(("busy", i))));
        keep_last(&mut all, 3, |said| &said.0);
        let left: Vec<u32> = all.iter().map(|said| said.1).collect();
        assert_eq!(left, [0, 3, 4, 5]);
    }
}
