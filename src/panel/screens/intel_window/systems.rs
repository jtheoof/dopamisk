//! Draws a system's row in the Intel window: where it is, then a line for each
//! source that said something of it, or once it's quiet, a dim line of what it
//! was.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Bounds, Div, KeyDownEvent, MouseButton, MouseDownEvent,
    Pixels, Point, SharedString, Window,
};
use gpui_component::Icon;

use super::crowds::{self, Crowd, Group, Kills, What};
use super::model::{joined, Line, Part, Says, System};
use super::Drawing;
use crate::clock::ago;
use crate::eve_data;
use crate::feed::entry::{Mood, Said};
use crate::intel::source::Source;
use crate::intel::state::Found;
use crate::map::intel::friendly;
use crate::panel::kit::frame::{self, KeyPress};
use crate::panel::kit::{flag, icons, Link, Truncated};
use crate::panel::screens::intel_card::{bell, ship_tip, Watching};
use crate::panel::screens::intel_pictures::{self, marked};
use crate::panel::screens::intel_rows::{
    alert, known_pilot, padding, part, pilot, ship_name, so_many, source_mark, system, wormhole,
};
use crate::panel::theme::{color, font, size, text};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::standings::sides;

/// Seen this recently, in seconds: its age stands out.
const FRESH: i64 = 60;

/// How a row is, besides what it says.
pub struct State {
    /// The player hasn't seen it.
    pub new: bool,
    pub open: bool,
    /// The map it's over shows it.
    pub picked: bool,
    /// Who watches it, if somebody does.
    pub watch: Option<Watching>,
    /// Its menu, if it has one, and whether it's open.
    pub menu: Option<OpenMenu>,
    pub menu_open: bool,
}

/// Opens a system's menu there; by the keyboard under its row, which is so
/// high.
pub type OpenMenu = Rc<dyn Fn(Point<Pixels>, Option<Pixels>, &mut App)>;

/// A system's row, which a press opens, with what's `below` it then.
pub fn row(
    row: &System,
    state: &State,
    look: &Drawing,
    press: impl Fn(&mut Window, &mut App) + 'static,
    below: Option<Div>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = gpui::ElementId::from(("head", row.system));
    // gpui keeps the one the pointer was on when it left the window.
    let here = window.is_window_hovered();
    let over = window.use_keyed_state((id.clone(), "over"), cx, |_, _| false);
    let lit = state.picked || state.menu_open || (here && *over.read(cx));
    let ink = if lit { look.t.on_fill() } else { *look.t };
    let look = &Drawing { t: &ink, ..*look };
    let t = look.t;
    let (compact, narrow) = (look.window.compact, look.narrow);
    let age = look.now - row.time;
    // As high as its pictures, which are on the first line.
    let first = match &row.says {
        Says::Now(parts) => parts
            .first()
            .map_or(size::MESSAGE_LINE, |p| line_of(p, look)),
        Says::Wormhole(_) | Says::Earlier(..) => size::MESSAGE_LINE,
    };
    let ink = match age < FRESH && row.is_now() {
        true => t.text_strong,
        false => t.text_secondary,
    };
    let when = part(color(ink), short(age))
        .flex_none()
        .w(size::POPUP_AGE)
        .line_height(first)
        .whitespace_nowrap()
        .text_right();
    let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle());
    let focus = focus.read(cx).clone().tab_stop(true);
    let words = match &row.says {
        Says::Now(parts) => {
            let lines = parts.iter().enumerate();
            // A bell means an alert asked: one that turns alerts on or off is
            // only seen on the row pointed at, or with the keyboard in it, but
            // where they're off. Its room is kept, so that nothing moves.
            let near = lit || focus.contains_focused(window, cx);
            let watch = state.watch.as_ref().map(|w| (w, !w.alerts || near));
            let lines = lines.map(|(i, p)| source_line(i, p, row, watch, look));
            (div().flex().flex_col().flex_1().min_w_0())
                .when(!compact, |d| d.gap(size::S4))
                .children(lines)
                .children(row.wormhole.as_ref().map(|(time, from)| {
                    let said = format!("Wormhole, {} ago", ago(look.now - time));
                    hole_line(said, "hole-from", from, t)
                }))
        }
        Says::Wormhole(from) => hole_line("Wormhole".to_string(), "from", from, t)
            .flex_1()
            .min_w_0(),
        Says::Earlier(from, said) => {
            let marks = from.iter().enumerate().map(|(i, from)| {
                source_mark(("from", i), from, None, None, t).h(size::MESSAGE_LINE)
            });
            (div().flex().flex_1().min_w_0().gap(size::S8))
                .child(div().flex().flex_none().gap(size::S4).children(marks))
                .child(
                    (div().flex_1().min_w_0().text_color(color(t.text_secondary)))
                        .line_height(size::MESSAGE_LINE)
                        .child(Truncated::new("said", said.clone())),
                )
        }
    };
    let ring = frame::shows_ring(&focus, window);
    let keys = KeyPress::new(&id, &focus, window, cx);
    let dot = state.new.then(|| {
        let high = first + padding(compact) * 2.;
        div()
            .absolute()
            .left(size::S4)
            .top((high - size::NEWS_DOT) / 2.)
            .size(size::NEWS_DOT)
            .rounded_full()
            .bg(color(t.selected_bar))
    });
    // Where it was drawn, for its menu.
    let drawn = window.use_keyed_state((id.clone(), "drawn"), cx, |_, _| {
        Rc::<Cell<Bounds<Pixels>>>::default()
    });
    let drawn = drawn.read(cx).clone();
    let measured = drawn.clone();
    let menu = state.menu.clone().map(|menu| (menu.clone(), menu));
    let head = keys
        .listen(div().id(id).track_focus(&focus))
        .role(gpui::Role::Button)
        .aria_label(spoken(row, state, look))
        .aria_expanded(state.open)
        .relative()
        .flex()
        .w_full()
        .gap(size::S12)
        .pl(size::S12)
        // The scrollbar lies over them.
        .pr(size::S16)
        .py(padding(compact))
        .cursor_pointer()
        .when(state.picked, |d| d.bg(color(t.selected)))
        .hover(|s| if here { s.bg(color(t.hover)) } else { s })
        .active(|s| s.bg(color(t.pressed)))
        .on_hover(move |on, _, cx| {
            over.update(cx, |over, cx| {
                *over = *on;
                cx.notify();
            })
        })
        .when(keys.down, |d| d.bg(color(t.pressed)))
        // Also from the keyboard: gpui makes a click of its press.
        .on_click(move |_, window, cx| press(window, cx))
        .when(state.menu_open, |d| d.bg(color(t.hover)))
        .when_some(menu, |d, (by_pointer, by_key)| {
            d.on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                cx.stop_propagation();
                by_pointer(ev.position, None, cx);
            })
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let keys = &ev.keystroke;
                if keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift) {
                    cx.stop_propagation();
                    let row = drawn.get();
                    let at = row.bottom_left() + gpui::point(size::S24, Pixels::ZERO);
                    by_key(at, Some(row.size.height), cx);
                }
            })
            .child(
                gpui::canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
        })
        .children(dot)
        .child(when)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                // There's no room for them beside each other.
                .when(narrow, |d| d.flex_col())
                .when(!narrow, |d| d.gap(size::S12))
                .child(place(row, first, look))
                .child(words),
        )
        .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
    div()
        .id(("system", row.system))
        .w_full()
        .when(!compact, |d| d.border_b_1().border_color(color(t.divider)))
        .when(state.open, |d| d.bg(color(t.surface_popup)))
        .child(head)
        .children(below)
        .into_any_element()
}

/// How wide the systems' column is: as the widest there was, for what's said
/// of them to be aligned and not to move with each report. It's fitted anew
/// when the player lists something else, and once most of the systems it was
/// fitted to are gone.
#[derive(Default)]
pub struct Column {
    pub width: Pixels,
    fitted: HashSet<usize>,
}

impl Column {
    /// Fit it to these systems, each with its width. Returns whether it
    /// changed.
    pub fn fit(&mut self, places: &[(usize, Pixels)]) -> bool {
        let left = places.iter().filter(|(at, _)| self.fitted.contains(at));
        let anew = left.count() * 2 < self.fitted.len();
        let widest = places.iter().fold(Pixels::ZERO, |w, (_, own)| w.max(*own));
        let before = self.width;
        if anew || widest > self.width {
            self.width = widest;
            self.fitted = places.iter().map(|(at, _)| *at).collect();
        }
        self.width != before
    }
}

/// How wide a system's place is, which `place` draws.
pub fn place_width(row: &System, region: bool, window: &Window, cx: &App) -> Pixels {
    let mut style = window.text_style();
    style.font_family = font(cx);
    let measure = |words: String, size| {
        let run = style.to_run(words.len());
        let line = (window.text_system()).shape_line(words.into(), size, &[run], None);
        line.width
    };
    let universe = eve_data::universe();
    let at = &universe.systems[row.system];
    let mut first = measure(at.name.clone(), text::BODY);
    if let Some(jumps) = row.jumps {
        first += size::S8 + measure(far(jumps), text::BODY);
    }
    if !row.alerts.is_empty() {
        first += size::S8 + size::ICON;
    }
    let region = universe.region(at.region).filter(|_| region);
    let region = region.map(|r| measure(r.name.clone(), text::DETAIL));
    // A little more for rounding, or a region's name would be cut.
    first.max(region.unwrap_or_default()).ceil() + size::LINE
}

fn far(jumps: u32) -> String {
    match jumps {
        0 => "Here".into(),
        n => format!("{n} j"),
    }
}

/// "12s", "4m", "1h".
fn short(secs: i64) -> String {
    crate::panel::screens::intel_card::age(secs)
}

/// The system, how far it is, and that an alert asked for it.
fn place(row: &System, line: Pixels, look: &Drawing) -> Div {
    let t = look.t;
    let universe = eve_data::universe();
    let at = &universe.systems[row.system];
    let aside = color(t.text_secondary);
    let name = match at.map.is_some() {
        true => {
            let id = at.id;
            let show = move |_: &mut App| {
                panel_bridge::request(UiRequest::ShowOnMap(Some(id)));
            };
            let link = Link::to("name", at.name.clone(), show).tip("Show on Map");
            let link = link.ink(color(t.primary));
            div().flex_none().child(link)
        }
        false => part(color(t.text), at.name.clone()).flex_none(),
    };
    let far = row.jumps.map(|jumps| {
        let ink = if jumps == 0 { color(t.primary) } else { aside };
        part(ink, far(jumps))
    });
    let region = universe
        .region(at.region)
        .filter(|_| look.window.show_region);
    let first = div()
        .flex()
        .items_center()
        .gap(size::S8)
        .h(line)
        .whitespace_nowrap()
        .child(name)
        .children(far.map(|far| far.flex_none()))
        .children(bell(&row.alerts, t));
    div()
        .flex_none()
        .when(!look.narrow, |d| d.w(look.place))
        .child(first)
        .children(region.map(|r| {
            (div()
                .text_color(aside)
                .line_height(size::LIST_ROW)
                .text_size(text::DETAIL))
            .child(Truncated::new("region", r.name.clone()))
        }))
}

/// How high the lines of what a source says are: without any picture they're
/// those of a text.
fn line_of(part: &Part, look: &Drawing) -> Pixels {
    intel_pictures::line(look.side().filter(|_| !part.named().is_empty()))
}

/// What one source says, after its icon. A watcher's ends with whether
/// what it sees there alerts.
fn source_line(
    i: usize,
    said: &Part,
    row: &System,
    watch: Option<(&Watching, bool)>,
    look: &Drawing,
) -> Div {
    let t = look.t;
    let aside = color(t.text_secondary);
    let high = line_of(said, look);
    let mut words: Vec<AnyElement> = Vec::new();
    match &said.what {
        Line::Groups(groups) => {
            for group in groups {
                let begins = words.len();
                say(group, row.system, look, &mut words);
                if row.time - group.time >= crowds::TOGETHER && begins < words.len() {
                    older(begins, look.now - group.time, look, &mut words);
                }
            }
        }
        Line::Event(event, danger) => {
            say_event(event, *danger, look, &mut words);
            if row.time - said.time >= crowds::TOGETHER {
                older(0, look.now - said.time, look, &mut words);
            }
        }
    }
    let name = look.names().then(|| {
        let name = part(aside, format!("{}:", said.from.name()));
        name.flex_none().whitespace_nowrap()
    });
    let when = Some(look.now - said.time);
    let ours = |(w, _): &(&Watching, bool)| matches!(&said.from, Source::Website(name) if **name == *w.name);
    let name_of = || eve_data::universe().systems[row.system].name.clone();
    let bell = watch.filter(ours).map(|(w, shown)| {
        let bell = w.bell(row.system, &name_of());
        // Pressing it doesn't press the row.
        let down = |_: &MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        (div().flex().flex_none().items_center().h(high))
            .when(!shown, |d| d.invisible())
            .on_mouse_down(MouseButton::Left, down)
            .child(bell)
    });
    div()
        .flex()
        .w_full()
        .gap(size::S8)
        .line_height(high)
        .child(source_mark(("from", i), &said.from, said.by.as_deref(), when, t).h(high))
        .child(
            div()
                // Its own: links keep a state.
                .id(("says", i))
                .flex()
                .flex_wrap()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_x(size::S8)
                .children(name)
                .children(words),
        )
        .children(bell)
}

/// Say how old what begins there is: in one piece with the first of it, and
/// farther from what's before, which is of another time.
fn older(begins: usize, secs: i64, look: &Drawing, words: &mut Vec<AnyElement>) {
    let ago = part(color(look.t.text_secondary), format!("{} ago:", ago(secs)));
    let first = words.remove(begins);
    let piece = div().flex().flex_none().whitespace_nowrap().gap(size::S8);
    words.insert(begins, piece.child(ago).child(first).into_any_element());
    if let Some(before) = begins.checked_sub(1) {
        let last = words.remove(before);
        let last = div().min_w_0().mr(size::S8).child(last);
        words.insert(before, last.into_any_element());
    }
}

fn say(group: &Group, system: usize, look: &Drawing, words: &mut Vec<AnyElement>) {
    match &group.what {
        What::There(there) => crowd(there, true, system, look, words),
        What::Clear(gone) => {
            words.push(part(color(look.t.positive), "Clear of").into_any_element());
            crowd(gone, false, system, look, words);
        }
        What::Kills(lost) => kills(lost, system, look, words),
    }
}

/// Something that happened, in words.
pub fn say_event(event: &Said, danger: bool, look: &Drawing, words: &mut Vec<AnyElement>) {
    let t = look.t;
    let ink = match event.mood {
        Mood::Plain => t.text_strong,
        Mood::Hostiles | Mood::Loss => t.negative,
        Mood::Friends => t.friend,
    };
    let sign = danger.then(|| {
        let sign = Icon::new(icons::ALERT).size(size::ICON);
        sign.flex_none().text_color(color(t.warning))
    });
    let first = (div().flex().items_center().min_w_0().gap(size::S4))
        .children(sign)
        .child(part(color(ink), event.first.clone()));
    words.push(first.into_any_element());
    if let Some(friends) = &event.friendly {
        words.push(part(color(t.friend), friends.clone()).into_any_element());
    }
    let rest: Vec<&str> = (event.rest.iter().map(String::as_str))
        .filter(|s| !s.is_empty())
        .collect();
    if !rest.is_empty() {
        words.push(part(color(t.text), rest.join(", ")).into_any_element());
    }
}

/// That there's a wormhole, after the icons of those who said so.
fn hole_line(said: String, id: &'static str, from: &[Source], t: &Tokens) -> Div {
    let marks = from.iter().enumerate();
    let marks =
        marks.map(|(i, from)| source_mark((id, i), from, None, None, t).h(size::MESSAGE_LINE));
    let line = div()
        .flex()
        .h(size::MESSAGE_LINE)
        .items_center()
        .gap(size::S8);
    line.child(div().flex().flex_none().gap(size::S4).children(marks))
        .child(wormhole(said, false, t))
}

/// What a screen reader says of a row.
fn spoken(row: &System, state: &State, look: &Drawing) -> String {
    let name = &eve_data::universe().systems[row.system].name;
    let far = match row.jumps {
        Some(0) => "here".to_string(),
        Some(1) => "1 jump".into(),
        Some(n) => format!("{n} jumps"),
        None => String::new(),
    };
    let from = match &row.says {
        Says::Now(parts) => {
            let said = parts.iter().map(told);
            let hole = row.wormhole.as_ref();
            let hole = hole.map(|(time, _)| format!("Wormhole, {} ago", ago(look.now - time)));
            said.chain(hole).collect::<Vec<_>>().join(", ")
        }
        Says::Wormhole(_) => "Wormhole".into(),
        Says::Earlier(_, said) => said.clone(),
    };
    let new = if state.new { "New" } else { "" };
    let when = format!("{} ago", short(look.now - row.time));
    let alerted = match row.alerts.is_empty() {
        true => "",
        false => "from your alerts",
    };
    let said = [new, name, &far, alerted, &from, &when];
    let said: Vec<&str> = said.into_iter().filter(|s| !s.is_empty()).collect();
    said.join(", ")
}

/// What a source said, for a screen reader: "catch.intel: Ana Prime, Sabre".
fn told(part: &Part) -> String {
    let said = match &part.what {
        Line::Event(event, _) => joined(event),
        Line::Groups(groups) => {
            let groups = groups.iter().map(|group| match &group.what {
                What::There(there) => named(there),
                What::Clear(gone) => format!("Clear of {}", named(gone)),
                What::Kills(lost) => {
                    let mut all: Vec<String> = (lost.last.iter())
                        .map(|kill| crowds::lost_name(kill.lost).to_string())
                        .collect();
                    all.extend((lost.more > 0).then(|| format!("{} more", lost.more)));
                    format!("Lost: {}", all.join(", "))
                }
            });
            groups.collect::<Vec<_>>().join(", ")
        }
    };
    format!("{}: {said}", part.from.name())
}

fn named(crowd: &Crowd) -> String {
    let systems = &eve_data::universe().systems;
    let more = |n: u32, what: &str| match n {
        0 => None,
        1 => Some(format!("1 {what}")),
        n => Some(format!("{n} {what}s")),
    };
    let pilots = crowd.pilots.iter().map(|(_, name, flies)| {
        let ship = flies.and_then(|f| Some((ship_name(f.ship)?, f.last_seen.is_some())));
        match ship {
            Some((ship, false)) => format!("{name} in {ship}"),
            Some((ship, true)) => format!("{name}, last seen in {ship}"),
            None => name.clone(),
        }
    });
    let ships = crowd.ships.iter().map(|&(ship, count, friends)| {
        let name = friendly(ship_name(ship).unwrap_or("Unknown ship"), friends);
        so_many(&name, count)
    });
    let other = crowd.other.iter().filter_map(|found| match *found {
        Found::Gate { to, ansiblex } => {
            let what = if ansiblex { "Ansiblex" } else { "gate" };
            Some(format!("{} {what}", systems[to].name))
        }
        _ => crowds::word(found).map(str::to_string),
    });
    let all = pilots
        .chain(more(crowd.more_pilots, "pilot"))
        .chain(ships)
        .chain(more(crowd.more_ships, "ship"))
        .chain(other);
    all.collect::<Vec<_>>().join(", ")
}

/// Add who and what is there, or was, to a row's words.
fn crowd(crowd: &Crowd, there: bool, here: usize, look: &Drawing, words: &mut Vec<AnyElement>) {
    let t = look.t;
    let pictures = look.pictures();
    let pictures = pictures.as_ref();
    let ink = color(if there {
        t.text_strong
    } else {
        t.text_secondary
    });
    for (id, name, flies) in &crowd.pilots {
        let pilot = match pictures {
            Some(pictures) => pictures.pilot(*id, name, there, None),
            None => known_pilot(*id, name.clone(), there, None, look.who, t),
        };
        let Some(flies) = flies else {
            words.push(pilot);
            continue;
        };
        // Theirs, or only a hint of it: quieter, and it asks.
        let name = ship_name(flies.ship).unwrap_or("Unknown ship");
        let (ink, said) = match flies.last_seen {
            Some(_) => (color(t.text_secondary), format!("{name}?")),
            None if there && look.who.is_friend(*id) => (color(t.friend), name.to_string()),
            None => (ink, name.to_string()),
        };
        let at = ("flies", *id);
        let named = match flies.last_seen {
            Some(_) => {
                let tip = ship_tip(*flies, here, look.now);
                intel_pictures::ship_with_tip(at, flies.ship, &said, ink, pictures, tip)
            }
            None => intel_pictures::ship(at, flies.ship, &said, 1, ink, pictures),
        };
        // Where there's no room, the ship goes under, whole.
        let sign = part(color(t.text_secondary), "·");
        let ship = div().flex().flex_none().items_center().gap(size::S4);
        let ship = ship.child(sign).child(named.whitespace_nowrap());
        let one = div().flex().flex_wrap().items_center().gap(size::S4);
        let one = one.child(div().flex_none().child(pilot)).child(ship);
        words.push(one.into_any_element());
    }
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
        words.push(match (found, crowds::word(found)) {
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
            (Found::Wormhole, Some(word)) if there => wormhole(word, false, t),
            (_, Some(word)) if there => alert(word, t),
            (_, Some(word)) => part(ink, word).into_any_element(),
            (_, None) => continue,
        });
    }
}

/// Add the kills, each leading to its page, to a row's words.
fn kills(kills: &Kills, at: usize, look: &Drawing, words: &mut Vec<AnyElement>) {
    let (who, t) = (look.who, look.t);
    let one = kills.last.len() + kills.more == 1;
    let flag_of = |kill: &crowds::Lost| who.of(kill.victim.as_ref()?.0).map(|s| s.flag);
    let ours = |kill: &crowds::Lost| flag_of(kill).is_some_and(|f| f.is_friend());
    let (title, ink) = match (kills.last.iter().all(ours), one) {
        (true, true) => ("Loss:", t.negative),
        (true, false) if kills.more == 0 => ("Losses:", t.negative),
        (_, true) => ("Kill:", t.text),
        (_, false) => ("Kills:", t.text),
    };
    let mut title = Some(title);
    let last = kills.last.len() - 1;
    for (i, kill) in kills.last.iter().enumerate() {
        let lost = crowds::lost_name(kill.lost);
        let tip: SharedString = match &kill.victim {
            Some((id, victim)) => {
                let what = who.of(*id).map(|s| format!(" ({})", sides::words(s)));
                let what = what.unwrap_or_default();
                format!("{victim}{what} lost this {lost}: see it on zKillboard").into()
            }
            None => format!("This {lost} was lost: see it on zKillboard").into(),
        };
        let url = format!("https://zkillboard.com/kill/{}/", kill.id);
        let link = Link::new(("kill", kill.id), url)
            .label(lost)
            .tip(tip)
            .ink(color(t.primary));
        let comma = (i < last).then_some(",");
        // What has no name of its own is any of its kind.
        let mark = ship_name(kill.lost).map(|_| {
            let (id, ink) = (("lost", kill.id), color(t.text_strong));
            marked(id, kill.lost, ink, look.pictures().as_ref())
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
            .ink(color(t.primary))
            .tip(format!("The kills in {} on zKillboard", system.name));
        words.push(link.into_any_element());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_reader_hears_what_is_there() {
        let sabre = eve_data::types().ship("Sabre").unwrap().id;
        let crowd = Crowd {
            pilots: vec![(1, "Ana Prime".into(), None)],
            more_pilots: 2,
            ships: vec![(sabre, 3, false)],
            other: vec![Found::GateCamp],
            ..Crowd::default()
        };
        assert_eq!(named(&crowd), "Ana Prime, 2 pilots, 3 × Sabre, Gate camp");
        let part = |what| Part {
            from: crate::intel::source::Source::channel("some intel"),
            by: None,
            time: 0,
            what: Line::Groups(vec![Group { time: 0, what }]),
        };
        let gone = Crowd {
            pilots: Vec::new(),
            more_pilots: 0,
            ..crowd
        };
        let said = "some intel: Clear of 3 × Sabre, Gate camp";
        assert_eq!(told(&part(What::Clear(gone))), said);
    }

    #[test]
    fn the_column_grows_at_once_and_shrinks_when_most_is_gone() {
        let of = |places: &[(usize, f32)]| -> Vec<(usize, Pixels)> {
            places.iter().map(|&(at, w)| (at, w.into())).collect()
        };
        let mut column = Column::default();
        assert!(column.fit(&of(&[(1, 60.), (2, 80.)])));
        assert!(!column.fit(&of(&[(1, 60.), (2, 80.), (3, 70.)])));
        assert!(column.fit(&of(&[(1, 60.), (2, 80.), (3, 70.), (4, 120.)])));
        // The widest is gone, then half of them.
        assert!(!column.fit(&of(&[(1, 60.), (2, 80.), (3, 70.)])));
        assert!(!column.fit(&of(&[(1, 60.), (2, 80.), (5, 50.)])));
        assert_eq!(column.width, 120.0f32.into());
        assert!(column.fit(&of(&[(1, 60.), (5, 50.)])));
        assert_eq!(column.width, 60.0f32.into());
    }
}
