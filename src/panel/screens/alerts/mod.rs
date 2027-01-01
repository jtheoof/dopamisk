//! The Alerts screen: the user's rules, "when this happens, do that".
//! They work with every window closed.
//!
//! [`Alerts`] (the state) gives what's new, from `shared.intel` and from
//! `crate::alerts::watch`, to the engine, and does what the engine says.
//! `view` lists the rules, `editor` is the form for one, step by step if
//! it's new, and `draft` what the form holds, without widgets.

mod contested;
pub mod details;
mod draft;
mod editor;
mod on_screen;
mod place;
mod popup;
mod route;
mod tackled;
mod tackled_page;
mod view;
mod whispers;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::oneshot;
use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, Pixels, Task, Window};
use gpui_kit_assets::IconName;

use self::draft::{Draft, Kind, Sort, Step};
use self::on_screen::OnScreen;
use self::popup::Popups;
use super::{Screen, Shared};
use crate::alerts::docked::docked;
use crate::alerts::engine::sovereignty::Around;
use crate::alerts::engine::{self, Alert, Cleared, Engine};
use crate::alerts::game_log::{Event, Happened};
use crate::alerts::rules::{AlertSettings, Cue, MiningEvent, OrOff, Rule, Sound, When};
use crate::alerts::sound;
use crate::alerts::watch::{self, Wanted};
use crate::eve_login::Logins;
use crate::eve_notifications::examples;
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::message::Message;
#[cfg(unix)]
use crate::feed::Threat;
use crate::intel::positions::now;
#[cfg(unix)]
use crate::intel::state::Found;
#[cfg(unix)]
use crate::local_scan::who;
use crate::local_scan::Watch;
#[cfg(unix)]
use crate::notifications::sighted;
use crate::notifications::{Notification, Origin, Own};
use crate::notify::Urgency;
use crate::panel::crew::{AsteroidSays, CrystalSays, Due, Whisper, Whispers};
use crate::panel::eve_notifications as eve;
use crate::panel::history::{Arrival, Form, Forms, Place};
use crate::panel::intel::{AskedFor, Intel, News, Told};
use crate::panel::intel_sources::{logged_out, LoggedIn, Saw};
use crate::panel::kit::icons;
use crate::panel::layer;
use crate::panel::screens::sound_picker::Picked;
use crate::panel::theme::size;
use crate::panel::timers::{Looked, Viewer};
use crate::panel_bridge::UiRequest;
use crate::standings::Standings;
use crate::tackled::settings::Does;
use crate::tackled::{Holder, New, Tackled as Settings};
pub use editor::durations;
pub use view::AlertsView;

/// How often to see whether a fight is over, while one is waited for.
const TICK: Duration = Duration::from_secs(1);
/// How long ago an example happened, in seconds: they're all told late.
const EXAMPLE_AGE: i64 = 8 * 60;

pub struct Alerts {
    shared: Shared,
    engine: Engine,
    popups: Entity<Popups>,
    /// Where they are, to drag.
    on_screen: Entity<OnScreen>,
    /// What the follower reads.
    wanted: Arc<Mutex<Wanted>>,
    /// What was last looked at to know my characters: see `Known`.
    known: Option<Known>,
    page: Page,
    forms: Forms<Box<Draft>>,
    /// How often the form went to an earlier step.
    backs: usize,
    /// The last one removed, to put it back.
    removed: Option<Removed>,
    /// Why the last sound tried couldn't be played.
    trouble: Option<String>,
    /// The sound files of the rules, and of the form, that aren't there.
    gone: HashSet<PathBuf>,
    drafts: usize,
    /// The screen is seen.
    visible: bool,
    /// Waits for the end of a fight.
    tick: Option<Task<()>>,
    /// Intel not looked at yet, the oldest first: EVE is asked who is docked
    /// for the one before it.
    queue: VecDeque<News>,
    asking: bool,
}

/// An alert that was removed.
enum Removed {
    /// A rule, and its place.
    Rule(usize, Box<Rule>),
    /// Tackled, and whether it was on.
    Tackled(bool),
}

/// What my characters are found from. Finding them reads a file, which
/// each change of any setting shouldn't do.
#[derive(PartialEq)]
struct Known {
    characters: Vec<String>,
    main: Option<String>,
    /// Those in the game since the last downtime.
    places: Rc<Vec<(String, usize)>>,
}

/// What the screen shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Rules,
    /// The form: for a new rule, or to change one.
    Form(Box<Draft>),
    /// The alert that has a page of its own.
    Tackled,
}

/// Where one is in the screen: the list, or a step of a form.
#[derive(Debug, Clone, PartialEq)]
enum At {
    Rules,
    Form(Form<Box<Draft>>, Step),
    Tackled,
}

/// How wide the screen is.
fn room(window: &Window) -> Pixels {
    window.viewport_size().width
}

/// Whether the form only has room for a field under its label.
fn is_narrow(window: &Window) -> bool {
    room(window) < size::NARROW
}

impl Screen for Alerts {
    const TITLE: &'static str = "Alerts";
    const ICON: IconName = icons::ALERTS;
    const FILLS: bool = true;
    type View = AlertsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let mut alerts = Alerts {
            shared: shared.clone(),
            engine: Engine::new(now()),
            popups: cx.new(|cx| Popups::new(shared, cx)),
            on_screen: cx.new(|cx| OnScreen::new(this, shared, cx)),
            wanted: Arc::default(),
            known: None,
            page: Page::Rules,
            forms: Forms::default(),
            backs: 0,
            removed: None,
            trouble: None,
            gone: HashSet::new(),
            drafts: 0,
            visible: false,
            tick: None,
            queue: VecDeque::new(),
            asking: false,
        };
        // Alone in its process, a feature leaves the alerts to the panel.
        if !shared.status.read(cx).one_window {
            alerts.watch(cx);
        }
        cx.subscribe(
            &shared.crew,
            |this, _, Whispers(lines), cx| match Popups::supported(cx) {
                Some(true) => this.popups.update(cx, |p, cx| p.whisper(lines, cx)),
                _ => popup::whisper_to_desktop(lines),
            },
        )
        .detach();
        cx.subscribe(&shared.crew, |this, _, due: &Due, cx| this.due(due, cx))
            .detach();
        cx.observe(&shared.regions, |this, regions, cx| {
            let boxed = regions.read(cx).picking.is_some();
            this.change(|d| d.boxed = boxed, cx);
        })
        .detach();
        alerts
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        match request {
            UiRequest::EditAlert(id) => {
                let note = self.popups.read(cx).note(*id);
                self.edit_for(note.map(|n| n.because.clone()), cx);
            }
            UiRequest::EditTackled => self.show_tackled(cx),
            UiRequest::EditAlertOf(id) => {
                let entries = self.shared.happened.read(cx).kept();
                let entry = entries.iter().find(|e| e.id == *id);
                self.edit_for(entry.map(|e| e.alerts.clone()), cx);
            }
            UiRequest::NewThreatAlert(watch) => {
                let draft = Draft::filled(0, draft::threat(*watch), Step::Details);
                self.lead_to(draft, cx);
            }
            UiRequest::AlertForEve(pick) => {
                let rule = self.shared.config(cx).alerts.for_eve(*pick).cloned();
                let draft = match rule {
                    Some(rule) => Draft::change(0, rule),
                    None => {
                        // What sets it off is known, unless nobody's logged in.
                        let lacks = eve::Lacks::of(&self.shared.logins.read(cx).known);
                        let step = match lacks.is_some_and(|l| l.is_all()) {
                            true => Step::Details,
                            false => Step::Does,
                        };
                        Draft::filled(0, draft::eve(*pick), step)
                    }
                };
                self.lead_to(draft, cx);
            }
            UiRequest::NewAlertFor(id) => {
                let systems = &crate::eve_data::universe().systems;
                let Some(system) = systems.iter().find(|s| s.id == *id) else {
                    return;
                };
                // What and where are known. Without a channel it would
                // never go off, which its details say.
                let step = match self.shared.config(cx).intel.channels.is_empty() {
                    true => Step::Details,
                    false => Step::Does,
                };
                let draft = Draft::filled(0, draft::hostiles_in(&system.name), step);
                self.lead_to(draft, cx);
            }
            _ => {}
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        use UiRequest::*;
        matches!(
            request,
            EditAlert(_)
                | EditAlertOf(_)
                | EditTackled
                | NewAlertFor(_)
                | NewThreatAlert(_)
                | AlertForEve(_)
        )
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.on_screen.update(cx, |s, cx| s.shown(visible, cx));
        self.look(cx);
        if visible {
            self.find_gone(cx);
        }
    }

    fn place(&self, _: &App) -> Place {
        let at = match &self.page {
            Page::Rules => At::Rules,
            Page::Form(draft) => At::Form(self.forms.open().clone(), draft.step()),
            Page::Tackled => At::Tackled,
        };
        Place::new(at).back(self.backs)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        match to.get() {
            Some(At::Form(form, step)) => self.go_to(form, *step, cx),
            Some(At::Tackled) if !self.shared.config(cx).alerts.tackled.is_there() => Arrival::Gone,
            Some(At::Tackled) => {
                self.show_tackled(cx);
                Arrival::There
            }
            _ => {
                if self.page != Page::Rules {
                    self.show(Page::Rules, cx);
                }
                Arrival::There
            }
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<AlertsView>,
    ) -> AlertsView {
        AlertsView::new(state, shared, window, cx)
    }
}

impl Alerts {
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.config_changed(cx);
        // The Mining window needs the game logs too.
        let mut mines = false;
        cx.observe(&self.shared.mining, move |this, _, cx| {
            let now = this.shared.mines(cx);
            if std::mem::replace(&mut mines, now) != now {
                this.config_changed(cx);
            }
        })
        .detach();
        cx.observe(&self.shared.store, |this, _, cx| this.config_changed(cx))
            .detach();
        cx.subscribe(&self.shared.intel, Self::intel_came).detach();
        self.engine.who = self.shared.standings.read(cx).known();
        cx.observe(&self.shared.standings, |this, standings, cx| {
            this.engine.who = standings.read(cx).known();
        })
        .detach();
        // A character logged in.
        cx.observe(&self.shared.intel, |this, _, cx| this.find_mine(cx))
            .detach();
        let mut news = watch::start(Arc::clone(&self.wanted));
        cx.spawn(async move |this, cx| {
            while let Some(news) = news.next().await {
                if this.update(cx, |s, cx| s.came(news, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.subscribe(&self.shared.eve, |this, _, event: &eve::Event, cx| {
            this.notified(event, cx);
        })
        .detach();
        cx.subscribe(&self.shared.sources, |this, _, logged: &LoggedIn, cx| {
            this.logged(logged, cx);
        })
        .detach();
        cx.subscribe(&self.shared.sources, |this, _, saw: &Saw, cx| {
            this.saw(saw, cx);
        })
        .detach();
        cx.subscribe(&self.shared.timers, |this, _, looked: &Looked, cx| {
            this.contested(looked, cx);
        })
        .detach();
        #[cfg(unix)]
        self.watch_sightings(cx);
    }

    /// The sovereignty timers were looked at.
    fn contested(&mut self, looked: &Looked, cx: &mut Context<Self>) {
        let is_contested = |r: &Rule| matches!(r.when, When::Sovereignty(_));
        let config = self.shared.config(cx);
        if !config.alerts.active().any(is_contested) {
            return;
        }
        self.engine.positions = (*self.shared.intel.read(cx).positions).clone();
        let timers = self.shared.timers.read(cx);
        let around = Around {
            names: &timers.names,
            on_the_map: &config.map.regions,
        };
        let now = now();
        let alerts = (self.engine).contested(&looked.0, timers.all(), around, now);
        let close = timers.all().iter();
        let close = close.filter(|t| t.is_running(now));
        let close = close.into_iter().any(|t| self.engine.watches(t, around));
        (self.shared.timers).update(cx, |t, cx| t.need(Viewer::Alerts, Some(close), cx));
        for alert in &alerts {
            self.keep(alert.note.clone(), false, cx);
            self.alert(alert, cx);
        }
    }

    /// An intel watcher saw something change. Messages has a line of it,
    /// which gets the alerts' bell.
    fn saw(&mut self, saw: &Saw, cx: &mut Context<Self>) {
        // What EVE just said of its pilots counts.
        self.engine.who = self.shared.standings.read(cx).known();
        let positions = self.shared.intel.read(cx).positions.clone();
        self.engine.positions = positions.to_vec();
        self.engine.docked.clear();
        let now = now();
        let sources = &self.shared.config(cx).intel.sources;
        let Some(source) = sources.iter().find(|s| s.id == saw.id) else {
            return;
        };
        // Not of the systems it doesn't alert for.
        let watched: Vec<_> = saw
            .watched
            .iter()
            .filter_map(|w| source.for_alerts(w))
            .collect();
        for watch in &watched {
            let alert = self.engine.watched(&saw.name, watch, now);
            self.tell_hostile(cx);
            if let Some(alert) = alert {
                let because = alert.note.because.clone();
                let happened = self.shared.happened.clone();
                happened.update(cx, |h, cx| h.asked_watch(&saw.name, watch, &because, cx));
                self.alert(&alert, cx);
            }
            for because in self.tell_cleared(cx) {
                let happened = self.shared.happened.clone();
                happened.update(cx, |h, cx| h.asked_watch(&saw.name, watch, &because, cx));
            }
        }
    }

    /// A green card goes as soon as somebody's there again, also if that's no
    /// alert.
    fn tell_hostile(&mut self, cx: &mut Context<Self>) {
        let hostile = self.engine.take_hostile();
        self.popups.update(cx, |p, cx| p.hostile(&hostile, cx));
    }

    /// Say which systems are clear again, of those an alert told of. What
    /// each was told for.
    fn tell_cleared(&mut self, cx: &mut Context<Self>) -> Vec<Vec<String>> {
        let cleared = self.engine.take_cleared();
        for Cleared { system, alert } in &cleared {
            let supported = Popups::supported(cx) == Some(true);
            let shown = alert.as_ref().filter(|a| a.popup && supported);
            self.popups
                .update(cx, |p, cx| p.cleared(*system, shown, cx));
            let Some(alert) = alert else { continue };
            if alert.desktop || (alert.popup && !supported) {
                popup::send_to_desktop(alert);
            }
            self.play_good(alert.sound.as_ref(), cx);
        }
        let told = cleared.into_iter().filter_map(|c| c.alert);
        told.map(|alert| alert.note.because).collect()
    }

    /// How loud `cue` is.
    fn loud(&self, cue: &Cue, cx: &App) -> u8 {
        cue.loud(self.shared.config(cx).alerts.volume)
    }

    fn play_good(&self, cue: Option<&Cue>, cx: &mut Context<Self>) {
        if let Some(cue) = cue {
            self.say_trouble(sound::play_good(&cue.sound, self.loud(cue, cx)), cx);
        }
    }

    /// `pilot`, whom a player held, jumped to `system`. Their card says so
    /// itself.
    fn got_away(&mut self, pilot: &str, system: &str, cx: &mut Context<Self>) {
        let alerts = self.shared.config(cx).alerts.clone();
        let (tackled, good) = (alerts.tackled, alerts.good_news);
        let supported = Popups::supported(cx) == Some(true);
        if good.show && (tackled.desktop || (tackled.popup && !supported)) {
            let note = Notification {
                title: format!("{pilot} got away"),
                good: true,
                ..Notification::new(now(), Origin::Game, format!("Jumped to {system}"))
            };
            popup::send_to_desktop(&Alert {
                note: note.tidied(),
                repeats: false,
                popup: false,
                desktop: true,
                urgency: Urgency::Normal,
                sound: None,
            });
        }
        let sound = good.cue().filter(|_| tackled.sound.is_some());
        self.play_good(sound.as_ref(), cx);
    }

    /// An intel website logged us out: a card leads to where a new key or
    /// cookie goes, as nothing is read there until then.
    fn logged(&mut self, logged: &LoggedIn, cx: &mut Context<Self>) {
        let LoggedIn::Out { id, name, how } = logged else {
            return;
        };
        let (title, text) = logged_out(name, *how);
        let mut note = Notification::new(now(), Origin::Dopamisk, text);
        note.title = title;
        note.website = Some(id.clone());
        let alert = Alert {
            note: note.tidied(),
            repeats: false,
            popup: true,
            desktop: false,
            urgency: Urgency::Normal,
            sound: None,
        };
        self.popups.update(cx, |p, cx| p.show(&alert, cx));
    }

    /// EVE notified my characters of something. The Intel window has it already.
    fn notified(&mut self, event: &eve::Event, cx: &mut Context<Self>) {
        match event {
            eve::Event::Came(news) => {
                self.engine.positions = (*self.shared.intel.read(cx).positions).clone();
                let told = self.engine.notified(news, now());
                let happened = self.shared.happened.clone();
                happened.update(cx, |h, cx| {
                    told.asked.iter().for_each(|asked| h.asked_eve(asked, cx));
                });
                for alert in &told.alerts {
                    self.alert(alert, cx);
                }
            }
            eve::Event::LoggedOut(gone) => {
                self.popups.update(cx, |p, cx| p.logged_out(gone, cx));
            }
            // The Intel window says it.
            eve::Event::Silent => {}
        }
    }

    /// Keep in the Intel window what the threat watch alerts about, and show it if
    /// it's to be: how many at once, then who they are as it finds out. The
    /// rest of what an alert does is done by then, as is all of it where no
    /// card can be shown.
    #[cfg(unix)]
    fn watch_sightings(&mut self, cx: &mut Context<Self>) {
        let screens = layer::screens(cx);
        // Without a monitor the desktop keeps them for later.
        let can = |cx: &gpui::App| {
            let is_one = !layer::screens(cx).read(cx).choices().is_empty();
            who::can_show(is_one && Popups::supported(cx) == Some(true));
        };
        can(cx);
        cx.observe(&screens, move |_, _, cx| can(cx)).detach();
        let mut news = who::listen();
        cx.spawn(async move |this, cx| {
            while let Some(news) = news.next().await {
                if this.update(cx, |s, cx| s.sighted(&news, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[cfg(unix)]
    fn sighted(&mut self, news: &who::News, cx: &mut Context<Self>) {
        let (told, note) = match news {
            who::News::Counted(told) => (told, sighted::counted(told)),
            who::News::Found(report) => (&report.told, sighted::note(report)),
        };
        if let (who::News::Found(report), Watch::Local, true) =
            (news, told.watch, told.known_system)
        {
            let pilots = note
                .found
                .iter()
                .filter(|f| matches!(f, Found::Pilot { .. }));
            let pilots: Vec<Found> = pilots.cloned().collect();
            let count = report.seen.len() as u32 + report.others;
            if let Some(system) = crate::eve_data::universe().find(&told.place) {
                let sources = self.shared.sources.clone();
                sources.update(cx, |s, cx| s.name_own(system, pilots, count, cx));
            }
        }
        let happened = self.shared.happened.clone();
        happened.update(cx, |h, cx| match news {
            who::News::Counted(told) => {
                let threat = Threat {
                    alerts: vec![told.alert],
                    identified: false,
                    counted: told.what.clone(),
                    note: note.clone(),
                };
                h.threat(threat, told.grows, told.held_back, cx);
            }
            who::News::Found(_) => h.identify(told.alert, note.clone(), cx),
        });
        let alert = Alert {
            note,
            repeats: false,
            popup: told.card,
            desktop: told.desktop,
            urgency: told.urgency,
            sound: None,
        };
        let pilots = alert.note.found.iter().filter_map(|f| match f {
            Found::Pilot { id, .. } => Some(*id),
            _ => None,
        });
        let pilots: Vec<u64> = pilots.collect();
        (self.shared.standings).update(cx, |s, cx| s.want(pilots, cx));
        if told.card {
            self.popups
                .update(cx, |p, cx| p.tell(&alert, told.about(), told.alert, cx));
        }
    }

    fn config_changed(&mut self, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        self.engine.set_rules(&config.alerts);
        let is_contested = |r: &Rule| matches!(r.when, When::Sovereignty(_));
        let contested = config.alerts.active().any(is_contested);
        let wanted = Wanted::by(
            &config.alerts,
            self.shared.mines(cx),
            config.eve_settings_dir.clone(),
        );
        if let Ok(mut now) = self.wanted.lock() {
            if *now != wanted {
                *now = wanted;
            }
        }
        (self.shared.timers).update(cx, |t, cx| t.need_or_not(Viewer::Alerts, contested, cx));
        self.find_mine(cx);
        if self.visible {
            // One for threats may be on now.
            self.look(cx);
            cx.notify();
        }
    }

    /// Who my characters are.
    fn find_mine(&mut self, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        let known = Known {
            characters: config.characters.clone(),
            main: config.main_character.clone(),
            places: self.shared.intel.read(cx).last_places.clone(),
        };
        if self.known.as_ref() == Some(&known) {
            return;
        }
        let listed = known.characters.iter().chain(&known.main);
        let mut names: HashSet<String> = listed.cloned().collect();
        let accounts = self.shared.accounts(cx).unwrap_or_default();
        names.extend(accounts.list.into_iter().flat_map(|a| a.characters));
        names.extend(known.places.iter().map(|(name, _)| name.clone()));
        self.known = Some(known);
        self.engine.mine.clone_from(&names);
        #[cfg(unix)]
        who::set_mine(&names);
    }

    fn intel_came(&mut self, intel: Entity<Intel>, news: &News, cx: &mut Context<Self>) {
        let positions = intel.read(cx).positions.clone();
        self.engine.positions.clone_from(&positions);
        // They heard of it first, and may know who's a friend.
        self.engine.who = self.shared.standings.read(cx).known();
        self.queue.push_back(news.clone());
        self.next_intel(cx);
    }

    /// Alert on the intel that came, in its order. When a rule is only for
    /// undocked characters, EVE is asked about those near it first.
    fn next_intel(&mut self, cx: &mut Context<Self>) {
        while !self.asking {
            let Some(news) = self.queue.pop_front() else {
                return;
            };
            let heard = news.heard.iter().chain(&news.scanned).map(|h| h.as_ref());
            let unsure = self.engine.unsure(heard, news.kills.iter(), now());
            self.engine.docked.clear();
            if unsure.is_empty() {
                self.tell(&news, cx);
                continue;
            }
            self.asking = true;
            let positions = self.engine.positions.iter();
            let who = positions.filter(|(name, _)| unsure.contains(name));
            let who: Vec<(String, usize)> = who.cloned().collect();
            let found = cx.background_spawn(async move { docked(Logins::shared(), who) });
            cx.spawn(async move |this, cx| {
                let found = found.await;
                let _ = this.update(cx, |s, cx| {
                    s.engine.docked = found;
                    s.tell(&news, cx);
                    s.asking = false;
                    // EVE may have refused a login.
                    s.shared.logins.update(cx, |l, cx| l.sync(cx));
                    s.next_intel(cx);
                });
            })
            .detach();
        }
    }

    fn tell(&mut self, news: &News, cx: &mut Context<Self>) {
        let now = now();
        let heard = news.heard.iter().map(|h| (h, false));
        for (heard, scanned) in heard.chain(news.scanned.iter().map(|h| (h, true))) {
            let alert = match scanned {
                true => self.engine.scanned(heard, now),
                false => self.engine.heard(heard, now),
            };
            self.say_asked_for(|| Told::Heard(heard.clone()), cx);
            self.tell_hostile(cx);
            if let Some(alert) = alert {
                self.alert(&alert, cx);
            }
            self.tell_cleared(cx);
        }
        for kill in &news.kills {
            let alert = self.engine.killed(kill, now);
            self.say_asked_for(|| Told::Kill(kill.clone()), cx);
            if let Some(alert) = alert {
                self.alert(&alert, cx);
            }
        }
    }

    /// Tell the map that what was just judged is what an alert asks for.
    fn say_asked_for(&mut self, what: impl FnOnce() -> Told, cx: &mut Context<Self>) {
        let alerts = self.engine.take_fits();
        if !alerts.is_empty() {
            let what = what();
            let intel = self.shared.intel.clone();
            intel.update(cx, |_, cx| cx.emit(AskedFor { what, alerts }));
        }
    }

    /// Something happened in the game, or was said.
    fn came(&mut self, news: Vec<watch::News>, cx: &mut Context<Self>) {
        let now = now();
        for new in news {
            // What a small card of its own says.
            let mut quiet = None;
            let alert = match new {
                watch::News::Happened(happened) => {
                    let tackled = self.shared.tackled.clone();
                    let told = match crate::tackled::is_news(happened.time, now) {
                        true => tackled.update(cx, |t, cx| t.happened(&happened, cx)),
                        false => crate::panel::tackled::Told::default(),
                    };
                    // Nor does the tackle hold back an alert of the user's: only
                    // its card isn't shown twice.
                    let alert = self.engine.happened(&happened, now);
                    if let Event::CrystalDestroyed { crystal, module } = &happened.event {
                        let says = CrystalSays::new(&happened.character, crystal, module);
                        quiet = Some(Whisper::Crystal(says));
                    }
                    if let (Event::AsteroidDepleted(module), Some(asteroid)) =
                        (&happened.event, self.engine.take_asteroid())
                    {
                        let says = AsteroidSays {
                            who: happened.character.clone(),
                            module: module.clone(),
                            asteroid,
                            sample: false,
                        };
                        if alert.is_none() {
                            self.join_asteroid(&says, cx);
                        }
                        quiet = Some(Whisper::Asteroid(says));
                    }
                    let does = told
                        .new
                        .map(|new| self.tackled(&happened, new, alert.as_ref(), cx));
                    let (is_shown, sounds) = does.map_or((false, false), |does| {
                        (does.desktop, !does.sounds.is_empty())
                    });
                    if told.new == Some(New::Player) {
                        // It's kept already.
                        self.engine.take_asked();
                    }
                    if let (true, Event::JumpedTo(system)) = (told.got_away, &happened.event) {
                        self.got_away(&happened.character, system, cx);
                    }
                    let has_card = told.has_card && Popups::supported(cx) == Some(true);
                    alert.and_then(|a| a.beside_tackled(has_card || is_shown, sounds))
                }
                watch::News::Said(message) => self.engine.said(&message, now),
                watch::News::Mined(mined) => {
                    let crew = &self.shared.crew;
                    crew.update(cx, |c, cx| c.mined(&mined, cx));
                    let mining = &self.shared.mining;
                    mining.update(cx, |mining, cx| mining.mined(&mined, cx));
                    continue;
                }
                watch::News::Earlier(lines) => {
                    let crew = &self.shared.crew;
                    crew.update(cx, |c, _| c.mined_earlier(&lines));
                    let mining = &self.shared.mining;
                    mining.update(cx, |mining, cx| mining.mined_earlier(&lines, cx));
                    continue;
                }
            };
            if let Some(note) = self.engine.take_asked() {
                self.keep(note, alert.is_none(), cx);
            }
            match (alert, quiet) {
                (Some(alert), Some(says)) => {
                    if let Whisper::Crystal(CrystalSays { who, .. })
                    | Whisper::Asteroid(AsteroidSays { who, .. }) = &says
                    {
                        let who = [who];
                        (self.shared.crew).update(cx, |c, cx| c.find_ids(who.into_iter(), cx));
                    }
                    self.alert_quietly(&alert, says, cx);
                }
                (Some(alert), None) => self.alert(&alert, cx),
                (None, _) => {}
            }
        }
        if self.engine.is_waiting() && self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                let waiting = this.update(cx, |s, cx| {
                    for alert in s.engine.tick(crate::intel::positions::now()) {
                        s.keep(alert.note.clone(), false, cx);
                        s.alert(&alert, cx);
                    }
                    if !s.engine.is_waiting() {
                        s.tick = None;
                    }
                    s.tick.is_some()
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }));
        }
    }

    /// One of my characters is held. Neither another alert's pause nor how
    /// many came lately stops this one. `rule`: what one of the user's own
    /// alerts does for the same. Whether the desktop shows this one.
    fn tackled(
        &mut self,
        happened: &Happened,
        new: New,
        rule: Option<&Alert>,
        cx: &mut Context<Self>,
    ) -> Does {
        let its_sound = self.engine.take_sound_of_tackle();
        let settings = &self.shared.config(cx).alerts.tackled;
        let by = match &happened.event {
            Event::ScrambledBy(by) => by,
            _ => "",
        };
        let does = settings.does(new, Popups::supported(cx) == Some(true), rule, its_sound);
        let holder = Holder::read(by, happened.shows_more);
        let ship = holder.ship.as_ref().map(|s| format!(", {}", s.name));
        let tickers = holder.bracketed().map(|t| format!(" {t}"));
        let text = [
            format!("By {}", holder.name),
            ship.unwrap_or_default(),
            tickers.unwrap_or_default(),
        ];
        let mut note = Notification {
            title: format!("{} is tackled", happened.character),
            own: Some(Own {
                character: happened.character.clone(),
                danger: true,
            }),
            ..Notification::new(happened.time, Origin::Game, text.concat())
        };
        note.because = vec![settings.sentence().into()];
        let note = note.tidied();
        if new == New::Player {
            self.keep(note.clone(), false, cx);
        }
        self.warn_of_tackle(happened.character.clone(), note, new, &does, cx);
        does
    }

    /// What it does, but for the card: that's there as long as they're held.
    fn warn_of_tackle(
        &mut self,
        pilot: String,
        note: Notification,
        new: New,
        does: &Does,
        cx: &mut Context<Self>,
    ) {
        if new == New::Player {
            // As the sound, it goes with the card.
            let red = self.shared.config(cx).alerts.tackled.red_edge;
            self.popups.update(cx, |p, cx| p.warn_of(pilot, red, cx));
        }
        if does.desktop {
            popup::send_to_desktop(&Alert {
                note,
                repeats: false,
                popup: false,
                desktop: true,
                urgency: match new {
                    New::Player => Urgency::Critical,
                    New::Rat => Urgency::Normal,
                },
                sound: None,
            });
        }
        if !does.sounds.is_empty() {
            let sounds = does.sounds.iter();
            let sounds = sounds.map(|cue| (cue.sound.clone(), self.loud(cue, cx)));
            self.say_trouble(sound::warn(sounds.collect()), cx);
        }
    }

    /// Do what it does, as if one of my characters was held.
    fn try_tackled(&mut self, cx: &mut Context<Self>) {
        self.trouble = None;
        let settings = &self.shared.config(cx).alerts.tackled;
        let note = Notification {
            title: "Alerts look like this".into(),
            ..Notification::new(now(), Origin::Game, settings.sentence())
        };
        let does = settings.does(New::Player, Popups::supported(cx) == Some(true), None, None);
        if settings.popup {
            (self.shared.tackled).update(cx, |t, cx| t.show_sample(cx));
        }
        let cards = self.shared.tackled.read(cx).cards();
        let pilot = cards.first().map(|c| c.held.pilot().to_string());
        self.warn_of_tackle(pilot.unwrap_or_default(), note, New::Player, &does, cx);
    }

    /// Keep what an alert asks for with what happened lately.
    fn keep(&self, note: Notification, held_back: bool, cx: &mut Context<Self>) {
        let happened = self.shared.happened.clone();
        happened.update(cx, |h, cx| h.note(note, held_back, cx));
    }

    fn alert(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        self.alert_by(alert, Popups::show, cx);
    }

    /// A hold is nearly full, or it's time to compress. Not kept with what
    /// happened: it's over once the hold is empty.
    fn due(&mut self, due: &Due, cx: &mut Context<Self>) {
        let event = match &due.says {
            Whisper::Hold(_) => MiningEvent::NearlyFull,
            _ => MiningEvent::Every,
        };
        let (who, text) = match &due.says {
            Whisper::Hold(hold) => {
                let full = hold.full.as_ref();
                let text = full.map(|(percent, room)| format!("{percent}% full, {room}"));
                (Some(&hold.who), text.unwrap_or_default())
            }
            _ => (None, String::new()),
        };
        let says = (due.says.says(), text);
        if let Some(alert) = self.engine.reminded(&due.rules, event, who, says, now()) {
            self.alert_quietly(&alert, due.says.clone(), cx);
        }
    }

    /// Nothing new, but the card of that asteroid may still be there.
    fn join_asteroid(&mut self, says: &AsteroidSays, cx: &mut Context<Self>) {
        let who = [&says.who];
        (self.shared.crew).update(cx, |c, cx| c.find_ids(who.into_iter(), cx));
        self.popups.update(cx, |p, cx| p.join(says, cx));
    }

    /// With the small card for what needs nothing done, that `says` it.
    fn alert_quietly(&mut self, alert: &Alert, says: Whisper, cx: &mut Context<Self>) {
        let popup = alert.popup && Popups::supported(cx) == Some(true);
        if popup {
            self.popups.update(cx, |p, cx| p.whisper(&[says], cx));
        }
        let rest = Alert {
            popup: alert.popup && !popup,
            ..alert.clone()
        };
        self.alert(&rest, cx);
    }

    /// `show`: how it comes among the notifications that are there.
    fn alert_by(
        &mut self,
        alert: &Alert,
        show: fn(&mut Popups, &Alert, &mut Context<Popups>),
        cx: &mut Context<Self>,
    ) {
        let popup = alert.popup && Popups::supported(cx) == Some(true);
        if popup {
            self.popups.update(cx, |p, cx| show(p, alert, cx));
        }
        if alert.desktop || (alert.popup && !popup) {
            popup::send_to_desktop(alert);
        }
        if let Some(cue) = &alert.sound {
            self.say_trouble(sound::play(&cue.sound, self.loud(cue, cx)), cx);
        }
    }

    /// Play a sound for the user to hear it, or to know why they can't.
    fn try_sound(&mut self, cue: &Cue, cx: &mut Context<Self>) {
        self.trouble = None;
        self.say_trouble(sound::try_out(&cue.sound, self.loud(cue, cx)), cx);
        cx.notify();
    }

    /// Play a sound that was just picked, `of` the settings, or that's tried.
    fn hear(
        &mut self,
        picked: &Picked,
        of: fn(&AlertSettings) -> Option<Cue>,
        cx: &mut Context<Self>,
    ) {
        let cue = of(&self.shared.config(cx).alerts);
        match (picked, cue) {
            (Picked::Chosen(_) | Picked::Try, Some(cue)) => self.try_sound(&cue, cx),
            (Picked::Chosen(None), None) => sound::hush(),
            _ => {}
        }
        // A path isn't whole while it's typed.
        if !matches!(picked, Picked::Typed(_)) {
            self.find_gone(cx);
        }
    }

    /// Show on the screen why a sound can't be played, if so.
    fn say_trouble(&self, problem: oneshot::Receiver<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Ok(problem) = problem.await {
                let _ = this.update(cx, |s, cx| {
                    s.trouble = Some(problem);
                    s.find_gone(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// See which sound files aren't there: a theme may be uninstalled, or
    /// the user's own moved.
    fn find_gone(&self, cx: &mut Context<Self>) {
        let drafted = match &self.page {
            Page::Form(draft) => Some(draft.rule()),
            Page::Rules | Page::Tackled => None,
        };
        let alerts = &self.shared.config(cx).alerts;
        let rules = alerts.rules.iter().chain(&drafted);
        let sounds = rules.flat_map(|r| {
            let own = r.sounds.values().map(|OrOff(sound)| sound.clone());
            own.chain([r.sound.clone()])
        });
        let sounds = sounds
            .chain([alerts.tackled.sound.clone(), alerts.good_news.sound.clone()])
            .flatten();
        let files = sounds.filter_map(|s| match s {
            Sound::File(path) if path.is_absolute() => Some(path),
            _ => None,
        });
        let files: HashSet<PathBuf> = files.collect();
        let gone = cx.background_spawn(async move {
            let gone = files.into_iter().filter(|f| !f.is_file());
            gone.collect::<HashSet<PathBuf>>()
        });
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            let _ = this.update(cx, |s, cx| {
                if s.gone != gone {
                    s.gone = gone;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What to say of `sound` if its file isn't there.
    fn gone(&self, sound: Option<&Sound>) -> Option<String> {
        match sound {
            Some(Sound::File(path)) if self.gone.contains(path) => {
                Some(format!("No sound: there's no file at {}.", path.display()))
            }
            _ => None,
        }
    }

    /// Do what `rule` does, as if it had happened.
    fn try_rule(&mut self, rule: &Rule, cx: &mut Context<Self>) {
        // What EVE notifies of is seldom there to wait for: one that's made
        // up shows what it looks like.
        let example = match &rule.when {
            When::Eve(eve) => {
                let of = eve.groups().next().unwrap_or(Group::Attacked);
                // There isn't one for each type.
                let example = examples::of(of, now() - EXAMPLE_AGE);
                example.filter(|m| eve.is_empty() || eve.asks(m.group, &m.kind))
            }
            _ => None,
        };
        let note = match example {
            _ if matches!(rule.when, When::Sovereignty(_)) => {
                engine::sovereignty::example(rule, now())
            }
            Some(example) => {
                let title = format!("Example: {}", example.within_title());
                let note = engine::eve::note(&Rc::new(example), &Standings::default(), &[]);
                Notification { title, ..note }
            }
            None => Notification {
                title: "Alerts look like this".into(),
                ..Notification::new(now(), Origin::Game, rule.when.sentence())
            },
        };
        let quiet = match &rule.when {
            When::Mining(asks) => (self.shared.crew).update(cx, |c, cx| c.sample(asks, cx)),
            _ => None,
        };
        self.try_with(note, quiet, rule, cx);
    }

    /// Show one that EVE has told, with what the rule in the form does.
    fn show_again(&mut self, message: &Rc<Message>, cx: &mut Context<Self>) {
        let Page::Form(draft) = &self.page else {
            return;
        };
        let rule = draft.rule();
        let who = self.shared.standings.read(cx).known();
        let positions = self.shared.intel.read(cx).positions.clone();
        let note = Notification {
            title: format!("Shown again: {}", message.within_title()),
            ..engine::eve::note(message, &who, &positions)
        };
        self.try_with(note, None, &rule, cx);
    }

    /// `quiet`: what its small card says, if it has that one.
    fn try_with(
        &mut self,
        note: Notification,
        quiet: Option<Whisper>,
        rule: &Rule,
        cx: &mut Context<Self>,
    ) {
        let alert = Alert {
            note,
            repeats: false,
            popup: rule.popup,
            desktop: rule.desktop,
            urgency: rule.urgency,
            sound: None,
        };
        match quiet {
            Some(says) => self.alert_quietly(&alert, says, cx),
            None => self.alert_by(&alert, Popups::show_tried, cx),
        }
        self.trouble = None;
        // The first of what sets it off, as the card is; without one, the
        // first that has a sound.
        let causes = rule.when.causes().into_iter();
        let mut cues = causes.map(|cause| rule.cue(&[cause]));
        let cue = match rule.popup || rule.desktop {
            true => cues.next().flatten(),
            false => cues.flatten().next(),
        };
        if let Some(cue) = cue {
            self.try_sound(&cue, cx);
        }
    }

    /// Show `page`. A form that was open is kept as it is for who comes back
    /// to it: nothing of it is saved.
    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if let Page::Form(draft) = std::mem::replace(&mut self.page, page) {
            let has_changes = draft.is_changed();
            self.forms.leave(draft, has_changes);
        }
        self.trouble = None;
        sound::hush();
        self.look(cx);
        self.find_gone(cx);
        cx.notify();
    }

    /// Have shown what the watchers see, where the screen shows it.
    fn look(&self, cx: &mut Context<Self>) {
        let watches = self.watched();
        let shows = self.visible && !watches.is_empty();
        self.shared.regions.update(cx, |regions, cx| {
            regions.shown(Self::TITLE, shows.then_some(watches), cx);
        });
        let details = |d: &Draft| !d.is_new() || d.step() == Step::Details;
        let lists = match &self.page {
            Page::Form(d) => self.visible && d.kind() == Some(Kind::Eve) && details(d),
            Page::Rules | Page::Tackled => false,
        };
        self.shared
            .eve
            .update(cx, |eve, cx| eve.show(eve::Shown::Form, lists, cx));
    }

    /// The watchers whose details are in sight, with what sets where they
    /// look.
    fn watched(&self) -> Vec<Watch> {
        match &self.page {
            Page::Form(d) if self.visible && (!d.is_new() || d.step() == Step::Details) => {
                d.watches().to_vec()
            }
            _ => Vec::new(),
        }
    }

    /// Open the form for `draft`, or the one with changes to the same alert
    /// that waits.
    fn open(&mut self, mut draft: Draft, cx: &mut Context<Self>) {
        let same = |waits: &Draft| match (&waits.original, &draft.original) {
            (Some(one), Some(other)) => one.same(other),
            _ => false,
        };
        let waits = self.forms.unsaved();
        let waits = waits
            .filter(|form| form.left(|d| same(d)) == Some(true))
            .cloned();
        if waits.is_some_and(|form| self.reopen(&form, cx)) {
            return;
        }
        self.drafts += 1;
        draft.id = self.drafts;
        draft.boxed = self.shared.regions.read(cx).picking.is_some();
        self.show(Page::Form(Box::new(draft)), cx);
        self.forms.begin();
    }

    /// Close the form, which is done with: there's no way back to it.
    fn close(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Rules;
        self.show(Page::Rules, cx);
    }

    /// Whether `draft` can still be saved: its rule may be gone.
    fn is_good(&self, draft: &Draft, cx: &App) -> bool {
        let rules = &self.shared.config(cx).alerts.rules;
        let there = |o: &Rule| rules.iter().any(|r| r.same(o));
        draft.original.as_ref().is_none_or(there)
    }

    /// Open a form again as it was left. Whether it's still there.
    fn reopen(&mut self, form: &Form<Box<Draft>>, cx: &mut Context<Self>) -> bool {
        if form.left(|draft| self.is_good(draft, cx)) != Some(true) {
            return false;
        }
        if let Page::Form(open) = std::mem::replace(&mut self.page, Page::Rules) {
            let has_changes = open.is_changed();
            self.forms.leave(open, has_changes);
        }
        let Some(mut draft) = self.forms.reopen(form) else {
            return false;
        };
        draft.boxed = self.shared.regions.read(cx).picking.is_some();
        self.show(Page::Form(draft), cx);
        true
    }

    /// Whether changes wait to be gone on with, and then whether the alert is
    /// a new one.
    fn unsaved(&self, cx: &App) -> Option<bool> {
        let form = self.forms.unsaved().filter(|_| self.page == Page::Rules)?;
        form.left(|draft| self.is_good(draft, cx).then_some(draft.is_new()))?
    }

    fn go_on_with_unsaved(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.forms.unsaved().cloned() {
            self.reopen(&form, cx);
        }
    }

    /// Back or forward to a step of a form, if it can be reached now.
    fn go_to(&mut self, form: &Form<Box<Draft>>, step: Step, cx: &mut Context<Self>) -> Arrival {
        let open = matches!(self.page, Page::Form(_)) && self.forms.open() == form;
        if !open && !self.reopen(form, cx) {
            return Arrival::Gone;
        }
        self.change(|d| d.go_to(step), cx);
        match &self.page {
            Page::Form(draft) if open && draft.step() != step => Arrival::NotNow,
            _ => Arrival::There,
        }
    }

    /// Make a new one of that kind, or go on with the one being made.
    fn pick(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if let Page::Form(_) = &self.page {
            self.change(|d| d.pick(kind), cx);
        } else {
            let mut draft = Draft::blank(0);
            draft.pick(kind);
            self.open(draft, cx);
        }
    }

    /// Open the form for the rule with one of these reasons.
    fn edit_for(&mut self, because: Option<Vec<String>>, cx: &mut Context<Self>) {
        let alerts = &self.shared.config(cx).alerts;
        if because.as_ref().is_some_and(|b| Settings::is_reason(b)) {
            return self.show_tackled(cx);
        }
        let Some(rule) = because.and_then(|because| alerts.rule_for(&because)) else {
            return;
        };
        self.lead_to(Draft::change(0, rule.clone()), cx);
    }

    /// Open the page of Tackled, or where it's to be had again. A form that's
    /// open waits, as when one goes back from it.
    fn show_tackled(&mut self, cx: &mut Context<Self>) {
        if !self.shared.config(cx).alerts.tackled.is_there() {
            let mut draft = Draft::blank(0);
            draft.pick(Kind::Threat);
            draft.sort = Some(Sort::Tackled);
            return self.lead_to(draft, cx);
        }
        if self.page != Page::Tackled {
            self.show(Page::Tackled, cx);
        }
    }

    /// Open the form as [`Alerts::open`] does, from elsewhere: not over
    /// changes that aren't saved yet.
    fn lead_to(&mut self, draft: Draft, cx: &mut Context<Self>) {
        let Page::Form(open) = &self.page else {
            self.open(draft, cx);
            return;
        };
        let same = open.kind().is_some()
            && match &open.original {
                Some(_) => open.original == draft.original,
                None => draft.is_new() && open.rule() == draft.rule(),
            };
        if !same && !open.is_changed() {
            self.open(draft, cx);
            return;
        }
        // Open already, or in the way.
        let first = match open.is_new() {
            true => "Add or cancel this alert first.",
            false => "Save or cancel this alert first.",
        };
        self.trouble = (!same).then(|| first.into());
        cx.notify();
    }

    /// Open the form for `rule`, which does already what the new one in the
    /// form would.
    fn edit_instead(&mut self, rule: &Rule, cx: &mut Context<Self>) {
        let draft = Draft::change(0, rule.clone());
        match self.drop_ticks() {
            true => self.open(draft, cx),
            false => self.lead_to(draft, cx),
        }
    }

    /// Change the rule in the form, or go to another of its steps.
    fn change(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        if let Page::Form(draft) = &mut self.page {
            let before = draft.clone();
            change(draft);
            draft.suit();
            if *draft == before {
                return;
            }
            if draft.is_changed() {
                self.forms.changed();
            }
            if (draft.step() as u8) < before.step() as u8 {
                self.backs += 1;
            }
            if draft.step() != before.step() {
                // It was about the step left.
                self.trouble = None;
            }
            let shown = |d: &Draft| (d.step(), d.kind(), d.watches().to_vec());
            if shown(draft) != shown(&before) {
                self.look(cx);
            }
            cx.notify();
        }
    }

    /// What the form's main button does: on to the next step, or done.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Page::Form(draft) = &self.page else {
            return;
        };
        match draft.next() {
            Some(Step::Does) if draft.is_tackled() => self.add_tackled(cx),
            Some(_) => self.change(Draft::forward, cx),
            None => self.save(cx),
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Page::Form(draft) = &self.page else {
            return;
        };
        if draft.problem().is_some() {
            return;
        }
        let (original, rule) = (draft.original.clone(), draft.rule());
        if rule.looks_up() && !original.as_ref().is_some_and(Rule::looks_up) {
            // What went wrong the last time it was on is old.
            let regions = self.shared.regions.read(cx);
            draft
                .watches()
                .iter()
                .for_each(|w| regions.forget_unnamed(*w));
        }
        self.shared.edit(cx, move |c| {
            draft::keep(&mut c.alerts, original.as_ref(), &rule)
        });
        self.removed = None;
        self.close(cx);
    }

    /// For who has none. It may be the one just removed.
    fn add_most_useful(&mut self, cx: &mut Context<Self>) {
        let rule = draft::most_useful();
        self.removed
            .take_if(|r| matches!(r, Removed::Rule(_, removed) if removed.same(&rule)));
        self.set_alerts(move |a| draft::keep(a, None, &rule), cx);
        cx.notify();
    }

    fn remove(&mut self, rule: Rule, cx: &mut Context<Self>) {
        let rules = &self.shared.config(cx).alerts.rules;
        let Some(index) = rules.iter().position(|r| r.same(&rule)) else {
            return;
        };
        self.removed = Some(Removed::Rule(index, Box::new(rule.clone())));
        self.shared
            .edit(cx, move |c| draft::remove(&mut c.alerts, &rule));
        cx.notify();
    }

    fn undo_remove(&mut self, cx: &mut Context<Self>) {
        match self.removed.take() {
            Some(Removed::Rule(index, rule)) => self
                .shared
                .edit(cx, move |c| draft::put_back(&mut c.alerts, index, &rule)),
            Some(Removed::Tackled(on)) => {
                self.shared.edit(cx, move |c| c.alerts.tackled.put_back(on))
            }
            None => return,
        }
        cx.notify();
    }

    /// Out of the list, with its texts kept: New Alert has it again.
    fn remove_tackled(&mut self, cx: &mut Context<Self>) {
        let on = self.shared.config(cx).alerts.tackled.on;
        self.removed = Some(Removed::Tackled(on));
        self.shared.edit(cx, |c| {
            c.alerts.tackled.remove();
        });
        cx.notify();
    }

    /// Have it, on, and go on with its page.
    fn add_tackled(&mut self, cx: &mut Context<Self>) {
        self.shared.edit(cx, |c| c.alerts.tackled.put_back(true));
        self.removed.take_if(|r| matches!(r, Removed::Tackled(_)));
        // The form is done with.
        self.page = Page::Rules;
        self.show(Page::Tackled, cx);
    }

    /// Its page, from the form for a new one.
    fn edit_tackled_instead(&mut self, cx: &mut Context<Self>) {
        self.drop_ticks();
        self.show(Page::Tackled, cx);
    }

    /// What was ticked is how one got to another alert: that's not to go on
    /// with. Whether that was all.
    fn drop_ticks(&mut self) -> bool {
        if !matches!(&self.page, Page::Form(open) if open.only_ticks()) {
            return false;
        }
        if let Page::Form(ticks) = std::mem::replace(&mut self.page, Page::Rules) {
            self.forms.leave(ticks, false);
        }
        true
    }

    fn switch(&mut self, rule: Rule, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| draft::switch(&mut c.alerts, &rule, on));
    }

    fn switch_group(&mut self, group: String, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| draft::switch_group(&mut c.alerts, &group, on));
    }

    /// One to see where they are.
    fn show_sample(&mut self, cx: &mut Context<Self>) {
        let alert = Alert {
            note: Notification {
                title: "Alerts show here".into(),
                ..Notification::new(now(), Origin::Game, "Click one for its details.")
            },
            repeats: false,
            popup: true,
            desktop: false,
            urgency: Urgency::Normal,
            sound: None,
        };
        self.popups.update(cx, |p, cx| p.show_sample(&alert, cx));
    }

    fn set_alerts(
        &mut self,
        set: impl Fn(&mut AlertSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.shared.edit(cx, move |c| set(&mut c.alerts));
    }
}
