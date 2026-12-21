//! A picture from EVE's image server, in a square that's there before it
//! comes: nothing moves when it does.

use std::sync::Arc;

use gpui::{div, img, prelude::*, Div, Hsla, Pixels, RenderImage};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use crate::panel::theme::size;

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
pub fn picture(there: Option<Arc<RenderImage>>, side: Pixels, instead: IconName, ink: Hsla) -> Div {
    match there {
        Some(picture) => square(side).child(img(picture).size(side)),
        None => square(side).child(Icon::new(instead).size(size::ICON).text_color(ink)),
    }
}
