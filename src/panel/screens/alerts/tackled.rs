//! The card of one who's held, among the alerts' notifications: who, by
//! whom, what to do, and the texts to copy. It's nearest the screen's edge
//! and stays for as long as they're held. Red has to be seen at once and
//! never on an intel alert: the edge, the word, the ring round the portrait
//! and "held by" are what tell them apart.

use gpui::{
    div, point, prelude::*, relative, AnyElement, App, BoxShadow, Context, Div, FontWeight, Pixels,
    SharedString, Window,
};

use crate::eve_data;
use crate::panel::kit::{icons, picture, ringed_face, Button, Tip as _, Truncated};
use crate::panel::layer::take_clicks;
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::intel_card::{line, place};
use crate::panel::screens::tackled::copies;
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::tackled::{Ship, Stage, Warning};

/// How far the red of the screen's edge shines, of all there is.
const EDGE_SHINES: f32 = 0.55;
/// How much of the red is left once nothing is new.
const QUIET: f32 = 0.5;

/// Red while a player holds them, green once they got away, orange for a
/// rat, which can wait.
pub fn ink(card: &Warning, t: &Tokens) -> gpui::Hsla {
    match card.stage {
        Stage::Held => color(t.alarm),
        Stage::Quiet => color(t.alarm).opacity(QUIET),
        Stage::Away => color(t.positive),
        Stage::Rat => color(t.act_on),
    }
}

/// All of it in words, for the screen reader.
pub fn label(card: &Warning) -> String {
    let held = &card.held;
    let (who, by) = (held.pilot(), &held.holder().name);
    match card.stage {
        Stage::Held | Stage::Rat => format!("Tackled: {who} is held by {by}"),
        Stage::Quiet => format!("{who} scrambled by {by}, {}", card.when),
        Stage::Away => format!("{who} was held by {by}, {}", card.when),
    }
}

/// Its pictures, if the map's options want any: my portrait, which has its
/// room in any case, and the ships.
fn there(what: Picture, shared: &Shared, window: &Window, cx: &App) -> Option<Drawn> {
    let wanted = shared.config(cx).map.pictures;
    wanted.then(|| shared.pilots.read(cx).drawn(what, side(window)))
}

fn side(window: &Window) -> u32 {
    (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32
}

/// Ask for those of `cards` that aren't there yet.
pub fn look_up(cards: &[Warning], shared: &Shared, window: &Window, cx: &mut App) {
    if cards.is_empty() {
        return;
    }
    let names: Vec<String> = cards.iter().map(|c| c.held.pilot().to_string()).collect();
    let crew = shared.crew.clone();
    cx.defer(move |cx| crew.update(cx, |c, cx| c.find_ids(names.iter(), cx)));
    if !shared.config(cx).map.pictures {
        return;
    }
    let mut all = Vec::new();
    for held in cards.iter().map(|c| &c.held) {
        let id = shared.crew.read(cx).id_of(held.pilot());
        all.extend(id.map(Picture::Pilot));
        let ships = held.ship().into_iter().chain(&held.holder().ship);
        all.extend(ships.map(|ship| Picture::Item(ship.id)));
    }
    let mut all: Vec<_> = all.into_iter().map(|p| (p, side(window))).collect();
    all.sort_by_key(|(picture, _)| format!("{picture:?}"));
    all.dedup();
    let viewer = Viewer::NotificationTackled;
    if let Some(missing) = shared.pilots.read(cx).missing_pictures(viewer, all) {
        let pilots = shared.pilots.clone();
        cx.defer(move |cx| {
            pilots.update(cx, |p, cx| {
                p.open(viewer, cx);
                p.want(viewer, missing, cx);
            })
        });
    }
}

/// What's in the card, after the bar at its left.
pub fn content(card: &Warning, shared: &Shared, t: &Tokens, window: &Window, cx: &App) -> Div {
    let steps = card.steps.iter().enumerate().map(|(i, step)| {
        div()
            .flex()
            .flex_none()
            .gap(size::S4)
            .px(size::S8)
            .child(div().flex_none().child(format!("{}.", i + 1)))
            .child(
                div()
                    .min_w_0()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(step.clone()),
            )
    });
    let has_steps = !card.steps.is_empty();
    let rule = div().h(size::LINE).flex_none().bg(color(t.divider));
    let away = (card.stage == Stage::Away).then(|| card.held.got_away());
    // In the ships' place: the buttons stay where they are.
    let under = card.has_line.then(|| match away.flatten() {
        Some(says) => line()
            .h(size::POPUP_TAG)
            .text_color(color(t.text_strong))
            .child(div().min_w_0().truncate().child(says)),
        None => ships(card, t),
    });
    div()
        .relative()
        .flex()
        .flex_col()
        .pl(size::S2)
        .py(size::S4)
        .text_size(text::DETAIL)
        .text_color(color(t.text))
        .child(header(card, t))
        .child(names(card, shared, t, window, cx))
        .children(under)
        .when(has_steps, |d| d.child(rule.my(size::S4)))
        .children(steps)
        .children(buttons(card, shared, cx))
}

/// Where it is, as the others' have it, and at the right that it's a tackle
/// and for how long.
fn header(card: &Warning, t: &Tokens) -> Div {
    let systems = &eve_data::universe().systems;
    let name = card.held.system();
    let system = name.and_then(|name| systems.iter().position(|s| s.name == name));
    let is_held = matches!(card.stage, Stage::Held | Stage::Rat);
    let word = is_held.then(|| {
        div()
            .flex_none()
            .text_color(ink(card, t))
            .font_weight(FontWeight::BOLD)
            .child("TACKLED")
    });
    // It takes the system's place if that's not known.
    let (at_left, at_right) = match system {
        Some(_) => (None, word),
        None => (word, None),
    };
    let system = system.map(|index| {
        let id = systems[index].id;
        let at = SharedString::from(format!("tackled-in-{}", card.held.pilot()));
        let on_map = systems[index].map.is_some();
        place(index, t)
            .id(at)
            .when(on_map, |d| {
                d.cursor_pointer()
                    .hover(|s| s.underline())
                    .tip("Show on Map")
                    .on_click(move |_, _, _| {
                        panel_bridge::request(UiRequest::ShowOnMap(Some(id)));
                    })
            })
            .into_any_element()
    });
    line()
        // Clear of the cross.
        .pr(size::S4 + size::POPUP_CLOSE + size::S4)
        .gap(size::S8)
        .children(system)
        .children(at_left)
        .child(div().flex_1())
        .children(at_right)
        .child(
            div()
                .flex_none()
                .text_color(color(if is_held { t.text_strong } else { t.text }))
                .child(card.when.clone()),
        )
}

/// "Mia Hart held by Rook Dane", with my portrait and the ships.
fn names(card: &Warning, shared: &Shared, t: &Tokens, window: &Window, cx: &App) -> Div {
    let held = &card.held;
    let face = shared.crew.read(cx).id_of(held.pilot());
    let face = face.and_then(|id| there(Picture::Pilot(id), shared, window, cx));
    let face = match face {
        Some(Drawn::There(face)) => Some(face),
        _ => None,
    };
    let ship = |ship: Option<&Ship>| {
        let seen = there(Picture::Item(ship?.id), shared, window, cx)?;
        let seen = match seen {
            Drawn::There(seen) => Some(seen),
            _ => None,
        };
        let ink = color(t.text_secondary);
        Some(picture(seen, size::POPUP_PICTURE, icons::ship(), ink))
    };
    let name = |what: &'static str, name: &str| {
        let id = SharedString::from(format!("{what}-{}", held.pilot()));
        div()
            .min_w_0()
            .text_color(color(t.text_strong))
            .child(Truncated::new(id, name.to_string()))
    };
    let (word, tint) = match card.stage {
        Stage::Held | Stage::Rat => ("held by", ink(card, t)),
        // It's not known that they're free, but if they jumped.
        Stage::Quiet => ("scrambled by", color(t.text_secondary)),
        Stage::Away => ("was held by", color(t.text_secondary)),
    };
    line()
        .h(size::ROW_PICTURE + size::S4)
        .child(ringed_face(face, ink(card, t), *t))
        .children(ship(held.ship()))
        .child(name("pilot", held.pilot()))
        .child(div().flex_none().text_color(tint).child(word))
        .children(ship(held.holder().ship.as_ref()))
        .child(name("holder", &held.holder().name))
}

/// What mine flies at the left, and at the right what holds them, with the
/// tickers and how many more there are.
fn ships(card: &Warning, t: &Tokens) -> Div {
    let held = &card.held;
    let mine = held.ship().map(|s| s.name.clone());
    let more = (held.more() > 0).then(|| format!("+{}", held.more()));
    let theirs = held.holder().ship.as_ref().map(|s| s.name.clone());
    let theirs: Vec<String> = (theirs.into_iter())
        .chain(held.holder().bracketed())
        .chain(more)
        .collect();
    let part = |words: String| div().min_w_0().truncate().child(words);
    line()
        .h(size::POPUP_TAG)
        .gap(size::S8)
        .text_color(color(t.text))
        .children(mine.map(part))
        .child(part(theirs.join(" ")).ml_auto())
}

/// A rat's has none: nobody comes to help with that.
fn buttons(card: &Warning, shared: &Shared, cx: &App) -> Option<AnyElement> {
    if card.stage == Stage::Rat {
        return None;
    }
    // The one to press first, of the one to look at first.
    let copies = copies(&card.held, card.is_full, shared, cx);
    let pilot = card.held.pilot().to_string();
    let first = pilot.split_whitespace().next().unwrap_or(&pilot);
    let switch = (!card.is_in_front).then(|| {
        let id = gpui::ElementId::Name(format!("switch-{pilot}").into());
        let label = format!("Switch to {first}");
        let (tackled, pilot) = (shared.tackled.clone(), pilot.clone());
        Button::icon_only(id, icons::TO_CLIENT, label.clone())
            .tip(label)
            .on_click(move |_, _, cx| tackled.update(cx, |t, cx| t.switch_to(&pilot, cx)))
    });
    let row = div()
        .flex()
        .flex_none()
        .items_center()
        .px(size::S8)
        .child(copies.buttons)
        .child(div().flex_1())
        .children(switch);
    let all = div().flex().flex_col().child(row).children(copies.others);
    Some(all.into_any_element())
}

/// The edge of a screen, red for a moment: seen wherever one looks.
pub struct Edge;

impl Render for Edge {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let red: Rgb = tokens(window, cx as &App).alarm;
        let shine = BoxShadow {
            color: color(red).opacity(EDGE_SHINES),
            offset: point(Pixels::ZERO, Pixels::ZERO),
            blur_radius: size::SCREEN_EDGE_SHINE,
            spread_radius: Pixels::ZERO,
            inset: true,
        };
        div()
            .w(relative(1.))
            .h(relative(1.))
            .border(size::SCREEN_EDGE)
            .border_color(color(red))
            .shadow(vec![shine])
            .child(take_clicks(None))
    }
}
