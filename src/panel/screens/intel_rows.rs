//! What the windows showing intel share: the list of rows they scroll,
//! how a system, a pilot or a ship is drawn in one, the toolbar over it,
//! and what's shown instead when there's no intel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, list, prelude::*, AnyElement, App, Context, Div, ElementId, FocusHandle, FollowMode, Hsla,
    KeyDownEvent, ListAlignment, ListOffset, ListState, Pixels, SharedString, Stateful, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::Shared;
use crate::clock::ago;
use crate::config::{IntelKind, Near};
use crate::eve_data;
use crate::intel::source::Source;
use crate::map::colors::WORMHOLE;
use crate::panel::intel::Reading;
use crate::panel::kit::{
    content_size, flag, frame, icons, square, Button, Link, NameLink, Note, Tip as _, Tone,
};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::Page;
use crate::standings::{sides, Standings};

/// How long rows wait after the pointer moved over them, and at most if
/// it keeps moving.
const STILL: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(8);

/// A row of [`Rows`].
pub trait Row: 'static {
    /// Tells it from the others, whatever it says now.
    fn key(row: &Rc<Self>) -> usize;
}

/// A long list of rows that differ in height: only those in sight are
/// drawn. It's told which came, went or moved rather than starting over,
/// so it stays where it's scrolled to.
pub struct Rows<T> {
    rows: Rc<Vec<Rc<T>>>,
    list: ListState,
    /// The places of those last drawn: the ones in sight, and those next to
    /// them that weren't measured yet.
    drawn: Rc<RefCell<Vec<usize>>>,
    newest_last: bool,
    /// To scroll it with the keys.
    focus: FocusHandle,
}

impl<T: Row> Rows<T> {
    /// `newest_last`: it begins at the end, and follows it.
    pub fn new(newest_last: bool, cx: &mut App) -> Self {
        Rows {
            rows: Rc::default(),
            list: new_list(newest_last),
            drawn: Rc::default(),
            newest_last,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    /// Turn it over, which starts it over.
    pub fn set_newest_last(&mut self, newest_last: bool) {
        if newest_last != self.newest_last {
            self.newest_last = newest_last;
            self.list = new_list(newest_last);
            self.rows = Rc::default();
        }
    }

    /// The rows are of another height now.
    pub fn remeasure(&self) {
        self.list.remeasure();
    }

    /// Show `rows`. One not drawn yet is guessed to be `height` high, for
    /// the scrollbar. The row at `pointer`, a height in the window, stays
    /// there, unless the list is at its top.
    /// Returns whether anything changed.
    pub fn set(&mut self, rows: Vec<Rc<T>>, height: Pixels, pointer: Option<Pixels>) -> bool {
        let same = |(a, b): (&Rc<T>, &Rc<T>)| Rc::ptr_eq(a, b);
        if rows.len() == self.rows.len() && rows.iter().zip(self.rows.iter()).all(same) {
            return false;
        }
        let keys = |rows: &[Rc<T>]| rows.iter().map(T::key).collect::<Vec<_>>();
        let top = self.list.logical_scroll_top();
        let at_top = top.item_ix == 0 && top.offset_in_item <= size::LINE;
        let pointed = pointer.filter(|_| !at_top).and_then(|y| self.row_at(y));
        let pointed = pointed.and_then(|(key, above)| {
            let at = rows.iter().position(|row| T::key(row) == key)?;
            Some((at, above))
        });
        // How high those in sight are: the list forgets, or guesses.
        let drawn: HashMap<usize, Pixels> = (self.rows.iter().enumerate())
            .skip(top.item_ix)
            .map_while(|(i, row)| Some((T::key(row), self.list.bounds_for_item(i)?.size.height)))
            .collect();
        // From the last, for the places of those before to stay right.
        for (old, count) in changes(&keys(&self.rows), &keys(&rows)).into_iter().rev() {
            self.list.splice(old, count);
        }
        if at_top && !self.newest_last {
            // New ones come in at the top: stay there, not on the old one.
            self.list.scroll_to(ListOffset::default());
        }
        self.list = self.list.clone().with_uniform_item_height(height);
        if let Some((at, above)) = pointed {
            let high = |i: usize| *drawn.get(&T::key(&rows[i])).unwrap_or(&height);
            let (item_ix, offset_in_item) = above_it(at, above, high);
            self.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item,
            });
        }
        self.rows = Rc::new(rows);
        true
    }

    /// The key of the row at `y` in the window, and how far its top is
    /// below the list's.
    fn row_at(&self, y: Pixels) -> Option<(usize, Pixels)> {
        let top = self.list.logical_scroll_top().item_ix;
        let mut rows = self.rows.iter().enumerate().skip(top);
        rows.find_map(|(i, row)| {
            let bounds = self.list.bounds_for_item(i)?;
            let there = bounds.top() <= y && y < bounds.bottom();
            there.then(|| {
                (
                    T::key(row),
                    bounds.top() - self.list.viewport_bounds().top(),
                )
            })
        })
    }

    /// Bring the row with this key in sight.
    pub fn reveal(&self, key: usize) {
        if let Some(i) = self.rows.iter().position(|row| T::key(row) == key) {
            self.list.scroll_to_reveal_item(i);
        }
    }

    /// Each row's key, and how high it was drawn if it was in sight, or
    /// below it.
    pub fn heights(&self) -> impl Iterator<Item = (usize, Option<Pixels>)> + '_ {
        let rows = self.rows.iter().enumerate();
        rows.map(|(i, row)| {
            let bounds = self.list.bounds_for_item(i);
            (T::key(row), bounds.map(|b| b.size.height))
        })
    }

    pub fn go_to_top(&mut self) {
        self.list.scroll_to(ListOffset::default());
    }

    /// The rows in sight when last drawn.
    pub fn in_sight(&self) -> impl Iterator<Item = &T> {
        let top = self.list.logical_scroll_top().item_ix;
        let bottom = self.list.viewport_bounds().bottom();
        let seen = move |i| (self.list.bounds_for_item(i)).is_some_and(|b| b.top() < bottom);
        let from_top = self.rows.iter().enumerate().skip(top);
        from_top
            .take_while(move |(i, _)| seen(*i))
            .map(|(_, row)| &**row)
    }

    /// The places of the rows last drawn, in order.
    pub fn drawn(&self) -> Vec<usize> {
        let mut drawn = self.drawn.borrow().clone();
        drawn.sort_unstable();
        drawn.dedup();
        drawn
    }

    /// Each row, in order.
    pub fn all(&self) -> impl Iterator<Item = &Rc<T>> {
        self.rows.iter()
    }

    /// The rows last drawn, then up to `ahead` after them, and before.
    pub fn around(&self, ahead: usize) -> impl Iterator<Item = &Rc<T>> {
        let places = around(self.drawn(), ahead);
        places.into_iter().filter_map(|i| self.rows.get(i))
    }

    /// The list, filling what's left of its window. Each row is drawn by
    /// `draw`.
    pub fn element<V: 'static>(
        &self,
        id: &'static str,
        draw: impl Fn(&Rc<T>, &mut Window, &mut App) -> AnyElement + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Stateful<Div> {
        let (rows, drawn) = (self.rows.clone(), self.drawn.clone());
        drawn.borrow_mut().clear();
        let rows = list(self.list.clone(), move |i, window, cx| match rows.get(i) {
            Some(row) => {
                drawn.borrow_mut().push(i);
                draw(row, window, cx)
            }
            None => div().into_any_element(),
        });
        let ring = frame::shows_ring(&self.focus, window);
        let border = color(tokens(window, cx).border_primary);
        let (list, focus) = (self.list.clone(), self.focus.clone());
        div()
            .id(id)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |_, ev: &KeyDownEvent, window, cx| {
                if scroll(&list, ev) {
                    // From a link, which is gone once out of sight, and
                    // the keys with it.
                    focus.focus(window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.size_full())
            .vertical_scrollbar(&self.list)
            .when(ring, |d| d.child(frame::edge_ring(border)))
    }
}

fn new_list(newest_last: bool) -> ListState {
    let (alignment, follow) = if newest_last {
        (ListAlignment::Bottom, FollowMode::Tail)
    } else {
        (ListAlignment::Top, FollowMode::Normal)
    };
    let list = ListState::new(0, alignment, size::PREVIEW_MAX);
    list.set_follow_mode(follow);
    list
}

/// Scroll a list as a key says, if it says so.
fn scroll(list: &ListState, ev: &KeyDownEvent) -> bool {
    if ev.keystroke.modifiers.modified() {
        return false;
    }
    let line = size::MESSAGE_LINE;
    let page = (list.viewport_bounds().size.height - line).max(line);
    match ev.keystroke.key.as_str() {
        "down" => list.scroll_by(line),
        "up" => list.scroll_by(-line),
        "pagedown" => list.scroll_by(page),
        "pageup" => list.scroll_by(-page),
        "home" => list.scroll_to(ListOffset::default()),
        "end" => list.scroll_to_end(),
        _ => return false,
    }
    true
}

/// What's at the top of a list, and how much of it is out of sight, when
/// the top of row `at` is so far below the list's.
fn above_it(at: usize, below: Pixels, high: impl Fn(usize) -> Pixels) -> (usize, Pixels) {
    let (mut first, mut left) = (at, below);
    // Less than a pixel is how places are rounded.
    while left >= size::LINE && first > 0 {
        first -= 1;
        left -= high(first);
    }
    (first, (-left).max(Pixels::ZERO))
}

/// What turns `old` into `new`: ranges of `old`, and how many rows take
/// their place. The most rows that can stay do.
fn changes(old: &[usize], new: &[usize]) -> Vec<(Range<usize>, usize)> {
    let mut changes = Vec::new();
    let (mut next_old, mut next_new) = (0, 0);
    let end = (old.len(), new.len());
    for (in_old, in_new) in staying(old, new).into_iter().chain([end]) {
        if in_old > next_old || in_new > next_new {
            changes.push((next_old..in_old, in_new - next_new));
        }
        (next_old, next_new) = (in_old + 1, in_new + 1);
    }
    changes
}

/// The longest run of rows in both, in the same order: their places.
fn staying(old: &[usize], new: &[usize]) -> Vec<(usize, usize)> {
    let places: HashMap<usize, usize> = new.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    // Each row in both, and the one before it in the best run to it.
    let mut both: Vec<(usize, usize, Option<usize>)> = Vec::new();
    // The end of the best run of each length, by its place in `both`.
    let mut ends: Vec<usize> = Vec::new();
    for (in_old, key) in old.iter().enumerate() {
        let Some(&in_new) = places.get(key) else {
            continue;
        };
        let length = ends.partition_point(|&e| both[e].1 < in_new);
        let before = length.checked_sub(1).map(|i| ends[i]);
        match ends.get_mut(length) {
            Some(end) => *end = both.len(),
            None => ends.push(both.len()),
        }
        both.push((in_old, in_new, before));
    }
    let mut run = Vec::new();
    let mut at = ends.last().copied();
    while let Some(i) = at {
        let (in_old, in_new, before) = both[i];
        run.push((in_old, in_new));
        at = before;
    }
    run.reverse();
    run
}

/// These places, then so many after the last, and before the first.
fn around(places: Vec<usize>, ahead: usize) -> Vec<usize> {
    let (Some(&first), Some(&last)) = (places.first(), places.last()) else {
        return places;
    };
    let before = (first.saturating_sub(ahead)..first).rev();
    let after = last + 1..=last + ahead;
    places.into_iter().chain(after).chain(before).collect()
}

/// How high a row of one line, itself so high, is.
pub fn row_height(compact: bool, line: Pixels) -> Pixels {
    let divider = if compact { Pixels::ZERO } else { size::LINE };
    line + padding(compact) * 2. + divider
}

/// Above and below a row.
pub fn padding(compact: bool) -> Pixels {
    if compact {
        Pixels::ZERO
    } else {
        size::S4
    }
}

/// A row: when, then words that wrap like a sentence's, in lines so high.
pub fn row(
    key: usize,
    compact: bool,
    line: Pixels,
    when: impl IntoElement,
    words: Vec<AnyElement>,
    t: &Tokens,
) -> AnyElement {
    div()
        // Its own, whatever comes in before it: links keep a state.
        .id(("row", key))
        .flex()
        .w_full()
        .gap(size::S12)
        .px(size::S12)
        .py(padding(compact))
        .line_height(line)
        .when(!compact, |d| d.border_b_1().border_color(color(t.divider)))
        .child(when)
        .child(
            div()
                .flex()
                .flex_wrap()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_x(size::S8)
                // Lines as high as their pictures would touch.
                .when(line > size::MESSAGE_LINE, |d| d.gap_y(size::S4))
                .children(words),
        )
        .into_any_element()
}

/// Some words.
pub fn part(color: Hsla, text: impl Into<SharedString>) -> Div {
    div().min_w_0().text_color(color).child(text.into())
}

fn text(text: impl Into<SharedString>) -> AnyElement {
    div().min_w_0().child(text.into()).into_any_element()
}

/// Words after an icon.
fn marked(mark: Hsla, icon: impl Into<Icon>, color: Hsla, words: AnyElement) -> Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .text_color(color)
        .child(
            Icon::new(icon)
                .size(size::ICON)
                .flex_none()
                .text_color(mark),
        )
        .child(words)
}

/// "HED-GP 3 j", and its region with `region`: a system, with what's
/// said around its name. A click shows it on the map, if it's on it.
/// `id` is its own in its row.
pub fn system(
    id: usize,
    system: usize,
    (before, after): (&str, &str),
    region: bool,
    jumps: Option<u32>,
    t: &Tokens,
) -> AnyElement {
    let aside = color(t.text_secondary);
    let universe = eve_data::universe();
    let system = &universe.systems[system];
    let region = universe.region(system.region).filter(|_| region);
    let name = format!("{before}{}{after}", system.name);
    let name = if system.map.is_some() {
        let eve_id = system.id;
        let show = move |_: &mut App| {
            panel_bridge::request(UiRequest::ShowOnMap(Some(eve_id)));
        };
        (Link::to(("system", id), name, show).tip("Show on Map"))
            .ink(color(t.primary))
            .into_any_element()
    } else {
        text(name)
    };
    marked(aside, icons::SYSTEM, color(t.primary), name)
        .children(region.map(|r| part(aside, r.name.clone())))
        .children(jumps.map(|n| part(aside, format!("{n} j"))))
        .into_any_element()
}

pub fn pilot(name: impl Into<SharedString>, ink: Hsla, t: &Tokens) -> AnyElement {
    marked(color(t.text_secondary), icons::portrait(), ink, text(name)).into_any_element()
}

/// A pilot by their ID, with a flag where the icon would be once it's known
/// what they are to me. Who isn't `there` any more is no brighter than the
/// rest. With a `link`, its place in the row, their name leads to their page.
pub fn known_pilot(
    id: u64,
    name: impl Into<SharedString>,
    there: bool,
    link: Option<usize>,
    who: &Standings,
    t: &Tokens,
) -> AnyElement {
    let name = pilot_name(id, name, there, link, who, t);
    let Some(standing) = who.of(id) else {
        let mark = color(t.text_secondary);
        return marked(mark, icons::portrait(), mark, name).into_any_element();
    };
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .child(flag(Some(standing.flag)))
        .child(name)
        .into_any_element()
}

/// Their name alone, in a friend's colour if they are one. What they are to
/// me is its tooltip. See [`known_pilot`] for `link`.
pub fn pilot_name(
    id: u64,
    name: impl Into<SharedString>,
    there: bool,
    link: Option<usize>,
    who: &Standings,
    t: &Tokens,
) -> AnyElement {
    let name: SharedString = name.into();
    let standing = who.of(id);
    let ink = color(match standing {
        _ if !there => t.text_secondary,
        Some(s) if s.flag.is_friend() => t.friend,
        _ => t.text_strong,
    });
    let words = div().min_w_0().text_color(ink).child(name.clone());
    if let Some(place) = link {
        let link = pilot_link(("pilot", place), id, &name, who, words);
        return link.tab_stop().into_any_element();
    }
    (words.id(("pilot", id)))
        .tip(standing_words(id, who))
        .into_any_element()
}

/// What a pilot is to me, or why nobody knows.
fn standing_words(id: u64, who: &Standings) -> String {
    let why = || who.unknown_because(id).to_string();
    who.of(id).map_or_else(why, sides::words)
}

/// `child`, which leads to a pilot's page.
pub fn pilot_link(
    element: (&'static str, usize),
    pilot: u64,
    name: &str,
    who: &Standings,
    child: impl IntoElement,
) -> NameLink {
    let said = on_zkillboard(name);
    let tip = format!("{}\n{said}", standing_words(pilot, who));
    NameLink::new(element, Page::Pilot(pilot).url(), said, child).tip(tip)
}

/// What a link to the page of one of these says.
pub fn on_zkillboard(name: &str) -> String {
    format!("{name} on zKillboard")
}

/// "3 × Sabre".
pub fn so_many(name: &str, count: u32) -> String {
    match count {
        1 => name.to_string(),
        n => format!("{n} × {name}"),
    }
}

/// Words that ask for attention.
pub fn alert(words: impl Into<SharedString>, t: &Tokens) -> AnyElement {
    let mark = color(t.warning);
    marked(mark, icons::ALERT, color(t.text_strong), text(words)).into_any_element()
}

/// What's said of a wormhole: that there's one, or that it's closed.
pub fn wormhole(words: impl Into<SharedString>, closed: bool, t: &Tokens) -> AnyElement {
    let (mark, icon, ink) = match closed {
        true => (color(t.text_secondary), icons::wormhole_closed(), t.text),
        false => (color(Rgb(WORMHOLE)), icons::wormhole(), t.text_strong),
    };
    marked(mark, icon, color(ink), text(words)).into_any_element()
}

/// How a system is told to be clear, whatever word it was.
pub const CLEAR: &str = "Clear";

/// "✓ Clear".
pub fn clear(t: &Tokens) -> AnyElement {
    let ink = color(t.positive);
    marked(ink, icons::CLEAR, ink, text(CLEAR)).into_any_element()
}

pub fn ship_name(ship: u32) -> Option<&'static str> {
    eve_data::types().get(ship).map(|t| t.name.as_str())
}

/// The strip over the list.
pub fn toolbar() -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap(size::S8)
        .px(size::S12)
        .py(size::S8)
}

/// A field of the toolbar.
pub fn field(field: impl IntoElement) -> Div {
    div().flex_1().min_w(size::FIELD_MIN).child(field)
}

/// A toolbar with a search and two lists to pick from. Without room for three
/// beside each other, the search is over the lists.
pub fn three_fields(
    search: impl IntoElement,
    kinds: impl IntoElement,
    characters: impl IntoElement,
    window: &Window,
) -> Div {
    let search = field(search);
    let three = size::FIELD_MIN * 3. + size::S8 * 2. + size::S12 * 2.;
    if content_size(window).width >= three {
        return toolbar()
            .child(search)
            .child(field(kinds))
            .child(field(characters));
    }
    let half = || div().flex_1().min_w_0();
    let both = div().flex().w_full().gap(size::S8);
    let both = both.child(half().child(kinds));
    toolbar()
        .child(search.w_full())
        .child(both.child(half().child(characters)))
}

/// Whether the rows wait for the pointer to rest.
#[derive(Default)]
pub struct Pointer {
    pub moved: Option<Instant>,
    /// How far down the window it is, over the list.
    pub at: Option<Pixels>,
    /// Since when there's something new to show.
    pub waiting: Option<Instant>,
}

impl Pointer {
    pub fn holds(&self, now: Instant) -> bool {
        let within = |since: Option<Instant>, long| since.is_some_and(|s| now - s < long);
        within(self.moved, STILL) && (self.waiting.is_none() || within(self.waiting, LONGEST))
    }
}

pub fn options_label(open: bool) -> &'static str {
    if open {
        "Hide Options"
    } else {
        "Show Options"
    }
}

/// The button of the toolbar that shows or hides the options.
pub fn options_button(open: bool) -> Button {
    Button::icon_only("options", icons::SETTINGS, options_label(open)).selected(open)
}

/// Said where the list would be.
pub fn instead(note: impl Into<SharedString>, button: Option<Button>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(size::S8)
        .items_start()
        .p(size::S12)
        .child(Note::new(note, Tone::Secondary))
        .children(button)
        .into_any_element()
}

/// Why there's nothing near enough.
pub fn nothing_near(near: Near, shared: &Shared, cx: &App) -> &'static str {
    if near == Near::Map {
        "Nothing in the regions open on the map."
    } else if shared.intel.read(cx).positions.is_empty() {
        "None of your characters is in the game, so nothing is near them."
    } else {
        "Nothing near your characters."
    }
}

/// How many systems out of it there's intel on.
pub fn elsewhere(systems: usize) -> String {
    match systems {
        1 => "There's intel on 1 system elsewhere.".into(),
        n => format!("There's intel on {n} systems elsewhere."),
    }
}

/// Why there can't be any intel, if that's so.
pub fn no_intel(shared: &Shared, cx: &App) -> Option<AnyElement> {
    if shared.config(cx).intel.channels.is_empty() {
        let choose = Button::new("choose", "Choose Intel Channels")
            .on_click(|_, _, cx| crate::panel::app::show_screen("Intel Sources", cx));
        let note = "Choose the chat channels where intel is reported, and it shows here.";
        return Some(instead(note, Some(choose)));
    }
    let note = match shared.intel.read(cx).reading {
        Reading::Started => "Reading the chat logs…",
        Reading::NoLogs => {
            "EVE's chat logs weren't found. Settings > EVE > Sync can set where EVE keeps its settings."
        }
        Reading::Done => return None,
    };
    Some(instead(note, None))
}

/// What a source looks like.
pub fn source_icon(source: &Source) -> Icon {
    match source {
        Source::Channel(_) | Source::Kind(IntelKind::OtherChats) => Icon::new(icons::REPORTS),
        Source::Kind(IntelKind::ZKillboard) => icons::zkillboard(),
        Source::Kind(IntelKind::Threats) => Icon::new(icons::THREATS),
        Source::Kind(IntelKind::EveNotifications) => Icon::new(icons::EVE),
        Source::Kind(IntelKind::Sovereignty) => Icon::new(icons::CONTESTED),
        Source::Kind(IntelKind::Dopamisk) => icons::dopamisk(),
        Source::Kind(IntelKind::OwnFinds) => icons::scanner(),
        Source::Website(_) => icons::website(),
    }
}

/// Where something is from, as an icon: `by` whom and how long ago is in its
/// tooltip.
pub fn source_mark(
    id: impl Into<ElementId>,
    from: &Source,
    by: Option<&str>,
    secs: Option<i64>,
    t: &Tokens,
) -> Stateful<Div> {
    let who = match (from, by) {
        (Source::Kind(IntelKind::EveNotifications), Some(by)) => format!("EVE notified {by}"),
        (Source::Kind(IntelKind::Threats), Some(by)) => format!("Seen by {by}"),
        (from, Some(by)) => format!("From {}, by {by}", from.name()),
        (from, None) => format!("From {}", from.name()),
    };
    let tip = match secs {
        Some(secs) => format!("{who}, {} ago", ago(secs)),
        None => who,
    };
    square(size::ICON)
        .id(id)
        .text_color(color(t.text_secondary))
        .tip(tip)
        .child(source_icon(from).size(size::ICON))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_pointed_at_stays_in_its_place() {
        // Rows of 10, 20, 30 and 40 lines.
        let line = size::LINE;
        let high = |i: usize| line * (10. * (i + 1) as f32);
        let top = |at, below: f32| above_it(at, line * below, high);
        assert_eq!(top(2, 0.), (2, Pixels::ZERO));
        assert_eq!(top(2, 20.), (1, Pixels::ZERO));
        assert_eq!(top(2, 25.), (0, line * 5.));
        // Its own top is out of sight.
        assert_eq!(top(2, -5.), (2, line * 5.));
        // Nothing more above.
        assert_eq!(top(1, 50.), (0, Pixels::ZERO));
    }

    #[test]
    fn those_in_sight_come_first() {
        assert_eq!(around(vec![2, 3], 3), [2, 3, 4, 5, 6, 1, 0]);
        assert_eq!(around(vec![], 3), [] as [usize; 0]);
    }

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
    fn says_what_changed() {
        assert_eq!(changes(&[1, 2], &[1, 2]), []);
        assert_eq!(changes(&[1, 2], &[0, 1, 2]), [(0..0, 1)]);
        assert_eq!(changes(&[1, 2], &[1, 2, 3, 4]), [(2..2, 2)]);
        assert_eq!(changes(&[1, 2, 3], &[3]), [(0..2, 0)]);
        assert_eq!(changes(&[], &[3]), [(0..0, 1)]);
        assert_eq!(changes(&[3], &[]), [(0..1, 0)]);
        // One in, one out.
        assert_eq!(changes(&[1, 2, 3], &[0, 1, 2]), [(0..0, 1), (2..3, 0)]);
        // One moves to the top, or to the bottom: the others stay.
        assert_eq!(changes(&[1, 2, 3], &[3, 1, 2]), [(0..0, 1), (2..3, 0)]);
        assert_eq!(changes(&[1, 2, 3], &[2, 3, 1]), [(0..1, 0), (3..3, 1)]);
    }

    #[test]
    fn changes_lead_to_the_new_rows() {
        let shuffled = |by: usize| {
            (0..40)
                .map(move |i| i * by % 41)
                .filter(move |i| i % 5 != by % 5)
        };
        for (a, b) in [(1, 7), (3, 20), (12, 12), (40, 1)] {
            let (old, new): (Vec<usize>, Vec<usize>) =
                (shuffled(a).collect(), shuffled(b).collect());
            let mut rows: Vec<Option<usize>> = old.iter().copied().map(Some).collect();
            for (range, count) in changes(&old, &new).into_iter().rev() {
                rows.splice(range, std::iter::repeat_n(None, count));
            }
            assert_eq!(rows.len(), new.len());
            assert!(rows
                .iter()
                .zip(&new)
                .all(|(r, n)| r.is_none_or(|r| r == *n)));
        }
    }
}
