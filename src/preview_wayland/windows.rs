//! The compositor's windows, as `zwlr_foreign_toplevel_manager_v1` reports
//! them, and which one has the focus.

use crate::preview_common::focus_keeps_previews;
use std::collections::HashMap;
use std::hash::Hash;
use wayland_client::protocol::wl_output::WlOutput;

#[derive(Default)]
struct Window {
    title: String,
    /// The compositor's mark. It isn't to be asked who has the focus: see
    /// [`WlrWindows`].
    activated: bool,
    /// Outputs the window is currently on (output_enter/leave).
    outputs: Vec<WlOutput>,
    pending_title: Option<String>,
    pending_activated: Option<bool>,
}

/// The window with the focus is the one that got it last. Another can still
/// be marked as activated, when it's reported late or not at all that it
/// lost the focus, so the marks alone don't tell.
pub struct WlrWindows<K> {
    all: HashMap<K, Window>,
    focused: Option<K>,
}

impl<K: Clone + Eq + Hash> WlrWindows<K> {
    pub fn new() -> Self {
        Self {
            all: HashMap::new(),
            focused: None,
        }
    }

    pub fn added(&mut self, key: K) {
        self.all.insert(key, Window::default());
    }

    pub fn title(&mut self, key: &K, title: String) {
        if let Some(w) = self.all.get_mut(key) {
            w.pending_title = Some(title);
        }
    }

    pub fn activated(&mut self, key: &K, activated: bool) {
        if let Some(w) = self.all.get_mut(key) {
            w.pending_activated = Some(activated);
        }
    }

    pub fn entered(&mut self, key: &K, output: WlOutput) {
        let Some(w) = self.all.get_mut(key) else {
            return;
        };
        if !w.outputs.contains(&output) {
            w.outputs.push(output);
        }
    }

    pub fn left(&mut self, key: &K, output: &WlOutput) {
        if let Some(w) = self.all.get_mut(key) {
            w.outputs.retain(|o| o != output);
        }
    }

    /// What was reported of a window since the last time holds from now on.
    pub fn done(&mut self, key: &K) {
        let Some(w) = self.all.get_mut(key) else {
            return;
        };
        if let Some(title) = w.pending_title.take() {
            w.title = title;
        }
        let Some(activated) = w.pending_activated.take() else {
            return;
        };
        w.activated = activated;
        if !activated {
            self.focused.take_if(|f| f == key);
            return;
        }
        let before = self.focused.replace(key.clone());
        for (k, w) in &mut self.all {
            // The one before may only be reported after this one.
            if w.activated && k != key && before.as_ref() != Some(k) {
                w.activated = false;
                let what = match w.title.as_str() {
                    title if title == "EVE" || title.starts_with("EVE - ") => "an EVE client",
                    title if focus_keeps_previews(Some(title)) => "a window of Dopamisk",
                    _ => "another program's window",
                };
                println!("Wayland preview: {what} was still marked as focused");
            }
        }
    }

    pub fn closed(&mut self, key: &K) {
        self.all.remove(key);
        self.focused.take_if(|f| f == key);
    }

    pub fn focused_title(&self) -> Option<&str> {
        let window = self.all.get(self.focused.as_ref()?)?;
        Some(&window.title)
    }

    /// The outputs that the window with this title is on.
    pub fn outputs(&self, title: &str) -> Option<&[WlOutput]> {
        let window = self.all.values().find(|w| w.title == title)?;
        Some(&window.outputs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "EVE - Ana Prime";
    const BO: &str = "EVE - Bo Prime";

    /// As the compositor reports it: a title, whether it has the focus, done.
    fn report(w: &mut WlrWindows<u32>, key: u32, title: &str, focused: bool) {
        if !w.all.contains_key(&key) {
            w.added(key);
        }
        w.title(&key, title.into());
        w.activated(&key, focused);
        w.done(&key);
    }

    /// A window whose loss of the focus was never reported used to win over
    /// some characters, by where the map happened to have it: their previews
    /// stayed dark. Many characters, as one or two could have been lucky.
    #[test]
    fn focus_is_on_the_window_that_got_it_last_whatever_is_still_marked() {
        for stuck in ["A Browser", "Dopamisk - Map", ANA] {
            let mut w = WlrWindows::new();
            report(&mut w, 100, stuck, true);
            let title = |n: u32| format!("EVE - Pilot {n}");
            (0..40).for_each(|n| report(&mut w, n, &title(n), false));
            for n in 0..40 {
                // The mark that stays, put back each time.
                w.all.get_mut(&100).unwrap().activated = true;
                report(&mut w, n, &title(n), true);
                assert_eq!(w.focused_title(), Some(title(n).as_str()), "{stuck}");
                // Something else is reported meanwhile.
                w.title(&100, stuck.into());
                w.done(&100);
                assert_eq!(w.focused_title(), Some(title(n).as_str()), "{stuck}");
                report(&mut w, n, &title(n), false);
                assert_eq!(w.focused_title(), None, "not back to {stuck}");
            }
        }
    }

    /// Hyprland can move the focus to one window while it's still telling
    /// of another: the one in between is never told that it lost it.
    #[test]
    fn focus_moves_on_while_another_is_reported() {
        const CY: &str = "EVE - Cy Prime";
        const DI: &str = "EVE - Di Prime";
        let mut w = WlrWindows::new();
        for (key, title) in [(1, ANA), (2, BO), (3, CY), (4, DI)] {
            report(&mut w, key, title, key == 3);
        }
        report(&mut w, 3, CY, false);
        report(&mut w, 2, BO, true);
        report(&mut w, 2, BO, true);
        report(&mut w, 1, ANA, false);
        assert_eq!(w.focused_title(), Some(BO));
        // Bo is never reported as left.
        report(&mut w, 4, DI, true);
        assert_eq!(w.focused_title(), Some(DI));
        report(&mut w, 4, DI, false);
        report(&mut w, 1, ANA, true);
        assert_eq!(w.focused_title(), Some(ANA));
        report(&mut w, 1, ANA, false);
        assert_eq!(w.focused_title(), None);
    }

    #[test]
    fn focus_goes_over_in_either_order() {
        let mut w = WlrWindows::new();
        report(&mut w, 1, ANA, true);
        report(&mut w, 2, BO, false);
        // The one that loses it first, as Hyprland does, and twice.
        report(&mut w, 1, ANA, false);
        report(&mut w, 2, BO, true);
        report(&mut w, 1, ANA, false);
        report(&mut w, 2, BO, true);
        assert_eq!(w.focused_title(), Some(BO));
        // The one that gets it first.
        report(&mut w, 1, ANA, true);
        assert_eq!(w.focused_title(), Some(ANA));
        report(&mut w, 2, BO, false);
        assert_eq!(w.focused_title(), Some(ANA));
    }

    #[test]
    fn a_closed_window_has_no_focus() {
        let mut w = WlrWindows::new();
        report(&mut w, 1, ANA, true);
        report(&mut w, 2, BO, false);
        w.closed(&2);
        assert_eq!(w.focused_title(), Some(ANA));
        w.closed(&1);
        assert_eq!(w.focused_title(), None);
        // Hyprland says "done" once more after that.
        w.activated(&1, true);
        w.done(&1);
        assert_eq!(w.focused_title(), None);
        assert!(w.all.is_empty());
    }

    #[test]
    fn a_character_logs_in_to_the_focused_client() {
        let mut w = WlrWindows::new();
        report(&mut w, 1, "EVE", true);
        w.title(&1, ANA.into());
        assert_eq!(w.focused_title(), Some("EVE"), "not before it's done");
        w.done(&1);
        assert_eq!(w.focused_title(), Some(ANA));
    }
}
