//! The mouse's side buttons, where there's a way back (docs/design.md,
//! Step by step). One that Dopamisk switches EVE clients with
//! (`mouse_listener`) does that whatever has the focus: it's left alone
//! here, for a press not to do both.

use gpui::{prelude::*, App, MouseButton, NavigationDirection, Window};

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

pub trait SideButtons: InteractiveElement + Sized {
    /// Call `go` when a side button is pressed over it.
    fn on_side_button(
        mut self,
        config: &Config,
        go: impl Fn(NavigationDirection, &mut Window, &mut App) + Clone + 'static,
    ) -> Self {
        for way in [NavigationDirection::Back, NavigationDirection::Forward] {
            if !is_taken(way, config) {
                let go = go.clone();
                self = self.on_mouse_down(MouseButton::Navigate(way), move |_, window, cx| {
                    go(way, window, cx)
                });
            }
        }
        self
    }
}

impl<E: InteractiveElement> SideButtons for E {}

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
