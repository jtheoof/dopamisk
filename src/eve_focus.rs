//! Which character the player is flying: the one in the EVE client that
//! had the focus last. The preview managers know as soon as it changes,
//! from the window manager's own events, so they tell it here, and the
//! panel, in the same process, listens: nobody asks the window manager
//! again and again.
//!
//! A window that isn't an EVE client with a character in it (another
//! program, Dopamisk's own, a client at character selection) changes
//! nothing: the last character stays the one flown.
//!
//! On Hyprland, the Wayland preview manager sees every client. Elsewhere
//! the X11 one only sees those that run through XWayland: a client run
//! natively on Wayland (`PROTON_ENABLE_WAYLAND`) on KDE, GNOME or Sway
//! is never told.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};

static LAST: Mutex<Option<String>> = Mutex::new(None);
static LISTENERS: Mutex<Vec<UnboundedSender<String>>> = Mutex::new(Vec::new());
/// Somebody in this process tells.
static TOLD: AtomicBool = AtomicBool::new(false);

/// A preview manager started: it tells which client has the focus.
#[cfg_attr(windows, allow(dead_code))]
pub fn telling() {
    TOLD.store(true, Ordering::Relaxed);
}

/// The preview manager stopped: nothing tells any more.
#[cfg_attr(windows, allow(dead_code))]
pub fn silent() {
    TOLD.store(false, Ordering::Relaxed);
}

/// Whether anything in this process tells: not in a panel whose daemon is
/// another process, nor where previews couldn't start.
pub fn is_told() -> bool {
    TOLD.load(Ordering::Relaxed)
}

/// The window that has the focus now, by its title.
#[cfg_attr(windows, allow(dead_code))]
pub fn focused(title: Option<&str>) {
    let Some(name) = title.and_then(character) else {
        return;
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(name) {
        return;
    }
    *last = Some(name.to_string());
    let mut listeners = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
    listeners.retain(|listener| listener.unbounded_send(name.to_string()).is_ok());
}

/// The character flown last, if any was yet.
pub fn last() -> Option<String> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Each character flown from now on, when the player switches to them.
pub fn listen() -> UnboundedReceiver<String> {
    let (tx, rx) = unbounded();
    LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
    rx
}

/// The character in an EVE client's window, by its title.
fn character(title: &str) -> Option<&str> {
    let name = title.strip_prefix("EVE - ")?.trim();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_client_with_a_character_is_flown() {
        assert_eq!(character("EVE - Ana Prime"), Some("Ana Prime"));
        // Character selection.
        assert_eq!(character("EVE"), None);
        assert_eq!(character("EVE - "), None);
        assert_eq!(character("Dopamisk Map"), None);
    }
}
