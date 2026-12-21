//! Key recorder (docs/design.md, Key binding): a button showing the
//! bound key. Pressing it arms it: it reads "Press a key…" with an
//! accent border, and the next key pressed is recorded. Esc, a
//! second press, a click elsewhere, or focus moving away cancels. The
//! modifier is a separate dropdown ([`modifier_items`]); an optional `×`
//! inside it clears the binding ([`KeyRecorder::on_clear`]).
//!
//! While armed it takes every key before the window's bindings do, so
//! Tab, Enter, Space and the arrows can be recorded instead of moving
//! focus or pressing it again.
//!
//! The codes are the ones the config stores and the daemon reads: Linux
//! evdev keycodes (see `crate::keys`).

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, prelude::*, App, ElementId, Entity, FocusHandle, IntoElement, Keystroke, RenderOnce,
    SharedString, Subscription, Window,
};
use gpui_component::select::SelectItem;
use gpui_component::Icon;

use super::frame::{self, Cut, KeyPress};
use super::{icons, TipAbove as _};
use crate::keys::{self, ModifierChoice, MODIFIER_CHOICES};
use crate::panel::theme::{color, size, text, tokens};

type OnRecord = Rc<dyn Fn(u16, &mut Window, &mut App)>;
type OnClear = Rc<dyn Fn(&mut Window, &mut App)>;

/// The key context of an armed recorder.
pub const RECORDS: &str = "KeyRecorder";

/// What an armed recorder shows: short, to fit beside a modifier
/// dropdown in a 720 px window. Esc is in what it says to a screen
/// reader, and in the screen's help.
const ARMED: &str = "Press a key…";
const ARMED_SPOKEN: &str = "Press a key, Esc cancels";

/// The evdev code of a key gpui reports, or `None` for one the config
/// can't hold (Escape, a lone modifier, a shifted symbol such as `!`).
/// The keystroke's modifiers are ignored: the modifier is picked apart.
pub fn keystroke_code(keystroke: &Keystroke) -> Option<u16> {
    let key = keystroke.key.as_str();
    named_key_to_code(key).or_else(|| {
        // A printable key is one character; a longer name that isn't
        // above ("escape", "shift") has no code.
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(_), None) => keys::char_to_evdev(key),
            _ => None,
        }
    })
}

/// The evdev code of a named key, as gpui names it on Linux (lowercase:
/// "f1", "tab", "pageup", "left"...).
fn named_key_to_code(name: &str) -> Option<u16> {
    Some(match name {
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        "f13" => 183,
        "f14" => 184,
        "f15" => 185,
        "f16" => 186,
        "f17" => 187,
        "f18" => 188,
        "f19" => 189,
        "f20" => 190,
        "f21" => 191,
        "f22" => 192,
        "f23" => 193,
        "f24" => 194,
        "tab" => 15,
        "space" => 57,
        "enter" => 28,
        "backspace" => 14,
        "insert" => 110,
        "delete" => 111,
        "home" => 102,
        "end" => 107,
        "pageup" => 104,
        "pagedown" => 109,
        "up" => 103,
        "down" => 108,
        "left" => 105,
        "right" => 106,
        _ => return None,
    })
}

impl SelectItem for ModifierChoice {
    type Value = Option<u16>;

    fn title(&self) -> SharedString {
        self.label.into()
    }

    fn value(&self) -> &Option<u16> {
        &self.code
    }
}

/// The modifier dropdown's items ("None", "Shift", "Ctrl", "Alt",
/// "Super"), for a [`super::Choices`]`<ModifierChoice>`: its value is the
/// code the config stores, `None` for no modifier.
pub fn modifier_items() -> Vec<ModifierChoice> {
    MODIFIER_CHOICES.to_vec()
}

/// A recorder's own state: its focus, whether it's armed, and while it
/// is, the key interceptor and the focus-out watch.
struct Recording {
    focus: FocusHandle,
    armed: bool,
    _watch: Vec<Subscription>,
}

#[derive(IntoElement)]
pub struct KeyRecorder {
    id: ElementId,
    code: Option<u16>,
    empty_label: SharedString,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    cut: Cut,
    on_record: Option<OnRecord>,
    on_clear: Option<OnClear>,
}

impl KeyRecorder {
    /// A recorder showing `code`, the key bound now.
    pub fn new(id: impl Into<ElementId>, code: Option<u16>) -> Self {
        KeyRecorder {
            id: id.into(),
            code,
            empty_label: "None".into(),
            disabled: false,
            accessibility_label: None,
            cut: Cut::BottomRight,
            on_record: None,
            on_clear: None,
        }
    }

    /// Shown when no key is bound ("None" by default).
    pub fn empty_label(mut self, label: impl Into<SharedString>) -> Self {
        self.empty_label = label.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// What a screen reader says before the key ("Forward Key").
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Which bottom corners are cut, when it sits in a row of buttons
    /// (bottom-right alone).
    pub fn cut(mut self, cut: Cut) -> Self {
        self.cut = cut;
        self
    }

    /// Show a `×` inside it while a key is bound, clearing the binding
    /// (spoken "Clear <accessibility label>"). Leave it out where a key
    /// is required.
    pub fn on_clear(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear = Some(Rc::new(f));
        self
    }

    /// Called with the key's code when one is recorded (never on cancel).
    pub fn on_record(mut self, f: impl Fn(u16, &mut Window, &mut App) + 'static) -> Self {
        self.on_record = Some(Rc::new(f));
        self
    }
}

/// Stop recording. Deferred: it may run from inside the interceptor it
/// drops.
fn disarm(state: &Entity<Recording>, window: &mut Window, cx: &mut App) {
    let state = state.clone();
    window.defer(cx, move |_, cx| {
        state.update(cx, |s, cx| {
            s.armed = false;
            s._watch.clear();
            cx.notify();
        });
    });
}

fn arm(state: &Entity<Recording>, on_record: Option<OnRecord>, window: &mut Window, cx: &mut App) {
    let focus = state.read(cx).focus.clone();
    window.focus(&focus, cx);
    let keys_state = state.clone();
    let intercept = cx.intercept_keystrokes(move |ev, window, cx| {
        let s = keys_state.read(cx);
        if !s.armed || !s.focus.is_focused(window) {
            return;
        }
        // Every key goes to the recorder while it's armed: Tab doesn't
        // move focus, Enter doesn't press it again.
        cx.stop_propagation();
        if ev.keystroke.key == "escape" {
            disarm(&keys_state, window, cx);
            return;
        }
        // A key the config can't hold leaves it armed.
        if let Some(code) = keystroke_code(&ev.keystroke) {
            disarm(&keys_state, window, cx);
            if let Some(f) = &on_record {
                f(code, window, cx);
            }
        }
    });
    let blur_state = state.clone();
    let blur = window.on_focus_out(&focus, cx, move |_, window, cx| {
        disarm(&blur_state, window, cx);
    });
    state.update(cx, |s, cx| {
        s.armed = true;
        s._watch = vec![intercept, blur];
        cx.notify();
    });
}

impl RenderOnce for KeyRecorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| Recording {
            focus: cx.focus_handle(),
            armed: false,
            _watch: Vec::new(),
        });
        let clear_id = ElementId::NamedChild(Arc::new(self.id.clone()), "clear".into());
        let frame_id = ElementId::NamedChild(Arc::new(self.id.clone()), "frame".into());
        let clear_focus = window
            .use_keyed_state(clear_id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let (focus, armed) = {
            let s = state.read(cx);
            (s.focus.clone(), s.armed && !self.disabled)
        };
        let disabled = self.disabled;
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let ring = !disabled && !armed && frame::shows_ring(&focus, window);
        let clear_keys = KeyPress::new(&clear_id, &clear_focus, window, cx);
        let clear_ring = !disabled && frame::shows_ring(&clear_focus, window);
        let (inside, hover, border, label_color) = match (disabled, armed) {
            (true, _) => (None, None, t.text_disabled, t.text_disabled),
            (false, true) => (
                Some(t.control_fill),
                Some(t.control_fill),
                t.border_primary,
                // `text`, not `text-secondary`: on `control-fill` that's
                // under 4.5:1 in Nord.
                t.text,
            ),
            (false, false) => (
                Some(t.control_fill),
                Some(t.hover),
                t.border_control,
                t.text,
            ),
        };
        let shown: SharedString = match (armed, self.code) {
            (true, _) => ARMED.into(),
            (false, Some(code)) => keys::code_to_label(code).into(),
            (false, None) => self.empty_label.clone(),
        };
        let said: SharedString = if armed {
            ARMED_SPOKEN.into()
        } else {
            shown.clone()
        };
        let spoken: SharedString = match &self.accessibility_label {
            Some(name) => format!("{name}: {said}").into(),
            None => said,
        };
        let clear_spoken: SharedString = match &self.accessibility_label {
            Some(name) => format!("Clear {name}").into(),
            None => "Clear".into(),
        };
        let on_clear = self
            .on_clear
            .filter(|_| !disabled && !armed && self.code.is_some());
        let cut = self.cut;
        let on_record = self.on_record;
        let outside = state.clone();
        let clear_to = focus.clone();
        let recorder = gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .disabled(disabled)
            .accessibility_label(spoken)
            .relative()
            .flex()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            // Less than a button's: "Press a key…" fits a narrow one.
            .px(size::S8)
            .min_w_0()
            .overflow_hidden()
            .text_color(color(label_color))
            .when(!disabled, |b| keys.listen(b.cursor_pointer()))
            // Truncated rather than drawn past the frame in a narrow
            // window.
            .child(div().min_w_0().truncate().child(shown))
            .when(!disabled, |b| {
                b.on_click(move |_, window, cx| {
                    if state.read(cx).armed {
                        disarm(&state, window, cx);
                    } else {
                        arm(&state, on_record.clone(), window, cx);
                    }
                })
            });
        div()
            // The hover fill needs an id (see `frame::backdrop`).
            .id(frame_id)
            .relative()
            .flex()
            // Shrinks with the window, down to a number field's width.
            .flex_shrink(1.)
            .items_center()
            .h(size::CONTROL)
            .min_w(size::NUMBER_FIELD)
            .text_size(text::BODY)
            .whitespace_nowrap()
            .when(!disabled, |d| d.hover(|s| s))
            // A click anywhere else cancels, even where nothing takes
            // focus (blank space keeps it here, and the next key would
            // be recorded).
            .when(armed, |d| {
                d.key_context(RECORDS)
                    .on_mouse_down_out(move |_, window, cx| disarm(&outside, window, cx))
            })
            .child(
                frame::backdrop(
                    cut,
                    inside.map(color),
                    hover.map(color),
                    (!disabled).then(|| color(t.pressed)),
                    color(border),
                )
                .held(keys.down),
            )
            .when(ring, |d| {
                d.child(frame::focus_ring(cut, color(t.border_primary)))
            })
            .child(recorder)
            .when_some(on_clear, |d, f| {
                d.child(
                    gpui_base::Button::new(clear_id)
                        .track_focus(&clear_focus)
                        .accessibility_label(clear_spoken)
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        // Inside the frame's border.
                        .w(size::CONTROL)
                        .h(size::CONTROL - size::LINE * 2.)
                        .mr(size::CUT)
                        // A press on it isn't one on the recorder.
                        .block_mouse_except_scroll()
                        .cursor_pointer()
                        .text_color(color(t.text_secondary))
                        // As a search field's: no fill, a step back
                        // while held down.
                        .hover(|s| s.text_color(color(t.text_strong)))
                        .active(|s| s.text_color(color(t.text)))
                        .tip_above("Clear")
                        .map(|b| clear_keys.listen(b))
                        .when(clear_keys.down, |b| b.text_color(color(t.text)))
                        .child(Icon::new(icons::REMOVE).size(size::ICON))
                        .when(clear_ring, |b| {
                            b.child(frame::inner_focus_ring(color(t.border_primary)))
                        })
                        .on_click(move |_, window, cx| {
                            // The × goes away with the key: keep focus on
                            // the recorder rather than losing it.
                            window.focus(&clear_to, cx);
                            f(window, cx);
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str) -> Keystroke {
        Keystroke {
            key: k.into(),
            key_char: None,
            modifiers: Default::default(),
        }
    }

    /// Every named key round-trips to its label.
    #[test]
    fn named_keys_map_to_labelled_codes() {
        let cases = [
            ("f1", "F1"),
            ("f12", "F12"),
            ("f13", "F13"),
            ("f24", "F24"),
            ("tab", "Tab"),
            ("space", "Space"),
            ("enter", "Enter"),
            ("backspace", "Backspace"),
            ("insert", "Insert"),
            ("delete", "Delete"),
            ("home", "Home"),
            ("end", "End"),
            ("pageup", "PageUp"),
            ("pagedown", "PageDown"),
            ("up", "Up"),
            ("down", "Down"),
            ("left", "Left"),
            ("right", "Right"),
        ];
        for (name, label) in cases {
            let code = keystroke_code(&key(name)).unwrap_or_else(|| panic!("{name} unmapped"));
            assert_eq!(keys::code_to_label(code), label, "{name}");
        }
    }

    /// Printable keys get their QWERTY-position codes.
    #[test]
    fn printable_keys_map_to_codes() {
        for c in "abcdefghijklmnopqrstuvwxyz0123456789`-=[]\\;',./".chars() {
            let s = c.to_string();
            assert_eq!(keystroke_code(&key(&s)), keys::char_to_evdev(&s), "{s}");
            assert!(keystroke_code(&key(&s)).is_some(), "{s} unmapped");
        }
        assert_eq!(keystroke_code(&key("a")), Some(30));
        assert_eq!(keystroke_code(&key("1")), Some(2));
    }

    /// Names that start with a letter don't fall through to that letter.
    #[test]
    fn unknown_keys_have_no_code() {
        for name in [
            "escape", "shift", "control", "alt", "platform", "fn", "!", "",
        ] {
            assert_eq!(keystroke_code(&key(name)), None, "{name:?}");
        }
    }

    /// The modifier is picked apart: Shift+Tab records Tab.
    #[test]
    fn modifiers_are_ignored() {
        let mut k = key("tab");
        k.modifiers.shift = true;
        assert_eq!(keystroke_code(&k), Some(15));
    }
}
