//! A text of several lines (docs/design.md, Text input): the text input's
//! frame, as high as the lines there's room for; more of them scroll. As
//! there, the screen's view owns the text, and has it on blur.

use gpui::{
    div, prelude::*, App, Entity, Focusable, IntoElement, RenderOnce, SharedString, Window,
};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::Sizable;

use super::frame::{self, Cut};
use crate::panel::theme::{color, kit_size, size, text, tokens};

#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    label: SharedString,
    lines: usize,
}

impl TextArea {
    /// `label` is what a screen reader calls it.
    pub fn new(
        state: &Entity<TextareaState>,
        label: impl Into<SharedString>,
        lines: usize,
    ) -> Self {
        TextArea {
            state: state.clone(),
            label: label.into(),
            lines,
        }
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let is_focused =
            window.is_window_active() && self.state.read(cx).focus_handle(cx).is_focused(window);
        let border = match is_focused {
            true => t.border_primary,
            false => t.border_field,
        };
        let high = size::TEXT_LINE * self.lines as f32;
        div()
            .id(("text-area", self.state.entity_id()))
            .relative()
            .w_full()
            .min_w_0()
            .py(size::S4)
            .text_size(text::BODY)
            .text_color(color(t.text))
            .hover(|s| s)
            .child(frame::backdrop(
                Cut::BottomRight,
                Some(color(t.surface_sunken)),
                Some(color(t.hover)),
                None,
                color(border),
            ))
            .child(
                div().relative().child(
                    Textarea::new(&self.state)
                        .aria_label(self.label)
                        .appearance(false)
                        .with_size(kit_size())
                        .h(high),
                ),
            )
    }
}
