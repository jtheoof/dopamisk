//! The list of what happened lately (docs/design.md, Feed), beside the dock and over the map's side. Each time it's shown is
//! a new [`FeedList`]: what's in it then has been seen, and what's new stays
//! above the rest until it's shown again.
//!
//! What comes meanwhile is new until the pointer is over the list: it may
//! be open where nobody looks.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement,
    KeyDownEvent, MouseMoveEvent, Pixels, Render, Subscription, Task, Window,
};

use super::entry::{self, State};
use crate::alerts::rules::{Rule, When};
use crate::config::{Config, FeedIntel, FeedSettings, IntelFeed, Near};
use crate::eve_data;
use crate::feed::{Entry, Kind};
use crate::intel::popup::Popup;
use crate::intel::positions::now;
use crate::intel::range::label;
use crate::panel::app::show_screen;
use crate::panel::eve_notifications::Lacks;
use crate::panel::kit::{
    column, icons, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, Link, Note, Tip as _,
    Tone,
};
use crate::panel::pilots::Viewer;
use crate::panel::screens::intel_card::{age, Look};
use crate::panel::screens::intel_rows::{
    self, elsewhere, no_intel, nothing_near, options_button, Pointer, Rows,
};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// How often the ages are looked at.
const TICK: Duration = Duration::from_secs(1);
/// The pilots of the first entries looked up, for the worst tag: as many as
/// there's an allowance for at once.
const TAGGED: usize = 30;

/// Where it's shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Dock,
    Map,
}

pub enum Event {
    /// Show this system, on the map it's over.
    Pick(usize),
    /// Put the list away.
    Close,
    /// Show it in a window instead.
    Window,
}

impl EventEmitter<Event> for FeedList {}

/// Which intel and kills are listed, in one choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Alerts,
    /// Not everywhere: that's all of it.
    Near(Near, u32),
    All,
}

impl Pick {
    fn of(config: &Config) -> Pick {
        let feed = &config.intel.feed;
        match (config.feed.intel, feed.near) {
            (FeedIntel::Alerts, _) => Pick::Alerts,
            (FeedIntel::All, _) | (_, Near::Everywhere) => Pick::All,
            (_, Near::Jumps) => Pick::Near(Near::Jumps, feed.jumps),
            (_, near) => Pick::Near(near, 0),
        }
    }

    fn set(self, config: &mut Config) {
        config.feed.intel = match self {
            Pick::Alerts => FeedIntel::Alerts,
            Pick::Near(..) => FeedIntel::Near,
            Pick::All => FeedIntel::All,
        };
        if let Pick::Near(near, jumps) = self {
            config.intel.feed.near = near;
            if near == Near::Jumps {
                config.intel.feed.jumps = jumps;
            }
        }
    }

    fn label(self) -> String {
        match self {
            Pick::Alerts => "Only My Alerts".into(),
            Pick::All => "All Intel".into(),
            Pick::Near(Near::Jumps, jumps) => format!("Intel {}", label(Near::Jumps, jumps)),
            Pick::Near(near, jumps) => format!("Intel in {}", label(near, jumps)),
        }
    }
}

fn picks(config: &Config) -> Vec<Choice<Pick>> {
    let near = near_choices(&config.intel.feed).into_iter();
    let near = near.filter(|(near, _)| *near != Near::Everywhere);
    let near = near.map(|(near, jumps)| Pick::Near(near, jumps));
    [Pick::Alerts]
        .into_iter()
        .chain(near)
        .chain([Pick::All])
        .map(|pick| Choice::new(pick, pick.label()))
        .collect()
}

/// What's listed now, for what follows it.
pub fn chosen(config: &Config) -> String {
    Pick::of(config).label()
}

/// The choices of jumps, the farthest first.
const JUMPS: [u32; 4] = [9, 7, 5, 3];

/// How near, with a jumps of 0 where it doesn't count.
fn near_choices(options: &IntelFeed) -> Vec<(Near, u32)> {
    let mut choices = vec![(Near::Everywhere, 0), (Near::Regions, 0), (Near::Map, 0)];
    let mut jumps = JUMPS.to_vec();
    // Set to another by hand, in the file.
    if options.near == Near::Jumps && !jumps.contains(&options.jumps) {
        jumps.push(options.jumps);
        jumps.sort_by(|a, b| b.cmp(a));
    }
    choices.extend(jumps.into_iter().map(|n| (Near::Jumps, n)));
    choices
}

type Get = fn(&FeedSettings) -> bool;
type Set = fn(&mut FeedSettings, bool);

/// The kinds that can be left out.
const KINDS: [(&str, Kind, Get, Set); 5] = [
    (
        "Intel",
        Kind::Intel,
        |f| f.show_intel,
        |f, on| f.show_intel = on,
    ),
    (
        "Kills",
        Kind::Kill,
        |f| f.show_kills,
        |f, on| f.show_kills = on,
    ),
    (
        "Threats",
        Kind::Threat,
        |f| f.show_threats,
        |f, on| f.show_threats = on,
    ),
    (
        "EVE Notifications",
        Kind::Eve,
        |f| f.show_eve,
        |f, on| f.show_eve = on,
    ),
    (
        "Dopamisk",
        Kind::Dopamisk,
        |f| f.show_dopamisk,
        |f, on| f.show_dopamisk = on,
    ),
];

/// A row of the list.
enum Line {
    Group(&'static str),
    Entry(Rc<Entry>),
    /// The blank below the last, for those above to stay in their places.
    Blank(Pixels),
}

const UNSEEN: &str = "New";
const SEEN: &str = "Seen Before";

impl intel_rows::Row for Line {
    fn key(line: &Rc<Self>) -> usize {
        match &**line {
            Line::Group(UNSEEN) => usize::MAX,
            Line::Group(_) => usize::MAX - 1,
            Line::Blank(_) => usize::MAX - 2,
            Line::Entry(entry) => entry.id as usize,
        }
    }
}

pub struct FeedList {
    shared: Shared,
    place: Place,
    which: Choices<Choice<Pick>>,
    options_open: bool,
    rows: Rows<Line>,
    /// How high they were when last drawn, where that counts.
    high: Pixels,
    /// The blank there was below them when the pointer came to hold them,
    /// and whether they're to stay as high as they were.
    blank: Option<Pixels>,
    same_height: bool,
    /// Those in the list, to keep the ones that say the same.
    lines: HashMap<usize, Rc<Line>>,
    listed: Rc<Vec<Rc<Entry>>>,
    /// Those above the rest, whether they're seen since or not.
    unseen: HashSet<u64>,
    /// The entry whose details show, and what had the keyboard then.
    open: Option<u64>,
    back: Option<FocusHandle>,
    /// The system picked on the map, and the entry that was pressed for it.
    picked: Option<usize>,
    pressed: Option<u64>,
    /// The ages in sight, as drawn last.
    ages: Vec<String>,
    pointer: Pointer,
    /// What the keyboard is on inside the list.
    focus: FocusHandle,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl FeedList {
    pub fn new(shared: &Shared, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (which, pick) = Choices::new(window, cx, |this: &mut Self, pick: Pick, _, cx| {
            this.shared.edit(cx, move |c| pick.set(c));
            // What's asked for shows at once, whatever is pointed at.
            this.rows.go_to_top();
            (this.pointer.moved, this.pointer.at, this.blank) = Default::default();
        });
        let viewer = viewer(place);
        let subs = vec![
            pick,
            cx.observe(&shared.happened, |this, _, cx| this.changed(cx)),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.show_choice(window, cx);
                cx.notify();
            }),
            // More about the pilots shown.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
            cx.observe(&shared.standings, |_, _, cx| cx.notify()),
            // Whose notifications EVE lets be read.
            cx.observe(&shared.logins, |this, _, cx| {
                if this.options_open {
                    cx.notify();
                }
            }),
            // Why nothing is there may be another.
            cx.observe(&shared.intel, |this, _, cx| {
                if this.listed.is_empty() {
                    cx.notify();
                }
            }),
            cx.on_release(move |this, cx| {
                this.shared
                    .pilots
                    .update(cx, |known, _| known.close(viewer));
            }),
        ];
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let there = this.update(cx, |this: &mut Self, cx| this.tick(cx));
            if there.is_err() {
                break;
            }
        });
        let mut list = FeedList {
            shared: shared.clone(),
            place,
            which,
            options_open: false,
            rows: Rows::new(false, cx).hold_at_top(),
            high: Pixels::ZERO,
            blank: None,
            same_height: false,
            lines: HashMap::new(),
            listed: Rc::default(),
            unseen: HashSet::new(),
            open: None,
            back: None,
            picked: None,
            pressed: None,
            ages: Vec::new(),
            pointer: Pointer::default(),
            focus: cx.focus_handle(),
            _tick: tick,
            _subs: subs,
        };
        list.show_choice(window, cx);
        list.update(cx);
        let all: Vec<u64> = list.listed.iter().map(|e| e.id).collect();
        list.see(all, cx);
        list
    }

    /// Put the keyboard on the choice of what's listed.
    pub fn focus_choice(&self, window: &mut Window, cx: &mut App) {
        let focus = self.which.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// The map shows this system.
    pub fn set_picked(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        if self.picked != system {
            self.picked = system;
            cx.notify();
        }
    }

    /// One entry is picked, not all those of the system.
    fn picked_entry(&self) -> Option<u64> {
        let picked = self.picked?;
        let mut here = self.listed.iter().filter(|e| e.system == Some(picked));
        let first = here.next()?.id;
        let pressed = here.find(|e| Some(e.id) == self.pressed);
        match Some(first) == self.pressed {
            true => Some(first),
            false => Some(pressed.map_or(first, |e| e.id)),
        }
    }

    /// How high the entries are with all of them in sight.
    fn height(&self, window: &Window, cx: &App) -> Pixels {
        let who = self.shared.standings.read(cx).known();
        let is_group = |line: &&Rc<Line>| matches!(***line, Line::Group(_));
        let groups = self.lines.values().filter(is_group).count();
        let groups = size::POPUP_ROW * groups as f32;
        let entries = self.listed.iter().map(|e| match self.open == Some(e.id) {
            true => (self.rows.height_of(e.id as usize)).unwrap_or(window.viewport_size().height),
            false => entry::height(e, &who),
        });
        entries.fold(groups, |sum, high| sum + high)
    }

    fn show_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        let (picks, pick) = (picks(config), Pick::of(config));
        self.which.set(picks, Some(&pick), window, cx);
    }

    /// Something happened, or something else is listed.
    fn changed(&mut self, cx: &mut Context<Self>) {
        if Rc::ptr_eq(self.shared.happened.read(cx).entries(), &self.listed) {
            return;
        }
        if !self.listed.is_empty() && self.pointer.holds(Instant::now()) {
            self.pointer.waiting.get_or_insert_with(Instant::now);
        } else {
            self.update(cx);
        }
    }

    /// Show what's listed now.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        let happened = self.shared.happened.read(cx);
        self.listed = happened.entries().clone();
        let there: HashSet<u64> = self.listed.iter().map(|e| e.id).collect();
        self.unseen.retain(|id| there.contains(id));
        let unseen = there.iter().filter(|id| happened.is_new(**id));
        self.unseen.extend(unseen);
        self.open.take_if(|id| !there.contains(id));
        let (new, seen): (Vec<_>, Vec<_>) =
            (self.listed.iter()).partition(|e| self.unseen.contains(&e.id));
        // With nothing new there's nothing to tell apart.
        let groups = !new.is_empty();
        let group = |title, entries: Vec<&Rc<Entry>>| {
            let title = (groups && !entries.is_empty()).then_some(Line::Group(title));
            let entries = entries.into_iter().map(|e| Line::Entry(e.clone()));
            title.into_iter().chain(entries.collect::<Vec<_>>())
        };
        // Pointed at, they stay where they are, whatever comes above them.
        if self.pointer.at.is_some() && !self.rows.is_empty() && self.blank.is_none() {
            (self.blank, self.same_height) = (Some(self.rows.blank()), true);
        }
        let blank = self.blank.filter(|blank| *blank > Pixels::ZERO);
        let lines: Vec<Rc<Line>> = group(UNSEEN, new)
            .chain(group(SEEN, seen))
            .chain(blank.map(Line::Blank))
            .map(|line| {
                let line = Rc::new(line);
                let key = <Line as intel_rows::Row>::key(&line);
                match (self.lines.get(&key), &*line) {
                    (Some(old), Line::Group(_)) => old.clone(),
                    (Some(old), Line::Entry(entry)) if says(old, entry) => old.clone(),
                    _ => line,
                }
            })
            .collect();
        self.lines = (lines.iter())
            .map(|line| (<Line as intel_rows::Row>::key(line), line.clone()))
            .collect();
        let height = size::POPUP_ROW + size::LIST_ROW + size::S4 + size::LINE;
        self.rows.set(lines, height, self.pointer.at);
        cx.notify();
    }

    /// The pointer left: nothing has to stay in its place any more.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        (self.pointer.moved, self.pointer.at) = (None, None);
        let blank = self.blank.take().is_some();
        if self.rows.let_go() || blank || self.pointer.waiting.is_some() {
            self.update(cx);
        }
    }

    fn see(&self, ids: Vec<u64>, cx: &mut Context<Self>) {
        let happened = self.shared.happened.clone();
        happened.update(cx, |happened, cx| happened.see(ids, cx));
    }

    /// The player looks at the list: they see what's in sight.
    fn see_in_sight(&self, cx: &mut Context<Self>) {
        let happened = self.shared.happened.read(cx);
        let ids: Vec<u64> = (self.rows.in_sight())
            .filter_map(|line| match line {
                Line::Entry(entry) => Some(entry.id),
                _ => None,
            })
            .filter(|&id| happened.is_new(id))
            .collect();
        if !ids.is_empty() {
            self.see(ids, cx);
        }
    }

    /// Once a second: draw again only if an age in sight says otherwise.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.pointer.waiting.is_some() && !self.pointer.holds(Instant::now()) {
            self.update(cx);
        }
        let now = now();
        let ages = (self.rows.in_sight()).filter_map(|line| match line {
            Line::Entry(entry) => Some(age(now - entry.time)),
            _ => None,
        });
        let ages = ages.collect();
        if self.ages != ages {
            self.ages = ages;
            cx.notify();
        }
    }

    /// Whether an entry opens in place: over the map, only what the map
    /// doesn't have.
    fn opens(&self, entry: &Entry) -> bool {
        let on_map = |s: usize| eve_data::universe().systems[s].map.is_some();
        self.place != Place::Map || !entry.system.is_some_and(on_map)
    }

    /// An entry was pressed: show its system on the map, or its details.
    fn press(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.see(vec![id], cx);
        self.same_height = false;
        let Some(entry) = self.listed.iter().find(|e| e.id == id) else {
            return;
        };
        if let (false, Some(system)) = (self.opens(entry), entry.system) {
            (self.pressed, self.open) = (Some(id), None);
            cx.emit(Event::Pick(system));
        } else {
            self.open = (self.open != Some(id)).then_some(id);
            self.back = window.focused(cx);
        }
        // Its details leave it less room: in sight again once that's drawn.
        let list = cx.entity();
        window.on_next_frame(move |window, cx| {
            list.update(cx, |_, cx| cx.notify());
            window.on_next_frame(move |_, cx| {
                list.update(cx, |list, cx| {
                    list.rows.reveal(id as usize);
                    cx.notify();
                });
            });
        });
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let plain = !ev.keystroke.modifiers.modified();
        if plain && ev.keystroke.key == "escape" && self.open.take().is_some() {
            cx.stop_propagation();
            if let Some(back) = self.back.take() {
                window.focus(&back, cx);
            }
            cx.notify();
        } else {
            self.see_in_sight(cx);
        }
    }
}

/// Whether `line` is for `entry` as it is now.
fn says(line: &Line, entry: &Rc<Entry>) -> bool {
    matches!(line, Line::Entry(old) if Rc::ptr_eq(old, entry))
}

fn viewer(place: Place) -> Viewer {
    match place {
        Place::Dock => Viewer::DockFeed,
        Place::Map => Viewer::MapFeed,
    }
}

/// Why there can't be any intel with "Only My Alerts", if that's so. And
/// whether Alerts can help.
pub fn no_alerts(shared: &Shared, cx: &App) -> Option<(&'static str, bool)> {
    let config = shared.config(cx);
    if config.feed.intel != FeedIntel::Alerts {
        return None;
    }
    let intel = |r: &Rule| matches!(r.when, When::Intel(_)) && r.when.problem().is_none();
    if shared.status.read(cx).one_window {
        return Some(("Alerts need Dopamisk running", false));
    }
    (!config.alerts.active().any(intel)).then_some(("No alert for intel is on", true))
}

impl FeedList {
    fn title(&self, t: &Tokens, cx: &mut Context<Self>) -> Div {
        let dock = self.place == Place::Dock;
        let close = Button::icon_only("close", icons::REMOVE, "Hide Feed")
            .map(|b| if dock { b.bare() } else { b })
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close)));
        let open = Button::icon_only("window", icons::WINDOW, "Open in a Window")
            .bare()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Window)));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .px(size::S12)
            .text_color(color(t.text_strong))
            .map(|d| match dock {
                // As a window's own.
                true => d
                    .h(size::NAV_ROW)
                    .border_b_1()
                    .border_color(color(t.divider))
                    .text_size(text::HEADER)
                    .child(icons::history().size(size::LOGO)),
                false => d.pt(size::S8).text_size(text::BODY),
            })
            .child(div().flex_1().child("Feed"))
            .when(dock, |d| d.child(open))
            .child(close)
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let config = self.shared.config(cx);
        // Over the map the longest are cut off, and its popups follow it.
        let tip = (self.place == Place::Map).then(|| {
            let chosen = chosen(config);
            match config.map.popups {
                true => format!("Listed here, and opens cards by itself: {chosen}"),
                false => format!("Listed here: {chosen}"),
            }
        });
        let which = div()
            .id("which")
            .when_some(tip, |d, tip| d.tip(tip))
            .child(Dropdown::new(&self.which).accessibility_label("Intel Listed"));
        intel_rows::toolbar().child(intel_rows::field(which)).child(
            options_button(self.options_open).on_click(cx.listener(|this, _, _, cx| {
                let open = !this.options_open;
                this.options_open = open;
                cx.notify();
            })),
        )
    }

    fn options(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        let feed = &self.shared.config(cx).feed;
        let boxes = KINDS.map(|(label, kind, get, set)| {
            let shared = self.shared.clone();
            Checkbox::new(label)
                .icon(entry::icon(kind))
                .label(label)
                .checked(get(feed))
                .on_change(move |on, _, cx| shared.edit(cx, move |c| set(&mut c.feed, on)))
        });
        // The map on its own has no alerts.
        let has_alerts = !self.shared.status.read(cx).one_window;
        let always = has_alerts.then(|| {
            div()
                .h(size::LIST_ROW)
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child("What other alerts ask for is always listed.")
        });
        // Nothing to say before it's known, or while they're not asked for.
        let lacks = Lacks::of(&self.shared.logins.read(cx).known);
        let lacks = lacks.filter(|_| self.options_open && feed.show_eve);
        let lacks = lacks.map(|lacks| {
            let says = match &lacks {
                Lacks::Login => "EVE's notifications need a character logged in with EVE.".into(),
                lacks => lacks.says(),
            };
            let link = Link::to("eve-logins", lacks.link(), |cx| {
                show_screen("Characters", cx)
            });
            column(size::S2)
                .child(Note::new(says, Tone::Secondary).dense())
                .child(div().flex().text_size(text::DETAIL).child(link))
        });
        self.options_open.then(|| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(size::S12)
                .pb(size::S8)
                .child(div().flex().flex_wrap().gap_x(size::S16).children(boxes))
                .children(always)
                .children(lacks)
        })
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.rows.is_empty() {
            return self.nothing(cx);
        }
        let list = cx.entity();
        let draw = move |line: &Rc<Line>, window: &mut Window, cx: &mut App| {
            draw_line(&list, line, window, cx)
        };
        self.rows
            .element("feed", draw, window, cx)
            .on_scroll(cx.listener(|this, _, _, _| this.rows.scrolled()))
            // Nothing to draw again for either.
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                this.pointer.moved = Some(Instant::now());
                this.pointer.at = Some(ev.position.y);
                this.see_in_sight(cx);
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.let_go(cx);
                }
            }))
            .into_any_element()
    }

    /// Why nothing is listed, and what to do about it.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let happened = self.shared.happened.read(cx);
        let (left_out, near) = (happened.left_out(), happened.range().near);
        let threats = happened.hides_threats();
        let off = no_alerts(&self.shared, cx);
        if let Some(why) = no_intel(&self.shared, cx).filter(|_| off.is_none() && !threats) {
            return why;
        }
        let config = self.shared.config(cx);
        let pick = Pick::of(config);
        let hidden = match (config.feed.show_intel, config.feed.show_kills) {
            _ if left_out == 0 || off.is_some() => None,
            (true, true) => None,
            (false, false) => Some(("Intel and kills are", "Show Intel and Kills")),
            (false, true) => Some(("Intel is", "Show Intel")),
            (true, false) => Some(("Kills are", "Show Kills")),
        };
        let mut threats_said = !threats;
        let said = match (pick, off) {
            _ if let Some((what, _)) = hidden => {
                let what = match (threats, config.feed.show_intel, config.feed.show_kills) {
                    (false, ..) => what,
                    (true, false, false) => "Intel, kills and threats are",
                    (true, false, true) => "Intel and threats are",
                    (true, true, _) => "Kills and threats are",
                };
                threats_said = true;
                format!("{what} left out in the options.")
            }
            // Something from an alert there may be, only not listed.
            (pick, None) if threats && (left_out == 0 || pick == Pick::Alerts) => {
                threats_said = true;
                "Threats are left out in the options.".into()
            }
            (_, Some((why, _))) => format!("{why}, so no intel is listed."),
            (Pick::Alerts, None) => "Nothing from your alerts yet.".into(),
            (Pick::Near(..), _) if left_out > 0 => nothing_near(near, &self.shared, cx).into(),
            _ if self.shared.status.read(cx).one_window => {
                "Nothing happened yet. What's reported and killed is listed here.".into()
            }
            _ => "Nothing happened yet. What's reported and killed is listed here, what EVE \
                  notifies you of, and what your alerts ask for."
                .into(),
        };
        let said = match (left_out, pick) {
            (0, _) => said,
            _ if hidden.is_some() => said,
            (1, Pick::Alerts) => format!("{said} There's other intel on 1 system."),
            (n, Pick::Alerts) => format!("{said} There's other intel on {n} systems."),
            (n, _) => format!("{said} {}", elsewhere(n)),
        };
        let said = match threats_said {
            true => said,
            false => format!("{said} Threats are left out in the options."),
        };
        let alerts = off.filter(|(_, can_help)| *can_help).map(|_| {
            Button::new("alerts", "Open Alerts").on_click(|_, _, cx| show_screen("Alerts", cx))
        });
        let shared = self.shared.clone();
        let all = (left_out > 0).then(|| {
            let (label, all) = match hidden {
                Some((_, show)) => (show, false),
                None => ("Show All Intel", true),
            };
            Button::new("all-intel", label).on_click(move |_, _, cx| {
                shared.edit(cx, move |c| {
                    if all {
                        c.feed.intel = FeedIntel::All;
                    }
                    (c.feed.show_intel, c.feed.show_kills) = (true, true);
                })
            })
        });
        let shared = self.shared.clone();
        // A third would be below the edge over the map.
        let threats = (threats && (alerts.is_none() || all.is_none())).then(|| {
            Button::new("threats", "Show Threats")
                .on_click(move |_, _, cx| shared.edit(cx, |c| c.feed.show_threats = true))
        });
        let buttons = alerts.into_iter().chain(all).chain(threats);
        let buttons: Vec<Button> = buttons.collect();
        column(size::S8)
            .items_start()
            .p(size::S12)
            .child(Note::new(said, Tone::Secondary))
            .when(!buttons.is_empty(), |d| {
                d.child(ButtonRow::new().buttons(buttons))
            })
            .into_any_element()
    }

    /// Have what isn't known of the pilots shown looked up.
    fn look_up_pilots(&self, window: &Window, cx: &mut Context<Self>) {
        let known = self.shared.pilots.read(cx);
        let who = self.shared.standings.read(cx).known();
        let open = (self.listed.iter()).find(|e| Some(e.id) == self.open);
        let open = open.and_then(|e| entry::drawn(e, &who, |id| known.stats(id)).1);
        let shown: Vec<(&Popup, bool)> = open.iter().map(|(_, c)| (&c.popup, true)).collect();
        let tagged = self.listed.iter().flat_map(|e| e.pilots());
        let tagged = tagged.filter(|&id| !who.is_friend(id)).take(TAGGED);
        // Whoever looks at a friend wants their tags as well.
        let friends = open.iter().flat_map(|(_, c)| c.popup.friends.clone());
        let tagged: Vec<u64> = friends.chain(tagged).collect();
        let side = (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32;
        let (viewer, map) = (viewer(self.place), &self.shared.config(cx).map);
        if let Some(missing) = known.missing(viewer, &shown, &tagged, map, side) {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |known, cx| {
                    known.open(viewer, cx);
                    known.want(viewer, missing, cx);
                })
            });
        }
    }
}

/// A row, drawn while the list is laid out.
fn draw_line(
    list: &Entity<FeedList>,
    line: &Rc<Line>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = tokens(window, cx);
    let (shared, place) = (list.read(cx).shared.clone(), list.read(cx).place);
    let (open, picked) = (list.read(cx).open, list.read(cx).picked_entry());
    let (tags, pictures) = (shared.config(cx).map.tags, shared.config(cx).map.pictures);
    let jumps = shared.intel.read(cx).jumps.clone();
    let who = shared.standings.read(cx).known();
    let list = list.clone();
    shared.pilots.clone().update(cx, |known, cx| {
        let look = Look {
            viewer: viewer(place),
            t: &t,
            now: now(),
            data: eve_data::universe(),
            known,
            who: &who,
            tags,
            pictures,
            // It's at the entry's start.
            ages: false,
            links: true,
            all: true,
            keys: place != Place::Dock,
        };
        let entry = match &**line {
            Line::Group(title) => return entry::group(title, &look).into_any_element(),
            Line::Blank(high) => return div().h(*high).into_any_element(),
            Line::Entry(entry) => entry,
        };
        let id = entry.id;
        let state = State {
            jumps: entry.system.and_then(|s| jumps.get(&s)).copied(),
            picked: picked == Some(id),
            open: open == Some(id),
            opens: list.read(cx).opens(entry),
        };
        let press = move |window: &mut Window, cx: &mut App| {
            list.update(cx, |list, cx| list.press(id, window, cx));
        };
        let head = entry::head(entry, &state, &look, press, window, cx);
        let below = (state.open).then(|| entry::below(entry, &shared, &look, window, cx));
        div()
            .id(("row", id))
            .flex()
            .flex_col()
            .w_full()
            .border_b_1()
            .border_color(color(t.divider))
            .when(state.open, |d| d.bg(color(t.surface_popup)))
            .child(head)
            .children(below)
            .into_any_element()
    })
}

impl Render for FeedList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        self.look_up_pilots(window, cx);
        // Once the pointer has left the dock, gpui still goes by where it
        // last was.
        if !window.is_window_hovered() {
            self.let_go(cx);
        }
        // Over the map it's no higher than it has to be.
        let over_map = self.place == Place::Map;
        let high = (over_map && !self.rows.is_empty()).then(|| {
            let same = self.blank.is_some() && self.same_height;
            match same {
                true => self.high,
                false => self.height(window, cx),
            }
        });
        if let Some(high) = high {
            self.high = high;
            if self.open.is_some() {
                // Once more if it was drawn higher, or lower.
                let list = cx.weak_entity();
                window.defer(cx, move |window, cx| {
                    let _ = list.update(cx, |list, cx| {
                        let same = list.blank.is_some() && list.same_height;
                        if !same && list.height(window, cx) != list.high {
                            cx.notify();
                        }
                    });
                });
            }
        }
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .when(!over_map, |d| d.size_full())
            .min_h_0()
            .text_color(color(t.text))
            .child(self.title(&t, cx))
            .child(self.toolbar(cx))
            .children(self.options(&t, cx))
            .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .when(!over_map, |d| d.flex_1())
                    .when_some(high, |d, high| d.h(high))
                    .child(self.body(window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_choice_for_what_is_near_and_what_is_listed() {
        let mut config = Config::build_default(1920, 1080);
        assert_eq!(chosen(&config), "Intel Within 9 Jumps");
        for pick in picks(&config).iter().map(|choice| choice.value) {
            pick.set(&mut config);
            assert_eq!(Pick::of(&config), pick);
        }
        // All of New Eden is all of it, and has no choice of its own.
        config.feed.intel = FeedIntel::Near;
        config.intel.feed.near = Near::Everywhere;
        assert_eq!(Pick::of(&config), Pick::All);
        Pick::Alerts.set(&mut config);
        assert_eq!(chosen(&config), "Only My Alerts");
        // Which leaves what's near as it was.
        assert_eq!(config.intel.feed.near, Near::Everywhere);
    }
}
