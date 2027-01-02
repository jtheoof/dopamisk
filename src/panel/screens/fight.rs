//! How a fight over a Sovereignty Hub stands, for the map's card and that of
//! an alert: the defender's share as a bar, and what each side still needs.

use gpui::{div, prelude::*, Div};

use crate::map::colors::CONTESTED;
use crate::panel::kit::{column, meter};
use crate::panel::screens::intel_card::inked;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::sovereignty::timer::{nodes, Timer};

/// How high it is.
pub fn high() -> f32 {
    f32::from(size::S4 * 2. + size::METER + size::S2 * 2. + size::MAP_FACT * 2.)
}

/// None if it hasn't started, or EVE doesn't say.
pub fn stands(timer: &Timer, now: i64, t: &Tokens) -> Option<Div> {
    let (score, needs) = timer.score_at(now).zip(timer.needs(now))?;
    let sides = |left: String, right: String| {
        div()
            .flex()
            .justify_between()
            .gap(size::S8)
            .h(size::MAP_FACT)
            .items_center()
            .text_size(text::DETAIL)
            .child(left)
            .child(right)
    };
    let bar = meter(score as f32 / 100., color(Rgb(CONTESTED)), *t);
    let stand = column(size::S2)
        .py(size::S4)
        .text_color(color(t.text))
        .child(div().flex().child(bar))
        .child(sides(
            format!("Defender {score}%"),
            format!("Attackers {}%", 100 - score),
        ))
        .child(inked(
            sides(
                format!("needs {}", nodes(needs.defender)),
                format!("need {}", nodes(needs.attackers)),
            ),
            t.text_secondary,
            t,
        ));
    Some(stand)
}

/// The same in words, for a screen reader.
pub fn say(timer: &Timer, now: i64) -> Option<String> {
    let (score, needs) = timer.score_at(now).zip(timer.needs(now))?;
    Some(format!(
        "Defender {score}%, needs {}. Attackers {}%, need {}",
        nodes(needs.defender),
        100 - score,
        nodes(needs.attackers)
    ))
}
