//! The Intel Feed, in its own window: what's known now, a row per system,
//! from the intel channels and zKillboard.
//!
//! [`Feed`] (the state) only changes what's shown, in the config: what's
//! known is in `shared.intel`. `model` makes the rows of it, and
//! [`FeedView`] shows them. A row that says the same as before is kept,
//! so most of what's heard changes nothing here.
//!
//! Rows come and go every few seconds. While the pointer moves over the
//! list they wait, for a click to land on what was aimed at, and the one
//! it rests on stays under it. Not at the top of the list, where what's
//! new has to be seen.

mod model;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, IntoElement, MouseMoveEvent, Pixels, Render,
    SharedString, Subscription, Task, Window,
};
use gpui_kit_assets::IconName;

use self::model::{Asked, Crowd, Kills, Row, What};
use super::intel_rows::{self, alert, part, pilot, ship_name, ships, system, Rows};
use super::{Screen, Shared};
use crate::clock::ago;
use crate::config::{IntelFeed, Near};
use crate::eve_data::{self, universe::Region};
use crate::intel::positions::now;
use crate::intel::state::{Found, Known};
use crate::panel::kit::{
    icons, Button, Checkbox, Choice, Choices, Dropdown, InputEvent, InputState, Link, TextInput,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// How often the ages are looked at.
const TICK: Duration = Duration::from_secs(1);
/// How long rows wait after the pointer moved over them, and at most if
/// it keeps moving.
const STILL: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(8);
/// Seen this recently, in seconds: its age stands out.
const FRESH: i64 = 60;

pub struct Feed {
    shared: Shared,
}

impl Screen for Feed {
    const TITLE: &'static str = "Intel Feed";
    const ICON: IconName = icons::FEED;
    const DEFAULT_SIZE: (u32, u32) = (640, 480);
    type View = FeedView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Feed {
            shared: shared.clone(),
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<FeedView>,
    ) -> FeedView {
        FeedView::new(state, shared, window, cx)
    }
}

impl Feed {
    fn set(&mut self, set: fn(&mut IntelFeed, bool), on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| set(&mut c.intel.feed, on));
    }

    fn set_near(&mut self, (near, jumps): (Near, u32), cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            c.intel.feed.near = near;
            if near == Near::Jumps {
                c.intel.feed.jumps = jumps;
            }
        });
    }
}

type Get = fn(&IntelFeed) -> bool;
type Set = fn(&mut IntelFeed, bool);
type Choose = (&'static str, Get, Set);

/// The options, as checkboxes, a line each.
const OPTIONS: [(&str, [Choose; 3]); 3] = [
    (
        "Show",
        [
            (
                "Pilots and Ships",
                |o| o.show_pilots,
                |o, on| o.show_pilots = on,
            ),
            ("Kills", |o| o.show_kills, |o, on| o.show_kills = on),
            ("Other Intel", |o| o.show_other, |o, on| o.show_other = on),
        ],
    ),
    (
        "In",
        [
            (
                "Known Space",
                |o| o.show_known_space,
                |o, on| o.show_known_space = on,
            ),
            (
                "Wormholes",
                |o| o.show_wormholes,
                |o, on| o.show_wormholes = on,
            ),
            (
                "Abyssal Space",
                |o| o.show_abyssal,
                |o, on| o.show_abyssal = on,
            ),
        ],
    ),
    (
        "Rows",
        [
            (
                "Nearest First",
                |o| o.nearest_first,
                |o, on| o.nearest_first = on,
            ),
            ("Compact", |o| o.compact, |o, on| o.compact = on),
            ("Region", |o| o.show_region, |o, on| o.show_region = on),
        ],
    ),
];

/// The choices of jumps, the farthest first.
const JUMPS: [u32; 4] = [9, 7, 5, 3];

/// How near, with a jumps of 0 where it doesn't count.
fn near_choices(options: &IntelFeed) -> Vec<Choice<(Near, u32)>> {
    let mut choices = vec![
        Choice::new((Near::Everywhere, 0), "All of New Eden"),
        Choice::new((Near::Regions, 0), "My Characters' Regions"),
    ];
    if cfg!(feature = "map") || options.near == Near::Map {
        choices.push(Choice::new((Near::Map, 0), "Regions Open on the Map"));
    }
    let mut jumps = JUMPS.to_vec();
    // Set to another by hand, in the file.
    if options.near == Near::Jumps && !jumps.contains(&options.jumps) {
        jumps.push(options.jumps);
        jumps.sort_by(|a, b| b.cmp(a));
    }
    choices.extend(jumps.into_iter().map(|n| {
        let s = if n == 1 { "" } else { "s" };
        Choice::new((Near::Jumps, n), format!("Within {n} Jump{s}"))
    }));
    choices
}

fn near_choice(options: &IntelFeed) -> (Near, u32) {
    match options.near {
        Near::Jumps => (Near::Jumps, options.jumps),
        near => (near, 0),
    }
}

/// Whether the rows wait for the pointer to rest.
#[derive(Default)]
struct Pointer {
    moved: Option<Instant>,
    /// How far down the window it is, over the list.
    at: Option<Pixels>,
    /// Since when there's something new to show.
    waiting: Option<Instant>,
}

impl Pointer {
    fn holds(&self, now: Instant) -> bool {
        let within = |since: Option<Instant>, long| since.is_some_and(|s| now - s < long);
        within(self.moved, STILL) && (self.waiting.is_none() || within(self.waiting, LONGEST))
    }
}

pub struct FeedView {
    state: Entity<Feed>,
    shared: Shared,
    search: Entity<InputState>,
    near: Choices<Choice<(Near, u32)>>,
    options_open: bool,
    options: IntelFeed,
    /// What the rows were made from.
    known: Rc<Known>,
    jumps: Rc<HashMap<usize, u32>>,
    regions: HashSet<u32>,
    rows: Rows<Row>,
    /// Those in the list, by system.
    by_system: HashMap<usize, Rc<Row>>,
    /// With no rows, how many there are farther away.
    farther: usize,
    /// The ages in sight, as drawn last.
    ages: Vec<String>,
    pointer: Pointer,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl FeedView {
    fn new(
        state: Entity<Feed>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let (near, pick) = Choices::new(window, cx, |this: &mut Self, near, _, cx| {
            this.state.update(cx, |s, cx| s.set_near(near, cx));
        });
        let subs = vec![
            pick,
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.rows.to_top();
                    this.update(cx);
                }
            }),
            cx.observe(&shared.intel, |this, _, cx| this.heard(cx)),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.configured(window, cx)
            }),
        ];
        // The window's: no ticking without one.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            if this
                .update(cx, |this: &mut Self, cx| this.tick(cx))
                .is_err()
            {
                break;
            }
        });
        let mut view = FeedView {
            state,
            shared: shared.clone(),
            search,
            near,
            options_open: false,
            options: shared.config(cx).intel.feed.clone(),
            known: Rc::default(),
            jumps: Rc::default(),
            regions: HashSet::new(),
            rows: Rows::new(false, cx),
            by_system: HashMap::new(),
            farther: 0,
            ages: Vec::new(),
            pointer: Pointer::default(),
            _tick: tick,
            _subs: subs,
        };
        view.show_near(window, cx);
        view.update(cx);
        view
    }

    fn show_near(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (choices, choice) = (near_choices(&self.options), near_choice(&self.options));
        self.near.set(choices, Some(&choice), window, cx);
    }

    fn configured(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.shared.config(cx).intel.feed.clone();
        if options != self.options {
            let order = |o: &IntelFeed| (o.nearest_first, o.near, o.jumps);
            if order(&options) != order(&self.options) {
                self.rows.to_top();
            }
            self.options = options;
            self.rows.remeasure();
            self.show_near(window, cx);
            self.update(cx);
            cx.notify();
        } else if self.regions != self.regions(cx) {
            // Opened or closed on the map.
            self.update(cx);
        } else if self.rows.is_empty() {
            // The intel channels may have been chosen.
            cx.notify();
        }
    }

    /// Something was heard, or a character moved.
    fn heard(&mut self, cx: &mut Context<Self>) {
        let intel = self.shared.intel.read(cx);
        if Rc::ptr_eq(&intel.known, &self.known) && Rc::ptr_eq(&intel.jumps, &self.jumps) {
            if self.rows.is_empty() {
                // Why may be another.
                cx.notify();
            }
        } else if self.pointer.holds(Instant::now()) {
            self.pointer.waiting.get_or_insert_with(Instant::now);
        } else {
            self.update(cx);
        }
    }

    /// The regions intel counts in, by ID, if it's by region.
    fn regions(&self, cx: &App) -> HashSet<u32> {
        let universe = eve_data::universe();
        let positions = &self.shared.intel.read(cx).positions;
        let region = |&(_, system): &(String, usize)| universe.systems[system].region;
        match self.options.near {
            Near::Jumps | Near::Everywhere => HashSet::new(),
            Near::Regions => positions.iter().map(region).collect(),
            Near::Map => {
                let config = self.shared.config(cx);
                // The map follows the main, or the first who's there.
                let main = config.main_character.as_ref();
                let main = positions.iter().find(|(name, _)| Some(name) == main);
                let open = |r: &&Region| config.map.regions.contains(&r.name);
                (universe.regions.iter().filter(open).map(|r| r.id))
                    .chain(main.or_else(|| positions.first()).map(region))
                    .collect()
            }
        }
    }

    /// Show what's known now.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        self.regions = self.regions(cx);
        let intel = self.shared.intel.read(cx);
        (self.known, self.jumps) = (intel.known.clone(), intel.jumps.clone());
        let term = self.search.read(cx).value().trim().to_lowercase();
        let asked = Asked {
            options: &self.options,
            term: &term,
            jumps: &self.jumps,
            regions: &self.regions,
        };
        let rows: Vec<Rc<Row>> = (model::rows(&self.known, &asked).into_iter())
            .map(|row| match self.by_system.get(&row.system) {
                Some(old) if **old == row => old.clone(),
                _ => Rc::new(row),
            })
            .collect();
        self.farther = 0;
        if rows.is_empty() && self.options.near != Near::Everywhere {
            let options = &IntelFeed {
                near: Near::Everywhere,
                ..self.options.clone()
            };
            self.farther = model::rows(&self.known, &Asked { options, ..asked }).len();
        }
        self.by_system = rows.iter().map(|r| (r.system, r.clone())).collect();
        let height = intel_rows::row_height(self.options.compact);
        if self.rows.set(rows, height, self.pointer.at) || self.rows.is_empty() {
            cx.notify();
        }
    }

    /// Once a second: draw again only if an age in sight says otherwise.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.pointer.waiting.is_some() && !self.pointer.holds(Instant::now()) {
            self.update(cx);
        }
        let now = now();
        let ages = self.rows.in_sight().flat_map(|row| row.ages(now)).collect();
        if self.ages != ages {
            self.ages = ages;
            cx.notify();
        }
    }
}

impl intel_rows::Row for Row {
    fn key(row: &Rc<Self>) -> usize {
        row.system
    }
}

impl Render for FeedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let view = cx.entity();
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let near = Dropdown::new(&self.near).accessibility_label("How Near");
        let toolbar = intel_rows::toolbar()
            .child(intel_rows::field(search))
            .child(intel_rows::field(near))
            .child(
                intel_rows::options_button(self.options_open).on_click(move |_, _, cx| {
                    view.update(cx, |v, cx| {
                        v.options_open = !v.options_open;
                        cx.notify();
                    })
                }),
            );
        let options = self.options_open.then(|| {
            let lines = OPTIONS.iter().map(|(title, boxes)| {
                let boxes = boxes.iter().map(|&(label, get, set)| {
                    let state = self.state.clone();
                    Checkbox::new(label)
                        .label(label)
                        .checked(get(&self.options))
                        .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set(set, on, cx)))
                });
                let title = part(color(t.text_secondary), *title);
                div()
                    .flex()
                    .items_center()
                    .child(
                        title
                            .flex_none()
                            .w(size::OPTIONS_LABEL)
                            .text_size(text::DETAIL),
                    )
                    .child(div().flex().flex_wrap().gap_x(size::S16).children(boxes))
            });
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(size::S12)
                .pb(size::S8)
                .children(lines)
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .children(options)
            .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            .child(self.body(window, cx))
    }
}

impl FeedView {
    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let no_channels = self.shared.config(cx).intel.channels.is_empty();
        if no_channels || self.rows.is_empty() {
            let nothing = intel_rows::no_intel(&self.shared, cx);
            return nothing.unwrap_or_else(|| self.nothing(cx));
        }
        let options = self.options.clone();
        let draw = move |row: &Rc<Row>, window: &mut Window, cx: &mut App| {
            line(row, &options, now(), &tokens(window, cx))
        };
        self.rows
            .element("systems", draw, window, cx)
            // Nothing to draw again for either.
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
                this.pointer.moved = Some(Instant::now());
                this.pointer.at = Some(ev.position.y);
            }))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    (this.pointer.moved, this.pointer.at) = (None, None);
                    if this.pointer.waiting.is_some() {
                        this.update(cx);
                    }
                }
            }))
            .into_any_element()
    }

    /// Why no system is shown.
    fn nothing(&self, cx: &App) -> AnyElement {
        if self.known.is_empty() {
            let secs = i64::from(self.shared.config(cx).intel.expire_secs);
            let note = format!("No intel in the last {}.", in_words(secs));
            return intel_rows::instead(note, None);
        }
        if self.farther == 0 {
            return intel_rows::instead("No system matches.", None);
        }
        let why = if self.options.near == Near::Map {
            "Nothing in the regions open on the map."
        } else if self.shared.intel.read(cx).positions.is_empty() {
            "None of your characters is in the game, so nothing is near them."
        } else {
            "Nothing near your characters."
        };
        let more = match self.farther {
            1 => "There's intel on 1 system elsewhere.".to_string(),
            n => format!("There's intel on {n} systems elsewhere."),
        };
        let state = self.state.clone();
        let all = Button::new("everywhere", "Show All of New Eden").on_click(move |_, _, cx| {
            state.update(cx, |s, cx| s.set_near((Near::Everywhere, 0), cx))
        });
        intel_rows::instead(format!("{why} {more}"), Some(all))
    }
}

fn in_words(secs: i64) -> String {
    let (n, unit) = match secs {
        ..120 => (secs, "second"),
        120..7200 => (secs / 60, "minute"),
        _ => (secs / 3600, "hour"),
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{s}")
}

/// A system: how long ago, where, and what's there.
fn line(row: &Rc<Row>, options: &IntelFeed, now: i64, t: &Tokens) -> AnyElement {
    let aside = color(t.text_secondary);
    let age = now - row.time();
    let ink = if age < FRESH {
        t.text_strong
    } else {
        t.text_secondary
    };
    let when = part(color(ink), ago(age))
        .flex_none()
        .w(size::AGE)
        .whitespace_nowrap()
        .text_right();
    let mut words = vec![system(
        0,
        row.system,
        ("", ""),
        options.show_region,
        row.jumps,
        t,
    )];
    for group in &row.groups {
        let begins = words.len();
        match &group.what {
            What::There(there) => crowd(there, true, t, &mut words),
            What::Clear(gone) => {
                words.push(part(color(t.positive), "Clear of").into_any_element());
                crowd(gone, false, t, &mut words);
            }
            What::Kills(lost) => kills(lost, row.system, t, &mut words),
        }
        if row.is_older(group) && begins < words.len() {
            // How old it is, in one piece with the first of it, and
            // farther from what's before, which is of another time.
            let ago = part(aside, format!("{} ago:", ago(now - group.time)));
            let first = words.remove(begins);
            let piece = div().flex().flex_none().whitespace_nowrap().gap(size::S8);
            words.insert(begins, piece.child(ago).child(first).into_any_element());
            let before = words.remove(begins - 1);
            let before = div().min_w_0().mr(size::S8).child(before);
            words.insert(begins - 1, before.into_any_element());
        }
    }
    intel_rows::row(row.system, options.compact, when, words, t)
}

/// Add who and what is there, or was, to a row's words.
fn crowd(crowd: &Crowd, there: bool, t: &Tokens, words: &mut Vec<AnyElement>) {
    let ink = color(if there {
        t.text_strong
    } else {
        t.text_secondary
    });
    let names = crowd.pilots.iter().cloned();
    words.extend(names.map(|name| pilot(name, ink, t)));
    match (crowd.more_pilots, crowd.pilots.is_empty()) {
        (0, _) => {}
        (n, false) => words.push(part(ink, format!("+{n}")).into_any_element()),
        (1, true) => words.push(pilot("1 pilot", ink, t)),
        (n, true) => words.push(pilot(format!("{n} pilots"), ink, t)),
    }
    for &(ship, count) in &crowd.ships {
        words.push(ships(
            ship_name(ship).unwrap_or("Unknown ship"),
            count,
            ink,
            t,
        ));
    }
    match crowd.more_ships {
        0 => {}
        1 => words.push(part(ink, "+1 ship").into_any_element()),
        n => words.push(part(ink, format!("+{n} ships")).into_any_element()),
    }
    for found in &crowd.other {
        words.push(match (found, model::word(found)) {
            (&Found::Gate { to, ansiblex }, _) => {
                let after = if ansiblex { " Ansiblex" } else { " gate" };
                if !there {
                    let name = &eve_data::universe().systems[to].name;
                    words.push(part(ink, format!("{name}{after}")).into_any_element());
                    continue;
                }
                system(words.len(), to, ("", after), false, None, t)
            }
            (Found::NoVisual, Some(word)) => part(color(t.text_secondary), word).into_any_element(),
            (_, Some(word)) if there => alert(word, t),
            (_, Some(word)) => part(ink, word).into_any_element(),
            (_, None) => continue,
        });
    }
}

/// Add the kills, each leading to its page, to a row's words.
fn kills(kills: &Kills, at: usize, t: &Tokens, words: &mut Vec<AnyElement>) {
    let one = kills.last.len() + kills.more == 1;
    let mut title = Some(if one { "Kill:" } else { "Kills:" });
    let last = kills.last.len() - 1;
    for (i, kill) in kills.last.iter().enumerate() {
        let lost = model::lost_name(kill.lost);
        let tip: SharedString = match &kill.victim {
            Some(victim) => format!("{victim} lost this {lost}: see it on zKillboard").into(),
            None => format!("This {lost} was lost: see it on zKillboard").into(),
        };
        let url = format!("https://zkillboard.com/kill/{}/", kill.id);
        let link = Link::new(("kill", kill.id), url).label(lost).tip(tip);
        let comma = (i < last).then_some(",");
        let link = div().flex().child(link).children(comma);
        // In one piece with the title, or that may end a line alone.
        let title = title.take().map(|s| part(color(t.negative), s));
        let piece = div().flex().flex_none().whitespace_nowrap();
        let piece = piece.gap(size::S8).children(title).child(link);
        words.push(piece.into_any_element());
    }
    if kills.more > 0 {
        let system = &eve_data::universe().systems[at];
        let url = format!("https://zkillboard.com/system/{}/", system.id);
        let link = Link::new("more-kills", url)
            .label(format!("+{}", kills.more))
            .tip(format!("The kills in {} on zKillboard", system.name));
        words.push(link.into_any_element());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_wait_for_the_pointer_to_rest() {
        let start = Instant::now();
        let after = |secs| start + Duration::from_secs(secs);
        let mut pointer = Pointer::default();
        assert!(!pointer.holds(start));
        pointer.moved = Some(start);
        assert!(pointer.holds(after(1)) && !pointer.holds(after(2)));
        // It keeps moving.
        (pointer.moved, pointer.waiting) = (Some(after(7)), Some(start));
        assert!(pointer.holds(after(7)));
        pointer.moved = Some(after(8));
        assert!(!pointer.holds(after(8)));
    }

    #[test]
    fn jumps_set_by_hand_can_be_chosen() {
        let mut options = IntelFeed::default();
        let count = near_choices(&options).len();
        options.jumps = 1;
        let choices = near_choices(&options);
        assert_eq!(choices[count].label.as_ref(), "Within 1 Jump");
        assert_eq!(choices[count].value, near_choice(&options));
        options.near = Near::Regions;
        assert_eq!(near_choices(&options)[1].value, near_choice(&options));
    }

    #[test]
    fn durations_in_words() {
        let said = [60, 300, 3600, 86_400].map(in_words);
        assert_eq!(said, ["60 seconds", "5 minutes", "60 minutes", "24 hours"]);
    }
}
