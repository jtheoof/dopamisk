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
use std::time::Duration;

use gpui::{
    div, prelude::*, App, Entity, Focusable, IntoElement, MouseButton, RenderOnce, Role,
    SharedString, Task, Window,
};
use gpui_component::input::{AnyInputState, Input, InputEvent, InputState};
use gpui_component::{Icon, IconName, Sizable, WindowExt as _};

use super::frame::{self, Cut};
use super::Tip as _;
use crate::panel::theme::{color, kit_size, size, text, tokens};

pub use gpui_component::input::StepAction;

/// A spinner arrow held down steps again after this long, then at this
/// pace, about as a held key does.
const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(40);

/// The group of a field's frame, for its placeholder.
const GROUP: &str = "text-input";

type OnStep = Rc<dyn Fn(StepAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TextInput {
    state: Entity<InputState>,
    placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    disabled: bool,
    on_step: Option<OnStep>,
    search: bool,
}

impl TextInput {
    pub fn new(state: &Entity<InputState>) -> Self {
        TextInput {
            state: state.clone(),
            placeholder: None,
            accessibility_label: None,
            disabled: false,
            on_step: None,
            search: false,
        }
    }

    /// Shown while the field is empty: sentence case, capital first. Set
    /// it here, not on the `InputState`: GPUI Kit would draw it in one
    /// colour, too faint on `hover`.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// What a screen reader calls it, when the placeholder doesn't say.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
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

    /// A search field: a magnifier, and a `×` that empties it, as Esc
    /// does.
    pub fn search(mut self) -> Self {
        self.search = true;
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
        let name = self.accessibility_label.or(self.placeholder.clone());
        let placeholder = self
            .placeholder
            .filter(|_| self.state.read(cx).value().is_empty());
        // The repeated steps of the arrow held down, until it's released.
        let held =
            window.use_keyed_state(("text-input-held", self.state.entity_id()), cx, |_, _| {
                None::<Task<()>>
            });
        let arrow = |icon: IconName, action: StepAction, f: OnStep| {
            let (press, release, release_out) = (held.clone(), held.clone(), held.clone());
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
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    f(action, w, cx);
                    let repeat = repeat(action, f.clone(), w, cx);
                    press.update(cx, |held, _| *held = Some(repeat));
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    release.update(cx, |held, _| *held = None)
                })
                .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                    release_out.update(cx, |held, _| *held = None)
                })
        };
        div()
            // The hover fill needs an id (see `frame::backdrop`).
            .id(("text-input", self.state.entity_id()))
            .group(GROUP)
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
            .when(self.search, |d| {
                d.child(
                    Icon::new(IconName::Search)
                        .size(size::ICON)
                        .ml(size::S8)
                        .text_color(color(t.text_secondary)),
                )
            })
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
                    .when_some(placeholder, |d, p| {
                        d.child(
                            div()
                                // For the hover colour, as the frame's fill.
                                .id("placeholder")
                                .absolute()
                                .left_0()
                                .right_0()
                                .px(size::S8)
                                .truncate()
                                .text_color(color(if disabled {
                                    t.text_disabled
                                } else {
                                    t.text_secondary
                                }))
                                .when(!disabled, |d| {
                                    d.group_hover(GROUP, |s| s.text_color(color(t.text)))
                                })
                                .child(p),
                        )
                    })
                    .child(
                        Input::new(&self.state)
                            .when_some(name, |i, n| i.aria_label(n))
                            .appearance(false)
                            .disabled(disabled)
                            .with_size(kit_size())
                            .h_auto()
                            .py_0(),
                    ),
            )
            .when(
                self.search && !self.state.read(cx).value().is_empty(),
                |d| {
                    let (click, key) = (self.state.clone(), self.state.clone());
                    d.capture_key_down(move |ev, w, cx| {
                        if ev.keystroke.key == "escape" {
                            cx.stop_propagation();
                            clear(&key, w, cx);
                        }
                    })
                    .child(
                        div()
                            .id("clear")
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(size::CONTROL)
                            .h_full()
                            .cursor_pointer()
                            .text_color(color(t.text_secondary))
                            // As EVE's: no fill, the field's frame stays
                            // whole. Held down, a step back.
                            .hover(|s| s.text_color(color(t.text_strong)))
                            .active(|s| s.text_color(color(t.text)))
                            .role(Role::Button)
                            .aria_label("Clear Search")
                            .tip("Clear")
                            .child(Icon::new(IconName::Close).size(size::ICON))
                            .on_click(move |_, w, cx| clear(&click, w, cx)),
                    )
                },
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

/// Step again and again while an arrow is held: until the task is
/// dropped, or the window loses focus (the release may go elsewhere).
fn repeat(action: StepAction, f: OnStep, window: &mut Window, cx: &mut App) -> Task<()> {
    window.spawn(cx, async move |cx| {
        cx.background_executor().timer(REPEAT_DELAY).await;
        while let Ok(true) = cx.update(|window, cx| {
            let active = window.is_window_active();
            if active {
                f(action, window, cx);
            }
            active
        }) {
            cx.background_executor().timer(REPEAT_EVERY).await;
        }
    })
}

/// Take what's being typed in a field as if it had lost focus, now: a
/// field tells the screen on blur, too late when the window closes.
/// Screens have it once the current update is over (`cx.defer`).
pub fn commit_typing(window: &mut Window, cx: &mut App) {
    match window.focused_input(cx) {
        Some(AnyInputState::Input(input)) => input.update(cx, |_, cx| cx.emit(InputEvent::Blur)),
        Some(AnyInputState::Textarea(text)) => text.update(cx, |_, cx| cx.emit(InputEvent::Blur)),
        _ => return,
    }
    window.blur(cx);
}

/// Empty a search field, as if it had been typed: GPUI Kit tells nobody of a
/// text that's set, and the list would stay as it was searched.
fn clear(state: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    set_text(state, "", window, cx);
    state.update(cx, |_, cx| cx.emit(InputEvent::Change));
}

/// Set an input's text if it isn't that already: setting it moves the
/// cursor, so not on every edit.
pub fn set_text(state: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App) {
    if state.read(cx).value() != value {
        let value = value.to_string();
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
}
