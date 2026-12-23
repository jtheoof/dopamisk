//! Draws the popup by a system with intel (docs/design.md, Map), and what
//! the card of the system picked has of it, its first two lines. Its rows
//! are in `panel::screens::intel_card`, what they say in
//! `crate::intel::popup`.

use gpui::{div, prelude::*, App, Div, Pixels, Role, SharedString, Stateful, Window};
use gpui_component::Icon;

use crate::clock::ago;
use crate::intel::popup::{Popup, Row, What};
use crate::panel::kit::{icons, HelpIcon, Tip as _};
use crate::panel::screens::intel_card::{
    bell, count, friendly, inked, line, link_to, named, rows, which_alerts, worst, Look, ROW,
};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::pilots::Page;
use crate::standings::sides::Crowd;

/// What a popup says of its system, besides the intel.
pub struct Head {
    /// Its index in the universe.
    pub system: usize,
    pub holder: Option<SharedString>,
    pub jumps: Option<u32>,
    /// My characters there: "Ana is", "Ana, Bors are".
    pub mine: Option<SharedString>,
    /// How many, when, and whether it's clear: as it is now, also while
    /// the rows are kept in their places.
    pub crowd: Crowd,
    pub time: i64,
    pub clear: bool,
    /// Whether anything was reported at all: the card is there without.
    pub heard: bool,
    /// The alerts that ask for it, in their sentences.
    pub alerts: Vec<String>,
}

/// Narrower when no pilot is named: there's nothing to put at the right.
/// Wider when one is in a ship, which is on their row.
pub fn width(popup: &Popup) -> Pixels {
    let named = |row: &Row| matches!(row.what, What::Pilot { .. });
    let flies = |row: &Row| matches!(row.what, What::Pilot { ship: Some(_), .. });
    if popup.rows.iter().any(flies) {
        size::MAP_POPUP_WIDE
    } else if popup.rows.iter().any(named) {
        size::MAP_POPUP
    } else {
        size::MAP_POPUP_NARROW
    }
}

/// How high a popup is: the same whatever is found out later.
pub fn height(popup: &Popup) -> Pixels {
    let rows = popup.rows.len() as f32;
    let line = match rows > 0. {
        true => size::LINE + size::S4,
        false => Pixels::ZERO,
    };
    size::POPUP_ROW * (2. + rows) + size::S4 * 2. + line + size::LINE * 2.
}

pub fn popup(
    head: &Head,
    popup: &Popup,
    look: &Look,
    close: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let t = look.t;
    div()
        .w(width(popup))
        .h(height(popup))
        .flex()
        .flex_col()
        .py(size::S4)
        .bg(color(t.surface_popup))
        .border_1()
        .border_color(color(t.border_popup))
        .text_size(text::DETAIL)
        .text_color(color(t.text))
        .child(
            div()
                .flex()
                .flex_none()
                .child(title(head, look, window, cx).flex_1().min_w_0())
                .child(cross(&look.data.systems[head.system].name, look.t, close)),
        )
        .child(summary(head, &popup.pilots, look))
        .when(!popup.rows.is_empty(), |d| d.child(rule(t)))
        .children(rows(popup, head.system, look, window, cx).0)
}

/// Between the parts of a popup or the card.
pub const RULE: f32 = 5.0;

pub fn rule(t: &Tokens) -> Div {
    let line = div().h(size::LINE).flex_none().bg(color(t.divider));
    line.mb(size::S4)
}

/// The system, its security and who holds it. A click opens its page.
pub fn title(head: &Head, look: &Look, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let t = look.t;
    let system = &look.data.systems[head.system];
    // Who holds it may be cut off.
    let mut tip = "The kills here, on zKillboard".to_string();
    if let Some(holder) = &head.holder {
        tip = format!("Held by {holder}\n{tip}");
    }
    // One of its rows may lead to the same page.
    let (title, _) = window.with_id("title", |window| {
        let page = Page::System(system.id);
        let said = format!("{}, {}", system.name, tip.replace('\n', ". "));
        link_to(page, said, line().group(ROW), look, window, cx)
    });
    let title = title
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .tip(tip)
        .child(named(head.system, look))
        .children(head.holder.clone().map(|holder| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .map(|d| inked(d, t.text_secondary, t))
                .child(holder)
        }));
    div().id("title").flex().flex_col().child(title)
}

/// Closes the popup. Not a button of the kit: those are bigger than a row.
fn cross(name: &str, t: &Tokens, close: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id("close")
        .role(Role::Button)
        .aria_label(format!("Close {name}"))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size::POPUP_ROW)
        .cursor_pointer()
        .text_color(color(t.text_secondary))
        .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
        .active(|s| s.bg(color(t.pressed)))
        .tip("Close until there's newer intel. Esc closes all that opened by themselves.")
        .on_click(move |_, window, cx| close(window, cx))
        .child(Icon::new(icons::REMOVE).size(size::ICON))
}

/// How many, the worst there is of `pilots`, and how far.
pub fn summary(head: &Head, pilots: &[u64], look: &Look) -> Div {
    let t = look.t;
    let worst = look.tags.then(|| worst(pilots, look)).flatten();
    let words = |said: String, ink| div().flex_none().text_color(color(ink)).child(said);
    let bell = match look.keys {
        true => which_alerts(&head.alerts)
            .map(|which| HelpIcon::new("alerted", which).icon(icons::ALERTS))
            .map(|icon| icon.into_any_element()),
        false => bell(&head.alerts, t).map(|icon| icon.into_any_element()),
    };
    let said = match head.clear {
        _ if !head.heard => words("No recent intel".into(), t.text_secondary).into_any_element(),
        true => {
            let ago = ago(look.now - head.time);
            words(format!("Reported clear {ago} ago"), t.positive).into_any_element()
        }
        false => count(head.crowd, t)
            .map(|c| c.into_any_element())
            .unwrap_or_else(|| words("No count".into(), t.text_strong).into_any_element()),
    };
    // The card's rows may be scrolled away, the newest among them.
    let when = (look.keys && head.heard && !head.clear).then(|| {
        let ago = ago(look.now - head.time);
        let ago = div().flex_none().child(format!("{ago} ago"));
        ago.text_color(color(t.text_secondary))
    });
    let aside = match (&head.mine, head.jumps) {
        (Some(mine), _) => Some((format!("{mine} here").into(), t.primary)),
        (None, Some(1)) => Some(("1 jump".into(), t.text_secondary)),
        (None, Some(n)) => Some((format!("{n} jumps").into(), t.text_secondary)),
        (None, None) => None,
    };
    line()
        .child(said)
        .children(when)
        .children(worst)
        .children(bell)
        .child(div().flex_1())
        .children(friendly(head.crowd, t).filter(|_| !head.clear))
        .children(aside.map(|(said, ink): (SharedString, _)| {
            div()
                .min_w_0()
                // Apart from how many are friendly.
                .ml(size::S8)
                .truncate()
                .text_right()
                .text_color(color(ink))
                .child(said)
        }))
}
