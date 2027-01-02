//! Draws the rows that say what's in a system with intel (docs/design.md,
//! Map): in the map's popup and its card, the Intel window, and on a
//! notification's card. What they say is in `crate::intel::popup`.

use std::panic::Location;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Div, ElementId, Entity, Hsla, Role, SharedString, Stateful,
    StyleRefinement, Window,
};
use gpui_component::Icon;

use crate::alerts::kind;
use crate::clock::ago;
use crate::eve_data::{self, universe::Universe};
use crate::intel::popup::{self, Flies, Popup, Row, What};
use crate::intel::source::Source;
use crate::map::colors::{rounded_security, security_color, WORMHOLE};
use crate::panel::intel_sources::IntelSources;
use crate::panel::kit::{self, flag, frame, icons, Badge, Button, Tip as _};
use crate::panel::pilots::{logo, Known, Record, Viewer};
use crate::panel::screens::intel_pictures::{class_of, symbol};
use crate::panel::screens::intel_rows::source_mark;
use crate::panel::screens::ship_symbols;
use crate::panel::theme::{color, size};
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots::groups::GroupId;
use crate::pilots::pictures::Picture;
use crate::pilots::stats::Stats;
use crate::pilots::Page;
use crate::scanner::thousands;
use crate::standings::sides::{self, Crowd};
use crate::standings::Standings;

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
    /// Who's a friend.
    pub who: &'a Standings,
    pub viewer: Viewer,
    /// What zKillboard makes of the pilots, and portraits and logos.
    pub tags: bool,
    pub pictures: bool,
    /// How long ago each was said, before it.
    pub ages: bool,
    /// The rows lead to zKillboard. Not where a click is for all of them.
    pub links: bool,
    /// Also what zKillboard makes of friends, where somebody wants to know
    /// it all: they're no threat.
    pub all: bool,
    /// The rows can be reached with Tab. Not in popups: they come and go.
    pub keys: bool,
}

/// The alerts that ask for something, for a tooltip.
pub fn which_alerts(alerts: &[String]) -> Option<String> {
    match alerts {
        [] => None,
        [one] => Some(format!("Your alert: {one}")),
        all => Some(format!("Your alerts:\n{}", all.join("\n"))),
    }
}

/// An alert asks for this: which, in a tooltip.
pub fn bell(alerts: &[String], t: &Tokens) -> Option<Stateful<Div>> {
    let which = which_alerts(alerts)?;
    Some(
        div()
            .id("alerted")
            .flex()
            .flex_none()
            .items_center()
            .h(size::POPUP_ROW)
            .text_color(color(t.text_strong))
            .tip(which)
            .child(Icon::new(icons::ALERTS).size(size::ICON)),
    )
}

/// Who watches a system, and whether what it sees there may alert.
#[derive(Clone)]
pub struct Watching {
    /// The source's ID and name.
    pub id: String,
    pub name: SharedString,
    pub alerts: bool,
    /// Whether alerts for what watchers see are on at all.
    pub kind_on: bool,
    pub sources: Entity<IntelSources>,
}

impl Watching {
    /// Turns alerts for what it sees in `system`, so named, on or off at once.
    pub fn bell(&self, system: usize, name: &str) -> Button {
        let on = self.alerts;
        let (icon, label) = match on {
            true => (icons::ALERTS, format!("Turn Off Alerts for {name}")),
            false => (icons::NO_ALERTS, format!("Turn On Alerts for {name}")),
        };
        let says = match on {
            _ if !self.kind_on => format!("{} is off in Alerts.", kind::Kind::Watchers.label()),
            true => format!("What {} sees here may alert.", self.name),
            false => format!("What {} sees here doesn't alert.", self.name),
        };
        let (id, sources) = (self.id.clone(), self.sources.clone());
        Button::icon_only(("watch-alerts", system), icon, label.clone())
            .bare()
            .small()
            .tip(format!("{label}\n{says}"))
            .on_click(move |_, _, cx| {
                // Not for the row it's in as well.
                cx.stop_propagation();
                sources.update(cx, |s, cx| s.alerts(&id, system, !on, cx));
            })
    }
}

/// The tag of a whole system: the worst of its pilots', with how many
/// have it, which a pilot's own never says.
pub fn worst(pilots: &[u64], look: &Look) -> Option<Badge> {
    let (mark, how_many) = popup::worst(pilots, |id| look.known.stats(id))?;
    Some(Badge::new(
        mark,
        format!("{how_many} × {}", mark.tag.short()),
    ))
}

/// A system's name and its security, in its colour.
pub fn named(system: usize, look: &Look) -> Div {
    place(system, look.t)
}

pub fn place(system: usize, t: &Tokens) -> Div {
    let security = eve_data::universe().systems[system].security;
    place_with(system, Rgb(security_color(security)), t)
}

/// The same, its security status in `ink`: on a picked row its own colour is
/// hard to read.
pub fn place_with(system: usize, ink: Rgb, t: &Tokens) -> Div {
    let system = &eve_data::universe().systems[system];
    let security = rounded_security(system.security);
    div()
        .flex()
        .flex_none()
        .gap(size::S4)
        .child(
            div()
                .text_color(color(t.text_strong))
                .child(system.name.clone()),
        )
        .child(inked(div(), ink, t).child(format!("{security:.1}")))
}

pub fn hostiles(count: u32) -> String {
    match count {
        1 => "1 hostile".to_string(),
        n => format!("{n} hostiles"),
    }
}

/// The same, where they may be friends.
pub fn pilots(count: u32) -> String {
    match count {
        1 => "1 pilot".to_string(),
        n => format!("{n} pilots"),
    }
}

/// "3 hostiles", in red, or that there are only friends.
pub fn count(crowd: Crowd, t: &Tokens) -> Option<Inked> {
    let said = crowd.said()?;
    Some(inked(div().flex_none(), ink_of(crowd, t), t).child(said))
}

/// The colour of how many there are.
pub fn ink_of(crowd: Crowd, t: &Tokens) -> Rgb {
    match crowd.hostiles {
        0 => t.friend,
        _ => t.negative,
    }
}

/// "2 friendly", to the right of the rest.
pub fn friendly(crowd: Crowd, t: &Tokens) -> Option<Inked> {
    let said = crowd.friendly()?;
    Some(inked(div().flex_none(), t.friend, t).child(said))
}

/// Camps, bubbles and the like, after a sign that asks for attention.
pub fn alert(said: &[&str], look: &Look) -> Div {
    let t = look.t;
    let sign = Icon::new(icons::ALERT).size(size::ICON);
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .child(square().child(sign.text_color(color(t.warning))))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color(t.text_strong))
                .child(said.join(", ")),
        )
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
    // The age and the source once, for all they said at the same time.
    let mut above = (String::new(), None);
    let each = |(i, row): (usize, &Row)| {
        let when = age(look.now - row.time);
        let same_age = when == above.0;
        let from = row.from.as_ref();
        let said = Said {
            age: if same_age { "" } else { &when },
            from: from.filter(|_| !same_age || row.from != above.1),
        };
        let (drawn, has_focus) = self::row(i, row, said, system, look, window, cx);
        above = (when, row.from.clone());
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

pub fn line() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .h(size::POPUP_ROW)
        .px(size::S8)
}

/// When a row was said and by whom, unless the one above says the same.
struct Said<'a> {
    age: &'a str,
    from: Option<&'a Source>,
}

#[allow(clippy::too_many_arguments)]
fn row(
    i: usize,
    row: &Row,
    said: Said,
    system: usize,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (AnyElement, bool) {
    let t = look.t;
    let mut in_flag = false;
    let words = |said: String| div().flex_1().min_w_0().truncate().child(said);
    let icon = |icon, ink| square().child(Icon::new(icon).size(size::ICON).text_color(color(ink)));
    let ship = |id| picture(Some(Picture::Item(id)), icons::SHIP, look);
    let name = |ship| {
        let ship = eve_data::types().get(ship);
        ship.map_or("Unknown ship", |s| s.name.as_str())
    };
    let aside = t.text_secondary;
    let here = look.data.systems[system].id;
    let (link, tip, parts): (Option<Page>, SharedString, Vec<AnyElement>) = match &row.what {
        What::Alert(said) => (None, "".into(), vec![alert(said, look).into_any_element()]),
        What::Pilot { id, name, ship } => {
            let mut parts = pilot(*id, name, *ship, system, look);
            let (flag, has_focus) = flag_of(*id, look, window, cx);
            in_flag = has_focus;
            parts.push(flag);
            let tip = about(*id, name, *ship, look).into();
            (Some(Page::Pilot(*id)), tip, parts)
        }
        What::MorePilots(n, friends) => {
            let said = match (i, n) {
                // Nobody's named.
                (0, n) if *friends == 0 => hostiles(*n),
                _ => more(&[(*n, "more", "more"), (*friends, "friendly", "friendly")]),
            };
            let parts = vec![
                icon(icons::portrait(), aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Ship {
            ship: id,
            count,
            whose,
        } => {
            let said = match count {
                1 => name(*id).to_string(),
                n => format!("{n} × {}", name(*id)),
            };
            let friends = whose.friends == *count;
            let said = words(said);
            let said = match friends {
                true => inked(said, t.friend, t).into_any_element(),
                false => said.text_color(color(t.text_strong)).into_any_element(),
            };
            let aside = (whose.friends > 0 && !friends).then(|| {
                let said = format!("{} friendly", whose.friends);
                inked(div().flex_none(), t.friend, t).child(said)
            });
            let place = match (whose.standing, whose.unsaid) {
                (None, true) => inked(flag(None), t.text_secondary, t)
                    .child("?")
                    .into_any_element(),
                (standing, _) => flag(standing.map(|s| s.flag)).into_any_element(),
            };
            let mut tip = format!("{} on zKillboard", name(*id));
            if let Some(standing) = whose.standing {
                tip = format!("{}\n{tip}", sides::words(standing));
            } else if whose.unsaid {
                let nobody = match count {
                    1 => "Nobody said whose ship this is. Counted as hostile.",
                    _ => "Nobody said whose these all are. The others count as hostile.",
                };
                tip = format!("{nobody}\n{tip}");
            }
            let ink = match friends {
                true => t.friend,
                false => t.text_strong,
            };
            let class = class_of(*id).map(|c| symbol(c, color(ink)).into_any_element());
            let parts = [ship(*id), place].into_iter().chain(class).chain([said]);
            let parts = (parts.into_iter())
                .chain(aside.map(|a| a.into_any_element()))
                .collect();
            (Some(Page::Ship(*id)), tip.into(), parts)
        }
        What::MoreShips(n) => {
            let said = match n {
                1 => "+1 more ship".to_string(),
                n => format!("+{n} more ships"),
            };
            let parts = vec![
                icon(icons::SHIP.into(), aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Gate { to, ansiblex } => {
            let what = if *ansiblex { "Ansiblex" } else { "gate" };
            let said = format!("On the {} {what}", look.data.systems[*to].name);
            let parts = vec![
                icon(icons::SYSTEM.into(), aside).into_any_element(),
                words(said).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Said(said) => {
            let sign = (*said == "Wormhole").then(|| {
                let sign = icons::wormhole().size(size::ICON);
                sign.text_color(color(Rgb(WORMHOLE)))
            });
            let parts = vec![
                square().children(sign).into_any_element(),
                words(said.to_string()).into_any_element(),
            ];
            (None, "".into(), parts)
        }
        What::Lost {
            kill,
            ship: id,
            victim,
        } => {
            let standing = victim.as_ref().and_then(|(id, _)| look.who.of(*id));
            let lost = match standing.is_some_and(|s| s.flag.is_friend()) {
                true => inked(div().flex_none(), t.negative, t)
                    .child("Loss")
                    .into_any_element(),
                false => div().flex_none().child("Kill").into_any_element(),
            };
            let tip = match (victim, standing) {
                (Some((_, victim)), Some(standing)) => {
                    let what = sides::words(standing);
                    format!("{victim} lost it\n{what}\nClick for the kill on zKillboard")
                }
                (Some((_, victim)), None) => {
                    format!("{victim} lost it\nClick for the kill on zKillboard")
                }
                (None, _) => "The kill on zKillboard".into(),
            };
            let parts = vec![
                ship(*id),
                flag(standing.map(|s| s.flag)).into_any_element(),
                lost,
                words(name(*id).to_string()).into_any_element(),
            ];
            // The tooltip says whose, where there is one.
            let whose = victim.clone().filter(|_| !look.links);
            let whose =
                whose.map(|(_, v)| inked(words(v).text_right(), aside, t).into_any_element());
            let parts = parts.into_iter().chain(whose).collect();
            (Some(Page::Kill(*kill)), tip.into(), parts)
        }
        What::More(left) => {
            let said = words(more(&[
                (left.pilots, "pilot", "pilots"),
                (left.friends, "friendly", "friendly"),
                (left.ships, "ship", "ships"),
                (left.others, "more", "more"),
            ]));
            let said = inked(said, aside, t);
            let parts = vec![square().into_any_element(), said.into_any_element()];
            (None, "".into(), parts)
        }
        What::MoreLost(n, ours) => {
            let said = more(&[
                (*n, "more kill", "more kills"),
                (*ours, "more loss", "more losses"),
            ]);
            let said = words(said).text_color(color(aside));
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
        .child(said.age.to_string());
    let from = match said.from {
        Some(from) => source_mark(("from", i), from, None, None, t).into_any_element(),
        None => kit::square(size::ICON).into_any_element(),
    };
    let line = (line().relative())
        .when(look.ages, |d| d.child(when).child(from))
        .children(parts);
    if !look.links {
        return (line.into_any_element(), false);
    }
    let line = line.group(ROW);
    let Some(page) = link else {
        return (line.into_any_element(), false);
    };
    let (line, focused) = link_to(page, tip.clone(), line, look, window, cx);
    let line = line
        .cursor_pointer()
        .hover(|s| s.bg(color(t.hover)))
        .active(|s| s.bg(color(t.pressed)))
        .tip(tip);
    (line.into_any_element(), focused || in_flag)
}

/// "+2 pilots, +1 ship": each with its name for one, and for many.
fn more(each: &[(u32, &str, &str)]) -> String {
    let some = each.iter().filter(|(n, ..)| *n > 0);
    let some = some.map(|(n, one, many)| format!("+{n} {}", if *n == 1 { one } else { many }));
    some.collect::<Vec<_>>().join(", ")
}

/// Open a page by a click, or by the keyboard where that can get there,
/// and whether that is what's on it now. `said` is what a screen reader
/// says of it.
pub fn link_to(
    page: Page,
    said: impl Into<SharedString>,
    element: Div,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, bool) {
    let id = SharedString::from(format!("{page:?}"));
    leads_to(id, page.url(), said, element, look, window, cx)
}

/// The same with any other page.
pub fn leads_to(
    id: impl Into<ElementId>,
    url: String,
    said: impl Into<SharedString>,
    element: Div,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, bool) {
    let id: ElementId = id.into();
    let focus = look.keys.then(|| {
        let focus =
            window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
        focus.read(cx).clone()
    });
    let ring = focus.as_ref().is_some_and(|f| frame::shows_ring(f, window));
    let url: Rc<str> = url.into();
    let key = url.clone();
    let link = element
        .id(id)
        .role(Role::Link)
        .aria_label(said)
        .relative()
        .when_some(focus, |d, focus| {
            d.track_focus(&focus).on_key_down(move |ev, _, cx| {
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    if frame::follows(ev) {
                        cx.open_url(&key);
                    }
                }
            })
        })
        .on_click(move |ev, _, cx| {
            cx.stop_propagation();
            if frame::is_follow(ev) {
                cx.open_url(&url);
            }
        })
        .when(ring, |d| {
            d.child(frame::edge_ring(color(look.t.border_primary)))
        });
    (link, ring)
}

/// A pilot: portrait, flag, name and what they fly, the worst tags and how
/// dangerous.
fn pilot(id: u64, name: &str, ship: Option<Flies>, here: usize, look: &Look) -> Vec<AnyElement> {
    let t = look.t;
    let standing = look.who.of(id);
    let friend = standing.is_some_and(|s| s.flag.is_friend());
    let words = div().min_w_0().truncate().child(name.to_string());
    let words = match friend {
        true => inked(words, t.friend, t).into_any_element(),
        false => words.text_color(color(t.text_strong)).into_any_element(),
    };
    let words = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .child(words)
        .children(ship.map(|ship| flies(id, ship, friend, here, look)))
        .into_any_element();
    let mut parts = vec![
        picture(Some(Picture::Pilot(id)), icons::portrait(), look),
        flag(standing.map(|s| s.flag)).into_any_element(),
        words,
    ];
    if look.tags && friend && !look.all {
        // What's right of it stays in line.
        parts.push(danger_cell().into_any_element());
    } else if look.tags {
        let marks = look.known.stats(id).map(Stats::marks).unwrap_or_default();
        parts.extend(
            (marks.into_iter().take(TAGS))
                .map(|mark| Badge::new(mark, mark.tag.short()).into_any_element()),
        );
        parts.push(danger(look.known.record(id), t).into_any_element());
    }
    parts
}

/// "· Sabre", after its picture and its class's symbol. Only remembered,
/// it's quieter and asks "?", and its tooltip says where it was seen.
fn flies(pilot: u64, flies: Flies, friend: bool, here: usize, look: &Look) -> AnyElement {
    let t = look.t;
    let Flies { ship, last_seen } = flies;
    let name = eve_data::types()
        .get(ship)
        .map_or("Unknown ship", |s| s.name.as_str());
    let ink = match (last_seen, friend) {
        (Some(_), _) => t.text_secondary,
        (None, true) => t.friend,
        (None, false) => t.text_strong,
    };
    let class = class_of(ship);
    let said = match last_seen {
        Some(_) => format!("{name}?"),
        None => name.to_string(),
    };
    // Its name may be cut off.
    let tip = format!("{name}\n{}", ship_tip(flies, here, look.now));
    let sign = div()
        .flex_none()
        .text_color(color(t.text_secondary))
        .child("·");
    let pictured = look
        .pictures
        .then(|| picture(Some(Picture::Item(ship)), icons::SHIP, look));
    div()
        .id(("flies", pilot))
        .flex()
        // It's cut off before the pilot's name.
        .flex_shrink(100.)
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .child(sign)
        .children(class.map(|c| symbol(c, color(ink))))
        .children(pictured)
        .child(
            inked(div().min_w_0().truncate(), ink, t)
                .when(look.pictures, |d| d.ml(size::S4))
                .child(said),
        )
        .tip(tip)
        .into_any_element()
}

/// What a pilot's ship's tooltip says: its class, and of one only
/// remembered, when and where it was seen, from `here`.
pub fn ship_tip(flies: Flies, here: usize, now: i64) -> String {
    let class = class_of(flies.ship).map_or("Unknown ship", ship_symbols::label);
    let Some((time, system)) = flies.last_seen else {
        return class.to_string();
    };
    let at = match system {
        Some(system) if system == here => " here".to_string(),
        Some(system) => format!(" in {}", eve_data::universe().systems[system].name),
        // The report said no system.
        None => String::new(),
    };
    format!(
        "{class}\nNot in this report: seen {} ago{at}",
        ago(now - time)
    )
}

/// What a pilot flies, for their tooltip and a screen reader.
fn flying(flies: Flies) -> String {
    let name = eve_data::types().get(flies.ship);
    let name = name.map_or("Unknown ship", |s| s.name.as_str());
    match flies.last_seen {
        None => format!("In {} {name}", article(name)),
        Some(_) => format!("Last seen in {} {name}, not in this report", article(name)),
    }
}

/// "a" or "an", before a name.
fn article(name: &str) -> &'static str {
    let vowel = |c: char| "AEIOUaeiou".contains(c);
    match name.starts_with(vowel) {
        true => "an",
        false => "a",
    }
}

/// The logo and ticker of who a pilot flies for, with a page of its own.
fn flag_of(pilot: u64, look: &Look, window: &mut Window, cx: &mut App) -> (AnyElement, bool) {
    let t = look.t;
    let flag = look.known.flag(pilot);
    let group = flag.and_then(|f| look.known.group(f));
    let (ink, plain) = (color(t.text_secondary), color(t.text));
    let flag_box = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .w(size::POPUP_FLAG)
        .child(picture(flag.map(logo), icons::CHARACTERS, look))
        .children(group.map(|g| div().min_w_0().truncate().child(format!("[{}]", g.ticker))));
    let (Some(flag), Some(group), true) = (flag, group, look.links) else {
        let flag_box = tinted(flag_box.id("flag"), ink, plain, window);
        return (flag_box.into_any_element(), false);
    };
    let page = Page::from(flag);
    let said = format!("{} on zKillboard", group.name);
    // Of this row: others may fly for the same.
    let (link, focused) = window.with_id(("flag", pilot), |window| {
        link_to(page, said.clone(), flag_box, look, window, cx)
    });
    let link = tinted(link, ink, plain, window)
        .hover(|s| s.text_color(color(t.text_strong)).underline())
        .tip(said);
    let link = div().id(("flag", pilot)).flex_none().child(link);
    (link.into_any_element(), focused)
}

/// How dangerous, in percent: red from where zKillboard says so. Never
/// green beside a grave tag, as if that one were harmless; "?" when it
/// isn't known.
fn danger(record: Record, t: &Tokens) -> Inked {
    let (ratio, grave) = match record {
        Record::Known(stats) => {
            let grave = stats.marks().first().is_some_and(|m| m.tag.is_grave());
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
    inked(danger_cell(), ink, t).child(said)
}

fn danger_cell() -> Div {
    div().flex_none().w(size::DANGER).mr(size::S4).text_right()
}

/// Text in a colour that's hard to read on a row pointed at: plain there.
#[derive(IntoElement)]
pub struct Inked {
    text: Div,
    id: ElementId,
    ink: Hsla,
    plain: Hsla,
}

#[track_caller]
pub fn inked(text: Div, ink: Rgb, t: &Tokens) -> Inked {
    Inked {
        text,
        // gpui only tells what has an ID that its row is pointed at. Where
        // it's written will do: those with the same one share their row.
        id: ElementId::CodeLocation(*Location::caller()),
        ink: color(ink),
        plain: color(t.text),
    }
}

impl Styled for Inked {
    fn style(&mut self) -> &mut StyleRefinement {
        self.text.style()
    }
}

impl ParentElement for Inked {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.text.extend(elements);
    }
}

impl RenderOnce for Inked {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        tinted(self.text.id(self.id), self.ink, self.plain, window)
    }
}

/// The same, of what has an ID already.
fn tinted(text: Stateful<Div>, ink: Hsla, plain: Hsla, window: &Window) -> Stateful<Div> {
    // gpui keeps the row the pointer was on when it left the window. It has
    // to hear of it even so, or it misses the row the pointer comes back to.
    let over = match window.is_window_hovered() {
        true => plain,
        false => ink,
    };
    text.text_color(ink)
        .group_hover(ROW, move |s| s.text_color(over))
}

fn square() -> Div {
    kit::square(size::POPUP_PICTURE)
}

/// A picture, or an icon where it goes: nothing moves when it comes.
fn picture(what: Option<Picture>, instead: impl Into<Icon>, look: &Look) -> AnyElement {
    let there = what.filter(|_| look.pictures);
    let there = there.and_then(|p| look.known.picture(look.viewer, p));
    let ink = color(look.t.text_secondary);
    kit::picture(there, size::POPUP_PICTURE, instead, ink).into_any_element()
}

/// All that's known of a pilot, for the tooltip.
fn about(id: u64, name: &str, ship: Option<Flies>, look: &Look) -> String {
    let mut lines = vec![name.to_string()];
    lines.extend(ship.map(flying));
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
    lines.push(match look.who.of(id) {
        Some(standing) => sides::words(standing),
        None => look.who.unknown_because(id).to_string(),
    });
    if look.tags && (look.all || !look.who.is_friend(id)) {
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
    std::iter::once(first).chain(stats.explained()).collect()
}
