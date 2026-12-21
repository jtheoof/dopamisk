//! What's known now, a row per system, from the intel channels and
//! zKillboard: the Feed's first tab.
//!
//! What's known is in `shared.intel`. `model` makes the rows of it, and
//! [`NowView`] shows them. A row that says the same as before is kept,
//! so most of what's heard changes nothing here.
//!
//! Rows come and go every few seconds. While the pointer moves over the
//! list they wait, for a click to land on what was aimed at, and the one
//! it rests on stays under it. Not at the top of the list, where what's
//! new has to be seen.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, IntoElement, MouseMoveEvent, Pixels, Render,
    SharedString, Subscription, Task, Window,
};

use super::model::{self, Asked, Crowd, Kills, Row, What};
use crate::clock::ago;
use crate::config::{IntelFeed, Near};
use crate::eve_data;
use crate::intel::positions::now;
use crate::intel::range::{label, Range};
use crate::intel::state::{Found, Known};
use crate::map::intel::friendly;
use crate::panel::kit::{
    flag, Button, Checkbox, Choice, Choices, Dropdown, Groups, InputEvent, InputState, Link,
    MenuItem, TextInput,
};
use crate::panel::pilots::{Known as KnownPilots, Viewer};
use crate::panel::screens::intel_pictures::{self, marked, Pictured, Pictures};
use crate::panel::screens::intel_rows::{
    self, alert, known_pilot, part, pilot, ship_name, system, Pointer, Rows,
};
use crate::panel::screens::intel_search::{Flying, STILL_ASKING};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::standings::{sides, Standings};

/// How often the ages are looked at.
const TICK: Duration = Duration::from_secs(1);
/// Seen this recently, in seconds: its age stands out.
const FRESH: i64 = 60;

type Get = fn(&IntelFeed) -> bool;
type Set = fn(&mut IntelFeed, bool);
type Choose = (&'static str, Get, Set);

/// What's shown, as checkboxes, a line each.
const OPTIONS: [(&str, [Choose; 3]); 2] = [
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
        "Where",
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
];

/// What the window's menu has while this tab is open.
pub fn menu(shared: &Shared, cx: &App) -> Groups {
    let options = &shared.config(cx).intel.feed;
    let switch = |set: Set| {
        let shared = shared.clone();
        move |on, _: &mut Window, cx: &mut App| shared.edit(cx, move |c| set(&mut c.intel.feed, on))
    };
    let compact = MenuItem::compact_mode(options.compact, switch(|o, on| o.compact = on));
    let order = |nearest: bool| {
        let set = switch(|o, nearest| o.nearest_first = nearest);
        move |window: &mut Window, cx: &mut App| set(nearest, window, cx)
    };
    let nearest = options.nearest_first;
    let orders = vec![
        MenuItem::radio("Order", "Newest First", !nearest, order(false)),
        MenuItem::radio("Order", "Nearest First", nearest, order(true)),
    ];
    let parts = vec![
        MenuItem::check(
            "Pictures",
            options.pictures,
            switch(|o, on| o.pictures = on),
        ),
        MenuItem::check(
            "Region",
            options.show_region,
            switch(|o, on| o.show_region = on),
        ),
    ];
    vec![vec![compact], orders, parts]
}

/// The choices of jumps, the farthest first.
const JUMPS: [u32; 4] = [9, 7, 5, 3];

/// How near, with a jumps of 0 where it doesn't count.
pub fn near_choices(options: &IntelFeed) -> Vec<(Near, u32)> {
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

fn set_near(shared: &Shared, (near, jumps): (Near, u32), cx: &mut App) {
    shared.edit(cx, move |c| {
        c.intel.feed.near = near;
        if near == Near::Jumps {
            c.intel.feed.jumps = jumps;
        }
    });
}

fn near_choice(options: &IntelFeed) -> (Near, u32) {
    match options.near {
        Near::Jumps => (Near::Jumps, options.jumps),
        near => (near, 0),
    }
}

pub struct NowView {
    shared: Shared,
    search: Entity<InputState>,
    near: Choices<Choice<(Near, u32)>>,
    options_open: bool,
    options: IntelFeed,
    /// What the rows were made from.
    known: Rc<Known>,
    jumps: Rc<HashMap<usize, u32>>,
    range: Range,
    rows: Rows<Row>,
    /// Those in the list, by system.
    by_system: HashMap<usize, Rc<Row>>,
    /// Who flies for what's searched for, and how many corporations and
    /// alliances were known then.
    flying: Flying,
    answered: usize,
    /// With no rows, how many there are farther away.
    farther: usize,
    /// The ages in sight, as drawn last.
    ages: Vec<String>,
    pointer: Pointer,
    /// While it looks which rows are in sight, for their pictures.
    looking: Option<Task<()>>,
    /// Pixels to a logical one, when last drawn.
    scale: f32,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl NowView {
    pub fn new(
        shared: &Shared,
        search: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (near, pick) = Choices::new(window, cx, |this: &mut Self, near, _, cx| {
            set_near(&this.shared, near, cx);
        });
        let subs = vec![
            pick,
            cx.subscribe(search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.rows.go_to_top();
                    this.update(cx);
                }
            }),
            cx.observe(&shared.intel, |this, _, cx| this.heard(cx)),
            // Who turned out to be a friend goes last.
            cx.observe(&shared.standings, |this, _, cx| this.sorted(cx)),
            // More about the pilots shown, or searched for.
            cx.observe(&shared.pilots, |this, known, cx| {
                let more = known.read(cx).answered() != this.answered;
                if more && !this.term(cx).is_empty() {
                    this.sorted(cx);
                } else if this.options.pictures {
                    cx.notify();
                }
            }),
            cx.on_release(|this, cx| {
                this.shared.pilots.update(cx, |known, _| {
                    known.close(Viewer::Now);
                    known.close(Viewer::NowSearch);
                });
            }),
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
        let mut view = NowView {
            shared: shared.clone(),
            search: search.clone(),
            near,
            options_open: false,
            options: shared.config(cx).intel.feed.clone(),
            known: Rc::default(),
            jumps: Rc::default(),
            range: Range::default(),
            rows: Rows::new(false, cx),
            by_system: HashMap::new(),
            flying: Flying::default(),
            answered: 0,
            farther: 0,
            ages: Vec::new(),
            pointer: Pointer::default(),
            looking: None,
            scale: window.scale_factor(),
            _tick: tick,
            _subs: subs,
        };
        view.show_near(window, cx);
        view.update(cx);
        view
    }

    fn show_near(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = near_choices(&self.options).into_iter();
        let choices = choices.map(|(near, jumps)| Choice::new((near, jumps), label(near, jumps)));
        let (choices, choice) = (choices.collect(), near_choice(&self.options));
        self.near.set(choices, Some(&choice), window, cx);
    }

    fn configured(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.shared.config(cx).intel.feed.clone();
        if options != self.options {
            let order = |o: &IntelFeed| (o.nearest_first, o.near, o.jumps);
            if order(&options) != order(&self.options) {
                self.rows.go_to_top();
            }
            self.options = options;
            self.rows.remeasure();
            self.show_near(window, cx);
            self.update(cx);
            cx.notify();
        } else if self.range != self.range(cx) {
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

    fn sorted(&mut self, cx: &mut Context<Self>) {
        match self.pointer.holds(Instant::now()) {
            true => {
                self.pointer.waiting.get_or_insert_with(Instant::now);
            }
            false => self.update(cx),
        }
        // Their flags show at once.
        cx.notify();
    }

    fn range(&self, cx: &App) -> Range {
        Range::new(
            self.shared.config(cx),
            &self.shared.intel.read(cx).positions,
        )
    }

    /// What's searched for.
    fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// Show what's known now.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        self.range = self.range(cx);
        let intel = self.shared.intel.read(cx);
        (self.known, self.jumps) = (intel.known.clone(), intel.jumps.clone());
        let term = self.term(cx);
        let who = self.shared.standings.read(cx).known();
        let everywhere = Range::everywhere();
        let mut asked = Asked {
            who: &who,
            options: &self.options,
            term: &term,
            flying: &Flying::default(),
            jumps: &self.jumps,
            range: &self.range,
        };
        let pilots = model::pilots(&self.known, &asked);
        self.flying = Flying::find(Viewer::NowSearch, &term, pilots, &self.shared, cx);
        self.answered = self.shared.pilots.read(cx).answered();
        asked.flying = &self.flying;
        let rows: Vec<Rc<Row>> = (model::rows(&self.known, &asked).into_iter())
            .map(|row| match self.by_system.get(&row.system) {
                Some(old) if **old == row => old.clone(),
                _ => Rc::new(row),
            })
            .collect();
        self.farther = 0;
        if rows.is_empty() && self.options.near != Near::Everywhere {
            asked.range = &everywhere;
            // Names out there aren't asked for: there may be a thousand.
            let pilots = match term.is_empty() {
                true => Vec::new(),
                false => model::pilots(&self.known, &asked).into_iter().collect(),
            };
            let flying = Flying::known(&term, pilots, &self.shared, cx);
            asked.flying = &flying;
            self.farther = model::rows(&self.known, &asked).len();
        }
        self.by_system = rows.iter().map(|r| (r.system, r.clone())).collect();
        let line = intel_pictures::line(side(&self.options));
        let height = intel_rows::row_height(self.options.compact, line);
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

impl Pictured for NowView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        self.rows.drawn()
    }

    fn want_pictures(&self, cx: &mut Context<Self>) {
        let (rows, side) = (&self.rows, side(&self.options));
        intel_pictures::want(
            Viewer::Now,
            rows,
            Row::named,
            side,
            self.scale,
            &self.shared,
            cx,
        );
    }
}

fn side(options: &IntelFeed) -> Option<Pixels> {
    intel_pictures::side(options.pictures, options.compact)
}

impl intel_rows::Row for Row {
    fn key(row: &Rc<Self>) -> usize {
        row.system
    }
}

impl Render for NowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        intel_pictures::look(self, cx);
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
                    let shared = self.shared.clone();
                    Checkbox::new(label)
                        .label(label)
                        .checked(get(&self.options))
                        .on_change(move |on, _, cx| {
                            shared.edit(cx, move |c| set(&mut c.intel.feed, on))
                        })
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

impl NowView {
    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let no_channels = self.shared.config(cx).intel.channels.is_empty();
        if no_channels || self.rows.is_empty() {
            let nothing = intel_rows::no_intel(&self.shared, cx);
            return nothing.unwrap_or_else(|| self.nothing(cx));
        }
        let options = self.options.clone();
        let who = self.shared.standings.read(cx).known();
        let known = self.shared.pilots.clone();
        let draw = move |row: &Rc<Row>, window: &mut Window, cx: &mut App| {
            let t = &tokens(window, cx);
            let look = Look::new(&options, known.read(cx), &who, t);
            line(row, &options, now(), &look)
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
        let searched = !self.term(cx).is_empty();
        if self.farther == 0 && self.flying.waits {
            return intel_rows::instead(STILL_ASKING, None);
        }
        if self.farther == 0 && (!searched || self.options.near == Near::Everywhere) {
            return intel_rows::instead("No system matches.", None);
        }
        let shared = self.shared.clone();
        let all = Button::new("everywhere", "Show All of New Eden")
            .on_click(move |_, _, cx| set_near(&shared, (Near::Everywhere, 0), cx));
        if self.farther == 0 {
            // Not everyone's corporation is known out there.
            return intel_rows::instead("No system in this range matches.", Some(all));
        }
        let why = intel_rows::nothing_near(self.options.near, &self.shared, cx);
        let more = intel_rows::elsewhere(self.farther);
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

/// What the rows' pilots and ships are drawn from.
struct Look<'a> {
    who: &'a Standings,
    pictures: Option<Pictures<'a>>,
    t: &'a Tokens,
}

impl<'a> Look<'a> {
    fn new(options: &IntelFeed, known: &'a KnownPilots, who: &'a Standings, t: &'a Tokens) -> Self {
        let pictures = side(options).map(|side| Pictures {
            known,
            who,
            viewer: Viewer::Now,
            side,
            t,
        });
        Look { who, pictures, t }
    }
}

/// A system: how long ago, where, and what's there.
fn line(row: &Rc<Row>, options: &IntelFeed, now: i64, look: &Look) -> AnyElement {
    let t = look.t;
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
            What::There(there) => crowd(there, true, look, &mut words),
            What::Clear(gone) => {
                words.push(part(color(t.positive), "Clear of").into_any_element());
                crowd(gone, false, look, &mut words);
            }
            What::Kills(lost) => kills(lost, row.system, look, &mut words),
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
    // Without any picture its lines are those of a text.
    let side = side(options).filter(|_| !row.named().is_empty());
    let line = intel_pictures::line(side);
    intel_rows::row(row.system, options.compact, line, when, words, t)
}

/// Add who and what is there, or was, to a row's words.
fn crowd(crowd: &Crowd, there: bool, look: &Look, words: &mut Vec<AnyElement>) {
    let (t, pictures) = (look.t, look.pictures.as_ref());
    let ink = color(if there {
        t.text_strong
    } else {
        t.text_secondary
    });
    words.extend(crowd.pilots.iter().map(|(id, name)| match pictures {
        Some(pictures) => pictures.pilot(*id, name, there),
        None => known_pilot(*id, name.clone(), there, look.who, t),
    }));
    match (crowd.more_pilots, crowd.pilots.is_empty()) {
        (0, _) => {}
        (n, false) => words.push(part(ink, format!("+{n}")).into_any_element()),
        (1, true) => words.push(pilot("1 pilot", ink, t)),
        (n, true) => words.push(pilot(format!("{n} pilots"), ink, t)),
    }
    for &(ship, count, friends) in &crowd.ships {
        let name = friendly(ship_name(ship).unwrap_or("Unknown ship"), friends);
        let ink = match friends && there {
            true => color(t.friend),
            false => ink,
        };
        let id = ("ship", words.len());
        words.push(intel_pictures::ship(id, ship, &name, count, ink, pictures).into_any_element());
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
fn kills(kills: &Kills, at: usize, look: &Look, words: &mut Vec<AnyElement>) {
    let (who, t) = (look.who, look.t);
    let one = kills.last.len() + kills.more == 1;
    let flag_of = |kill: &model::Lost| who.of(kill.victim.as_ref()?.0).map(|s| s.flag);
    let ours = |kill: &model::Lost| flag_of(kill).is_some_and(|f| f.is_friend());
    let (title, ink) = match (kills.last.iter().all(ours), one) {
        (true, true) => ("Loss:", t.negative),
        (true, false) if kills.more == 0 => ("Losses:", t.negative),
        (_, true) => ("Kill:", t.text),
        (_, false) => ("Kills:", t.text),
    };
    let mut title = Some(title);
    let last = kills.last.len() - 1;
    for (i, kill) in kills.last.iter().enumerate() {
        let lost = model::lost_name(kill.lost);
        let tip: SharedString = match &kill.victim {
            Some((id, victim)) => {
                let what = who.of(*id).map(|s| format!(" ({})", sides::words(s)));
                let what = what.unwrap_or_default();
                format!("{victim}{what} lost this {lost}: see it on zKillboard").into()
            }
            None => format!("This {lost} was lost: see it on zKillboard").into(),
        };
        let url = format!("https://zkillboard.com/kill/{}/", kill.id);
        let link = Link::new(("kill", kill.id), url).label(lost).tip(tip);
        let comma = (i < last).then_some(",");
        // What has no name of its own is any of its kind.
        let mark = ship_name(kill.lost).map(|_| {
            let (id, ink) = (("lost", kill.id), color(t.text_strong));
            marked(id, kill.lost, ink, look.pictures.as_ref())
        });
        // Among others, whose it was.
        let whose = flag_of(kill).filter(|f| f.is_friend());
        let link = (div().flex().items_center())
            .children(whose.map(|f| flag(Some(f)).mr(size::S4)))
            .children(mark.map(|mark| mark.mr(size::S4)))
            .child(link)
            .children(comma);
        // In one piece with the title, or that may end a line alone.
        let title = title.take().map(|s| part(color(ink), s));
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
    fn jumps_set_by_hand_can_be_chosen() {
        let mut options = IntelFeed::default();
        let count = near_choices(&options).len();
        options.jumps = 1;
        let choices = near_choices(&options);
        assert_eq!(choices[count], near_choice(&options));
        options.near = Near::Regions;
        assert_eq!(near_choices(&options)[1], near_choice(&options));
    }

    #[test]
    fn durations_in_words() {
        let said = [60, 300, 3600, 86_400].map(in_words);
        assert_eq!(said, ["60 seconds", "5 minutes", "60 minutes", "24 hours"]);
    }
}
