//! The mark of a feature that works, but not everywhere yet.

use crate::panel::theme::{color, size, text, tokens};
use gpui::prelude::*;
use gpui::{div, App, Window};

/// "Beta", in an outline, after the feature's name. The help next to it
/// says what can't be done yet.
#[derive(IntoElement)]
pub struct Beta;

impl RenderOnce for Beta {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::POPUP_TAG)
            .px(size::S4)
            .border_1()
            .border_color(color(t.border_control))
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child("Beta")
    }
}
