//! Text input (docs/design.md, Text input): the field frame of the
//! dropdown (hover fills it with `hover`), the placeholder in
//! `text-secondary`, sentence case with a capital first. Number inputs get a
//! small up/down spinner, and Up and Down step them. Focus turns the
//! border to the accent (from the mouse too: it's where typing goes).
//!
//! GPUI Kit's `Input` does the editing, drawn without its own frame. Its
//! text lives in an `InputState` entity the screen's view owns: subscribe
//! to its `InputEvent`s, and write the model's value back with
//! [`set_text`] (never on every edit: it moves the cursor).

use std::rc::Rc;

use gpui::{div, prelude::*, App, Entity, Focusable, IntoElement, RenderOnce, Window};
use gpui_component::input::{Input, InputState};
use gpui_component::{Icon, IconName, Sizable};

use super::frame::{self, Cut};
use crate::panel::theme::{color, kit_size, size, text, tokens};

pub use gpui_component::input::StepAction;

type OnStep = Rc<dyn Fn(StepAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TextInput {
    state: Entity<InputState>,
    disabled: bool,
    on_step: Option<OnStep>,
}

impl TextInput {
    pub fn new(state: &Entity<InputState>) -> Self {
        TextInput {
            state: state.clone(),
            disabled: false,
            on_step: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A number input: a spinner, and Up and Down, call `f` to step the
    /// value (the screen parses, clamps and writes it back).
    pub fn number(mut self, f: impl Fn(StepAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_step = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for TextInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focused =
            window.is_window_active() && self.state.read(cx).focus_handle(cx).is_focused(window);
        let border = if focused {
            t.border_primary
        } else {
            t.border_field
        };
        let disabled = self.disabled;
        let step = self.on_step.filter(|_| !disabled);
        let arrow = |icon: IconName, action: StepAction, f: OnStep| {
            div()
                .id(match action {
                    StepAction::Increment => "increment",
                    StepAction::Decrement => "decrement",
                })
                .flex()
                .items_center()
                .justify_center()
                .w(size::SPINNER_W)
                .h(size::SPINNER_H)
                .cursor_pointer()
                .text_color(color(t.text_secondary))
                .hover(|s| s.text_color(color(t.text_strong)))
                .child(Icon::new(icon).size(size::ICON_SMALL))
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    f(action, w, cx)
                })
        };
        div()
            // The hover fill needs an id (see `frame::backdrop`).
            .id(("text-input", self.state.entity_id()))
            .relative()
            .flex()
            .items_center()
            .h(size::CONTROL)
            .w_full()
            .min_w_0()
            .text_size(text::BODY)
            .text_color(color(if disabled { t.text_disabled } else { t.text }))
            .when(!disabled, |d| d.hover(|s| s))
            .child(frame::backdrop(
                Cut::BottomRight,
                Some(color(t.surface_sunken)),
                (!disabled).then(|| color(t.hover)),
                // Pressing it already shows: it takes focus.
                None,
                color(border),
            ))
            .child(
                // Body-size text, centred in the field: the input as tall
                // as its line, the field centring it.
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        Input::new(&self.state)
                            .appearance(false)
                            .disabled(disabled)
                            .with_size(kit_size())
                            .h_auto()
                            .py_0(),
                    ),
            )
            .when_some(step, |d, f| {
                let keys = f.clone();
                d.capture_key_down(move |ev, w, cx| {
                    let action = match ev.keystroke.key.as_str() {
                        "up" => StepAction::Increment,
                        "down" => StepAction::Decrement,
                        _ => return,
                    };
                    cx.stop_propagation();
                    keys(action, w, cx);
                })
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .mr(size::CUT)
                        .child(arrow(IconName::ChevronUp, StepAction::Increment, f.clone()))
                        .child(arrow(IconName::ChevronDown, StepAction::Decrement, f)),
                )
            })
    }
}

/// Set an input's text if it isn't that already: setting it moves the
/// cursor, so not on every edit.
pub fn set_text(state: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App) {
    if state.read(cx).value() != value {
        let value = value.to_string();
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
}
