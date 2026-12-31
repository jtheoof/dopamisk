//! The Shortcuts screen: cycling through the EVE clients with the keyboard
//! and the mouse, and the keys that toggle the previews and the In-Game
//! Threat alerts.
//!
//! Every value is a key code the daemon reads from config.toml (Linux
//! evdev codes), with an optional modifier held with it. Nothing goes
//! through `LiveSettings`: the daemon picks the bindings up from the file.

use gpui::{
    div, prelude::*, Context, Entity, IntoElement, Render, SharedString, Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::alerts::shortcut::THREATS;
use crate::config::Config;
use crate::keys::ModifierChoice;
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, columns, icons, modifier_items, Checkbox, Choices, Dropdown, FormRow, KeyRecorder,
    Link, Note, Section, Tone,
};
use crate::panel::theme::{color, size, text, tokens};

/// One of the bindings the screen edits: a key and its modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    Forward,
    Backward,
    TogglePreviews,
    ToggleThreats,
}

impl Binding {
    const ALL: [Binding; 4] = [
        Binding::Forward,
        Binding::Backward,
        Binding::TogglePreviews,
        Binding::ToggleThreats,
    ];

    /// The row's label, in Title Case.
    fn label(self) -> &'static str {
        match self {
            Binding::Forward => "Forward",
            Binding::Backward => "Backward",
            Binding::TogglePreviews => "Show or Hide Previews",
            Binding::ToggleThreats => "Threat Alerts On or Off",
        }
    }

    /// A stable name for the row's element ids.
    fn id(self) -> &'static str {
        match self {
            Binding::Forward => "forward",
            Binding::Backward => "backward",
            Binding::TogglePreviews => "toggle-previews",
            Binding::ToggleThreats => "toggle-threats",
        }
    }

    /// The bound key. The cycle keys are always bound; the toggles may
    /// not be.
    fn key(self, c: &Config) -> Option<u16> {
        match self {
            Binding::Forward => Some(c.forward_key),
            Binding::Backward => Some(c.backward_key),
            Binding::TogglePreviews => c.toggle_previews_key,
            Binding::ToggleThreats => c.toggle_threats_key,
        }
    }

    fn modifier(self, c: &Config) -> Option<u16> {
        match self {
            Binding::Forward => c.forward_modifier,
            Binding::Backward => c.backward_modifier,
            Binding::TogglePreviews => c.toggle_previews_modifier,
            Binding::ToggleThreats => c.toggle_threats_modifier,
        }
    }

    fn set_key(self, c: &mut Config, code: u16) {
        match self {
            Binding::Forward => c.forward_key = code,
            Binding::Backward => c.backward_key = code,
            Binding::TogglePreviews => c.toggle_previews_key = Some(code),
            Binding::ToggleThreats => c.toggle_threats_key = Some(code),
        }
    }

    fn set_modifier(self, c: &mut Config, modifier: Option<u16>) {
        match self {
            Binding::Forward => c.forward_modifier = modifier,
            Binding::Backward => c.backward_modifier = modifier,
            Binding::TogglePreviews => c.toggle_previews_modifier = modifier,
            Binding::ToggleThreats => c.toggle_threats_modifier = modifier,
        }
    }

    /// Whether the row is disabled: the cycle keys do nothing while
    /// keyboard cycling is off. The toggles work either way.
    fn disabled(self, c: &Config) -> bool {
        matches!(self, Binding::Forward | Binding::Backward) && !c.enable_keyboard_buttons
    }

    /// Whether the binding can be left unbound (cleared with the recorder's ×).
    fn clearable(self) -> bool {
        matches!(self, Binding::TogglePreviews | Binding::ToggleThreats)
    }

    /// Unbind the key and its modifier.
    /// The cycle keys can't be unbound: nothing happens to them.
    fn clear(self, c: &mut Config) {
        match self {
            Binding::Forward | Binding::Backward => {}
            Binding::TogglePreviews => {
                c.toggle_previews_key = None;
                c.toggle_previews_modifier = None;
            }
            Binding::ToggleThreats => {
                c.toggle_threats_key = None;
                c.toggle_threats_modifier = None;
            }
        }
    }
}

pub struct Shortcuts {
    shared: Shared,
}

impl Shortcuts {
    fn set_keyboard(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| c.enable_keyboard_buttons = on);
    }

    fn set_focus_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.hotkeys_eve_focus_only = on);
    }

    fn set_mouse(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.enable_mouse_buttons = on);
    }

    /// The key recorded for `binding`.
    fn record(&mut self, binding: Binding, code: u16, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| binding.set_key(c, code));
    }

    fn set_modifier(&mut self, binding: Binding, modifier: Option<u16>, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| binding.set_modifier(c, modifier));
    }

    fn clear(&mut self, binding: Binding, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| binding.clear(c));
    }
}

impl Screen for Shortcuts {
    const TITLE: &'static str = "Shortcuts";
    const ICON: IconName = icons::SHORTCUTS;
    type View = ShortcutsView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Shortcuts {
            shared: shared.clone(),
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ShortcutsView>,
    ) -> ShortcutsView {
        let mut subs = vec![cx.observe_in(&shared.store, window, |this, _, window, cx| {
            this.show(window, cx)
        })];
        let modifiers = Binding::ALL.map(|binding| {
            let (choices, sub) =
                Choices::new(window, cx, move |this: &mut ShortcutsView, m, _, cx| {
                    this.state
                        .update(cx, |s, cx| s.set_modifier(binding, m, cx))
                });
            subs.push(sub);
            choices
        });
        let mut view = ShortcutsView {
            state,
            shared: shared.clone(),
            modifiers,
            _subs: subs,
        };
        view.show(window, cx);
        view
    }
}

pub struct ShortcutsView {
    state: Entity<Shortcuts>,
    shared: Shared,
    /// The modifier dropdowns, in the order of `Binding::ALL`.
    modifiers: [Choices<ModifierChoice>; 4],
    _subs: Vec<Subscription>,
}

impl ShortcutsView {
    /// Bring the dropdowns in line with the config.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.shared.config(cx).clone();
        for (binding, choices) in Binding::ALL.iter().zip(self.modifiers.iter_mut()) {
            choices.set(
                modifier_items(),
                Some(&binding.modifier(&config)),
                window,
                cx,
            );
        }
    }

    /// A binding's row: the modifier and the key, read as "Shift + Tab".
    /// The toggles, which can be left unbound, get the recorder's `×`.
    /// The cycle keys are disabled while keyboard cycling is off: they
    /// do nothing then (the toggles work either way).
    fn binding_row(&self, binding: Binding, config: &Config) -> FormRow {
        let i = Binding::ALL.iter().position(|b| *b == binding).unwrap_or(0);
        let disabled = binding.disabled(config);
        // No modifier for a key that isn't bound: it would read "Shift + None".
        let unbound = binding.key(config).is_none();
        let recorder = self.state.clone();
        let mut key = KeyRecorder::new(
            SharedString::from(format!("{}-key", binding.id())),
            binding.key(config),
        )
        .accessibility_label(binding.label())
        .disabled(disabled)
        .on_record(move |code, _, cx| recorder.update(cx, |s, cx| s.record(binding, code, cx)));
        if binding.clearable() {
            let state = self.state.clone();
            key = key.on_clear(move |_, cx| state.update(cx, |s, cx| s.clear(binding, cx)));
        }
        FormRow::new(binding.label())
            .disabled(disabled)
            .child(
                div()
                    .flex_none()
                    .min_w(size::NUMBER_FIELD)
                    .child(Dropdown::new(&self.modifiers[i]).disabled(disabled || unbound)),
            )
            .child(
                // Narrower only when the window is.
                div()
                    .w(size::KEY_FIELD)
                    .min_w(size::NUMBER_FIELD)
                    .child(key),
            )
    }
}

impl Render for ShortcutsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = self.shared.config(cx).clone();
        let keyboard = {
            let state = self.state.clone();
            Checkbox::new("keyboard")
                .label("Enable Keyboard Cycling")
                .checked(config.enable_keyboard_buttons)
                .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_keyboard(on, cx)))
        };
        let focus_only = {
            let state = self.state.clone();
            Checkbox::new("focus-only")
                .label("Only When an EVE Client Is Focused")
                .checked(config.hotkeys_eve_focus_only)
                .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_focus_only(on, cx)))
        };
        let mouse = {
            let state = self.state.clone();
            Checkbox::new("mouse")
                .label("Cycle on Mouse Side Buttons")
                .checked(config.enable_mouse_buttons)
                .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_mouse(on, cx)))
        };
        let cycling = Section::new("Cycling Shortcuts")
            .subtitle("Switch EVE clients with a key or a mouse button.")
            .help(
                "Pick a key field, then press the new key; Esc cancels. Pick a modifier \
                         to require it with the key: Tab forward and Shift + Tab backward, \
                         for example. With None, the key does nothing while Ctrl, Alt or Super \
                         is held. The mouse's side buttons never do anything then. Cycle on \
                         Mouse Side Buttons uses the back and forward buttons: leave it off if \
                         a remapping tool (Solaar, Piper, input-remapper...) already gives them \
                         another job.",
            )
            .child(keyboard)
            .child(self.binding_row(Binding::Forward, &config))
            .child(self.binding_row(Binding::Backward, &config))
            .child(mouse);
        let toggles = Section::new("Toggle Shortcuts")
            .subtitle("One key to hide the previews, or to turn threat alerts off.")
            .help(
                "Show or Hide Previews hides every preview, or shows them again. \
                         Threat Alerts On or Off does the same as the bell of In-Game Threat in \
                         Your Alerts, with a desktop notification each time. Both work with \
                         keyboard cycling off.",
            )
            .child(self.binding_row(Binding::TogglePreviews, &config))
            .child(self.binding_row(Binding::ToggleThreats, &config))
            .child(Note::new(
                format!("All In-Game Threat alerts: {THREATS}."),
                Tone::Secondary,
            ));
        let all = Section::new("All Shortcuts")
            .subtitle("Every keyboard shortcut, the characters' own included.")
            .help(
                "With this on, the keyboard shortcuts do nothing while another app \
                         has focus, so the same keys stay free there.",
            )
            .child(focus_only)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(size::CHECK_ROW)
                    .text_size(text::BODY)
                    .text_color(color(tokens(window, cx).text_secondary))
                    .child("A character's own shortcut is in\u{a0}")
                    .child(Link::to("to-characters", "Characters", |cx| {
                        show_screen("Characters", cx)
                    }))
                    .child("."),
            );
        let others = column(size::SECTION_GAP).child(toggles).child(all);
        columns([cycling.into_any_element(), others.into_any_element()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config::build_default(1920, 1080)
    }

    #[test]
    fn a_recorded_key_lands_in_its_own_field() {
        let d = config();
        for binding in Binding::ALL {
            let mut c = config();
            binding.set_key(&mut c, 33);
            binding.set_modifier(&mut c, Some(42));
            assert_eq!(binding.key(&c), Some(33), "{binding:?}");
            assert_eq!(binding.modifier(&c), Some(42), "{binding:?}");
            for other in Binding::ALL.into_iter().filter(|b| *b != binding) {
                let same =
                    other.key(&c) == other.key(&d) && other.modifier(&c) == other.modifier(&d);
                assert!(same, "{binding:?} touched {other:?}");
            }
        }
    }

    #[test]
    fn only_the_cycle_keys_follow_keyboard_cycling() {
        let mut c = config();
        c.enable_keyboard_buttons = false;
        let off: Vec<_> = Binding::ALL.iter().map(|b| b.disabled(&c)).collect();
        assert_eq!(off, [true, true, false, false]);
        c.enable_keyboard_buttons = true;
        assert!(Binding::ALL.iter().all(|b| !b.disabled(&c)));
    }

    #[test]
    fn clear_unbinds_a_toggle_and_its_modifier() {
        let mut c = config();
        for binding in [Binding::TogglePreviews, Binding::ToggleThreats] {
            binding.set_key(&mut c, 59);
            binding.set_modifier(&mut c, Some(29));
            binding.clear(&mut c);
            assert_eq!(binding.key(&c), None);
            assert_eq!(binding.modifier(&c), None);
        }
    }

    #[test]
    fn the_cycle_keys_cannot_be_cleared() {
        let mut c = config();
        let (fwd, back) = (c.forward_key, c.backward_key);
        Binding::Forward.clear(&mut c);
        Binding::Backward.clear(&mut c);
        assert_eq!((c.forward_key, c.backward_key), (fwd, back));
        assert!(!Binding::Forward.clearable() && !Binding::Backward.clearable());
    }
}
