//! Draws an entry of the Feed (docs/design.md, Feed): what happened on a
//! line or two, and the rest once it's open. What it says is in
//! `crate::feed::entry`.

use gpui::{
    div, prelude::*, relative, AnyElement, App, Div, ElementId, Pixels, Role, SharedString, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use crate::eve_data;
use crate::feed::entry::{Entry, Kind, Mood, Said, What};
use crate::intel::state::Found;
use crate::map::intel::NEW;
use crate::notifications::card::{card, Card};
use crate::notifications::Notification;
use crate::panel::kit::frame::{self, KeyPress};
use crate::panel::kit::{icons, Truncated};
use crate::panel::screens::alerts::details::{actions, details};
use crate::panel::screens::intel_card::{self, age, bell, inked, which_alerts, worst, Look, ROW};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text};
use crate::panel_bridge::UiRequest;
use crate::standings::Standings;

/// Where what it says begins: after how long ago, and its icon.
const WORDS: Pixels = size::FEED_WORDS;

pub fn icon(kind: Kind) -> IconName {
    match kind {
        Kind::Intel => icons::SYSTEM,
        Kind::Kill => icons::KILL,
        Kind::Chat => icons::REPORTS,
        Kind::Own => icons::SHIP,
        Kind::Eve => icons::EVE,
        Kind::Threat => icons::THREATS,
        Kind::Dopamisk => icons::GEAR,
    }
}

/// How an entry is, besides what it says.
pub struct State {
    /// From the nearest of my characters.
    pub jumps: Option<u32>,
    pub picked: bool,
    pub open: bool,
    /// Whether a press opens it.
    pub opens: bool,
}

/// Whether the details say all of the second line.
fn says_it_below(entry: &Entry) -> bool {
    entry.kind() != Kind::Own
}

/// How high an entry is while it's closed.
pub fn height(entry: &Entry, who: &Standings) -> Pixels {
    let rest = entry
        .said(eve_data::universe(), eve_data::types(), who)
        .rest;
    let second = match rest.iter().all(|r| r.is_empty()) {
        true => Pixels::ZERO,
        false => size::LIST_ROW,
    };
    size::POPUP_ROW + second + size::S4 + size::LINE
}

/// An entry's line or two. A press opens it, or shows its system.
pub fn head(
    entry: &Entry,
    state: &State,
    look: &Look,
    press: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = look.t;
    let place = entry.place(look.data);
    let Said {
        first: said,
        friendly,
        rest,
        mood,
    } = entry.said(look.data, eve_data::types(), look.who);
    let said_ink = match mood {
        _ if entry.is_clear() => t.positive,
        Mood::Plain => t.text,
        Mood::Hostiles => t.negative,
        Mood::Friends => t.friend,
        Mood::Loss => t.negative,
    };
    let (far, far_ink) = match state.jumps {
        Some(0) => ("Here".into(), t.primary),
        Some(1) => ("1 jump".into(), t.text_secondary),
        Some(n) => (format!("{n} jumps"), t.text_secondary),
        None => (String::new(), t.text_secondary),
    };
    let secs = look.now - entry.time;
    let when = age(secs);
    let when_ink = match secs < NEW {
        true => t.text_strong,
        false => t.text_secondary,
    };
    let rest = rest.join(", ");
    let count = friendly.clone().unwrap_or_default();
    let spoken: Vec<String> = [
        place.clone(),
        said.clone(),
        count,
        rest.clone(),
        far.clone(),
    ]
    .into_iter()
    .filter(|said| !said.is_empty())
    .chain([format!("{when} ago")])
    .collect();
    let mut spoken = spoken.join(", ");
    if let Some(which) = which_alerts(&entry.alerts) {
        spoken = format!("{spoken}. {which}");
    }
    // The others are too faint on a row that's picked.
    let ink = |ink| if state.picked { t.text } else { ink };
    let warning = entry.is_danger(look.who).then(|| {
        let sign = Icon::new(icons::ALERT).size(size::ICON);
        sign.flex_none().text_color(color(t.warning))
    });
    let first = div()
        .flex()
        .items_center()
        .gap(size::S8)
        .h(size::POPUP_ROW)
        .child(
            div()
                .flex_none()
                .w(size::POPUP_AGE)
                .text_right()
                .whitespace_nowrap()
                .map(|d| inked(d, ink(when_ink), t))
                .child(when),
        )
        .child(
            inked(div().flex_none(), ink(t.text_secondary), t)
                .child(Icon::new(icon(entry.kind())).size(size::ICON)),
        )
        .child(
            div()
                .min_w_0()
                // It says the most, and a system's name is short.
                .flex_none()
                .when(entry.system.is_none(), |d| d.max_w(relative(0.4)))
                .text_color(color(t.text_strong))
                .child(Truncated::new("place", place)),
        )
        .children(warning)
        .child(
            div()
                .min_w_0()
                .flex()
                .child(
                    div()
                        .map(|d| match friendly {
                            // Rather cut than how many hostiles there are.
                            Some(_) => d.flex_none(),
                            None => d.min_w_0(),
                        })
                        .map(|d| inked(d, ink(said_ink), t))
                        .child(Truncated::new("said", said)),
                )
                .children(friendly.map(|friendly| {
                    let comma = inked(div().flex_none(), ink(t.text_secondary), t);
                    let count = inked(div().min_w_0(), ink(t.friend), t);
                    (div().flex().min_w_0())
                        .child(comma.mr(size::S4).child(","))
                        .child(count.child(Truncated::new("friendly", friendly)))
                })),
        )
        .children(bell(&entry.alerts, t))
        .child(div().flex_1())
        .child(inked(div().flex_none(), ink(far_ink), t).child(far));
    // A friend is no threat.
    let pilots = entry.pilots().filter(|&id| !look.who.is_friend(id));
    let pilots: Vec<u64> = pilots.collect();
    let tag = look.tags.then(|| worst(&pilots, look)).flatten();
    let hidden = rest.is_empty() || (state.open && says_it_below(entry));
    let second = (!hidden).then(|| {
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::LIST_ROW)
            .line_height(size::LIST_ROW)
            .pl(WORDS)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .map(|d| inked(d, ink(t.text_secondary), t))
                    .map(|d| match state.open {
                        // All of it, over as many lines as it takes.
                        true => d.child(rest),
                        false => d.child(Truncated::new("rest", rest)),
                    }),
            )
            .children(tag)
    });
    let id = ElementId::from(("entry", entry.id));
    let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle());
    // In the dock nothing takes the keyboard.
    let focus = focus.read(cx).clone().tab_stop(look.keys);
    let ring = frame::shows_ring(&focus, window);
    let keys = KeyPress::new(&id, &focus, window, cx);
    let head = div()
        .id(id)
        .group(ROW)
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .pl(size::S8)
        // The scrollbar lies over them.
        .pr(size::S16 + size::S4)
        .pb(size::S4)
        .text_size(text::DETAIL)
        .cursor_pointer()
        .when(look.keys, |d| keys.listen(d.track_focus(&focus)))
        .role(Role::Button)
        .aria_label(spoken)
        .when(state.opens, |d| d.aria_expanded(state.open))
        // Also from the keyboard: gpui makes a click of its press.
        .on_click(move |_, window, cx| press(window, cx))
        .when(state.picked, |d| d.bg(color(t.selected_item)))
        .when(!state.picked, |d| {
            // gpui keeps the one the pointer was on when it left the window.
            let here = window.is_window_hovered();
            d.hover(|s| if here { s.bg(color(t.hover)) } else { s })
        })
        .active(|s| s.bg(color(t.pressed)))
        .when(keys.down, |d| d.bg(color(t.pressed)))
        .child(first)
        .children(second)
        .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
    head.into_any_element()
}

/// What an entry's details say, and what's drawn of who's there, if it's
/// about intel or a kill.
pub fn drawn<'a>(
    entry: &Entry,
    who: &Standings,
    stats: impl Fn(u64) -> Option<&'a crate::pilots::stats::Stats>,
) -> (Notification, Option<(usize, Card)>) {
    let mut note = entry.details(who);
    let card = entry
        .system
        .and_then(|s| Some((s, card(&note, true, who, stats)?)));
    // Both lines say it already, but for who they are and who flies what.
    let says_more = match entry.what {
        What::Threat(_) => note.found.iter().any(|f| !matches!(f, Found::Others(_))),
        _ => note.own.is_none(),
    };
    if !says_more {
        note.text.clear();
    }
    (note, card)
}

/// What an entry says below its line or two once it's open: what a
/// notification does, and what can be done about it.
pub fn below(
    entry: &Entry,
    shared: &Shared,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let (note, card) = drawn(entry, look.who, |id| look.known.stats(id));
    let has_rows = card.is_some();
    let rows = card.map(|(system, card)| {
        let rows = intel_card::rows(&card.popup, system, look, window, cx).0;
        // Their icons are in line with the words above.
        div().pl(WORDS - size::S8).children(rows)
    });
    let edit = UiRequest::EditAlertOf(entry.id);
    div()
        .flex()
        .flex_col()
        .pl(size::S8)
        .pr(size::S16 + size::S4)
        .pb(size::S12)
        .text_size(text::DETAIL)
        .children(rows)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(size::S8)
                .pl(WORDS)
                .pt(size::S4)
                .child(details(&note, has_rows, window, cx))
                .children(actions(&note, edit, shared, cx)),
        )
}

/// What a group of entries is called.
pub fn group(title: &'static str, look: &Look) -> Div {
    div()
        .flex()
        .items_center()
        .h(size::POPUP_ROW)
        .px(size::S12)
        .text_size(text::DETAIL)
        .text_color(color(look.t.text_secondary))
        .child(SharedString::from(title))
}
