//! The window: search and filters over the list, and how many there are below.
//!
//! As in the Intel window, rows wait while the pointer moves over the list, and
//! what's in sight is seen once the player moves it there, or uses the keys.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Div, Entity, IntoElement, MouseMoveEvent,
    Pixels, Render, RenderImage, SharedString, Subscription, Task, Window,
};
use gpui_component::Icon;

use super::model::{self, Asked, Line, Listed};
use super::rows::{self, Drawing};
use super::{edit, Shared};
use crate::config::NotificationSettings;
use crate::eve_notifications::kinds::{self, Group, Pick};
use crate::intel::positions::now;
use crate::panel::app::show_screen;
use crate::panel::eve_notifications::{able, Lacks};
use crate::panel::kit::{
    content_size, icons, Bell, Button, CheckItem, CheckLine, CheckList, Checked, Foot, InputEvent,
    InputState, Link, Note, TextInput, Tone,
};
use crate::panel::pilots::{Drawn, Known, Viewer};
use crate::panel::screens::intel_pictures::{self, Pictured};
use crate::panel::screens::intel_rows::{self, instead, part, Pointer, Row, Rows};
use crate::panel::screens::logins;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;

const TICK: Duration = Duration::from_secs(1);
/// Rows beyond those in sight, on either side, that get their pictures.
const AHEAD: usize = 10;
/// From here on the time that's left has words, which would leave too little
/// for what happened.
const TIMER_WORDS: Pixels = px(640.);

impl Row for Line {
    fn key(line: &Rc<Self>) -> usize {
        Line::key(line)
    }
}

pub struct NotificationsView {
    shared: Shared,
    own: NotificationSettings,
    search: Entity<InputState>,
    kinds: Entity<CheckList>,
    /// What its lines pick, in order.
    picks: Vec<Pick>,
    /// The groups whose types are listed there.
    kinds_open: HashSet<Group>,
    characters: Entity<CheckList>,
    /// Those in its list, in order.
    listed: Vec<u64>,
    rows: Rows<Line>,
    /// Those in the list, to keep the ones that say the same.
    lines: HashMap<usize, Rc<Line>>,
    counts: Listed,
    /// The rows of similar ones that are open, and whether with all of them.
    open: HashMap<u64, bool>,
    /// What wasn't seen since the window opened, whether it was meanwhile.
    unseen: HashSet<u64>,
    pointer: Pointer,
    looking: Option<Task<()>>,
    /// Pixels to a logical one, when last drawn.
    scale: f32,
    /// The minute the times were last drawn at.
    minute: i64,
    _tick: Task<()>,
    _subs: Vec<Subscription>,
}

impl NotificationsView {
    pub fn new(shared: &Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = shared.config(cx).notifications.clone();
        let search = cx.new(|cx| InputState::new(window, cx));
        let kinds = cx.new(|cx| CheckList::new("Kinds", window, cx));
        let characters = cx.new(|cx| CheckList::new("Characters", window, cx));
        let subs = vec![
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.rows.go_to_top();
                    this.update(cx);
                }
            }),
            cx.subscribe(&kinds, |this, _, ev: &Checked, cx| {
                this.kind_checked(*ev, cx)
            }),
            cx.subscribe(&characters, |this, _, ev: &Checked, cx| {
                this.character_checked(*ev, cx)
            }),
            cx.observe(&shared.eve, |this, _, cx| this.changed(cx)),
            cx.observe(&shared.store, |this, _, cx| this.configured(cx)),
            cx.observe(&shared.logins, |this, _, cx| this.update(cx)),
            // Who's a friend is said of who did it.
            cx.observe(&shared.standings, |_, _, cx| cx.notify()),
            cx.observe(&shared.pilots, |this, _, cx| {
                if this.own.pictures {
                    this.show_characters(cx);
                    cx.notify();
                }
            }),
            cx.on_release(|this, cx| {
                this.shared
                    .pilots
                    .update(cx, |known, _| known.close(Viewer::EveNotifications));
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
        let mut view = NotificationsView {
            shared: shared.clone(),
            rows: Rows::new(own.newest_last, cx),
            own,
            search,
            kinds,
            picks: Vec::new(),
            kinds_open: HashSet::new(),
            characters,
            listed: Vec::new(),
            lines: HashMap::new(),
            counts: Listed::default(),
            open: HashMap::new(),
            unseen: HashSet::new(),
            pointer: Pointer::default(),
            looking: None,
            scale: window.scale_factor(),
            minute: 0,
            _tick: tick,
            _subs: subs,
        };
        view.update(cx);
        view
    }

    fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn configured(&mut self, cx: &mut Context<Self>) {
        let own = self.shared.config(cx).notifications.clone();
        if own == self.own {
            // There may be another alert.
            self.show_kinds(cx);
            return;
        }
        self.rows.set_newest_last(own.newest_last);
        self.own = own;
        // They may all be of another height.
        self.rows.remeasure();
        self.update(cx);
    }

    /// Something came: it waits for the pointer to rest.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.pointer.holds(now) {
            self.pointer.waiting.get_or_insert(now);
            return;
        }
        self.update(cx);
    }

    /// Once a second: an attack is over, or another minute or day began.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let waited = self.pointer.waiting.is_some();
        if now() / 60 != self.minute || waited {
            self.changed(cx);
        }
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        self.pointer.waiting = None;
        let (term, now) = (self.term(cx), now());
        self.minute = now / 60;
        let eve = self.shared.eve.read(cx);
        let new = eve.all().iter().filter(|m| eve.is_new(m));
        self.unseen.extend(new.map(|m| m.id));
        let asked = Asked {
            own: &self.own,
            term: &term,
            now,
            open: &self.open,
        };
        let mut listed = model::list(eve.all(), &asked);
        let lines = std::mem::take(&mut listed.lines).into_iter();
        let lines: Vec<Rc<Line>> = lines
            .map(|line| match self.lines.get(&line.key()) {
                Some(old) if **old == line => old.clone(),
                _ => Rc::new(line),
            })
            .collect();
        self.lines = lines.iter().map(|l| (l.key(), l.clone())).collect();
        self.counts = listed;
        let height = rows::height(self.own.compact);
        self.rows.set(lines, height, self.pointer.at);
        self.show_kinds(cx);
        self.show_characters(cx);
        // Also for how long is left, which is drawn with the rest.
        cx.notify();
    }

    /// The Kinds field and its list.
    fn show_kinds(&mut self, cx: &mut Context<Self>) {
        let (groups, types) = (&self.own.left_out, &self.own.left_out_types);
        let alerts = &self.shared.config(cx).alerts;
        // What EVE has added since has no line of its own.
        let count = |pick: Pick| -> usize {
            let of = |(group, words): &(Group, String)| match pick {
                Pick::Group(g) => *group == g,
                Pick::Called(g, short) => (*group, words.as_str()) == (g, short),
            };
            let there = self.counts.kinds.iter().filter(|(kind, _)| of(kind));
            there.map(|(_, count)| count).sum()
        };
        let line = |pick: Pick| {
            let out = kinds::how_much(groups, types, pick);
            let open = match pick {
                Pick::Group(group) => Some(self.kinds_open.contains(&group)),
                Pick::Called(..) => None,
            };
            let on = alerts.for_eve(pick).is_some();
            let bell = Bell {
                on,
                does: if on { "Edit Alert" } else { "New Alert" }.into(),
            };
            CheckItem::Line(CheckLine {
                label: pick.label().into(),
                bell: Some(bell),
                open,
                partly: out.is_none(),
                inset: open.is_none(),
                on: out == Some(false),
                count: count(pick),
                ..CheckLine::default()
            })
        };
        let picks: Vec<Pick> = Group::ALL
            .into_iter()
            .flat_map(|group| {
                let within = self.kinds_open.contains(&group);
                let within = within.then(|| Pick::within(group)).into_iter().flatten();
                std::iter::once(Pick::Group(group)).chain(within)
            })
            .collect();
        let heads = CheckItem::Heads("In the List".into(), "Alert".into());
        let lines = picks.iter().map(|pick| line(*pick));
        let lines = std::iter::once(heads).chain(lines).collect();
        let on = |group: &Group| kinds::how_much(groups, types, Pick::Group(*group)) != Some(true);
        let on = Group::ALL.iter().filter(|g| on(g)).count();
        let says = match (on, groups.is_empty() && types.is_empty()) {
            (_, true) => "All Kinds".to_string(),
            (all, false) if all == Group::ALL.len() => "Some Kinds".into(),
            (on, false) => format!("{on} of {} Kinds", Group::ALL.len()),
        };
        self.picks = picks;
        self.kinds
            .update(cx, |list, cx| list.set(says, lines, Foot::default(), cx));
    }

    fn kind_checked(&mut self, ev: Checked, cx: &mut Context<Self>) {
        self.pointer = Pointer::default();
        let pick = |i: usize| self.picks.get(i).copied();
        match ev {
            Checked::Switch(i, on) => {
                let Some(pick) = pick(i) else {
                    return;
                };
                edit(&self.shared, cx, move |n| {
                    kinds::put(&mut n.left_out, &mut n.left_out_types, pick, !on)
                });
            }
            Checked::Only(i) => {
                let Some(pick) = pick(i) else {
                    return;
                };
                edit(&self.shared, cx, move |n| {
                    (n.left_out, n.left_out_types) = (Group::ALL.to_vec(), Vec::new());
                    kinds::put(&mut n.left_out, &mut n.left_out_types, pick, false);
                });
            }
            Checked::Open(i) => {
                if let Some(Pick::Group(group)) = pick(i) {
                    if !self.kinds_open.remove(&group) {
                        self.kinds_open.insert(group);
                    }
                    self.show_kinds(cx);
                }
            }
            Checked::Bell(i) => {
                if let Some(pick) = pick(i) {
                    panel_bridge::request(UiRequest::AlertForEve(pick));
                }
            }
            Checked::Link => {}
        }
    }

    /// The Characters field and its list.
    fn show_characters(&mut self, cx: &mut Context<Self>) {
        let known = self.shared.pilots.read(cx);
        let who = able(&self.shared.logins.read(cx).known);
        let left_out = &self.own.left_out_characters;
        let lines = who.iter().map(|who| {
            CheckItem::Line(CheckLine {
                label: who.name.clone().into(),
                icon: Some(icons::portrait()),
                picture: self.face(who.id, known),
                on: !left_out.contains(&who.id),
                count: self.counts.characters.get(&who.id).copied().unwrap_or(0),
                ..CheckLine::default()
            })
        });
        let lines: Vec<CheckItem> = lines.collect();
        let on = who.iter().filter(|w| !left_out.contains(&w.id)).count();
        let says = match who.len() {
            all if all == on => "All Characters".to_string(),
            all => format!("{on} of {all} Characters"),
        };
        self.listed = who.iter().map(|who| who.id).collect();
        self.characters
            .update(cx, |list, cx| list.set(says, lines, Foot::default(), cx));
    }

    fn character_checked(&mut self, ev: Checked, cx: &mut Context<Self>) {
        self.pointer = Pointer::default();
        let all = self.listed.clone();
        match ev {
            Checked::Switch(i, on) => {
                let Some(id) = all.get(i).copied() else {
                    return;
                };
                edit(&self.shared, cx, move |n| {
                    n.left_out_characters.retain(|other| *other != id);
                    if !on {
                        n.left_out_characters.push(id);
                    }
                });
            }
            Checked::Only(only) => {
                let others = all.into_iter().enumerate().filter(|(i, _)| *i != only);
                let others: Vec<u64> = others.map(|(_, id)| id).collect();
                edit(&self.shared, cx, move |n| {
                    n.left_out_characters.clone_from(&others)
                });
            }
            Checked::Open(_) | Checked::Bell(_) | Checked::Link => {}
        }
    }

    fn show_all(&mut self, cx: &mut Context<Self>) {
        edit(&self.shared, cx, |n| {
            n.left_out.clear();
            n.left_out_types.clear();
            n.left_out_characters.clear();
        });
    }

    /// Open a row of similar ones, or close it. With `all` of them, the rest
    /// of one that's open.
    pub(super) fn press(&mut self, group: u64, all: bool, cx: &mut Context<Self>) {
        if all {
            self.open.insert(group, true);
        } else if self.open.remove(&group).is_none() {
            self.open.insert(group, false);
        }
        self.pointer.moved = None;
        self.update(cx);
        self.see_in_sight(cx);
    }

    /// The player looks at the list: they see what's in sight.
    fn see_in_sight(&self, cx: &mut Context<Self>) {
        let eve = self.shared.eve.clone();
        let seen: Vec<_> = {
            let eve = eve.read(cx);
            let sight = self.rows.in_sight().flat_map(|line| line.messages());
            sight.filter(|m| eve.is_new(m)).cloned().collect()
        };
        if !seen.is_empty() {
            eve.update(cx, |eve, cx| eve.see(&seen, cx));
        }
    }

    fn pixels(&self, side: Pixels) -> u32 {
        (f32::from(side) * self.scale).round() as u32
    }

    fn face(&self, id: u64, known: &Known) -> Option<Arc<RenderImage>> {
        self.picture(Picture::Pilot(id), size::POPUP_PICTURE, known)
    }

    pub(super) fn picture(
        &self,
        picture: Picture,
        side: Pixels,
        known: &Known,
    ) -> Option<Arc<RenderImage>> {
        match known.drawn(picture, self.pixels(side)) {
            Drawn::There(there) if self.own.pictures => Some(there),
            _ => None,
        }
    }

    fn toolbar(&self, window: &Window) -> Div {
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let search = intel_rows::field(search);
        let (kinds, characters) = (self.kinds.clone(), self.characters.clone());
        // Without room for three beside each other.
        let three = size::FIELD_MIN * 3. + size::S8 * 2. + size::S12 * 2.;
        if content_size(window).width >= three {
            return intel_rows::toolbar()
                .child(search)
                .child(intel_rows::field(kinds))
                .child(intel_rows::field(characters));
        }
        let half = || div().flex_1().min_w_0();
        let both = div().flex().w_full().gap(size::S8);
        let both = both.child(half().child(kinds));
        intel_rows::toolbar()
            .child(search.w_full())
            .child(both.child(half().child(characters)))
    }

    /// Whose notifications can't be read, while others' are.
    fn lacks(&self, cx: &App) -> Option<Div> {
        let lacks = Lacks::of(&self.shared.logins.read(cx).known)?;
        if lacks.is_all() && self.counts.all == 0 {
            // It's said in the place of the list.
            return None;
        }
        let link = Link::to("lacks", lacks.link(), |cx| show_screen("EVE Logins", cx));
        Some(
            (div().flex().flex_none().flex_wrap().items_center())
                .gap(size::S8)
                .px(size::S12)
                .pb(size::S8)
                .text_size(text::BODY)
                .child(Note::new(lacks.says(), Tone::Normal))
                .child(link),
        )
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.lines.is_empty() {
            let nothing = self.nothing(window, cx);
            return (div().flex_1().min_h_0().child(nothing)).into_any_element();
        }
        let view = cx.entity();
        let width = content_size(window).width;
        let narrow = width < size::INTEL_NARROW;
        let draw = move |line: &Rc<Line>, window: &mut Window, cx: &mut App| {
            let t = tokens(window, cx);
            let this = view.read(cx);
            let known = this.shared.pilots.read(cx);
            let drawing = Drawing {
                view: &view,
                this,
                known,
                who: &this.shared.standings.read(cx).known(),
                own: &this.own,
                unseen: &this.unseen,
                now: now(),
                narrow,
                timer_words: width >= TIMER_WORDS,
                t: &t,
            };
            drawing.line(line)
        };
        let list = self.rows.element("notifications", draw, window, cx);
        list.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            this.pointer.moved = Some(Instant::now());
            this.pointer.at = Some(ev.position.y);
            this.see_in_sight(cx);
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

    /// Why nothing is listed, and what helps.
    fn nothing(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let searched = !self.term(cx).is_empty();
        let own = &self.own;
        let left_out = !own.left_out.is_empty()
            || !own.left_out_types.is_empty()
            || !own.left_out_characters.is_empty();
        if self.counts.all > 0 {
            let view = cx.entity();
            let all = left_out.then(|| {
                Button::new("all", "Show All")
                    .on_click(move |_, _, cx| view.update(cx, |v, cx| v.show_all(cx)))
            });
            return match (searched, left_out) {
                (true, true) => instead("None of the kinds and characters picked matches.", all),
                (true, false) => instead("No notification matches.", None),
                _ => instead("Nothing of the kinds and characters picked.", all),
            };
        }
        let t = tokens(window, cx);
        let logins = self.shared.logins.clone();
        let lacks = Lacks::of(&logins.read(cx).known);
        match lacks.filter(Lacks::is_all) {
            Some(Lacks::Keyring(problem)) => {
                let open = Button::new("characters", "Open Characters")
                    .on_click(|_, _, cx| show_screen("EVE Logins", cx));
                let why = "Without it, EVE's notifications can't be read.";
                middle(problem.to_string(), why, open.into_any_element(), &t)
            }
            Some(lacks) => {
                let (title, why) = match lacks {
                    Lacks::Login => (
                        "No Character Is Logged In",
                        "Log in to see what EVE tells them.",
                    ),
                    _ => (
                        "Not Allowed Yet",
                        "Log in again to let Dopamisk read EVE's notifications.",
                    ),
                };
                let button = logins::doing(&logins, cx).unwrap_or_else(|| {
                    Button::new("log-in", "Log In with EVE")
                        .primary()
                        .on_click(move |_, _, cx| logins.update(cx, |l, cx| l.log_in(cx)))
                        .into_any_element()
                });
                middle(title, why, button, &t)
            }
            None if !self.shared.eve.read(cx).has_answers() => instead("Asking EVE…", None),
            None => middle(
                "Nothing from EVE Yet",
                "EVE has new ones every 10 minutes.",
                div().into_any_element(),
                &t,
            ),
        }
    }

    /// "45 notifications, 3 new".
    fn foot(&self, cx: &App) -> Option<SharedString> {
        let (shown, all) = (self.counts.shown, self.counts.all);
        let s = if all == 1 { "" } else { "s" };
        let count = match all {
            0 => return None,
            all if all == shown => format!("{all} notification{s}"),
            all => format!("{shown} of {all} notification{s}"),
        };
        let eve = self.shared.eve.read(cx);
        let new = model::count_new(eve.all(), &self.own, |m| eve.is_new(m));
        Some(match new {
            0 => count.into(),
            new => format!("{count}, {new} new").into(),
        })
    }
}

/// Said in the middle of the window, where the list would be.
fn middle(
    title: impl Into<SharedString>,
    why: &'static str,
    below: AnyElement,
    t: &Tokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap(size::S8)
        .p(size::S12)
        .text_center()
        .child(
            Icon::new(icons::EVE)
                .size(size::NAV_ICON)
                .text_color(color(t.text_secondary)),
        )
        .child(
            (div().text_size(text::HEADER))
                .text_color(color(t.text_strong))
                .child(title.into()),
        )
        .child(part(color(t.text_secondary), why).text_size(text::BODY))
        .child(below)
        .into_any_element()
}

impl Pictured for NotificationsView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        self.rows.drawn()
    }

    fn want_pictures(&self, cx: &mut Context<Self>) {
        let viewer = Viewer::EveNotifications;
        if !self.own.pictures {
            return self
                .shared
                .pilots
                .update(cx, |known, _| known.close(viewer));
        }
        let (about, face) = (
            self.pixels(rows::picture(self.own.compact)),
            self.pixels(size::POPUP_PICTURE),
        );
        let mut wanted: Vec<(Picture, u32)> = Vec::new();
        let mut add = |picture| {
            if !wanted.contains(&picture) {
                wanted.push(picture);
            }
        };
        for line in self.rows.around(AHEAD) {
            line.about().into_iter().for_each(|p| add((p, about)));
            line.to()
                .iter()
                .for_each(|(id, _)| add((Picture::Pilot(*id), face)));
        }
        let characters = self.listed.iter();
        characters.for_each(|id| add((Picture::Pilot(*id), face)));
        self.shared.pilots.update(cx, |known, cx| {
            if let Some(missing) = known.missing_pictures(viewer, wanted) {
                known.open(viewer, cx);
                known.want(viewer, missing, cx);
            }
        });
    }
}

impl Render for NotificationsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        intel_pictures::look(self, cx);
        let t = tokens(window, cx);
        let line = || div().flex_none().h(size::LINE).bg(color(t.divider));
        let foot = self.foot(cx).map(|said| {
            (div().flex().flex_none().items_center())
                .h(size::CHECK_ROW)
                .px(size::S12)
                .text_size(text::DETAIL)
                .child(part(color(t.text_secondary), said))
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .pt(size::S8)
            .on_key_down(cx.listener(|this, _, _, cx| this.see_in_sight(cx)))
            .child(self.toolbar(window))
            .children(self.lacks(cx))
            .child(line())
            .child(self.body(window, cx))
            .children(foot.map(|foot| {
                (div().flex().flex_col().flex_none())
                    .child(line())
                    .child(foot)
            }))
    }
}
