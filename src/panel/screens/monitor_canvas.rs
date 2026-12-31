//! What the canvases that draw monitors to scale share: the scale, the lines
//! that what's dragged snaps to, and the words beside it.

use gpui::{div, point, prelude::*, px, Div, Pixels, Point, SharedString};

use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::preview_layout::{Guides, Monitor, Rect, Spot};

/// Edges this near on the screen snap, in its pixels.
pub const SNAP: f32 = 8.0;
/// How far the pointer goes before a press is a drag.
pub const SLACK: f32 = 4.0;

/// How the desktop is drawn on the canvas.
#[derive(Clone, Copy)]
pub struct Scale {
    pub area: Rect,
    pub by: f32,
    /// Where the area begins, in the canvas.
    pub at: Point<Pixels>,
}

impl Scale {
    pub fn new(area: Rect, room: gpui::Size<Pixels>) -> Option<Self> {
        let (w, h) = (f32::from(room.width), f32::from(room.height));
        // Some room around it, for the edges behind a stack.
        let around = f32::from(size::S8) * 2.;
        let by = |room: f32, long: i32| (room - around) / long.max(1) as f32;
        let by = by(w, area.w).min(by(h, area.h));
        let left = |room: f32, long: i32| px((room - long as f32 * by) / 2.);
        (by > 0.).then(|| Scale {
            area,
            by,
            at: point(left(w, area.w), left(h, area.h)),
        })
    }

    pub fn long(&self, n: i32) -> Pixels {
        px(n as f32 * self.by)
    }

    pub fn x(&self, x: i32) -> Pixels {
        self.at.x + self.long(x - self.area.x)
    }

    pub fn y(&self, y: i32) -> Pixels {
        self.at.y + self.long(y - self.area.y)
    }

    /// Where a point of the canvas is on the desktop.
    pub fn back(&self, at: Point<Pixels>) -> Spot {
        let on = |n: Pixels| (f32::from(n) / self.by).round() as i32;
        (
            self.area.x + on(at.x - self.at.x),
            self.area.y + on(at.y - self.at.y),
        )
    }

    /// The middle of `r`, on the canvas.
    pub fn put_at(&self, r: Rect) -> Point<Pixels> {
        point(self.x(r.x + r.w / 2), self.y(r.y + r.h / 2))
    }

    pub fn put(&self, r: Rect) -> Div {
        div()
            .absolute()
            .left(self.x(r.x))
            .top(self.y(r.y))
            .w(self.long(r.w))
            .h(self.long(r.h))
    }
}

/// How high a canvas `width` wide is to show `area`, with some room around it.
pub fn height_for(area: Rect, width: Pixels) -> Pixels {
    let around = size::S8 * 2.;
    let by = area.h as f32 / area.w.max(1) as f32;
    ((width - around) * by + around).clamp(size::LAYOUT_MIN_H, size::LAYOUT_MAX_H)
}

/// The lines what's held snapped to, over those through the middle of `on`.
pub fn snap_lines(guides: Guides, on: Option<Rect>, scale: Scale, t: &Tokens) -> Vec<Div> {
    let line = || div().absolute().bg(color(t.primary));
    let down = (guides.x).map(|x| line().left(scale.x(x)).top_0().bottom_0().w(size::LINE));
    let across = (guides.y).map(|y| line().top(scale.y(y)).left_0().right_0().h(size::LINE));
    let middle = on.into_iter().flat_map(|on| {
        let line = || div().absolute().bg(color(t.border_control));
        let (x, y) = (on.x + on.w / 2, on.y + on.h / 2);
        [
            line()
                .left(scale.x(x))
                .top(scale.y(on.y))
                .w(size::LINE)
                .h(scale.long(on.h)),
            line()
                .left(scale.x(on.x))
                .top(scale.y(y))
                .w(scale.long(on.w))
                .h(size::LINE),
        ]
    });
    middle.chain(down).chain(across).collect()
}

/// Where what's held is, in words, to put beside it.
pub fn says_where(says: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .absolute()
        .px(size::S8)
        .py(size::S2)
        .bg(color(t.surface_tooltip))
        .border(size::LINE)
        .border_color(color(t.border_field))
        .text_size(text::DETAIL)
        .text_color(color(t.text))
        .whitespace_nowrap()
        .child(says.into())
}

/// "DP-1, 3840 × 2160".
pub fn says_monitor(m: &Monitor) -> String {
    match m.name.is_empty() {
        true => says_size(m),
        false => format!("{}, {}", m.name, says_size(m)),
    }
}

pub fn says_size(m: &Monitor) -> String {
    format!("{} × {}", m.rect.w, m.rect.h)
}

/// Whether the pointer went far enough to drag.
pub fn is_drag(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let by = to - from;
    f32::from(by.x).hypot(f32::from(by.y)) >= SLACK
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Rect = Rect {
        x: 0,
        y: 0,
        w: 3840,
        h: 2160,
    };

    #[test]
    fn a_point_goes_there_and_back() {
        let scale = Scale::new(ALL, gpui::size(px(800.), px(440.))).unwrap();
        let there = point(scale.x(1920), scale.y(540));
        assert_eq!(scale.back(there), (1920, 540));
    }
}
