//! The mouse's side buttons, which go back and forward (docs/design.md,
//! Back and Forward). One that Dopamisk switches EVE clients with
//! (`mouse_listener`) does that whatever has the focus: it's left alone
//! here, for a press not to do both.
//!
//! A press beside an open dropdown closes it, and one beside a key binding
//! that's being recorded cancels that: no more than that, as beside a menu.

use std::cell::Cell;

use gpui::{
    canvas, prelude::*, App, DispatchPhase, KeyContext, MouseButton, MouseDownEvent,
    NavigationDirection, Window,
};

use super::key_recorder::RECORDS;
use crate::config::Config;

/// What the kernel calls the buttons that gpui has as `way`.
fn codes(way: NavigationDirection) -> [u16; 2] {
    match way {
        // BTN_SIDE and BTN_BACK.
        NavigationDirection::Back => [0x113, 0x116],
        // BTN_EXTRA and BTN_FORWARD.
        NavigationDirection::Forward => [0x114, 0x115],
    }
}

/// Whether it switches clients.
fn is_taken(way: NavigationDirection, config: &Config) -> bool {
    let switches = [config.forward_button, config.backward_button];
    config.enable_mouse_buttons && codes(way).iter().any(|code| switches.contains(code))
}

/// Whether what has the keyboard is something open that has it all to itself.
pub fn takes_input(contexts: &[KeyContext]) -> bool {
    // A dropdown's list, a field's own menu, and a key binding.
    let open = ["List", "PopupMenu", RECORDS];
    contexts.iter().any(|c| open.iter().any(|o| c.contains(o)))
}

/// Nothing to see: calls `go` when a side button is pressed anywhere in the
/// window, also over what lies on top of the rest. It goes before what can be
/// pressed, to hear of a press before that does.
pub fn side_buttons(
    config: &Config,
    go: impl Fn(NavigationDirection, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let taken = |way| is_taken(way, config);
    let (back, forward) = (
        taken(NavigationDirection::Back),
        taken(NavigationDirection::Forward),
    );
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let open = Cell::new(false);
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                let MouseButton::Navigate(way) = ev.button else {
                    return;
                };
                let taken = match way {
                    NavigationDirection::Back => back,
                    NavigationDirection::Forward => forward,
                };
                match phase {
                    _ if taken => {}
                    DispatchPhase::Capture => {
                        // The focus stays where it is, to come back to.
                        window.prevent_default();
                        open.set(takes_input(&window.context_stack()));
                    }
                    DispatchPhase::Bubble if !open.get() => go(way, window, cx),
                    DispatchPhase::Bubble => {}
                }
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use NavigationDirection::{Back, Forward};

    #[test]
    fn one_that_switches_clients_is_left_alone() {
        let mut config = Config::build_default(1920, 1080);
        (config.forward_button, config.backward_button) = (276, 275);
        config.enable_mouse_buttons = false;
        assert!(!is_taken(Back, &config) && !is_taken(Forward, &config));
        config.enable_mouse_buttons = true;
        assert!(is_taken(Back, &config) && is_taken(Forward, &config));
        // Another of the mouse's buttons.
        config.backward_button = 279;
        assert!(!is_taken(Back, &config) && is_taken(Forward, &config));
    }
}
