//! Draws the popup over a system with intel (docs/design.md, Map). Its
//! rows are in `panel::screens::intel_card`, what they say in
//! `crate::intel::popup`.

use gpui::{div, prelude::*, App, Div, Pixels, Role, SharedString, Stateful, Window};
use gpui_component::Icon;

use crate::clock::ago;
use crate::intel::popup::{Popup, Row, What};
use crate::panel::kit::{icons, Tip as _};
use crate::panel::screens::intel_card::{
    bell, count, friendly, inked, line, named, open, rows, worst, Look, ROW,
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
    /// The alerts that ask for it, in their sentences.
    pub alerts: Vec<String>,
}

/// Narrower when no pilot is named: there's nothing to put at the right.
pub fn width(popup: &Popup) -> Pixels {
    let named = |row: &Row| matches!(row.what, What::Pilot { .. });
    match popup.rows.iter().any(named) {
        true => size::MAP_POPUP,
        false => size::MAP_POPUP_NARROW,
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
                .child(title(head, look).flex_1().min_w_0())
                .child(cross(&look.data.systems[head.system].name, look.t, close)),
        )
        .child(summary(head, popup, look))
        .when(!popup.rows.is_empty(), |d| {
            let line = div().h(size::LINE).flex_none().bg(color(t.divider));
            d.child(line.mb(size::S4))
        })
        .children(rows(popup, head.system, look, window, cx).0)
}

/// The system, its security and who holds it. A click opens its page.
fn title(head: &Head, look: &Look) -> Stateful<Div> {
    let t = look.t;
    let system = &look.data.systems[head.system];
    let url = Page::System(system.id).url();
    line()
        .id("system")
        .group(ROW)
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .on_click(move |ev, _, cx| open(ev, &url, cx))
        .tip("The kills here, on zKillboard")
        .child(named(head.system, look))
        .children(head.holder.clone().map(|holder| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .map(|d| inked(d, t.text_secondary, t))
                .child(holder)
        }))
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

/// How many, the worst there is, and how far.
fn summary(head: &Head, popup: &Popup, look: &Look) -> Div {
    let t = look.t;
    let worst = look.tags.then(|| worst(&popup.pilots, look)).flatten();
    let words = |said: String, ink| div().flex_none().text_color(color(ink)).child(said);
    let said = match head.clear {
        true => {
            let ago = ago(look.now - head.time);
            words(format!("Reported clear {ago} ago"), t.positive).into_any_element()
        }
        false => count(head.crowd, t)
            .map(|c| c.into_any_element())
            .unwrap_or_else(|| words("No count".into(), t.text_strong).into_any_element()),
    };
    let aside = match (&head.mine, head.jumps) {
        (Some(mine), _) => Some((format!("{mine} here").into(), t.primary)),
        (None, Some(1)) => Some(("1 jump".into(), t.text_secondary)),
        (None, Some(n)) => Some((format!("{n} jumps").into(), t.text_secondary)),
        (None, None) => None,
    };
    line()
        .child(said)
        .children(worst)
        .children(bell(&head.alerts, t))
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
