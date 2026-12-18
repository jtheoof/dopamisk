//! Draws the popup over a system with intel (docs/design.md, Map), and
//! its rows, which the system's details share. What it says is in
//! `crate::map::popup`.

use std::rc::Rc;

use gpui::{
    div, img, prelude::*, AnyElement, App, ClickEvent, Div, ElementId, Pixels, SharedString,
    Stateful, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::known::{logo, Known, Record};
use crate::clock::ago;
use crate::config::MapSettings;
use crate::eve_data::{self, universe::Universe};
use crate::map::colors::{rounded_security, security_color};
use crate::map::popup::{self, Popup, Row, What};
use crate::panel::kit::{frame, icons, Tip as _};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots::groups::GroupId;
use crate::pilots::pictures::Picture;
use crate::pilots::stats::{Stats, Tag};
use crate::pilots::Page;
use crate::scanner::thousands;

/// The most tags in a row: the rest is in its tooltip.
const TAGS: usize = 2;
/// From this danger on, in percent, zKillboard calls a pilot dangerous.
const DANGEROUS: u32 = 50;
/// The group of a row, for what changes in it while it's pointed at.
pub const ROW: &str = "intel-row";

/// What the rows are drawn from.
pub struct Look<'a> {
    pub t: &'a Tokens,
    pub now: i64,
    pub data: &'static Universe,
    pub known: &'a Known,
    pub settings: &'a MapSettings,
    /// The rows can be reached with Tab. Not in popups: they come and go.
    pub keys: bool,
}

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
    pub count: u32,
    pub time: i64,
    pub clear: bool,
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
                .child(cross(look.t, close)),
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
    let security = rounded_security(system.security);
    let url = Page::System(system.id).url();
    line()
        .id("system")
        .group(ROW)
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .on_click(move |ev, _, cx| open(ev, &url, cx))
        .tip("The kills here, on zKillboard")
        .child(
            div()
                .flex_none()
                .text_color(color(t.text_strong))
                .child(system.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_color(color(Rgb(security_color(system.security))))
                .child(format!("{security:.1}")),
        )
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
fn cross(t: &Tokens, close: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id("close")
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
    let worst = look
        .settings
        .tags
        .then(|| worst(&popup.pilots, look))
        .flatten();
    let said = match (head.clear, head.count) {
        (true, _) => format!("Reported clear {} ago", ago(look.now - head.time)),
        (_, 0) => "No count".into(),
        (_, 1) => "1 hostile".into(),
        (_, n) => format!("{n} hostiles"),
    };
    let ink = if head.clear {
        t.positive
    } else {
        t.text_strong
    };
    let aside = match (&head.mine, head.jumps) {
        (Some(mine), _) => Some((format!("{mine} here").into(), t.primary)),
        (None, Some(1)) => Some(("1 jump".into(), t.text_secondary)),
        (None, Some(n)) => Some((format!("{n} jumps").into(), t.text_secondary)),
        (None, None) => None,
    };
    line()
        .child(div().flex_none().text_color(color(ink)).child(said))
        .children(worst)
        .children(aside.map(|(said, ink): (SharedString, _)| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_color(color(ink))
                .child(said)
        }))
}

/// The tag of a whole system: the worst of its pilots'.
pub fn worst(pilots: &[u64], look: &Look) -> Option<Div> {
    let (mark, how_many) = popup::worst(pilots, |id| look.known.stats(id))?;
    let label = match how_many {
        1 => short(mark.tag).to_string(),
        n => format!("{n} × {}", short(mark.tag)),
    };
    let t = look.t;
    // The one that's filled, when it's grave.
    let chip = chip(label, mark.tag, t).when(is_grave(mark.tag), |d| {
        d.bg(color(t.negative)).text_color(color(t.map_background))
    });
    Some(chip)
}

/// The rows, and the one that has the keyboard's focus.
pub fn rows(
    popup: &Popup,
    system: usize,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<AnyElement>, Option<usize>) {
    let mut focused = None;
    // The age once, for all that was said at the same time.
    let mut above = String::new();
    let each = |(i, row): (usize, &Row)| {
        let when = age(look.now - row.time);
        let said = if when == above { "" } else { &*when };
        let (drawn, has_focus) = self::row(i, row, said, system, look, window, cx);
        above = when;
        focused = focused.or(has_focus.then_some(i));
        drawn
    };
    let rows = popup.rows.iter().enumerate().map(each).collect();
    (rows, focused)
}

/// "27s", "4m", "1h".
pub fn age(secs: i64) -> String {
    let said = ago(secs);
    said.split(' ').next().unwrap_or_default().to_string()
}

fn line() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .h(size::POPUP_ROW)
        .px(size::S8)
}

#[allow(clippy::too_many_arguments)]
fn row(
    i: usize,
    row: &Row,
    age: &str,
    system: usize,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, bool) {
    let t = look.t;
    let mut in_flag = false;
    let words = |said: String| div().flex_1().min_w_0().truncate().child(said);
    let icon = |icon, ink| square().child(Icon::new(icon).size(size::ICON).text_color(color(ink)));
    let ship = |id| picture(Some(Picture::Ship(id)), icons::SHIP, look);
    let name = |ship| {
        let ship = eve_data::types().get(ship);
        ship.map_or("Unknown ship", |s| s.name.as_str())
    };
    let aside = t.text_secondary;
    let here = look.data.systems[system].id;
    let (link, tip, parts): (Option<Page>, SharedString, Vec<AnyElement>) = match &row.what {
        What::Alert(said) => {
            let said = words(said.join(", ")).text_color(color(t.text_strong));
            let parts = vec![
                icon(icons::ALERT, t.warning).into_any_element(),
                said.into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Pilot { id, name } => {
            let mut parts = pilot(*id, name, look);
            let (flag, has_focus) = flag_of(*id, look, window, cx);
            in_flag = has_focus;
            parts.push(flag);
            let tip = about(*id, name, look).into();
            (Some(Page::Pilot(*id)), tip, parts)
        }
        What::MorePilots(n) => {
            let said = match (i, n) {
                // Nobody's named.
                (0, 1) => "1 hostile".to_string(),
                (0, n) => format!("{n} hostiles"),
                (_, 1) => "+1 more".to_string(),
                (_, n) => format!("+{n} more"),
            };
            let parts = vec![
                icon(icons::PILOT, aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Ship { ship: id, count } => {
            let said = match count {
                1 => name(*id).to_string(),
                n => format!("{n} × {}", name(*id)),
            };
            let said = words(said).text_color(color(t.text_strong));
            let tip = format!("{} on zKillboard", name(*id));
            let parts = vec![ship(*id), said.into_any_element()];
            (Some(Page::Ship(*id)), tip.into(), parts)
        }
        What::MoreShips(n) => {
            let said = match n {
                1 => "+1 more ship".to_string(),
                n => format!("+{n} more ships"),
            };
            let parts = vec![
                icon(icons::SHIP, aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Gate { to, ansiblex } => {
            let what = if *ansiblex { "Ansiblex" } else { "gate" };
            let said = format!("On the {} {what}", look.data.systems[*to].name);
            let parts = vec![
                icon(icons::SYSTEM, aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Said(said) => {
            let parts = vec![
                square().into_any_element(),
                words(said.to_string()).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Lost {
            kill,
            ship: id,
            victim,
        } => {
            let lost = inked(div().flex_none(), t.negative, t).child("Lost");
            let tip = match victim {
                Some(victim) => format!("{victim} lost it: the kill on zKillboard"),
                None => "The kill on zKillboard".into(),
            };
            let parts = vec![
                ship(*id),
                lost.into_any_element(),
                words(name(*id).to_string()).into_any_element(),
            ];
            (Some(Page::Kill(*kill)), tip.into(), parts)
        }
        What::MoreLost(n) => {
            let said = words(format!("+{n} more lost")).text_color(color(aside));
            let parts = vec![square().into_any_element(), said.into_any_element()];
            (
                Some(Page::System(here)),
                "The kills here, on zKillboard".into(),
                parts,
            )
        }
    };
    let fresh = look.now - row.time < crate::map::intel::NEW;
    let when = div()
        .flex_none()
        .w(size::POPUP_AGE)
        .whitespace_nowrap()
        .text_right()
        .map(|d| inked(d, if fresh { t.text_strong } else { aside }, t))
        .child(age.to_string());
    let line = line().group(ROW).relative().child(when).children(parts);
    let Some(page) = link else {
        return (line.into_any_element(), false);
    };
    let (line, focused) = link_to(page, line, look, window, cx);
    let line = line
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .tip(tip);
    (line.into_any_element(), focused || in_flag)
}

/// Not by the second click of two: the first may have been on what was
/// there before, such as the list of what was reported.
fn open(ev: &ClickEvent, url: &str, cx: &mut App) {
    if ev.click_count() < 2 {
        cx.open_url(url);
    }
}

/// Open a page by a click, or by the keyboard where that can get there,
/// and whether that is what's on it now.
fn link_to(
    page: Page,
    element: Div,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, bool) {
    let id: ElementId = SharedString::from(format!("{page:?}")).into();
    let focus = look.keys.then(|| {
        let focus =
            window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
        focus.read(cx).clone()
    });
    let ring = focus.as_ref().is_some_and(|f| frame::shows_ring(f, window));
    let url: Rc<str> = page.url().into();
    let key = url.clone();
    let link = element
        .id(id)
        .relative()
        .when_some(focus, |d, focus| {
            d.track_focus(&focus).on_key_down(move |ev, _, cx| {
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    cx.open_url(&key);
                }
            })
        })
        .on_click(move |ev, _, cx| {
            cx.stop_propagation();
            open(ev, &url, cx);
        })
        .when(ring, |d| {
            d.child(frame::edge_ring(color(look.t.border_primary)))
        });
    (link, ring)
}

/// A pilot: portrait, name, the worst tags and how dangerous. Their standing has its place before the name, once there are
/// any.
fn pilot(id: u64, name: &str, look: &Look) -> Vec<AnyElement> {
    let t = look.t;
    let mut parts = vec![
        picture(Some(Picture::Pilot(id)), icons::PILOT, look),
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(color(t.text_strong))
            .child(name.to_string())
            .into_any_element(),
    ];
    if look.settings.tags {
        let marks = look.known.stats(id).map(Stats::marks).unwrap_or_default();
        parts.extend(
            (marks.into_iter().take(TAGS))
                .map(|mark| chip(short(mark.tag), mark.tag, t).into_any_element()),
        );
        parts.push(danger(look.known.record(id), t).into_any_element());
    }
    parts
}

/// The logo and ticker of who a pilot flies for, with a page of its own.
fn flag_of(pilot: u64, look: &Look, window: &mut Window, cx: &mut App) -> (AnyElement, bool) {
    let t = look.t;
    let flag = look.known.flag(pilot);
    let group = flag.and_then(|f| look.known.group(f));
    let flag_box = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .w(size::POPUP_FLAG)
        .map(|d| inked(d, t.text_secondary, t))
        .child(picture(flag.map(logo), icons::CHARACTERS, look))
        .children(group.map(|g| div().min_w_0().truncate().child(format!("[{}]", g.ticker))));
    let (Some(flag), Some(group)) = (flag, group) else {
        return (flag_box.into_any_element(), false);
    };
    let page = match flag {
        GroupId::Corporation(id) => Page::Corporation(id),
        GroupId::Alliance(id) => Page::Alliance(id),
    };
    // Of this row: others may fly for the same.
    let (link, focused) = window.with_id(("flag", pilot), |window| {
        link_to(page, flag_box, look, window, cx)
    });
    let link = link
        .hover(|s| s.text_color(color(t.text_strong)).underline())
        .tip(format!("{} on zKillboard", group.name));
    let link = div().id(("flag", pilot)).flex_none().child(link);
    (link.into_any_element(), focused)
}

/// As players say it: names need the room.
fn short(tag: Tag) -> &'static str {
    match tag {
        Tag::BlackOps => "Blops",
        Tag::Capital => "Cap",
        tag => tag.name(),
    }
}

/// Who can bring a fleet, or is one.
fn is_grave(tag: Tag) -> bool {
    tag.threat() >= Tag::Capital.threat()
}

/// A pilot's tag: an outline, red when it's grave.
fn chip(said: impl Into<SharedString>, tag: Tag, t: &Tokens) -> Div {
    let (edge, ink) = match is_grave(tag) {
        true => (t.negative, t.text_strong),
        false => (t.text_secondary, t.text),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(size::POPUP_TAG)
        .px(size::S4)
        .border_1()
        .border_color(color(edge))
        .whitespace_nowrap()
        .text_color(color(ink))
        .child(said.into())
}

/// How dangerous, in percent: red from where zKillboard says so. Never
/// green beside a grave tag, as if that one were harmless; "?" when it
/// isn't known.
fn danger(record: Record, t: &Tokens) -> Div {
    let (ratio, grave) = match record {
        Record::Known(stats) => {
            let grave = stats.marks().first().is_some_and(|m| is_grave(m.tag));
            (stats.danger, grave)
        }
        _ => (None, false),
    };
    let (said, ink) = match ratio {
        None => ("?".into(), t.text_secondary),
        Some(n) if n >= DANGEROUS => (format!("{n}%"), t.negative),
        Some(n) if grave => (format!("{n}%"), t.text),
        Some(n) => (format!("{n}%"), t.positive),
    };
    let cell = div().flex_none().w(size::DANGER).mr(size::S4).text_right();
    inked(cell, ink, t).child(said)
}

/// Text in a colour that's hard to read on a row pointed at: plain there.
pub fn inked(text: Div, ink: Rgb, t: &Tokens) -> Div {
    let plain = color(t.text);
    text.text_color(color(ink))
        .group_hover(ROW, move |s| s.text_color(plain))
}

fn square() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size::POPUP_PICTURE)
}

/// A picture, or an icon where it goes: nothing moves when it comes.
fn picture(what: Option<Picture>, instead: IconName, look: &Look) -> AnyElement {
    let there = what.filter(|_| look.settings.pictures);
    let there = there.and_then(|p| look.known.picture(p));
    let ink = color(look.t.text_secondary);
    match there {
        Some(picture) => square().child(img(picture).size(size::POPUP_PICTURE)),
        None => square().child(Icon::new(instead).size(size::ICON).text_color(ink)),
    }
    .into_any_element()
}

/// All that's known of a pilot, for the tooltip.
fn about(id: u64, name: &str, look: &Look) -> String {
    let mut lines = vec![name.to_string()];
    let alliance = look
        .known
        .flag(id)
        .filter(|f| matches!(f, GroupId::Alliance(_)));
    let alliance = alliance.and_then(|f| look.known.group(f));
    let flies_for: Vec<&str> = [look.known.corporation(id), alliance]
        .into_iter()
        .flatten()
        .map(|g| g.name.as_str())
        .collect();
    if !flies_for.is_empty() {
        lines.push(flies_for.join(", "));
    }
    if look.settings.tags {
        match look.known.record(id) {
            Record::Waiting => lines.push("zKillboard wasn't asked yet".into()),
            Record::NoAnswer => lines.push("zKillboard doesn't answer".into()),
            Record::Known(stats) => lines.extend(record(stats)),
        }
    }
    lines.push("Click for their page on zKillboard".into());
    lines.join("\n")
}

fn record(stats: &Stats) -> Vec<String> {
    let fights = |n: u32, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{} {many}", thousands(n.into())),
    };
    let fought = format!(
        "{}, {}",
        fights(stats.kills, "kill", "kills"),
        fights(stats.losses, "loss", "losses")
    );
    let first = match stats.danger {
        Some(n) if n >= DANGEROUS => format!("Dangerous, {n}%: {fought}"),
        Some(n) => format!("Snuggly, {n}% dangerous: {fought}"),
        None => "No fights on zKillboard".into(),
    };
    let marks = stats.marks().into_iter().map(|mark| {
        let name = mark.tag.name();
        let times = |n: u32| match n {
            1 => "once".to_string(),
            n => format!("{n} times"),
        };
        match mark.tag {
            Tag::Cyno => {
                let c = stats.cynos;
                let kinds = [(c.covert, "covert"), (c.industrial, "industrial")];
                let kinds: Vec<String> = (kinds.iter().filter(|(n, _)| *n > 0))
                    .map(|(n, kind)| format!("{n} {kind}"))
                    .collect();
                let lost = fights(c.all, "ship", "ships");
                match kinds.is_empty() {
                    true => format!("{name}: on {lost} lost in a year"),
                    false => format!("{name}: on {lost} lost in a year, {}", kinds.join(", ")),
                }
            }
            Tag::Bait => format!("{name}: {} in a year", times(mark.count)),
            Tag::Ganker => format!("{name}: {} in a year, in high security", times(mark.count)),
            Tag::FleetCommander => format!("{name}: flies what fleet commanders fly"),
            Tag::Rookie => format!("{name}: new, and loses more than they kill"),
            _ => format!("{name}: {} in 90 days", times(mark.count)),
        }
    });
    std::iter::once(first).chain(marks).collect()
}
