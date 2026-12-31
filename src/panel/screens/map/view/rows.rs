//! Nearby as a row per jump: the choice between that and the game's map,
//! the room the rows have, their slide after a jump, what's left out of
//! them, and the ways that are lit.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, Role};

use super::regions::LEGEND;
use super::{nearby_view, Map, MapView};
use crate::intel::positions::now;
use crate::map::colors::age_color;
use crate::map::popup::{overlaps, Area, XY};
use crate::map::rows::{Rest, Space, View};
use crate::panel::kit::frame::Cut;
use crate::panel::kit::{icons, Button, Tip as _};
use crate::panel::screens::map::canvas;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};

/// Between two steps of a slide.
const STEP: Duration = Duration::from_millis(16);

/// Where "+4" is, at the end of its row.
fn area(map: &Map, rest: &Rest) -> Area {
    let half = (
        f32::from(size::MAP_REST_WIDE) / 2.0,
        f32::from(size::MAP_REST_HIGH) / 2.0,
    );
    let lens = map.lens.borrow();
    let (w, h) = lens.size;
    let (x, y): XY = lens.camera(&map.chart).to_screen(rest.at, w, h);
    ((x - half.0, y - half.1), (x + half.0, y + half.1))
}

/// How far down each row's number is, and between which sides: those of the
/// room the rows have, or of the window once it's zoomed, but for what's
/// `over` it there.
pub(super) fn numbers(map: &Map, over: &[Area]) -> Vec<(f32, XY)> {
    let Some(rows) = map.rows.as_ref() else {
        return Vec::new();
    };
    let lens = map.lens.borrow();
    let ((w, h), camera) = (lens.size, lens.camera(&map.chart));
    let Space { left, right, .. } = rows.asked.space;
    let high = f32::from(text::HEADER);
    let sides = |middle: f32| {
        let (_, y) = camera.to_screen((0.0, middle), w, h);
        let free = |x: f32| {
            let area = ((x, y - high), (x + canvas::NUMBER, y + high));
            camera.scale > 1.0 && !over.iter().any(|&o| overlaps(o, area))
        };
        let left = if free(0.0) { 0.0 } else { left };
        let right = if free(w - canvas::NUMBER) { w } else { right };
        (y, (left, right))
    };
    rows.middles().map(sides).collect()
}

/// What names keep off: what says how many are left out, and all along both
/// sides where the rows' numbers are, as names past those would be cut off.
pub(super) fn taken(map: &Map, numbers: &[(f32, XY)]) -> Vec<Area> {
    let Some(rows) = map.rows.as_ref() else {
        return Vec::new();
    };
    let (_, h) = rows.asked.space.size;
    let (number, past) = (canvas::NUMBER, f32::from(size::MAP_SEARCH));
    let high = f32::from(text::HEADER);
    let fits = map.lens.borrow().camera(&map.chart).scale <= 1.0;
    let sides = numbers.iter().flat_map(|&(y, (left, right))| {
        let (from, to) = if fits { (0.0, h) } else { (y - high, y + high) };
        let past = if fits { past } else { 0.0 };
        [
            ((left - past, from), (left + number, to)),
            ((right - number, from), (right + past, to)),
        ]
    });
    let rest = rows.rest.iter().map(|rest| area(map, rest));
    rest.chain(sides).collect()
}

impl MapView {
    /// How Nearby shows the systems.
    pub(super) fn nearby_views(&self, cx: &gpui::App) -> Div {
        let chosen = nearby_view(&self.state.read(cx).settings);
        let choice = |view: View, id: &'static str, icon, label: &'static str, cut| {
            let state = self.state.clone();
            Button::icon_only(id, icon, label)
                .pressed(chosen == view)
                .cut(cut)
                .on_click(move |_, _, cx| {
                    state.update(cx, |map, cx| map.set_nearby_view(view, cx));
                })
        };
        let rows = "A Row per Jump";
        div()
            .flex()
            .flex_none()
            .child(choice(
                View::Game,
                "as-in-the-game",
                icons::GAME_MAP,
                "As in the Game",
                Cut::BottomLeft,
            ))
            .child(choice(
                View::Rows,
                "a-row-per-jump",
                icons::ROWS,
                rows,
                Cut::BottomRight,
            ))
    }

    /// What the rows have of the map, beside the list and the legend, and
    /// whether that leaves the legend no room.
    pub(super) fn rows_space(&self, cx: &gpui::App) -> (Space, bool) {
        let map = self.state.read(cx);
        let size = map.lens.borrow().size;
        let (left, right) = match self.beside(cx) {
            Some((wide, true)) => (wide, size.0),
            Some((wide, false)) => (0.0, size.0 - wide),
            None => (0.0, size.0),
        };
        let space = Space { size, left, right };
        if !map.settings.legend {
            return (space, false);
        }
        // It isn't measured: what's in it depends on the rows.
        match space.beside(LEGEND + f32::from(size::S8 * 2.)) {
            Some(space) => (space, false),
            None => (space, true),
        }
    }

    /// Have the rows fit the map, and draw them again for as long as they're
    /// on their way.
    pub(super) fn lay_rows(&mut self, cx: &mut Context<Self>) {
        let (space, _) = self.rows_space(cx);
        let slides = self.state.update(cx, |map, cx| {
            map.draw_rows(space, cx);
            map.slide.is_some()
        });
        let map = self.state.read(cx);
        let drawn = (map.chart.kind, space.size);
        let other = self.drawn.replace(drawn) != Some(drawn);
        self.anew = map.rows.is_some() && (slides || other);
        if !slides || self.sliding {
            return;
        }
        self.sliding = true;
        cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(STEP).await;
            let goes_on = view.update(cx, |view, cx| {
                view.sliding = view.state.read(cx).is_sliding();
                cx.notify();
                view.sliding
            });
            if !goes_on.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    /// The gates on the way to each system with a card, or with room for its
    /// name alone, and to the one picked: orange to hostiles.
    pub(super) fn ways_lit(&self, t: &Tokens, cx: &gpui::App) -> HashMap<(usize, usize), Rgb> {
        let map = self.state.read(cx);
        if map.rows.is_none() {
            return HashMap::new();
        }
        let open = self.popups.iter().map(|p| p.system);
        let to = open.chain(self.left_out.iter().copied()).chain(map.picked);
        let hostile = |s: &usize| {
            let intel = map.intel.get(s);
            intel.is_some_and(|i| !i.clear && !i.only_friends)
        };
        // Those to hostiles last: they count where two share a gate.
        let (danger, quiet): (Vec<usize>, Vec<usize>) = to.partition(hostile);
        let quiet = quiet.into_iter().map(|s| (s, t.text_strong));
        let ways = quiet.chain(danger.into_iter().map(|s| (s, t.act_on)));
        let gates = ways.flat_map(|(s, ink)| map.way(s).into_iter().map(move |g| (g, ink)));
        gates.collect()
    }

    /// How many systems each row leaves out, at its right end.
    pub(super) fn left_out_of_rows(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let map = self.state.read(cx);
        let Some(rows) = map.rows.as_ref() else {
            return Vec::new();
        };
        let dragged = self.drag.as_ref().is_some_and(|d| !d.is_click());
        let chip = |(i, rest): (usize, &Rest)| {
            let ((x, y), _) = area(map, rest);
            let known = |s: &usize| map.intel.get(s).filter(|i| !i.clear);
            let hostiles = |s: &usize| known(s).is_some_and(|i| i.crowd.hostiles > 0);
            let name = |s: &usize| {
                let name = &map.data.systems[*s].name;
                match hostiles(s) {
                    true => format!("{name}: hostiles"),
                    false => name.clone(),
                }
            };
            let names: Vec<String> = rest.systems.iter().map(name).collect();
            // Only if there are more of these than a row has room for.
            let intel = rest.systems.iter().filter_map(|s| map.intel.get(s));
            let intel = intel.filter(|i| !i.clear && !i.only_friends);
            let newest = intel.max_by_key(|i| i.time);
            let edge = newest.map(|i| color(Rgb(age_color(i.age(now())))));
            div()
                .id(("left-out", i))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(size::MAP_REST_WIDE)
                .h(size::MAP_REST_HIGH)
                .flex()
                .items_center()
                .justify_center()
                // The map is dragged under the pointer, whatever comes by.
                .when(!dragged, |d| d.occlude())
                .on_scroll(cx.listener(Self::wheel))
                .bg(color(t.control_fill))
                .border(if edge.is_some() { size::S2 } else { size::LINE })
                .border_color(edge.unwrap_or(color(t.border_control)))
                .text_size(text::DETAIL)
                .text_color(color(t.text))
                .child(format!("+{}", rest.systems.len()))
                .role(Role::Group)
                .aria_label(format!("Left out: {}", names.join(", ")))
                .tip(names.join("\n"))
                .into_any_element()
        };
        rows.rest.iter().enumerate().map(chip).collect()
    }
}
