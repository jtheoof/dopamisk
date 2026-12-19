//! What somebody is to me, as EVE puts it before their name.

use super::badge::edge;
use super::icons;
use crate::panel::theme::{color, size};
use crate::panel::tokens::{flags, Rgb, WHITE};
use crate::standings::Flag;
use gpui::prelude::*;
use gpui::{div, Div};
use gpui_component::Icon;

fn fill(flag: Flag) -> Rgb {
    match flag {
        Flag::Mine | Flag::Corporation => flags::CORPORATION,
        Flag::Alliance | Flag::Excellent => flags::ALLIANCE,
        Flag::Good => flags::GOOD,
        Flag::Neutral => flags::NEUTRAL,
        Flag::Bad => flags::BAD,
        Flag::Terrible => flags::TERRIBLE,
    }
}

fn sign(flag: Flag) -> Icon {
    match flag {
        Flag::Mine | Flag::Corporation | Flag::Alliance => icons::flag_star(),
        Flag::Excellent | Flag::Good => icons::flag_plus(),
        Flag::Neutral => icons::flag_equal(),
        Flag::Bad | Flag::Terrible => icons::flag_minus(),
    }
}

/// The flag, or its place: what's beside it doesn't move when it comes.
pub fn flag(flag: Option<Flag>) -> Div {
    let place = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size::ICON);
    place.children(flag.map(|flag| {
        let fill = fill(flag);
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(size::FLAG)
            .border_1()
            .border_color(color(edge(fill)))
            .bg(color(fill))
            .child(sign(flag).size_full().text_color(color(WHITE)))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::tokens::{Tokens, PRESETS};

    #[test]
    fn flags_are_seen_in_every_theme() {
        use Flag::*;
        for flag in [
            Mine,
            Corporation,
            Alliance,
            Excellent,
            Good,
            Neutral,
            Bad,
            Terrible,
        ] {
            let fill = fill(flag);
            assert!(fill.contrast(WHITE) >= 4.5, "{flag:?}");
            for preset in &PRESETS {
                let t = Tokens::tinted(&preset.seeds);
                for on in [t.surface, t.surface_popup, t.map_background] {
                    let seen = edge(fill).contrast(on);
                    assert!(seen >= 2.5, "{flag:?} on {}: {seen:.2}", preset.name);
                }
            }
        }
    }
}
