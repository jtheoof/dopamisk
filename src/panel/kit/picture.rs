//! A picture from EVE's image server, in a square that's there before it
//! comes: nothing moves when it does.

use std::sync::Arc;

use gpui::{div, img, prelude::*, Div, Hsla, Pixels, RenderImage};
use gpui_component::Icon;

use super::icons;
use crate::panel::theme::{color, size};
use crate::panel::tokens::Tokens;

/// How much of a portrait's room the person takes.
const PERSON: f32 = 0.6;

/// The room for a picture, or for an icon in line with some.
pub fn square(side: Pixels) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(side)
}

/// A picture, or an icon where it goes.
pub fn picture(
    there: Option<Arc<RenderImage>>,
    side: Pixels,
    instead: impl Into<Icon>,
    ink: Hsla,
) -> Div {
    match there {
        Some(picture) => square(side).child(img(picture).size(side)),
        None => square(side).child(Icon::new(instead).size(size::ICON).text_color(ink)),
    }
}

/// A character's portrait, round and in a ring that says how they do, or a
/// person until it comes: 24 px, 20 of them the portrait's.
pub fn ringed_face(there: Option<Arc<RenderImage>>, ring: Hsla, t: Tokens) -> Div {
    let inner = size::ROW_PICTURE - size::FACE_RING * 2.;
    square(size::ROW_PICTURE)
        .rounded_full()
        .border(size::FACE_RING)
        .border_color(ring)
        .bg(color(t.surface_sunken))
        .map(|d| match there {
            Some(there) => d.child(img(there).size(inner).rounded_full()),
            None => d.child(
                Icon::new(icons::PILOT)
                    .size(inner * PERSON)
                    .text_color(color(t.text_secondary)),
            ),
        })
}
