//! Notifications of our own, over the game, as EVE's: a few small cards
//! on the screen and in the place the user chose. A click on one shows
//! its details in place, and its cross dismisses it. They never take the
//! keyboard, and clicks anywhere else, between two of them included, are
//! the game's.
//!
//! They're in one window (see `panel::layer`), open while there's a card.
//! Its size is fixed, since layer-shell windows are placed when they open;
//! only the cards are drawn, and take clicks. One at a time shows its
//! details: the others are cut short meanwhile, and it scrolls if there
//! still isn't enough room.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::{select, Either};
use gpui::layer_shell::Anchor;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, AnyWindowHandle, App, Bounds, Context, Div, Edges,
    Entity, Hsla, IntoElement, Pixels, Render, RenderImage, ScrollHandle, SharedString,
    Subscription, Task, WeakEntity, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::contested;
use super::details;
use super::place;
use super::route::{self, Mark, Way};
use super::tackled;
use super::whispers;
use crate::alerts::engine::Alert;
use crate::alerts::rules::{PopupSettings, Spot};
use crate::alerts::sound;
use crate::clock::ago;
use crate::eve_data;
use crate::eve_monitor::{self, Desk, Taken};
use crate::eve_notifications::book::without;
use crate::intel::popup::Popup;
use crate::intel::positions;
use crate::local_scan::Watch;
use crate::map::colors::rounded_security;
use crate::notifications::sighted::ALSO;
use crate::notifications::{card, copied, Notification, Origin};
use crate::notify::{self, Urgency};
use crate::panel::copying::Of;
use crate::panel::crew::{AsteroidSays, Whisper};
use crate::panel::intel_sources::mark;
use crate::panel::kit::frame::{self, Cut};
use crate::panel::kit::Button;
use crate::panel::kit::{icons, Truncated};
use crate::panel::layer;
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::intel_card::{
    self, alert, friendly, line, named, pilots, worst, Look, ROW,
};
use crate::panel::screens::intel_rows::{clear, source_mark};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::tackled::{Stage, Warning};

/// Cards at once; the oldest goes when another comes.
const CARDS: usize = 4;
/// How often to look for those whose time is over.
const TICK: Duration = Duration::from_millis(250);
/// How long the edge of the screen stays red.
const RED: Duration = Duration::from_secs(3);
/// How long to wait to be told which monitor EVE is on.
const ANSWER: Duration = Duration::from_millis(500);

/// What a card that may be told more is about: see [`Told::about`].
///
/// [`Told::about`]: crate::local_scan::who::Told::about
pub type About = (Watch, String, Option<String>);

/// What was last said of something there was a card about.
struct Said {
    news: u64,
    note: Notification,
    /// Its card was: more of the same doesn't bring it back.
    dismissed: bool,
}

#[derive(Clone)]
struct Card {
    id: usize,
    alert: Alert,
    until: Instant,
    /// Only shows where they are: another one takes its place.
    sample: bool,
    /// What it's about, if more may be found out...
    #[cfg_attr(not(unix), allow(dead_code))]
    about: Option<About>,
    /// ...and what was, while the pointer was on the cards.
    more: Option<Alert>,
    /// It isn't true any more: it goes once the pointer isn't on the cards.
    gone: bool,
    /// The system, by its index, and what's there, if it's about intel or
    /// a kill: drawn as on the map.
    intel: Option<(usize, Rc<card::Card>)>,
    /// The way there from the nearest of my characters, and what each
    /// system on it shows now.
    way: Option<Rc<Way>>,
    marks: Vec<Option<Mark>>,
}

/// One that needs nothing done, for all of these: more that come meanwhile
/// are added to it.
#[derive(Clone)]
struct Quiet {
    lines: Vec<Whisper>,
    until: Instant,
}

pub struct Popups {
    shared: Shared,
    /// The oldest first.
    cards: Vec<Card>,
    quiet: Option<Quiet>,
    /// Who of mine is held: nearest the screen's edge, and never put away by
    /// another.
    tackled: Vec<Warning>,
    /// Whose tackle was last warned of, until its card is closed: the sound and
    /// the red edge are of that.
    warned: Option<String>,
    /// The red edge of the screen, for a moment.
    edge: Option<AnyWindowHandle>,
    /// What EVE notified of that has no room yet: what's late already
    /// doesn't put away what isn't.
    waiting: VecDeque<Alert>,
    next_id: usize,
    told: HashMap<About, Said>,
    /// The card showing its details: it stays until it's closed.
    open: Option<usize>,
    /// How far down its details are.
    scroll: ScrollHandle,
    /// How long ago it says it was.
    age: String,
    window: Option<AnyWindowHandle>,
    opening: bool,
    /// They have to be placed anew once the window is open.
    moved: bool,
    /// More was found out while the pointer was on them: the worst pilots
    /// come first once it's gone.
    unsorted: bool,
    /// How the window was opened.
    placed: PopupSettings,
    tick: Option<Task<()>>,
    /// Why the one that was to show where they are didn't.
    pub trouble: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl Card {
    /// What it says, or will once the pointer isn't on the cards.
    fn latest(&self) -> &Notification {
        &self.more.as_ref().unwrap_or(&self.alert).note
    }
}

/// Whether it's about hostiles in a system, as intel has it.
fn tells_of_hostiles(note: &Notification) -> bool {
    let is_intel = matches!(note.origin, Origin::Intel | Origin::Website);
    is_intel && !note.good && !note.found.is_empty()
}

impl Popups {
    pub fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let this: WeakEntity<Self> = cx.weak_entity();
        let subs = vec![
            cx.on_window_closed(move |cx, id| {
                let _ = this.update(cx, |p, _| {
                    if p.window.is_some_and(|w| w.window_id() == id) {
                        p.window = None;
                    }
                });
            }),
            // Its screen went, or the one chosen is back.
            cx.observe(&layer::screens(cx), |p, _, cx| p.place(cx)),
            cx.observe(&shared.store, |p, _, cx| {
                if p.placed != p.shared.config(cx).alerts.popup {
                    p.place(cx);
                }
                // With or without tags and pictures.
                if p.cards.iter().any(|c| c.intel.is_some()) {
                    cx.notify();
                }
            }),
            // What's on the way.
            cx.observe(&shared.intel, |p, _, cx| p.mark(cx)),
            // A button says something else.
            cx.observe(&shared.copying, |_, _, cx| cx.notify()),
            // Who's held, and for how long.
            cx.observe(&shared.tackled, |p, _, cx| p.look_at_tackled(cx)),
            // Who turned out to be a friend.
            cx.observe(&shared.standings, |p, _, cx| {
                p.unsorted = true;
                p.sort(cx);
            }),
            cx.observe(&shared.pilots, |p, _, cx| {
                if p.quiet.is_some() || !p.tackled.is_empty() {
                    cx.notify();
                }
                if p.cards.iter().any(|c| c.intel.is_some()) {
                    p.unsorted = true;
                    p.sort(cx);
                    cx.notify();
                }
            }),
        ];
        Popups {
            shared: shared.clone(),
            cards: Vec::new(),
            quiet: None,
            tackled: Vec::new(),
            warned: None,
            edge: None,
            waiting: VecDeque::new(),
            next_id: 0,
            told: HashMap::new(),
            open: None,
            scroll: ScrollHandle::new(),
            age: String::new(),
            window: None,
            opening: false,
            moved: false,
            unsorted: false,
            placed: shared.config(cx).alerts.popup.clone(),
            tick: None,
            trouble: None,
            _subs: subs,
        }
    }

    /// Put what's known by now on the clipboard, for an intel channel.
    fn copy_intel(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(card) = self.cards.iter().find(|c| c.id == id) else {
            return;
        };
        let who = self.shared.standings.read(cx).known();
        // None once they turned out to be friends, or rats.
        if let Some(line) = copied::line(card.latest(), &who) {
            let copying = self.shared.copying.clone();
            copying.update(cx, |c, cx| c.put(Of::Card(id), line, cx));
        }
    }

    /// Whether they can be shown on this desktop, once it's known.
    pub fn supported(cx: &App) -> Option<bool> {
        layer::screens(cx).read(cx).supported()
    }

    pub fn show_sample(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        self.cards.retain(|c| !c.sample);
        self.trouble = None;
        self.add(alert, true, None, cx);
    }

    /// It's about to go elsewhere.
    pub fn hide_sample(&mut self, cx: &mut Context<Self>) {
        self.cards.retain(|c| !c.sample);
        let there = |id: &mut usize| !self.cards.iter().any(|c| c.id == *id);
        self.open.take_if(there);
        if self.is_empty() {
            self.close(cx);
        }
        cx.notify();
    }

    /// Somebody wants to see it now.
    pub fn show_tried(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        self.add(alert, false, None, cx);
    }

    pub fn show(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        if alert.note.origin == Origin::Eve && self.cards.len() >= CARDS {
            self.waiting.push_back(alert.clone());
            return;
        }
        self.add(alert, false, None, cx);
    }

    /// Hostiles are in these systems, by their EVE IDs: they aren't clear any
    /// more.
    pub fn hostile(&mut self, systems: &[u32], cx: &mut Context<Self>) {
        for card in &mut self.cards {
            let note = card.latest();
            let is_there = note.system.is_some_and(|s| systems.contains(&s));
            card.gone |= is_there && note.is_clear();
        }
        self.drop_gone(cx);
    }

    /// The system by this EVE ID is clear: the card of hostiles there turns
    /// into `alert`'s, or goes if there's nothing to say.
    pub fn cleared(&mut self, system: u32, alert: Option<&Alert>, cx: &mut Context<Self>) {
        let until = self.until(cx);
        let mut alert = alert;
        // The newest one, if there are several.
        for card in self.cards.iter_mut().rev() {
            let note = card.latest();
            if card.sample || note.system != Some(system) || !tells_of_hostiles(note) {
                continue;
            }
            match alert.take() {
                Some(alert) => (card.more, card.until) = (Some(alert.clone()), until),
                None => card.gone = true,
            }
        }
        self.unsorted = true;
        self.sort(cx);
        self.drop_gone(cx);
        if let Some(alert) = alert {
            self.show(alert, cx);
        }
        cx.notify();
    }

    /// Those that aren't true any more go, unless that moved what the pointer
    /// is on.
    fn drop_gone(&mut self, cx: &mut Context<Self>) {
        if !self.cards.iter().any(|c| c.gone) || self.is_held(cx) {
            return;
        }
        self.cards.retain(|c| !c.gone);
        let there = |id: &mut usize| !self.cards.iter().any(|c| c.id == *id);
        self.open.take_if(there);
        // The rest is as when one's time is over.
        cx.notify();
    }

    /// Show those that wait, as far as there's room now.
    fn show_waiting(&mut self, cx: &mut Context<Self>) {
        while self.cards.len() < CARDS {
            let Some(alert) = self.waiting.pop_front() else {
                return;
            };
            self.add(&alert, false, None, cx);
        }
    }

    /// These characters logged out: what EVE notified only them of goes.
    pub fn logged_out(&mut self, gone: &HashSet<u64>, cx: &mut Context<Self>) {
        let stays = |note: &mut Notification| {
            let any = !note.eve.is_empty();
            without(&mut note.eve, gone, |m| m);
            !any || !note.eve.is_empty()
        };
        self.waiting.retain_mut(|alert| stays(&mut alert.note));
        self.cards.retain_mut(|card| stays(&mut card.alert.note));
        let there = |id: &mut usize| !self.cards.iter().any(|c| c.id == *id);
        self.open.take_if(there);
        // The rest is as when one's time is over.
        cx.notify();
    }

    /// Show it on the card about the same, if there's one. `news` counts
    /// up: the same number again only adds to what was said.
    #[cfg(unix)]
    pub fn tell(&mut self, alert: &Alert, about: About, news: u64, cx: &mut Context<Self>) {
        let before = self.told.get(&about).filter(|s| s.news == news);
        let dismissed = before.is_some_and(|s| s.dismissed);
        if dismissed || before.is_some_and(|s| s.note == alert.note) {
            return;
        }
        let note = alert.note.clone();
        let said = Said {
            news,
            note,
            dismissed,
        };
        self.told.insert(about.clone(), said);
        let until = self.until(cx);
        let card = self
            .cards
            .iter_mut()
            .find(|c| c.about.as_ref() == Some(&about));
        let Some(card) = card else {
            self.add(alert, false, Some(about), cx);
            return;
        };
        card.more = Some(alert.clone());
        card.until = until;
        // Now, unless the pointer is on one: then once it's gone.
        self.unsorted = true;
        self.sort(cx);
        self.look_up(cx);
    }

    fn add(&mut self, alert: &Alert, sample: bool, about: Option<About>, cx: &mut Context<Self>) {
        let until = self.until(cx);
        self.next_id += 1;
        let intel = self.intel(&alert.note, false, cx);
        let way = way(&alert.note, intel.as_ref());
        self.cards.push(Card {
            intel,
            way,
            marks: Vec::new(),
            id: self.next_id,
            alert: alert.clone(),
            until,
            sample,
            about,
            more: None,
            gone: false,
        });
        if self.cards.len() > CARDS {
            let all = self.cards.iter();
            let all = all.map(|c| (self.open == Some(c.id), c.latest().good));
            self.cards.remove(goes(&all.collect::<Vec<_>>()));
        }
        self.look_up(cx);
        self.mark(cx);
        self.start(cx);
    }

    pub fn whisper(&mut self, lines: &[Whisper], cx: &mut Context<Self>) {
        let mut quiet = self.quiet.take().map_or_else(Vec::new, |q| q.lines);
        quiet.retain(|line| !lines.iter().any(|new| new.is_of(line)));
        quiet.extend(lines.iter().cloned());
        self.quiet = Some(Quiet {
            lines: quiet,
            until: self.until(cx),
        });
        self.start(cx);
    }

    /// One more was on an asteroid that the card may still have. It's no news:
    /// the card doesn't come back for it, nor stay longer.
    pub fn join(&mut self, says: &AsteroidSays, cx: &mut Context<Self>) {
        let quiet = self.quiet.as_mut();
        if quiet.is_some_and(|quiet| whispers::join(&mut quiet.lines, says)) {
            cx.notify();
        }
    }

    /// The holds go on filling while it's there, or are emptied.
    fn look_at_holds(&mut self, cx: &mut Context<Self>) {
        let Some(quiet) = &mut self.quiet else {
            return;
        };
        let crew = self.shared.crew.read(cx);
        let now = quiet.lines.iter().filter_map(|line| match line {
            Whisper::Hold(hold) => crew.still(hold, cx).map(Whisper::Hold),
            says => Some(says.clone()),
        });
        let now: Vec<Whisper> = now.collect();
        if now != quiet.lines {
            quiet.lines = now;
            cx.notify();
        }
        self.quiet.take_if(|quiet| quiet.lines.is_empty());
    }

    /// Who's held by now.
    fn look_at_tackled(&mut self, cx: &mut Context<Self>) {
        let is_held = self.is_held(cx);
        self.place_tackled(self.tackled.clone(), is_held, cx);
    }

    /// The cards there are now, after those `before`: while the pointer is on
    /// them (`is_held`), no other button is to come under it.
    fn place_tackled(&mut self, before: Vec<Warning>, is_held: bool, cx: &mut Context<Self>) {
        let cards = self.shared.tackled.read(cx).cards();
        // Without a window for them the desktop has told it all.
        let mut now = there_can_be(cards, Self::supported(cx));
        if !before.is_empty() && is_held {
            now = kept_in_place(&before, &now);
        }
        if now != self.tackled {
            self.set_tackled(now, cx);
        }
    }

    fn set_tackled(&mut self, now: Vec<Warning>, cx: &mut Context<Self>) {
        self.tackled = now;
        self.look_up(cx);
        if !self.tackled.is_empty() {
            self.start(cx);
        } else if self.is_empty() {
            self.close(cx);
        }
        cx.notify();
    }

    fn close_tackled(&mut self, pilot: &str, cx: &mut Context<Self>) {
        let tackled = self.shared.tackled.clone();
        tackled.update(cx, |t, cx| t.close(pilot, cx));
        // All of it is over, for who closed it knows.
        if self.warned.take_if(|warned| warned == pilot).is_some() {
            sound::hush_warning();
            if let Some(edge) = self.edge.take() {
                layer::remove(edge, cx);
            }
        }
        let others = self.tackled.iter().filter(|c| c.held.pilot() != pilot);
        // Whoever closes one has the pointer on it. The window can't say so now:
        // it's busy with the click.
        self.place_tackled(others.cloned().collect(), true, cx);
    }

    /// `pilot` was just tackled: `red` for the edge of the screen, too.
    pub fn warn_of(&mut self, pilot: String, red: bool, cx: &mut Context<Self>) {
        self.warned = Some(pilot.clone());
        if red {
            self.redden(pilot, cx);
        }
    }

    /// The edge of the screen they're on turns red, for a moment.
    fn redden(&mut self, pilot: String, cx: &mut Context<Self>) {
        if Self::supported(cx) != Some(true) {
            return;
        }
        let chosen = self.shared.config(cx).alerts.popup.screen.clone();
        let asked = cx.background_spawn(async move { chosen.or_else(eve_monitor::last_used) });
        let late = cx.background_executor().timer(ANSWER);
        cx.spawn(async move |this, cx| {
            let screen = match select(asked, pin!(late)).await {
                Either::Left((screen, _)) => screen,
                Either::Right(_) => None,
            };
            let opened = this.update(cx, |p, cx| {
                // Closed meanwhile.
                p.warned.as_ref().filter(|warned| **warned == pilot)?;
                let screens = layer::screens(cx).read(cx);
                let name = screens.pick(screen.as_deref())?.name.clone();
                let monitors = screens.monitors();
                let on = monitors.iter().find(|m| m.name == name)?;
                let options = layer::options_at(on, on.rect, cx)?;
                Some(cx.open_window(options, |_, cx| cx.new(|_| tackled::Edge)))
            });
            let Ok(Some(opened)) = opened else { return };
            let Ok(window) = opened.await else { return };
            let window: AnyWindowHandle = window.into();
            let _ = this.update(cx, |p, cx| {
                let is_closed = p.warned.as_ref() != Some(&pilot);
                if let Some(before) = p.edge.replace(window) {
                    layer::remove(before, cx);
                }
                if let Some(edge) = p.edge.take_if(|_| is_closed) {
                    layer::remove(edge, cx);
                }
            });
            cx.background_executor().timer(RED).await;
            let _ = window.update(cx, |_, window, _| window.remove_window());
            let _ = this.update(cx, |p, _| {
                p.edge
                    .take_if(|edge| edge.window_id() == window.window_id());
            });
        })
        .detach();
    }

    fn dismiss_quiet(&mut self, cx: &mut Context<Self>) {
        self.quiet = None;
        self.look_up(cx);
        if self.is_empty() {
            self.close(cx);
        }
        cx.notify();
    }

    fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.quiet.is_none() && self.tackled.is_empty()
    }

    /// Open their window, and look for those whose time is over.
    fn start(&mut self, cx: &mut Context<Self>) {
        if self.window.is_none() {
            self.open(cx);
        }
        if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if !matches!(this.update(cx, |p, cx| p.expire(cx)), Ok(true)) {
                    break;
                }
            }));
        }
        cx.notify();
    }

    /// What to draw for `note`, or all of it.
    fn intel(&self, note: &Notification, all: bool, cx: &App) -> Option<(usize, Rc<card::Card>)> {
        let known = self.shared.pilots.read(cx);
        let who = self.shared.standings.read(cx).known();
        let drawn = card::card(note, all, &who, |id| known.stats(id))?;
        let systems = &eve_data::universe().systems;
        let system = systems.iter().position(|s| Some(s.id) == note.system)?;
        Some((system, Rc::new(drawn)))
    }

    /// Put the worst first, by what's known by now, unless that moved what
    /// the pointer is on.
    fn sort(&mut self, cx: &mut Context<Self>) {
        if !self.unsorted || self.is_held(cx) {
            return;
        }
        self.unsorted = false;
        for i in 0..self.cards.len() {
            let more = self.cards[i].more.take();
            if let Some(more) = &more {
                self.cards[i].alert = more.clone();
            }
            let card = &self.cards[i];
            let all = self.open == Some(card.id);
            self.cards[i].intel = self.intel(&card.alert.note, all, cx);
            if more.is_some() {
                let card = &mut self.cards[i];
                card.way = way(&card.alert.note, card.intel.as_ref());
            }
        }
        self.mark(cx);
        cx.notify();
    }

    /// Only the cards take the pointer: whether it's on one.
    fn is_held(&self, cx: &mut Context<Self>) -> bool {
        self.window.is_some_and(|w| {
            w.update(cx, |_, window, _| window.is_window_hovered())
                .unwrap_or(false)
        })
    }

    /// Pilots are looked up while a card shows any, and portraits of my
    /// characters while one shows the way.
    fn look_up(&self, cx: &mut Context<Self>) {
        let any = self.cards.iter().any(|c| c.intel.is_some());
        let faces = self.cards.iter().any(|c| c.way.is_some());
        let (holds, tackled) = (self.quiet.is_some(), !self.tackled.is_empty());
        self.shared.pilots.update(cx, |known, cx| {
            match any {
                true => known.open(Viewer::Notifications, cx),
                false => known.close(Viewer::Notifications),
            }
            if !faces {
                known.close(Viewer::NotificationFaces);
            }
            if !holds {
                known.close(Viewer::NotificationHolds);
            }
            if !tackled {
                known.close(Viewer::NotificationTackled);
            }
        });
    }

    /// What the systems on each way show now, drawn again if that changed.
    fn mark(&mut self, cx: &mut Context<Self>) {
        if self.cards.iter().all(|c| c.way.is_none()) {
            return;
        }
        let known = self.shared.intel.read(cx).known.clone();
        let who = self.shared.standings.read(cx).known();
        let now = positions::now();
        let mut changed = false;
        for card in &mut self.cards {
            let mut marks =
                (card.way.as_ref()).map_or_else(Vec::new, |w| w.marks(&known, &who, now));
            let clear = card.intel.as_ref().is_some_and(|(_, drawn)| drawn.clear);
            if let Some(end) = marks.last_mut().filter(|_| clear) {
                *end = Some(route::cleared(*end, card.alert.note.time));
            }
            if let (Some(end @ None), false) =
                (marks.last_mut(), card.alert.note.contested.is_none())
            {
                *end = Some(Mark::Contested);
            }
            if marks != card.marks {
                card.marks = marks;
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// When one that shows from now on goes by itself.
    fn until(&self, cx: &Context<Self>) -> Instant {
        let secs = self.shared.config(cx).alerts.popup.secs.max(1);
        Instant::now() + Duration::from_secs(secs.into())
    }

    /// What a card says, while it's there.
    pub fn note(&self, id: usize) -> Option<&Notification> {
        let card = self.cards.iter().find(|c| c.id == id);
        card.map(|c| &c.alert.note)
    }

    /// The player saw what a card says: it isn't new in the feed.
    fn seen(&self, id: usize, cx: &mut Context<Self>) {
        let card = self.cards.iter().find(|c| c.id == id && !c.sample);
        if let Some(card) = card {
            let happened = self.shared.happened.clone();
            happened.update(cx, |h, cx| h.see_note(&card.alert.note, cx));
        }
    }

    /// Show a card's details, in place of another's.
    fn show_details(&mut self, id: usize, cx: &mut Context<Self>) {
        self.seen(id, cx);
        let until = self.until(cx);
        let before = self.open.replace(id);
        self.scroll = ScrollHandle::new();
        if let Some(card) = self.cards.iter_mut().find(|c| Some(c.id) == before) {
            card.until = until;
        }
        // All of this one now, and less of the other.
        self.unsorted = true;
        for i in 0..self.cards.len() {
            let card = &self.cards[i];
            if card.id == id || Some(card.id) == before {
                self.cards[i].intel = self.intel(&card.alert.note, card.id == id, cx);
            }
        }
        cx.notify();
    }

    /// Whether any is left.
    fn expire(&mut self, cx: &mut Context<Self>) -> bool {
        let before = (self.cards.len(), self.quiet.is_some());
        self.look_at_holds(cx);
        self.look_at_tackled(cx);
        // They stay while the pointer is on them.
        if !self.is_held(cx) {
            self.sort(cx);
            self.drop_gone(cx);
            let now = Instant::now();
            let open = self.open;
            self.cards.retain(|c| c.until > now || open == Some(c.id));
            self.quiet.take_if(|quiet| quiet.until <= now);
            self.show_waiting(cx);
        }
        let open = self.cards.iter().find(|c| self.open == Some(c.id));
        let age = open.map(|c| ago(positions::now() - c.alert.note.time));
        let age = age.unwrap_or_default();
        if age != self.age {
            self.age = age;
            cx.notify();
        }
        if self.is_empty() {
            self.close(cx);
            self.tick = None;
        }
        if (self.cards.len(), self.quiet.is_some()) != before {
            self.look_up(cx);
            cx.notify();
        }
        // Intel on the way ages.
        self.mark(cx);
        !self.is_empty()
    }

    fn dismiss(&mut self, id: usize, cx: &mut Context<Self>) {
        let card = self.cards.iter().find(|c| c.id == id);
        let about = card.and_then(|c| c.about.as_ref());
        if let Some(said) = about.and_then(|a| self.told.get_mut(a)) {
            said.dismissed = true;
        }
        self.seen(id, cx);
        self.cards.retain(|c| c.id != id);
        self.open.take_if(|open| *open == id);
        self.show_waiting(cx);
        self.look_up(cx);
        if self.is_empty() {
            self.close(cx);
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.window.take() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// Where the settings say now: a window can't be moved.
    fn place(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            self.moved = true;
            return;
        }
        self.close(cx);
        if !self.is_empty() {
            self.open(cx);
        }
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let settings = self.shared.config(cx).alerts.popup.clone();
        self.placed.clone_from(&settings);
        if settings.screen.is_some() {
            let screen = settings.screen.clone();
            // Chosen where there was room for it: not worth the wait to ask.
            self.open_on(screen, &HashMap::new(), settings, cx);
            return;
        }
        // Asked each time they show, and not in between: EVE may have
        // moved, and it costs nothing meanwhile.
        self.opening = true;
        let asked = cx.background_spawn(async { eve_monitor::desk() });
        let late = cx.background_executor().timer(ANSWER);
        cx.spawn(async move |this, cx| {
            let desk = match select(asked, pin!(late)).await {
                Either::Left((desk, _)) => desk,
                Either::Right(_) => Desk::default(),
            };
            let _ = this.update(cx, |p, cx| {
                p.opening = false;
                // Changed, or dismissed, meanwhile.
                if std::mem::take(&mut p.moved) || p.is_empty() {
                    p.place(cx);
                } else {
                    p.open_on(desk.eves, &desk.taken, settings, cx);
                }
            });
        })
        .detach();
    }

    /// Open them on the monitor `screen`, or on the first one if it isn't
    /// there.
    /// `taken`: by bars, by the screen's name, as far as it's known. The margins
    /// count from there.
    fn open_on(
        &mut self,
        screen: Option<String>,
        taken: &HashMap<String, Taken>,
        settings: PopupSettings,
        cx: &mut Context<Self>,
    ) {
        let screens = layer::screens(cx);
        let screen = screens.read(cx).pick(screen.as_deref()).cloned();
        let room = screen.as_ref().and_then(|s| {
            let taken = taken.get(&s.name).copied().unwrap_or_default();
            Some(place::left_of(screens.read(cx).rect(&s.name)?, taken))
        });
        let Some(display) = screen.and_then(|s| layer::display(&s.name, cx)) else {
            self.failed("no monitor to show it on", cx);
            return;
        };
        // It may be smaller than the one they were placed on.
        let at = room.map_or(settings.clone(), |room| place::within(&settings, room));
        let (side, edge) = (px(at.side as f32), px(at.edge as f32));
        let margin = Edges {
            top: edge,
            bottom: edge,
            left: side,
            right: side,
        };
        // For what's at the end to be on it, too.
        let high = room.map_or(size::POPUP_H, |room| {
            px(place::window_height(room.h, at.edge as i32) as f32)
        });
        let size = gpui::size(size::POPUP_W, high);
        let options = layer::options(
            "dopamisk-alerts",
            display,
            anchor(settings.spot),
            size,
            margin,
        );
        self.opening = true;
        let popups = cx.entity();
        let opened = cx.open_window(options, move |_, cx| {
            cx.new(|cx| PopupView::new(popups, settings.spot, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |p, cx| {
                p.opening = false;
                let moved = std::mem::take(&mut p.moved);
                match opened {
                    Ok(window) => {
                        p.window = Some(window.into());
                        p.trouble = None;
                        if p.is_empty() || moved {
                            p.place(cx);
                        }
                    }
                    Err(e) => {
                        eprintln!("Alerts: couldn't open the notification: {e:#}");
                        p.failed("the window couldn't be opened", cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The desktop says it instead, but for a sample: it's about ours.
    fn failed(&mut self, why: &str, cx: &mut Context<Self>) {
        #[cfg(unix)]
        for about in self.cards.iter().filter_map(|c| c.about.as_ref()) {
            // What's found out later isn't for another one.
            if let Some(said) = self.told.get_mut(about) {
                said.dismissed = true;
            }
        }
        for alert in self.waiting.drain(..).filter(|a| !a.desktop) {
            send_to_desktop(&alert);
        }
        if let Some(quiet) = self.quiet.take() {
            whisper_to_desktop(&quiet.lines);
        }
        let desktop = self.shared.config(cx).alerts.tackled.desktop;
        for card in std::mem::take(&mut self.tackled) {
            // Its sound has come: this says why.
            if card.stage == Stage::Held && !desktop {
                notify::send("Tackled", &tackled::label(&card), Urgency::Critical);
            }
            let pilot = card.held.pilot().to_string();
            (self.shared.tackled).update(cx, |t, cx| t.close(&pilot, cx));
        }
        for card in self.cards.drain(..) {
            if card.sample {
                let trouble = format!(
                    "Nothing shown: {why}. Until it can be, alerts are sent as desktop \
                     notifications."
                );
                self.trouble = Some(trouble.into());
            } else if !card.alert.desktop {
                // Not those sent there already.
                send_to_desktop(&card.alert);
            }
        }
        self.look_up(cx);
        cx.notify();
    }
}

/// The way from the nearest of my characters to what an intel card is
/// about, if there's one through gates.
fn way(note: &Notification, intel: Option<&(usize, Rc<card::Card>)>) -> Option<Rc<Way>> {
    let system = match (intel, note.contested.as_ref().map(|c| &c.timers[..])) {
        (Some((system, _)), _) => *system,
        (None, Some([timer])) => timer.system,
        _ => return None,
    };
    Way::new(note.nearest.as_ref()?, system).map(Rc::new)
}

pub fn send_to_desktop(alert: &Alert) {
    let (title, lines) = alert.note.on_desktop(positions::now());
    match alert.note.good {
        true => notify::send_good(&title, &lines, alert.urgency),
        false => notify::send(&title, &lines, alert.urgency),
    }
}

/// Where ours can't be shown.
pub fn whisper_to_desktop(lines: &[Whisper]) {
    let lines = whispers::in_words(lines);
    notify::send("Mining", &lines.join("\n"), Urgency::Low);
}

fn anchor(spot: Spot) -> Anchor {
    match spot {
        Spot::TopLeft => Anchor::TOP | Anchor::LEFT,
        Spot::Top => Anchor::TOP,
        Spot::TopRight => Anchor::TOP | Anchor::RIGHT,
        Spot::BottomLeft => Anchor::BOTTOM | Anchor::LEFT,
        Spot::Bottom => Anchor::BOTTOM,
        Spot::BottomRight => Anchor::BOTTOM | Anchor::RIGHT,
    }
}

struct PopupView {
    popups: Entity<Popups>,
    spot: Spot,
    _sub: Subscription,
}

impl PopupView {
    fn new(popups: Entity<Popups>, spot: Spot, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&popups, |_, _, cx| cx.notify());
        PopupView {
            popups,
            spot,
            _sub: sub,
        }
    }
}

/// What a card has under its title at first.
fn lines(card: &Card, brief: bool, t: &Tokens) -> Vec<AnyElement> {
    let mut lines = card.alert.note.lines(positions::now());
    if brief {
        lines.truncate(1);
    }
    let last = lines.len().saturating_sub(1);
    let lines = lines.into_iter().enumerate().map(|(i, line)| {
        div()
            .pt(size::S2)
            .pr(size::S12)
            .text_size(text::DETAIL)
            // Secondary is too faint on the hover fill.
            .text_color(color(t.text))
            .map(|d| {
                if i == last && !brief {
                    d.line_clamp(3).text_ellipsis()
                } else {
                    d.truncate()
                }
            })
            .child(line)
            .into_any_element()
    });
    lines.collect()
}

/// What the title's line of an intel card leaves for the way, between the
/// system's name and how far it is.
fn room(system: usize, place: Option<&str>, window: &Window, cx: &App) -> f32 {
    let mut style = window.text_style();
    style.font_family = font(cx);
    let wide = |text: String| {
        let run = style.to_run(text.len());
        let line = window
            .text_system()
            .shape_line(text.into(), text::DETAIL, &[run], None);
        f32::from(line.width)
    };
    let system = &eve_data::universe().systems[system];
    let security = rounded_security(system.security);
    let name = wide(system.name.clone()) + f32::from(size::S4) + wide(format!("{security:.1}"));
    let place = place.map_or(0., |p| wide(p.to_string()) + f32::from(size::S8));
    // The card's bar and border, the line's sides, the cross, and the gap
    // before the way.
    let sides = size::S2 + size::S8 + size::S4 + size::POPUP_CLOSE + size::S4 + size::S8;
    f32::from(size::POPUP_W - sides) - 2. - name - place
}

/// A portrait on a way, in pixels a side.
fn face_side(window: &Window) -> u32 {
    (route::FACE * window.scale_factor()).round() as u32
}

/// Which card goes where there are too many, the oldest first: whether it's
/// open, and good news. Good news goes before any other, also if it just came.
fn goes(cards: &[(bool, bool)]) -> usize {
    let good = cards.iter().position(|(open, good)| *good && !open);
    let oldest = || cards.iter().position(|(open, _)| !open);
    good.or_else(oldest).unwrap_or(0)
}

/// Where the cards are, as last laid out.
type Places = Rc<RefCell<Vec<Bounds<Pixels>>>>;

/// The bar at a card's left.
fn bar(ink: Hsla) -> Div {
    let bar = div().absolute().left_0().top_0().bottom_0();
    bar.w(size::S2).bg(ink)
}

/// Tells where the element it's put in is.
fn note_place(places: &Places) -> impl IntoElement {
    let places = places.clone();
    canvas(
        move |bounds, _, _| places.borrow_mut().push(bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// What a card says in a few words, for the screen reader: who turned out to
/// be a friend isn't counted any more.
fn title(note: &Notification, system: usize, drawn: &card::Card) -> String {
    let crowd = drawn.popup.crowd;
    let counts = note.origin == Origin::Intel && note.asked.is_empty();
    let said = crowd.said().filter(|_| counts && crowd.friends > 0);
    let system = &eve_data::universe().systems[system].name;
    said.map_or_else(|| note.title.clone(), |said| format!("{said} in {system}"))
}

/// Those of `cards` there can be: `supported` as [`Popups::supported`] has it.
fn there_can_be(cards: &[Warning], supported: Option<bool>) -> Vec<Warning> {
    match supported {
        Some(true) => cards.to_vec(),
        _ => Vec::new(),
    }
}

/// The cards there were, as high and in the order they were, with what's known
/// `now`. Whoever was caught since is after them, in short.
fn kept_in_place(before: &[Warning], now: &[Warning]) -> Vec<Warning> {
    let of = |old: &Warning| {
        let now = now.iter().find(|c| c.held.pilot() == old.held.pilot());
        Warning {
            is_full: old.is_full,
            has_line: old.has_line,
            steps: old.steps.clone(),
            ..now.unwrap_or(old).clone()
        }
    };
    let is_new = |card: &&Warning| !(before.iter()).any(|b| b.held.pilot() == card.held.pilot());
    let new = now.iter().filter(is_new).map(|card| Warning {
        is_full: false,
        has_line: card.stage == Stage::Away,
        steps: Vec::new(),
        ..card.clone()
    });
    before.iter().map(of).chain(new).collect()
}

impl PopupView {
    /// Whether the cards that aren't open have two lines: one is, or somebody
    /// is held.
    fn is_cut_short(&self, cx: &App) -> bool {
        let popups = self.popups.read(cx);
        popups.open.is_some() || !popups.tackled.is_empty()
    }

    /// Who's held.
    fn held(
        &self,
        i: usize,
        card: &Warning,
        places: &Places,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let (inside, border) = (color(t.surface_popup), color(t.border_popup));
        let frame = frame::backdrop(Cut::BottomRight, Some(inside), None, None, border);
        let shared = self.popups.read(cx).shared.clone();
        let content = tackled::content(card, &shared, &t, window, cx);
        let pilot = card.held.pilot().to_string();
        let cross = self.cross(
            ("close-tackled", i),
            &tackled::label(card),
            &t,
            move |p, cx| p.close_tackled(&pilot, cx),
        );
        div()
            .id(("tackled", i))
            .relative()
            .flex_none()
            .flex()
            .flex_col()
            .child(note_place(places))
            .child(frame)
            .child(bar(tackled::ink(card, &t)))
            .child(content)
            .child(cross)
            .into_any_element()
    }

    fn card(&self, card: &Card, places: &Places, window: &mut Window, cx: &mut App) -> AnyElement {
        let t = tokens(window, cx);
        let open = self.popups.read(cx).open;
        let shows_details = open == Some(card.id);
        // Room for the one that does, or for who's held.
        let brief = !shows_details && self.is_cut_short(cx);
        let (popups, id) = (self.popups.clone(), card.id);
        let website = card.alert.note.website.as_deref().map(mark);
        let title = SharedString::from(match &card.intel {
            Some((system, drawn)) => title(&card.alert.note, *system, drawn),
            None => card.alert.note.title.clone(),
        });
        let content = match &card.intel {
            Some((system, drawn)) => self.intel(card, *system, drawn, open, window, cx),
            None => div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                // Level with what's on the others.
                .pl(size::S2 + size::S8)
                .pt(size::S4)
                .pb(size::S8)
                .child(
                    div()
                        .flex_none()
                        // Level with the cross.
                        .line_height(size::POPUP_ROW)
                        // Clear of the cross.
                        .pr(size::S4 + size::POPUP_CLOSE + size::S4)
                        .text_size(text::BODY)
                        .text_color(color(t.text_strong))
                        .line_clamp(if brief { 1 } else { 2 })
                        .text_ellipsis()
                        .child(title.clone()),
                )
                .map(|d| {
                    if shows_details {
                        d.children(self.details(card, Vec::new(), window, cx))
                    } else if card.alert.note.contested.is_none() {
                        d.children(lines(card, brief, &t))
                    } else {
                        let way = card.way.as_deref().map(|way| {
                            let face = self.face(way, window, cx);
                            let words = match &face {
                                Some(_) => way.short(),
                                None => card.alert.note.place.clone(),
                            };
                            let room = room(way.end(), words.as_deref(), window, cx);
                            let strip = route::strip(card.id, way, &card.marks, face, room, &t);
                            (strip, words)
                        });
                        let note = &card.alert.note;
                        d.children(contested::lines(note, brief, way, positions::now(), &t))
                    }
                })
                // What it asks to be done is the press itself, and its button.
                .when(website.is_some() && !shows_details && !brief, |d| {
                    let shared = &self.popups.read(cx).shared;
                    let edit = UiRequest::EditAlert(card.id);
                    let actions = details::actions(&card.alert.note, edit, shared, cx);
                    d.children(actions.map(|a| div().flex_none().pt(size::S8).child(a)))
                }),
        };
        div()
            .id(("card", id))
            .relative()
            .flex()
            .flex_col()
            .child(note_place(places))
            .map(|d| {
                let frame = |hover, pressed| {
                    let (inside, border) = (color(t.surface_popup), color(t.border_popup));
                    frame::backdrop(Cut::BottomRight, Some(inside), hover, pressed, border)
                };
                if shows_details {
                    return d.min_h_0().child(frame(None, None));
                }
                d.flex_none()
                    // Its inks change with it.
                    .group(ROW)
                    .cursor_pointer()
                    .hover(|s| s)
                    .child(frame(Some(color(t.hover)), Some(color(t.pressed))))
                    .on_click(move |_, _, cx| match website {
                        // What it has to say is said: what's to be done is elsewhere.
                        Some(mark) => {
                            panel_bridge::request(UiRequest::LogInAgain(mark));
                            popups.update(cx, |p, cx| p.dismiss(id, cx));
                        }
                        None => popups.update(cx, |p, cx| p.show_details(id, cx)),
                    })
            })
            .child(bar(color(match card.alert.note.good {
                true => t.positive,
                false => t.warning,
            })))
            .child(content)
            .child(
                // The card under it isn't hovered or pressed with it.
                self.cross(("dismiss", id), &title, &t, move |p, cx| p.dismiss(id, cx))
                    .block_mouse_except_scroll(),
            )
            .into_any_element()
    }

    /// The one that needs nothing done. A press on it does nothing, and its
    /// cross is only there under the pointer.
    fn quiet(
        &self,
        quiet: &Quiet,
        places: &Places,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let ink = match whispers::any_full(&quiet.lines) {
            true => t.act_on,
            false => t.primary,
        };
        let (inside, border) = (color(t.surface_popup), color(t.border_popup));
        let frame = frame::backdrop(Cut::BottomRight, Some(inside), None, None, border);
        let shared = self.popups.read(cx).shared.clone();
        let content = whispers::content(&quiet.lines, &shared, &t, window, cx);
        let title = whispers::in_words(&quiet.lines).join(", ");
        let cross = self.cross(("dismiss-quiet", 0), &title, &t, Popups::dismiss_quiet);
        div()
            .id("quiet")
            .group(ROW)
            .relative()
            .flex_none()
            .flex()
            .flex_col()
            .child(note_place(places))
            .child(frame)
            .child(bar(color(ink)))
            .child(content)
            // The pointer is on the card there too, or it would go at once.
            .child(cross.invisible().group_hover(ROW, |s| s.visible()))
            .into_any_element()
    }

    /// What's in a system, as on the map. How far it is comes first: it's
    /// why it's here. As high as its rows are many, whatever is found out
    /// about them later.
    fn intel(
        &self,
        card: &Card,
        system: usize,
        drawn: &card::Card,
        open: Option<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let shows_details = open == Some(card.id);
        let card::Card {
            alerts,
            says,
            clear: is_clear,
            popup,
        } = drawn;
        let shared = self.popups.read(cx).shared.clone();
        let who = shared.standings.read(cx).known();
        let (t, map) = (tokens(window, cx), &shared.config(cx).map);
        let (tags, pictures) = (map.tags, map.pictures);
        let cut_short = self.is_cut_short(cx);
        let way = card.way.as_deref();
        let face = way.and_then(|way| self.face(way, window, cx));
        // The strip says from where, and the words how far: from whom too,
        // unless the portrait does.
        let place = match way {
            Some(way) if face.is_some() => way.short(),
            _ => card.alert.note.place.clone(),
        };
        let strip = way.map(|way| {
            // The way before whom it's from: those words may be cut.
            let short = way.short().or_else(|| place.clone());
            // And for the "…" after them, if they're cut.
            let cut = short
                .as_deref()
                .is_some_and(|s| place.as_deref() != Some(s));
            let short = short.map(|s| if cut { format!("{s} …") } else { s });
            let room = room(system, short.as_deref(), window, cx);
            route::strip(card.id, way, &card.marks, face, room, &t)
        });
        let copy = copied::line(&card.alert.note, &who).map(|_| {
            let (popups, id) = (self.popups.clone(), card.id);
            let button = Button::new("copy-intel", "Copy Intel")
                .small()
                .icon(icons::COPY)
                .act(
                    shared.copying.read(cx).act(&Of::Card(id)),
                    "Copying…",
                    "Copied",
                )
                .about(eve_data::universe().systems[system].name.clone())
                .tip("Paste it in an intel channel")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    popups.update(cx, |p, cx| p.copy_intel(id, cx));
                });
            // The card under it isn't hovered or pressed with it.
            div()
                .id(("copy", id))
                .block_mouse_except_scroll()
                .child(button)
        });
        shared.pilots.update(cx, |known, cx| {
            let look = Look {
                t: &t,
                now: positions::now(),
                data: eve_data::universe(),
                known,
                who: &who,
                viewer: Viewer::Notifications,
                tags,
                pictures,
                // They were all said at once.
                ages: false,
                links: shows_details,
                all: shows_details,
                keys: false,
            };
            let has_strip = strip.is_some();
            let title = line()
                // Clear of the cross.
                .pr(size::S4 + size::POPUP_CLOSE + size::S4)
                .gap(size::S8)
                .child(named(system, &look))
                // By how far it is: the name stays where it is.
                .children(strip.map(|s| s.ml_auto()))
                .children(place.map(|place| {
                    div()
                        .map(|d| {
                            if has_strip {
                                d.flex_initial()
                            } else {
                                d.flex_1()
                            }
                        })
                        .min_w_0()
                        .text_right()
                        .text_color(color(t.text_strong))
                        .child(Truncated::new(("place", card.id), place))
                }));
            let worst = tags.then(|| worst(&popup.pilots, &look)).flatten();
            let crowd = popup.crowd;
            let count = match card.alert.note.origin {
                // By the game's own flags, which may not agree.
                Origin::Grid if crowd.hostiles > 0 => {
                    let count = div().flex_none().text_color(color(t.text_strong));
                    Some(
                        count
                            .child(pilots(crowd.hostiles + crowd.friends))
                            .into_any_element(),
                    )
                }
                _ => intel_card::count(crowd, &t).map(|c| c.into_any_element()),
            };
            // The details say it below.
            let says = says.clone().filter(|_| !shows_details);
            let is_clear = *is_clear;
            let says = says.map(|s| Truncated::new(("says", card.id), s));
            let says = says.map(|s| {
                let ink = match is_clear {
                    true => t.text_secondary,
                    false => t.text_strong,
                };
                div().flex_1().min_w_0().text_color(color(ink)).child(s)
            });
            // A watcher's: "3 hostiles in Local, 1 joined".
            let note = &card.alert.note;
            let joined = note.facts.iter().find(|(what, _)| *what == "Joined");
            let joined = joined.map(|(_, names)| names.split(", ").count());
            let local = (note.origin == Origin::Website && count.is_some()).then(|| {
                let words = match joined {
                    Some(n) => format!("in Local, {n} joined"),
                    None => "in Local".to_string(),
                };
                div()
                    .flex_initial()
                    .min_w_0()
                    .text_color(color(t.text))
                    .child(Truncated::new(("local", card.id), words))
            });
            let count = count.or(says.map(|s| s.into_any_element()));
            let also = note.facts.iter().find(|(what, _)| *what == ALSO);
            let also = also.filter(|_| !shows_details).map(|(_, rats)| {
                let quiet = div().flex_initial().min_w_0();
                quiet
                    .text_color(color(t.text_secondary))
                    .child(Truncated::new(("also", card.id), rats.clone()))
            });
            let alerts = (!alerts.is_empty()).then(|| alert(alerts, &look));
            // The details have no fixed height: there it can have a line of its own.
            let has_line = is_clear || count.is_some() || alerts.is_some();
            let has_line = has_line || (shows_details && copy.is_some());
            let friendly = friendly(crowd, &t).map(|f| f.pr(size::S4));
            let summary = has_line.then(|| {
                let from = card.alert.note.source();
                line()
                    .gap(size::S8)
                    .child(source_mark("from", &from, None, None, &t))
                    .children(is_clear.then(|| div().flex_none().child(clear(&t))))
                    .children(count)
                    .children(local)
                    .children(also)
                    .children(alerts)
                    // After those: they may come later, and nothing moves. Beside
                    // the button the tag goes where there's no room: it wraps then.
                    .children(worst.map(|worst| {
                        if copy.is_none() {
                            return div().flex_none().child(worst);
                        }
                        let room = div().flex().flex_wrap().flex_1().min_w_0();
                        room.h(size::POPUP_ROW)
                            .overflow_hidden()
                            .child(div().h_full())
                            .child(div().flex().h_full().items_center().child(worst))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(size::S4)
                            .ml_auto()
                            .children(friendly)
                            .children(copy),
                    )
            });
            let head = 1 + usize::from(summary.is_some());
            let rows = match !cut_short || shows_details {
                true => intel_card::rows(popup, system, &look, window, cx).0,
                false => Vec::new(),
            };
            let high = size::S4 * 2.
                + size::POPUP_ROW * (head + rows.len()) as f32
                + if rows.is_empty() {
                    Pixels::ZERO
                } else {
                    size::LINE + size::S4
                };
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .pl(size::S2)
                .py(size::S4)
                .text_size(text::DETAIL)
                .text_color(color(t.text))
                .child(title)
                .children(summary)
                .when(!rows.is_empty(), |d| {
                    let line = div().h(size::LINE).flex_none().bg(color(t.divider));
                    d.child(line.mb(size::S4))
                })
                .map(|d| match shows_details {
                    true => d.children(self.details(card, rows, window, cx)),
                    false => d.h(high).children(rows),
                })
        })
    }

    /// What a card has under its title once it's clicked, below `rows`.
    fn details(
        &self,
        card: &Card,
        rows: Vec<AnyElement>,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let note = &card.alert.note;
        let scroll = &self.popups.read(cx).scroll;
        // Level with the words of the rows, where there are any.
        let inset = size::S8;
        let has_rows = !rows.is_empty();
        let known = div()
            .id("details")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(rows)
            .child(
                div()
                    .pt(size::S4)
                    .pr(size::S12)
                    .when(card.intel.is_some(), |d| d.pl(inset))
                    .child(details::details(note, has_rows, window, cx)),
            );
        let known = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(known)
            .vertical_scrollbar(scroll);
        let shared = &self.popups.read(cx).shared;
        let actions = details::actions(note, UiRequest::EditAlert(card.id), shared, cx);
        let actions = actions.map(|a| {
            let inset = if card.intel.is_some() {
                inset
            } else {
                Pixels::ZERO
            };
            div().flex_none().pt(size::S4).pl(inset).child(a)
        });
        let actions = actions.map(|a| a.into_any_element());
        [known.into_any_element()]
            .into_iter()
            .chain(actions)
            .collect()
    }

    /// The portrait of the character a way is from, if it's there.
    fn face(&self, way: &Way, window: &Window, cx: &App) -> Option<Arc<RenderImage>> {
        let picture = self.portrait(way, cx)?;
        let pilots = self.popups.read(cx).shared.pilots.read(cx);
        match pilots.drawn(picture, face_side(window)) {
            Drawn::There(face) => Some(face),
            _ => None,
        }
    }

    /// Whose portrait it is, if the map's options want them.
    fn portrait(&self, way: &Way, cx: &App) -> Option<Picture> {
        let shared = &self.popups.read(cx).shared;
        let wanted = way.nearest.character && shared.config(cx).map.portraits;
        let logins = shared.logins.read(cx).known.logins();
        let login = logins
            .iter()
            .find(|l| wanted && l.name == way.nearest.name)?;
        Some(Picture::Pilot(login.id))
    }

    /// Have what isn't known yet of the pilots shown looked up.
    fn look_up(&self, cards: &[Card], window: &Window, cx: &mut App) {
        let popups = self.popups.read(cx);
        let shown: Vec<(&Popup, bool)> = (cards.iter())
            .filter_map(|c| Some((&c.intel.as_ref()?.1.popup, popups.open == Some(c.id))))
            .collect();
        // Whoever looks at a friend wants their tags as well.
        let open = cards.iter().find(|c| popups.open == Some(c.id));
        let friends = open.and_then(|c| Some(&c.intel.as_ref()?.1.popup.friends[..]));
        let side = (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32;
        let pilots = popups.shared.pilots.clone();
        let (viewer, map) = (Viewer::Notifications, &popups.shared.config(cx).map);
        if let Some(missing) =
            pilots
                .read(cx)
                .missing(viewer, &shown, friends.unwrap_or_default(), map, side)
        {
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(viewer, missing, cx)));
        }
        // The portraits on the ways.
        let side = face_side(window);
        let mut faces: Vec<(Picture, u32)> = (cards.iter())
            .filter_map(|c| self.portrait(c.way.as_deref()?, cx))
            .map(|picture| (picture, side))
            .collect();
        if faces.is_empty() {
            return;
        }
        faces.sort_by_key(|(picture, _)| format!("{picture:?}"));
        faces.dedup();
        let pilots = self.popups.read(cx).shared.pilots.clone();
        let viewer = Viewer::NotificationFaces;
        if let Some(missing) = pilots.read(cx).missing_pictures(viewer, faces) {
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(viewer, cx);
                    p.want(viewer, missing, cx);
                })
            });
        }
    }

    /// What dismisses a card, at its top right.
    fn cross(
        &self,
        id: (&'static str, usize),
        title: &str,
        t: &Tokens,
        dismiss: impl Fn(&mut Popups, &mut Context<Popups>) + 'static,
    ) -> gpui_base::Button {
        let popups = self.popups.clone();
        gpui_base::Button::new(id)
            .accessibility_label(format!("Dismiss: {title}"))
            .absolute()
            .top(size::S4)
            .right(size::S4)
            .flex()
            .items_center()
            .justify_center()
            .size(size::POPUP_CLOSE)
            .cursor_pointer()
            .text_color(color(t.text))
            .hover(|s| s.bg(color(t.selected)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .child(Icon::new(icons::REMOVE).size(size::ICON))
            .on_click(move |_, _, cx| popups.update(cx, &dismiss))
    }
}

impl Render for PopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let places = Places::default();
        let cards = self.popups.read(cx).cards.clone();
        self.look_up(&cards, window, cx);
        let held = self.popups.read(cx).tackled.clone();
        let shared = self.popups.read(cx).shared.clone();
        tackled::look_up(&held, &shared, window, cx);
        let held = held.iter().enumerate();
        let held: Vec<AnyElement> = held
            .map(|(i, card)| self.held(i, card, &places, window, cx))
            .collect();
        let rest = cards
            .iter()
            .map(|card| self.card(card, &places, window, cx));
        let mut cards: Vec<AnyElement> = held.into_iter().chain(rest).collect();
        // Past those that wait for a click: it comes and goes by itself.
        let quiet = self.popups.read(cx).quiet.clone();
        cards.extend(quiet.map(|quiet| self.quiet(&quiet, &places, window, cx)));
        // A new one comes at the far end: those there stay where they are,
        // for a click to land on the one it was meant for.
        if self.spot.is_bottom() {
            cards.reverse();
        }
        // Laid out after them.
        let take_clicks = canvas(
            move |_, window, _| window.set_input_region(Some(&places.borrow())),
            |_, _, _, _| {},
        );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(size::S8)
            .font_family(font(cx))
            .when(self.spot.is_bottom(), |d| d.justify_end())
            .children(cards)
            .child(take_clicks.absolute().size_0())
            // gpui keeps the pointer's last place once it's gone, and takes
            // it to be at the top left before it ever came: what's there
            // would look hovered. Drawn again when this changes.
            .when(!window.is_window_hovered(), |d| {
                d.child(div().absolute().inset_0().occlude())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_card_of_a_tackle_where_there_can_be_none() {
        let mut tackles = crate::tackled::Tackles::default();
        tackles.held("Mia Hart", "Sabre [CORP] [Rook Dane]", None, 100);
        let card = Warning {
            held: crate::tackled::held::Held::new(tackles.of("Mia Hart").unwrap(), None),
            stage: Stage::Held,
            is_full: true,
            has_line: true,
            steps: Vec::new(),
            when: String::new(),
            is_in_front: false,
        };
        let cards = [card];
        assert_eq!(there_can_be(&cards, Some(true)), cards);
        assert_eq!(there_can_be(&cards, Some(false)), []);
        assert_eq!(there_can_be(&cards, None), [], "not known yet");
    }

    #[test]
    fn cards_stay_put_under_the_pointer() {
        let mut tackles = crate::tackled::Tackles::default();
        tackles.held("Ben Holt", "Rook Dane", None, 100);
        tackles.held("Mia Hart", "Sabre [CORP] [Rook Dane]", None, 100);
        let card = |pilot: &str, is_full: bool, step: &str| Warning {
            held: crate::tackled::held::Held::new(tackles.of(pilot).unwrap(), None),
            stage: Stage::Held,
            is_full,
            has_line: is_full,
            steps: vec![step.into()],
            when: "5s".into(),
            is_in_front: false,
        };
        let before = [Warning {
            has_line: false,
            when: "4s".into(),
            ..card("Ben Holt", true, "Any ship.")
        }];
        // Their ship is known now, and somebody else was caught.
        let now = [card("Mia Hart", true, "Hulk."), card("Ben Holt", false, "")];
        let kept = kept_in_place(&before, &now);
        let of = |c: &Warning| {
            let pilot = c.held.pilot().to_string();
            (
                pilot,
                c.is_full,
                c.has_line,
                c.steps.clone(),
                c.when.clone(),
            )
        };
        let ben = (
            "Ben Holt".into(),
            true,
            false,
            vec!["Any ship.".into()],
            "5s".into(),
        );
        let mia = ("Mia Hart".into(), false, false, Vec::new(), "5s".into());
        assert_eq!(kept.iter().map(of).collect::<Vec<_>>(), [ben, mia]);
    }

    #[test]
    fn good_news_pushes_nothing_out() {
        let (red, green, open) = ((false, false), (false, true), (true, false));
        assert_eq!(goes(&[red, red, red, green]), 3, "it just came");
        assert_eq!(goes(&[red, green, red, red]), 1);
        assert_eq!(goes(&[red, red, red, red]), 0);
        assert_eq!(goes(&[open, red, red, red]), 1);
        assert_eq!(goes(&[(true, true), red, red, red]), 1, "it's being read");
    }
}
