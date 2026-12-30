//! Draws the popup by a system with intel (docs/design.md, Map), and what
//! the card of the system picked has of it, its first two lines. Its rows
//! are in `panel::screens::intel_card`, what they say in
//! `crate::intel::popup`.

use gpui::{div, prelude::*, App, Div, Pixels, Role, SharedString, Stateful, Window};
use gpui_component::Icon;

use super::eyes;
use crate::clock::ago;
use crate::intel::popup::{Popup, Row, What};
use crate::intel::wormholes::Wormhole;
use crate::map::colors::WORMHOLE;
use crate::map::status::Holder;
use crate::map::watch::Eye;
use crate::panel::kit::{icons, HelpIcon, NameLink, Tip as _, Truncated};
use crate::panel::screens::intel_card::{
    bell, count, friendly, line, link_to, named, rows, which_alerts, worst, Look, ROW,
};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots::Page;
use crate::standings::sides::Crowd;

/// What a popup says of its system, besides the intel.
pub struct Head {
    /// Its index in the universe.
    pub system: usize,
    /// With their name.
    pub holder: Option<(Holder, SharedString)>,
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
    /// If somebody watches it.
    pub watch: Option<Watch>,
    /// Where its Ansiblexes lead, while they're shown: "Ansiblex to HED-GP".
    pub bridge: Option<SharedString>,
    /// The last report is of the wormhole that's there, and of nobody.
    pub only_wormhole: bool,
    /// The wormhole there, or that was closed lately.
    pub wormhole: Option<Wormhole>,
}

/// Somebody watches a system.
pub struct Watch {
    pub eye: Eye,
    /// When Local was last read, Unix time.
    pub read: i64,
    /// Who says so: the website's ID, if it's one, and what it's called.
    pub id: Option<String>,
    pub source: SharedString,
    /// Whether what it sees there may alert.
    pub alerts: bool,
}

impl Watch {
    /// What's known without anybody reported there, and its colour.
    pub fn nobody(&self, t: &Tokens) -> (&'static str, Rgb) {
        match self.eye {
            Eye::Unknown => ("Unknown", t.text_strong),
            _ => ("No hostiles", t.positive),
        }
    }

    /// When Local was read, and who says so.
    pub fn line(&self, now: i64, t: &Tokens) -> Div {
        let ago = ago(now - self.read);
        let said = match self.eye {
            Eye::Unknown => format!("Local last read {ago} ago"),
            // Under "No hostiles": no need to say it again.
            Eye::Empty => format!("Local read {ago} ago"),
            Eye::Hostiles => format!("In Local now, read {ago} ago"),
        };
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .text_size(text::DETAIL)
            .child(
                div().flex_none().size(size::ICON).child(match self.id {
                    Some(_) => eyes::drawn(self.eye, t).size_full().into_any_element(),
                    // The player's own Local.
                    None => Icon::new(icons::THREATS)
                        .size_full()
                        .text_color(color(t.text_strong))
                        .into_any_element(),
                }),
            )
            .child(div().flex_none().text_color(color(t.text)).child(said))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .text_color(color(t.text_secondary))
                    .child(Truncated::new("watch-source", self.source.clone())),
            )
    }
}

/// When Local was read, as the popup and the card have it.
pub fn watch_line(watch: &Watch, look: &Look) -> Div {
    line().child(watch.line(look.now, look.t).flex_1().min_w_0())
}

/// Where the Ansiblexes lead, as the popup and the card have it.
pub fn bridge_line(said: SharedString, t: &Tokens) -> Div {
    let said = Truncated::new("bridge", said);
    line().child(div().min_w_0().text_color(color(t.map_bridge)).child(said))
}

/// That there's a wormhole, or that it was closed, and when.
pub fn wormhole_line(hole: &Wormhole, now: i64, t: &Tokens) -> Div {
    let (icon, ink, words, time) = match &hole.closed {
        None => (
            icons::wormhole(),
            Rgb(WORMHOLE),
            (hole.name(), t.text_strong),
            hole.time,
        ),
        Some(closed) => (
            icons::wormhole_closed(),
            t.text_secondary,
            ("Wormhole closed".to_string(), t.text_secondary),
            closed.time,
        ),
    };
    let icon = icon.size(size::ICON).flex_none();
    let when = div().flex_none().child(format!("{} ago", ago(now - time)));
    // With several IDs it may be too long.
    let name = Truncated::new("wormhole", words.0);
    line()
        .child(icon.text_color(color(ink)))
        .child(div().min_w_0().text_color(color(words.1)).child(name))
        .child(when.text_color(color(t.text_secondary)))
}

/// Whether one of a popup's rows says that there's a wormhole.
fn says_wormhole(popup: &Popup) -> bool {
    popup.rows.iter().any(|row| row.what == WORMHOLE_ROW)
}

/// The row of a wormhole that was just reported.
pub const WORMHOLE_ROW: What = What::Said("Wormhole");

/// Whether a popup has a line for its system's wormhole: one that's open, and
/// that none of its rows tells of.
pub fn tells_wormhole(hole: Option<&Wormhole>, popup: &Popup) -> bool {
    hole.is_some_and(Wormhole::is_open) && !says_wormhole(popup)
}

/// Narrower when no pilot is named, nor a source: there's nothing to put at
/// the right. Wider when one is in a ship, which is on their row.
pub fn width(popup: &Popup, watched: bool) -> Pixels {
    let named = |row: &Row| matches!(row.what, What::Pilot { .. });
    let flies = |row: &Row| matches!(row.what, What::Pilot { ship: Some(_), .. });
    if popup.rows.iter().any(flies) {
        size::MAP_POPUP_WIDE
    } else if watched || popup.rows.iter().any(named) {
        size::MAP_POPUP
    } else {
        size::MAP_POPUP_NARROW
    }
}

/// How high a popup is: the same whatever is found out later. `watched`: it
/// says when Local was read. `bridged`: where an Ansiblex leads. `wormhole`:
/// that there's one.
pub fn height(popup: &Popup, watched: bool, bridged: bool, wormhole: bool) -> Pixels {
    let rows = popup.rows.len() as f32;
    let line = match rows > 0. {
        true => size::LINE + size::S4,
        false => Pixels::ZERO,
    };
    let head = 2. + f32::from(u8::from(watched) + u8::from(bridged) + u8::from(wormhole));
    size::POPUP_ROW * (head + rows) + size::S4 * 2. + line + size::LINE * 2.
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
    let hole = head.wormhole.as_ref();
    let hole = hole.filter(|_| tells_wormhole(hole, popup));
    let (watched, bridged) = (head.watch.is_some(), head.bridge.is_some());
    div()
        .w(width(popup, watched))
        .h(height(popup, watched, bridged, hole.is_some()))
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
        .children(head.watch.as_ref().map(|watch| watch_line(watch, look)))
        .children(head.bridge.clone().map(|said| bridge_line(said, t)))
        .children(hole.map(|hole| wormhole_line(hole, look.now, t)))
        .when(!popup.rows.is_empty(), |d| d.child(rule(t)))
        .children(rows(popup, head.system, look, window, cx).0)
}

/// Between the parts of a popup or the card.
pub const RULE: f32 = 5.0;

pub fn rule(t: &Tokens) -> Div {
    let line = div().h(size::LINE).flex_none().bg(color(t.divider));
    line.mb(size::S4)
}

/// The system with its security, and who holds it: each leads to its page.
pub fn title(head: &Head, look: &Look, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let t = look.t;
    let system = &look.data.systems[head.system];
    let tip = "The kills here, on zKillboard";
    // One of its rows may lead to the same page.
    let (place, _) = window.with_id("title", |window| {
        let page = Page::System(system.id);
        let said = format!("{}, {tip}", system.name);
        link_to(page, said, line().group(ROW), look, window, cx)
    });
    let place = place
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .tip(tip)
        .child(named(head.system, look));
    let holder = head.holder.as_ref().map(|(holder, name)| {
        let shown = div().min_w_0().truncate().child(name.clone());
        let Some(url) = holder.on_dotlan(name) else {
            return shown.into_any_element();
        };
        let said = format!("Held by {name}, on Dotlan");
        // It may be cut off.
        let link = NameLink::new("holder", url, said, shown).tip(format!("{name} on Dotlan"));
        let link = if look.keys { link.tab_stop() } else { link };
        link.into_any_element()
    });
    let holder = div()
        .flex()
        .flex_1()
        .min_w_0()
        .justify_end()
        .px(size::S8)
        .text_color(color(t.text_secondary))
        .children(holder);
    (div().id("title").flex().items_center())
        .child(place)
        .child(holder)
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
    // Bubbles may be there without anybody.
    let nobody = head.watch.as_ref().filter(|watch| {
        let bubbles = watch.eye == Eye::Empty && !head.clear && count(head.crowd, t).is_none();
        head.time == 0 || bubbles
    });
    let said = match head.clear {
        _ if nobody.is_some() => {
            let nobody = nobody.map(|watch| watch.nobody(t));
            let nobody = nobody.map(|(said, ink)| words(said.into(), ink));
            div().children(nobody).into_any_element()
        }
        _ if !head.heard || head.only_wormhole => {
            let said = match head.wormhole {
                Some(_) => "No recent hostiles",
                None => "No recent intel",
            };
            words(said.into(), t.text_secondary).into_any_element()
        }
        true => {
            let ago = ago(look.now - head.time);
            words(format!("Reported clear {ago} ago"), t.positive).into_any_element()
        }
        false => count(head.crowd, t)
            .map(|c| c.into_any_element())
            .unwrap_or_else(|| words("No count".into(), t.text_strong).into_any_element()),
    };
    // The card's rows may be scrolled away, the newest among them. Not
    // after what Local says: its line has its own time.
    let reported = head.heard && !head.only_wormhole;
    let when = (look.keys && reported && !head.clear && nobody.is_none()).then(|| {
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
