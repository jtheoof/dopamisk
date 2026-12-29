//! The Mining window when it's low, as with many windows beside it. First
//! the numbers over the tables get lower, then the tables share what's left
//! by what they need, and if that's too little for a few rows of each, all
//! that's under the tabs scrolls as one.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Div, Hsla, IntoElement, Pixels,
    ScrollHandle, SharedString, Window,
};

use super::{others_ink, swatch, MiningWindowView, Room, OTHERS};
use crate::mining::words::Rate;
use crate::panel::kit::{content_size, small_ring, Legend, Tip as _};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// A table keeps so many rows, or all of them.
const ROWS: usize = 3;
/// The numbers get lower where they'd take more than this of the room, and
/// the tables' rows aren't all in sight.
const MOST: f32 = 1. / 3.;

/// What of the window was measured, when it was last drawn.
#[derive(Clone, Copy, Default, PartialEq)]
struct Measured {
    /// Under the tabs, and in there the lines and the prices that are open.
    body: Pixels,
    lines: Pixels,
    prices: Pixels,
}

#[derive(Default)]
pub(super) struct Low {
    pub page: ScrollHandle,
    measured: Rc<Cell<Measured>>,
}

/// How it's laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    /// The numbers are lower.
    pub low: bool,
    /// All scrolls as one: the tables are as high as their rows.
    pub as_one: bool,
}

/// `numbers`: how high they are, and when they're lower. `all`: the tables
/// with all of their rows, `least`: with a few.
fn fit(body: Pixels, numbers: [Pixels; 2], all: Pixels, least: Pixels) -> Fit {
    let low = numbers[0] + all > body && numbers[0] > body * MOST;
    let as_one = numbers[usize::from(low)] + least > body;
    Fit {
        low: low || as_one,
        as_one: as_one && numbers[1] + least > body,
    }
}

/// How high a table of so many rows is, with its header and the line that
/// sets it apart.
pub(super) fn high(rows: usize) -> Pixels {
    size::TABLE_ROW + size::PICTURE_ROW * rows as f32 + size::LINE
}

pub(super) fn least(rows: usize) -> Pixels {
    high(rows.min(ROWS))
}

/// The numbers when they're lower.
fn low(narrow: bool) -> Pixels {
    match narrow {
        true => size::MINING_NUMBERS_LOW * 2.,
        false => size::MINING_NUMBERS_LOW,
    }
}

impl Low {
    /// `under`: the numbers are on two lines. `rows`: of each table, those
    /// beside each other or those under each other.
    pub fn fit(&self, room: Pixels, under: bool, narrow: bool, rows: &[usize], wide: bool) -> Fit {
        let known = self.measured.get();
        // The first time: about.
        let body = match known.body > Pixels::ZERO {
            true => known.body,
            false => room - size::MINING_OVER,
        };
        let sum = |of: fn(usize) -> Pixels| {
            let each = rows.iter().map(|rows| of(*rows));
            match wide {
                true => each.fold(Pixels::ZERO, Pixels::max),
                false => each.fold(Pixels::ZERO, |sum, one| sum + one),
            }
        };
        let full = match under {
            true => size::MINING_NUMBERS_UNDER,
            false => size::MINING_NUMBERS,
        };
        let room = body - known.lines - known.prices;
        fit(room, [full, low(narrow)], sum(high), sum(least))
    }

    /// How far down in the page the tables begin, when all scrolls: under
    /// two more lines that set them apart.
    pub fn tables_at(&self, narrow: bool) -> Pixels {
        let known = self.measured.get();
        known.lines + known.prices + low(narrow) + size::LINE * 2.
    }

    pub fn body(&self, cx: &Context<MiningWindowView>) -> impl IntoElement {
        self.measure(|m, high| m.body = high, cx)
    }

    pub fn lines(&self, cx: &Context<MiningWindowView>) -> impl IntoElement {
        self.measure(|m, high| m.lines = high, cx)
    }

    pub fn prices(&self, cx: &Context<MiningWindowView>) -> impl IntoElement {
        self.measure(|m, high| m.prices = high, cx)
    }

    /// Lies in what it measures.
    fn measure(
        &self,
        set: fn(&mut Measured, Pixels),
        cx: &Context<MiningWindowView>,
    ) -> impl IntoElement {
        let (measured, view) = (self.measured.clone(), cx.weak_entity());
        let measure = move |bounds: gpui::Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            let mut now = measured.get();
            set(&mut now, bounds.size.height);
            if now != measured.replace(now) {
                // It's laid out by that.
                cx.defer(move |cx| {
                    let _ = view.update(cx, |_, cx| cx.notify());
                });
            }
        };
        canvas(measure, |_, _, _, _| {}).absolute().inset_0()
    }
}

/// One of the numbers: what it is, and how much.
struct Number {
    id: &'static str,
    title: SharedString,
    /// Its colour in the ring.
    key: Option<Hsla>,
    large: String,
    /// How much a full site has. Smaller in a very narrow window.
    of: Option<String>,
    /// What there's no room for.
    tip: Vec<String>,
    /// Or that, under the parts of the whole site.
    about: Option<Legend>,
}

impl Number {
    fn draw(self, tight: bool, t: Tokens) -> impl IntoElement {
        let tip = self.tip.into_iter().filter(|line| !line.is_empty());
        let tip: Vec<String> = tip.collect();
        div()
            .id(self.id)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S4)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .children(self.key.map(swatch))
                    .child(div().min_w_0().truncate().child(self.title)),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(size::S4)
                    .text_size(text::BODY)
                    .text_color(color(t.text_strong))
                    .child(match self.of {
                        Some(_) => div().flex_none().child(self.large),
                        None => div().min_w_0().truncate().child(self.large),
                    })
                    .children(self.of.map(|of| {
                        let of = div().min_w_0().truncate().child(of);
                        of.when(tight, |d| d.text_size(text::DETAIL))
                    })),
            )
            .map(|d| match self.about {
                Some(about) => d.legend(about),
                None if tip.is_empty() => d,
                None => d.tip(tip.join("\n")),
            })
    }
}

impl MiningWindowView {
    /// All of the numbers in one line, or two if it's narrow: the rest of
    /// what they say is in their tooltips.
    pub(super) fn low_numbers(
        &self,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let tight = content_size(window).width < size::MINING_TIGHT;
        let shown = &self.shown;
        let none = || "–".to_string();
        let parted = self.is_parted();
        let warns = shown.scan.as_ref().is_some_and(|(_, warns)| *warns);
        let says = shown.scan.as_ref().map(|(says, _)| says.clone());
        let left = Number {
            id: "low-left",
            title: "Ore Left".into(),
            key: parted.then(|| self.left_ink(warns, t)),
            large: match (&shown.head, shown.ended) {
                (Some(head), _) => head.large.clone(),
                (None, true) => none(),
                (None, false) => "Not scanned".into(),
            },
            of: shown.head.as_ref().and_then(|head| head.of.clone()),
            tip: match &shown.head {
                Some(_) => Vec::new(),
                None => vec![self.not_scanned().into()],
            },
            about: shown.head.as_ref().map(|head| {
                let time = head.time.as_ref();
                let time = time.map_or(String::new(), |time| format!("Gone in {time}"));
                let each = head.each.clone().unwrap_or_default();
                self.whole(warns, t, [each, time, says.unwrap_or_default()])
            }),
        };
        let ring = shown.head.as_ref().map(|head| {
            let share = head.left.unwrap_or(0);
            small_ring(self.ring_parts(share, warns, t), t)
                .text_size(text::BADGE)
                .text_color(color(t.text_strong))
                .id("low-ring")
                .legend(self.whole(warns, t, []))
                .child(format!("{share}%"))
        });
        let left = div()
            .flex()
            .flex_1()
            // It has the most to say.
            .when(tight, |d| d.flex_grow(2.))
            .min_w_0()
            .items_center()
            .gap(size::S8)
            .children(ring)
            .child(left.draw(tight, t));
        let mined = shown.mined.as_ref();
        let mined = Number {
            id: "low-mined",
            title: "Mined".into(),
            key: parted.then(|| color(t.mine)),
            large: mined.map_or_else(none, |m| m.large.clone()),
            of: None,
            about: None,
            tip: vec![
                mined.map_or(String::new(), |m| m.small.clone()),
                shown.when.clone().unwrap_or_default(),
            ],
        };
        let others = shown.others.as_ref().filter(|_| parted);
        let others = others.map(|(large, small)| Number {
            id: "low-others",
            title: "By Others".into(),
            key: Some(others_ink(t)),
            large: large.clone(),
            of: None,
            about: None,
            tip: vec![small.clone(), OTHERS.into()],
        });
        let (large, small) = match &shown.rate {
            Some(Rate { m3, isk: Some(isk) }) => (isk.clone(), m3.clone()),
            Some(Rate { m3, isk: None }) => (m3.clone(), String::new()),
            None => (self.no_pace().0, self.no_pace().1.to_string()),
        };
        let pace = Number {
            id: "low-pace",
            title: match shown.ended {
                true => "Average Pace".into(),
                false => "Pace".into(),
            },
            key: None,
            large,
            of: None,
            about: None,
            tip: vec![small, self.how_many()],
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .gap(size::S12)
                .h(size::MINING_NUMBERS_LOW)
                .px(size::S12)
        };
        let (mined, pace) = (mined.draw(tight, t), pace.draw(tight, t));
        let others = others.map(|others| others.draw(tight, t));
        let numbers: Div = match narrow {
            true => div().child(line().child(left).child(pace)).child(
                line()
                    .child(mined)
                    .children(others)
                    .child(self.prices_link(Room::Least, t, cx)),
            ),
            false => line()
                .child(left)
                .child(mined)
                .children(others)
                .child(pace)
                .child(self.prices_link(Room::Tight, t, cx)),
        };
        numbers.flex_none().into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    fn says(body: f32, ores: usize, miners: usize) -> (bool, bool) {
        let all = high(ores) + high(miners);
        let few = least(ores) + least(miners);
        let fit = fit(px(body), [px(240.), px(56.)], all, few);
        (fit.low, fit.as_one)
    }

    #[test]
    fn the_numbers_give_way_first() {
        // All of it is in sight.
        assert_eq!(says(700., 9, 1), (false, false));
        // It isn't: the numbers get lower, but not if that's a small part.
        assert_eq!(says(600., 9, 4), (true, false));
        assert_eq!(says(900., 20, 8), (false, false));
        // Three rows of each still fit.
        assert_eq!(says(300., 9, 8), (true, false));
        assert_eq!(says(297., 9, 8), (true, true));
        // One miner needs less.
        assert_eq!(says(240., 9, 1), (true, false));
        assert_eq!(says(120., 9, 1), (true, true));
    }
}
