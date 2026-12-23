//! The towers on systems somebody watches (docs/design.md, Map): told by
//! their shape before their colour.

use gpui::{svg, Styled as _, Svg};

use crate::map::watch::Eye;
use crate::panel::theme::color;
use crate::panel::tokens::{Rgb, Tokens};

/// The mark on a system somebody watches: the intel watchers' tower, its
/// eye open with nothing in it, filled while hostiles are there, and the
/// whole tower crossed out when it sees nothing, the slash cut into it.
pub fn eye(eye: Eye) -> (&'static str, &'static [u8]) {
    match eye {
        Eye::Empty => (
            "dopamisk/tower-empty",
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"><path d="M2 4Q8-.6 14 4Q8 8.600 2 4z"/><path d="M6.700 8.200 5.600 14.500M9.300 8.200l1.100 6.300M4 14.500h8"/></svg>"#,
        ),
        Eye::Hostiles => (
            "dopamisk/tower-hostiles",
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"><path d="M1.500 4Q8-1.200 14.500 4Q8 9.200 1.500 4z" fill="black"/><path d="M6.700 8.200 5.600 14.500M9.300 8.200l1.100 6.300M4 14.500h8"/></svg>"#,
        ),
        Eye::Unknown => (
            "dopamisk/tower-unknown",
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"><mask id="m"><rect width="16" height="16" fill="white" stroke="none"/><path d="M3 15 15 3" stroke="black" stroke-width="3.600"/></mask><g mask="url(#m)"><path d="M2 4Q8-.6 14 4Q8 8.600 2 4z"/><path d="M6.700 8.200 5.600 14.500M9.300 8.200l1.100 6.300M4 14.500h8"/></g><path d="M3 15 15 3"/></svg>"#,
        ),
    }
}

/// In the map's ink while nothing is there, as the name it follows: most
/// watched systems are empty, and the one with hostiles has to be the only
/// one in colour. Unknown is grey, as in no hurry.
pub fn eye_ink(eye: Eye, t: &Tokens) -> Rgb {
    match eye {
        Eye::Empty => t.text,
        Eye::Hostiles => Rgb(crate::map::colors::age_color(crate::map::intel::Age::New)),
        Eye::Unknown => t.text_secondary,
    }
}

/// What it stands for, in the legend.
pub fn eye_label(eye: Eye) -> &'static str {
    match eye {
        Eye::Empty => "Watched, no hostiles",
        Eye::Hostiles => "Watched, hostiles there",
        Eye::Unknown => "Watched, unknown now",
    }
}

/// A tower as an element.
pub fn drawn(eye: Eye, t: &Tokens) -> Svg {
    svg()
        .data(self::eye(eye).1)
        .text_color(color(eye_ink(eye, t)))
}
