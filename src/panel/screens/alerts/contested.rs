//! The card of an alert about sovereignty timers: where it is and how far,
//! as for intel, then how the fight stands or when it starts.

use gpui::{div, prelude::*, AnyElement, Div, SharedString};

use crate::alerts::engine::sovereignty::{stands, starts};
use crate::eve_data;
use crate::map::colors::CONTESTED;
use crate::notifications::Notification;
use crate::panel::kit::{meter, Truncated};
use crate::panel::screens::fight;
use crate::panel::screens::intel_card::place;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::sovereignty::timer::{left, TimerEvent, Told};

/// As many are listed.
const LISTED: usize = 3;

/// What's under the title, but for `brief` only its first line. `way`: from
/// whom, drawn.
pub fn lines(
    note: &Notification,
    brief: bool,
    way: Option<(Div, Option<String>)>,
    now: i64,
    t: &Tokens,
) -> Vec<AnyElement> {
    let line = || {
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::POPUP_ROW)
            .pr(size::S12)
            .text_size(text::DETAIL)
            .text_color(color(t.text))
    };
    let Some(Told { event, timers }) = &note.contested else {
        return Vec::new();
    };
    let [timer] = &timers[..] else {
        let systems = &eve_data::universe().systems;
        let each = timers.iter().take(if brief { 1 } else { LISTED });
        let mut rows: Vec<AnyElement> = each
            .map(|timer| {
                let at = stands(*event, timer, now);
                line()
                    .justify_between()
                    .child(place(timer.system, t))
                    .child(at)
                    .into_any_element()
            })
            .collect();
        let hidden = &timers[rows.len()..];
        if !hidden.is_empty() && !brief {
            let names = hidden.iter().map(|t| systems[t.system].name.as_str());
            let names = names.collect::<Vec<_>>().join(", ");
            let more = format!("{} more: {names}", hidden.len());
            rows.push(
                line()
                    .child(Truncated::new("more", more))
                    .into_any_element(),
            );
        }
        return rows;
    };
    let (strip, words) = way.unzip();
    let words = words.flatten().or_else(|| note.place.clone());
    let head = line()
        .child(place(timer.system, t))
        .children(strip.map(|s| s.ml_auto()))
        .children(words.map(|w| {
            let words = div()
                .flex_initial()
                .min_w_0()
                .text_color(color(t.text_strong));
            words.child(Truncated::new("place", w))
        }));
    let mut rows = vec![head.into_any_element()];
    if brief {
        return rows;
    }
    // As it was when it was told: the title is of then.
    let over = *event == TimerEvent::Over;
    if let Some(score) = timer.score_at(note.time).filter(|_| over) {
        let bar = meter(score as f32 / 100., color(Rgb(CONTESTED)), *t);
        let bar = div().flex().pt(size::S4).pr(size::S12).child(bar);
        rows.push(bar.into_any_element());
        let last = line().child(format!("Last seen: defender {score}%"));
        rows.push(last.into_any_element());
    } else if let Some(stands) = fight::stands(timer, note.time, t) {
        rows.push(div().pr(size::S12).child(stands).into_any_element());
    } else if !timer.is_running(note.time) {
        let starts = format!("Starts {}", starts(timer, now));
        let left = format!("in {}", left(timer.start - now));
        let starts = line().justify_between().child(starts);
        // Else it's in the title, as it was then.
        let left = (*event == TimerEvent::New && !timer.is_running(now)).then_some(left);
        rows.push(starts.children(left).into_any_element());
    }
    let does = if over { "defended" } else { "defends" };
    let whose = note.facts.iter().find(|(what, _)| *what == "Defender");
    rows.extend(whose.map(|(_, name)| {
        line()
            .text_color(color(t.text))
            .child(Truncated::new(
                "defender",
                SharedString::from(format!("{name} {does}")),
            ))
            .into_any_element()
    }));
    rows
}
