//! Draws the list of what happened lately over the map's side
//! (docs/design.md, Map). What's in it is in `crate::feed`.

use std::rc::Rc;

use gpui::{div, prelude::*, App, Div, ElementId, Role, Stateful, Window};

use crate::eve_data;
use crate::eve_data::universe::Universe;
use crate::feed::entry::{Entry, Said};
use crate::map::intel::NEW;
use crate::panel::kit::{frame, Truncated};
use crate::panel::screens::intel_card::{age, bell, inked, which_alerts, worst, Look, ROW};
use crate::panel::theme::{color, size, text};

/// How far down what was at `y` in the `old` list goes in the `new` one,
/// to scroll as far: what's pointed at or read stays where it is.
pub fn moved(old: &[Rc<Entry>], new: &[Rc<Entry>], y: f32, data: &'static Universe) -> f32 {
    let tops = |entries: &[Rc<Entry>]| -> Vec<f32> {
        let mut top = 0.0;
        let mut add = |(i, entry): (usize, &Rc<Entry>)| {
            // Below the line between it and the one above.
            top += if i > 0 { f32::from(size::LINE) } else { 0.0 };
            let at = top;
            let more = !entry.said(data, eve_data::types()).rest.is_empty();
            let second = if more {
                size::LIST_ROW
            } else {
                gpui::Pixels::ZERO
            };
            top += f32::from(size::POPUP_ROW + second + size::S4);
            at
        };
        entries.iter().enumerate().map(&mut add).collect()
    };
    let (was, is) = (tops(old), tops(new));
    let first = was.partition_point(|&top| top <= y).saturating_sub(1);
    // The next one if that one was told of again, or is gone.
    let stays = (old.iter().zip(&was).skip(first)).find_map(|(entry, top)| {
        let same = |e: &Rc<Entry>| (e.id, e.time) == (entry.id, entry.time);
        Some(is[new.iter().position(same)?] - top)
    });
    stays.unwrap_or(0.0)
}

/// An entry, and whether the keyboard is on it. A press shows its system.
pub fn row(
    entry: &Entry,
    jumps: Option<u32>,
    picked: bool,
    look: &Look,
    press: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, bool) {
    let t = look.t;
    let place = entry.place(look.data);
    let Said { first: said, rest } = entry.said(look.data, eve_data::types());
    let said_ink = if entry.is_clear() { t.positive } else { t.text };
    let (far, far_ink) = match jumps {
        Some(0) => ("Here".into(), t.primary),
        Some(1) => ("1 jump".into(), t.text_secondary),
        Some(n) => (format!("{n} jumps"), t.text_secondary),
        None => (String::new(), t.text_secondary),
    };
    let secs = look.now - entry.time;
    let when = age(secs);
    let when_ink = if secs < NEW {
        t.text_strong
    } else {
        t.text_secondary
    };
    let mut spoken = format!("{place}, {said}, {far}, {when} ago");
    if let Some(which) = which_alerts(&entry.alerts) {
        spoken = format!("{spoken}. {which}");
    }
    // The others are too faint on a row that's picked.
    let ink = |ink| if picked { t.text } else { ink };
    let first = div()
        .flex()
        .items_center()
        .gap(size::S8)
        .h(size::POPUP_ROW)
        .child(
            div()
                .flex_none()
                .w(size::POPUP_AGE)
                .text_right()
                .whitespace_nowrap()
                .map(|d| inked(d, ink(when_ink), t))
                .child(when),
        )
        .child(
            div()
                .flex_none()
                .text_color(color(t.text_strong))
                .child(place),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .map(|d| inked(d, ink(said_ink), t))
                .child(said),
        )
        .children(bell(&entry.alerts, t))
        .child(div().flex_1())
        .child(inked(div().flex_none(), ink(far_ink), t).child(far));
    let pilots: Vec<u64> = entry.pilots().collect();
    let tag = look.tags.then(|| worst(&pilots, look)).flatten();
    let second = (!rest.is_empty()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .h(size::LIST_ROW)
            .pl(size::POPUP_AGE + size::S8)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .map(|d| inked(d, ink(t.text_secondary), t))
                    .child(Truncated::new("rest", rest.join(", "))),
            )
            .children(tag)
    });
    let id = ElementId::from(("entry", entry.id));
    let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
    let focus = focus.read(cx).clone();
    let ring = frame::shows_ring(&focus, window);
    let key = press.clone();
    let row = div()
        .id(id)
        .group(ROW)
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .pl(size::S8)
        // The scrollbar goes there.
        .pr(size::SCROLLBAR)
        .pb(size::S4)
        .text_size(text::DETAIL)
        .cursor_pointer()
        .track_focus(&focus)
        .role(Role::Button)
        .aria_label(spoken)
        .on_key_down(move |ev, window, cx| {
            if frame::is_press(ev) {
                cx.stop_propagation();
                key(window, cx);
            }
        })
        .on_click(move |_, window, cx| press(window, cx))
        .when(picked, |d| d.bg(color(t.selected_item)))
        .when(!picked, |d| d.hover(|s| s.bg(color(t.hover))))
        .active(|s| s.bg(color(t.pressed)))
        .child(first)
        .children(second)
        .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
    (row, ring)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FeedIntel, FeedSettings};
    use crate::feed::{History, Message};
    use crate::intel::range::Range;
    use crate::intel::state::{Found, Sense};

    #[test]
    fn what_is_read_stays_where_it_is() {
        let mut history = History::default();
        let all = FeedSettings {
            intel: FeedIntel::All,
            ..Default::default()
        };
        history.choose(&all, Range::default(), &Rc::default());
        let mut tell = |time, system, found| {
            let sense = Sense {
                systems: vec![system],
                found: vec![found],
                ..Default::default()
            };
            let message = Message {
                time,
                author: "Scout".into(),
                channel: "test.intel".into(),
                text: String::new(),
            };
            history.report(message, system, &sense, time);
            history.settle();
            history.entries().clone()
        };
        let data = eve_data::universe();
        tell(1, 1, Found::Others(2));
        let old = tell(2, 2, Found::Others(2));
        let one = f32::from(size::POPUP_ROW + size::S4 + size::LINE);
        assert_eq!(moved(&old, &old, 5.0, data), 0.0);
        // One more above, with the line between them.
        let new = tell(3, 3, Found::Others(2));
        assert_eq!(moved(&old, &new, 5.0, data), one);
        // The last one goes to the top: nothing is below it to stay.
        let again = tell(4, 1, Found::Others(3));
        assert_eq!(moved(&new, &again, 5.0, data), one);
        assert_eq!(moved(&new, &again, 500.0, data), 0.0);
    }
}
