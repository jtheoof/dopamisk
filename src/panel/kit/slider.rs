//! Slider (docs/design.md, Slider): a 6 px dark track with a 1 px grey
//! border and no filled part; the handle a 4 × 8 px `primary` tick. No
//! value shown: put a number input next to it when the value matters.
//! Nothing changes under the pointer, as in the client. Arrow keys step
//! it; keyboard focus draws the ring around its row. The value lives in
//! gpui-base's `SliderState`, an entity the screen's view owns: subscribe
//! to its `SliderEvent`s.

use gpui::{
    div, prelude::*, relative, App, Axis, Entity, IntoElement, RenderOnce, SharedString, Window,
};
use gpui_base::slider::SliderState;
use gpui_base::{Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack};

use super::frame::{self, Cut};
use crate::panel::theme::{color, size, tokens};

#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    label: SharedString,
    disabled: bool,
}

impl Slider {
    /// `label` names it for screen readers (the form row's label).
    pub fn new(state: &Entity<SliderState>, label: impl Into<SharedString>) -> Self {
        Slider {
            state: state.clone(),
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window
            .use_keyed_state(("kit-slider", self.state.entity_id()), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        let at = self.state.read(cx).percentage().end;
        let disabled = self.disabled;
        let slider = BaseSlider::new(&self.state)
            .axis(Axis::Horizontal)
            .disabled(disabled)
            .when(!disabled || focus.is_focused(window), |s| {
                s.track_focus(&focus.tab_stop(!disabled))
            })
            .accessibility_label(self.label)
            .flex()
            .flex_1()
            .items_center()
            .w_full()
            .h(size::CHECK_ROW)
            .child(
                // The whole row height takes clicks, not just the 6 px.
                SliderTrack::new(&self.state)
                    .axis(Axis::Horizontal)
                    .disabled(disabled)
                    .flex()
                    .items_center()
                    .w_full()
                    .h(size::SLIDER_HIT)
                    .when(!disabled, |s| s.cursor_pointer())
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(size::SLIDER_TRACK)
                            .child(
                                SliderIndicator::new(&self.state)
                                    .size_full()
                                    .bg(color(t.slider_track))
                                    .border_1()
                                    .border_color(color(t.checkbox_border)),
                            )
                            // Beside the track, not in it: a border is
                            // painted over what's inside, and would cut
                            // the handle in three.
                            .child(
                                SliderThumb::new(&self.state)
                                    .axis(Axis::Horizontal)
                                    .disabled(disabled)
                                    .absolute()
                                    .top(-size::LINE)
                                    .left(relative(at))
                                    .ml(-size::SLIDER_THUMB_W / 2.)
                                    .w(size::SLIDER_THUMB_W)
                                    .h(size::SLIDER_THUMB_H)
                                    .bg(color(if disabled {
                                        t.primary_disabled
                                    } else {
                                        t.primary
                                    }))
                                    .child(div()),
                            ),
                    ),
            );
        div()
            .relative()
            .flex()
            .flex_1()
            .items_center()
            .px(size::S4)
            .when(ring, |d| {
                d.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            })
            .child(slider)
    }
}
