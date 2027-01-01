//! What happened lately (`crate::feed`), kept on the UI thread for as long
//! as the app runs, and its last hour over a restart: one for all who show it. Screens observe the entity.

use std::ops::Deref;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, Subscription, Task};

use super::eve_notifications::{self as eve, EveNotifications};
use super::intel::{AskedFor, Intel, News, Told};
use super::intel_sources::{logged_out, IntelSources, LoggedIn, Saw};
use super::mining::{sources::Stopped, Mining};
use super::standings::Standings;
use super::store::Store;
use crate::alerts::engine::eve::Asked;
use crate::assets::load::write_text;
use crate::config::Near;
use crate::eve_focus;
use crate::feed::kept::Kept;
use crate::feed::{History, Message, Threat, LIMIT};
use crate::intel::follow::{Heard, HISTORY};
use crate::intel::kills::Kill;
use crate::intel::positions::now;
use crate::intel::range::Range;
use crate::intel::website::Watch;
use crate::map::intel::kills_begin_within;
use crate::notifications::Notification;
use crate::paths::log_dir;

/// Kills count as reported within so many jumps of my characters, if the
/// main Intel window has all of New Eden: they come from all of New Eden.
const NEAR: u32 = 9;

/// The last hour, for the next start, and how long after a change it's written.
const FILE: &str = "intel-last-hour";
const KEEP_AFTER: Duration = Duration::from_secs(3);
/// Not more often than this.
const KEEP_EVERY: Duration = Duration::from_secs(30);

pub struct Happened {
    history: History,
    /// The kills near my characters in the last hour, and those an alert
    /// asked for, in the order they came.
    kills: Rc<Vec<Rc<Kill>>>,
    store: Entity<Store>,
    intel: Entity<Intel>,
    _subs: Vec<Subscription>,
    _flown: Task<()>,
    /// What's in the file, how often it was to be written, and what's
    /// writing it. `changed`: there's more to write.
    on_disk: Arc<Mutex<OnDisk>>,
    turn: u64,
    changed: bool,
    writing: Option<Task<()>>,
}

/// To look at it: what changes it is here.
impl Deref for Happened {
    type Target = History;

    fn deref(&self) -> &History {
        &self.history
    }
}

impl Happened {
    pub fn start(
        store: &Entity<Store>,
        intel: &Entity<Intel>,
        mining: &Entity<Mining>,
        sources: &Entity<IntelSources>,
        standings: &Entity<Standings>,
        eve: &Entity<EveNotifications>,
        cx: &mut App,
    ) -> Entity<Happened> {
        cx.new(|cx| {
            // The map may follow whoever is flown to another region.
            let mut flown = eve_focus::listen();
            let flown = cx.spawn(async move |h, cx| {
                while flown.next().await.is_some() {
                    if h.update(cx, Happened::look_again).is_err() {
                        break;
                    }
                }
            });
            let mut happened = Happened {
                history: History::default(),
                kills: Rc::default(),
                store: store.clone(),
                intel: intel.clone(),
                _subs: vec![
                    cx.observe(store, |h: &mut Happened, _, cx| h.look_again(cx)),
                    cx.observe(intel, |h, _, cx| h.look_again(cx)),
                    cx.observe(standings, |h, standings, cx| {
                        if h.history.know(standings.read(cx).known()) {
                            cx.notify();
                        }
                    }),
                    cx.subscribe(intel, |h, _, news: &News, cx| h.came(news, cx)),
                    cx.subscribe(intel, |h, _, asked: &AskedFor, cx| h.asked_for(asked, cx)),
                    cx.subscribe(mining, |h, _, stopped: &Stopped, cx| h.stopped(stopped, cx)),
                    cx.subscribe(sources, |h, _, logged: &LoggedIn, cx| h.logged(logged, cx)),
                    cx.subscribe(sources, |h, _, saw: &Saw, cx| h.saw(saw, cx)),
                    cx.subscribe(eve, |h, _, event: &eve::Event, cx| h.notified(event, cx)),
                ],
                _flown: flown,
                on_disk: Arc::default(),
                turn: 0,
                changed: false,
                writing: None,
            };
            let kept = Kept::read(&file()).unwrap_or_default();
            happened.history.begin_with(kept, now());
            happened.choose(cx);
            // What's old goes from the file as well.
            happened.keep(cx);
            happened
        })
    }

    /// Something else may be asked for, or a character moved.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if self.choose(cx) {
            cx.notify();
        }
    }

    fn choose(&mut self, cx: &App) -> bool {
        let config = self.store.read(cx).config();
        let intel = self.intel.read(cx);
        let main = Range::main(config, &intel.positions);
        let windows = config.intel.windows.iter();
        let windows = windows.map(|w| Range::of(w.near, w.jumps, config, &intel.positions));
        (self.history).choose(main, windows.collect(), &intel.jumps, now())
    }

    /// Reports and kills came.
    fn came(&mut self, news: &News, cx: &mut Context<Self>) {
        self.choose(cx);
        if news.restart {
            self.history.restart(now() - HISTORY);
        }
        let now = now();
        for heard in news.heard.iter().chain(&news.scanned) {
            let system = heard.sense.moved_to.or(heard.system);
            if let Some(system) = system {
                (self.history).report(message(heard), system, &heard.sense, now);
            }
        }
        let jumps = self.intel.read(cx).jumps.clone();
        let within = kills_begin_within(&self.store.read(cx).config().map);
        for kill in news.kills.iter() {
            let near = jumps.get(&kill.system).is_some_and(|&n| n <= NEAR)
                || (self.history.range().near != Near::Everywhere
                    && self.history.is_near(kill.system));
            // They're often known a minute or two late: one that opens no
            // popup any more isn't listed either.
            let counts = now - kill.time < within && near;
            self.history.kill(kill, counts, now);
            if near || self.history.is_in_a_window(kill.system) {
                self.keep_kill(kill);
            }
        }
        self.settled(cx);
    }

    pub fn kills(&self) -> &Rc<Vec<Rc<Kill>>> {
        &self.kills
    }

    fn keep_kill(&mut self, kill: &Kill) {
        if self.kills.iter().any(|k| k.id == kill.id) {
            return;
        }
        let kills = Rc::make_mut(&mut self.kills);
        let since = now() - HISTORY;
        kills.retain(|k| k.time >= since);
        kills.push(Rc::new(kill.clone()));
        let old = kills.len().saturating_sub(LIMIT);
        kills.drain(..old);
    }

    /// This kill, which came, counts wherever it is: the player sees its
    /// system.
    pub fn in_sight(&mut self, kill: &Kill, cx: &mut Context<Self>) {
        self.history.kill(kill, true, now());
        self.settled(cx);
    }

    /// Some of what came is what an alert asks for.
    fn asked_for(&mut self, asked: &AskedFor, cx: &mut Context<Self>) {
        let (system, time) = match &asked.what {
            Told::Heard(heard) => (heard.sense.moved_to.or(heard.system), heard.report.time),
            Told::Kill(kill) => (Some(kill.system), kill.time),
        };
        let Some(system) = system else {
            return;
        };
        if let Told::Kill(kill) = &asked.what {
            // Listed however old or far: an alert told of it.
            self.history.kill(kill, true, now());
            self.keep_kill(kill);
        }
        (self.history).asked_for(system, time, asked.alerts.clone());
        self.settled(cx);
    }

    /// What an alert is for, if that isn't intel or a kill. `held_back`:
    /// the alert was resting.
    pub fn note(&mut self, note: Notification, held_back: bool, cx: &mut Context<Self>) {
        let own = note.own.as_ref().map(|own| own.character.as_str());
        // They may have logged out right after it.
        let places = &self.intel.read(cx).last_places;
        let at = places.iter().find(|(name, _)| Some(name.as_str()) == own);
        let system = at.map(|&(_, system)| system);
        self.history.note(note, system, held_back);
        self.settled(cx);
    }

    /// An alert went off for who was seen in a client: see
    /// [`History::threat`].
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn threat(&mut self, threat: Threat, grows: bool, held_back: bool, cx: &mut Context<Self>) {
        self.history.threat(threat, grows, held_back);
        self.settled(cx);
    }

    /// More is known of who the alert with this number was for.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn identify(&mut self, alert: u64, note: Notification, cx: &mut Context<Self>) {
        self.history.identify(alert, note);
        self.settled(cx);
    }

    /// An intel watcher saw Local change.
    fn saw(&mut self, saw: &Saw, cx: &mut Context<Self>) {
        for watch in &saw.watched {
            self.history.watched(&saw.name, watch);
        }
        for watch in &saw.quiet {
            self.history.watched_quietly(&saw.name, watch);
        }
        self.settled(cx);
    }

    /// Alerts with these sentences went off for what a watcher saw.
    pub fn asked_watch(
        &mut self,
        watcher: &str,
        watch: &Watch,
        because: &[String],
        cx: &mut Context<Self>,
    ) {
        self.history.asked_watch(watcher, watch, because);
        self.settled(cx);
    }

    fn stopped(&mut self, Stopped { name, why }: &Stopped, cx: &mut Context<Self>) {
        let text = format!("Nothing from “{name}” for an hour. {why}");
        (self.history).say(now(), "Mining source stopped".into(), text, None);
        self.settled(cx);
    }

    /// An intel website logged us out, or in again.
    fn logged(&mut self, logged: &LoggedIn, cx: &mut Context<Self>) {
        let (title, text, website) = match logged {
            LoggedIn::Out { id, name, how } => {
                let (title, text) = logged_out(name, *how);
                (title, text, Some(id.clone()))
            }
            LoggedIn::Again { name } => {
                let title = format!("Logged in to {name} again");
                (
                    title,
                    "Its intel is on the map and in Intel again.".into(),
                    None,
                )
            }
        };
        self.history.say(now(), title, text, website);
        self.settled(cx);
    }

    /// EVE notified my characters of something, or doesn't.
    fn notified(&mut self, event: &eve::Event, cx: &mut Context<Self>) {
        match event {
            eve::Event::Came(news) => {
                for news in news.iter() {
                    self.history.eve(&news.message, news.is_new);
                }
            }
            eve::Event::LoggedOut(gone) => self.history.logged_out(gone),
            eve::Event::Silent => {
                let text = "No answer for an hour, so alerts for what EVE notifies you of can't \
                            go off. Dopamisk keeps asking.";
                let title = "EVE's notifications can't be read";
                self.history.say(now(), title.into(), text.into(), None);
            }
        }
        self.settled(cx);
    }

    /// This is what the alerts with these sentences ask for. `held_back`:
    /// they were resting.
    pub fn asked_eve(&mut self, asked: &Asked, cx: &mut Context<Self>) {
        self.history
            .asked_eve(&asked.message, &asked.because, asked.held_back);
        self.settled(cx);
    }

    /// The player saw these entries.
    pub fn see(&mut self, ids: impl IntoIterator<Item = u64>, cx: &mut Context<Self>) {
        if self.history.see(ids) {
            self.keep(cx);
            cx.notify();
        }
    }

    /// The player saw a notification, or put it away.
    pub fn see_note(&mut self, note: &Notification, cx: &mut Context<Self>) {
        if self.history.see_note(note) {
            self.keep(cx);
            cx.notify();
        }
    }

    fn settled(&mut self, cx: &mut Context<Self>) {
        self.history.settle(now());
        cx.notify();
        self.keep(cx);
    }

    /// Write what's to be there after a restart, soon: more may come.
    fn keep(&mut self, cx: &mut Context<Self>) {
        self.changed = true;
        if self.writing.is_some() {
            return;
        }
        self.writing = Some(cx.spawn(async move |h, cx| loop {
            cx.background_executor().timer(KEEP_AFTER).await;
            let Ok(write) = h.update(cx, |h, _| h.writes()) else {
                return;
            };
            cx.background_spawn(async move { write() }).await;
            cx.background_executor()
                .timer(KEEP_EVERY - KEEP_AFTER)
                .await;
            let done = h.update(cx, |h, _| {
                if !h.changed {
                    h.writing = None;
                }
                !h.changed
            });
            if done.unwrap_or(true) {
                return;
            }
        }));
    }

    /// The same at once, on this thread: Dopamisk stops.
    pub fn keep_now(&mut self) {
        self.writes()();
    }

    /// Writes what there is now, unless something newer was written.
    fn writes(&mut self) -> impl FnOnce() + Send + 'static {
        self.changed = false;
        self.turn += 1;
        let (kept, turn, on_disk) = (self.history.to_keep(now()), self.turn, self.on_disk.clone());
        move || {
            let mut on_disk = on_disk.lock().unwrap_or_else(PoisonError::into_inner);
            if turn < on_disk.turn {
                return;
            }
            on_disk.turn = turn;
            let written = serde_json::to_vec(&kept).map_err(std::io::Error::from);
            let written = written.and_then(|text| {
                if text != on_disk.text {
                    write_text(&log_dir(), FILE, &text)?;
                    on_disk.text = text;
                }
                Ok(())
            });
            if let Err(e) = written {
                eprintln!("Couldn't keep the last hour of Intel: {e}");
            }
        }
    }
}

/// What was written last.
#[derive(Default)]
struct OnDisk {
    turn: u64,
    text: Vec<u8>,
}

fn file() -> PathBuf {
    log_dir().join(format!("{FILE}.json"))
}

fn message(heard: &Heard) -> Message {
    let report = &heard.report;
    let words: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
    Message {
        time: report.time,
        author: report.author.clone(),
        channel: report.channel.clone(),
        text: words.join(" "),
    }
}
