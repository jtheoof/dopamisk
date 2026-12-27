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

use crate::preview_common::focus_keeps_previews;

static LAST: Mutex<Option<String>> = Mutex::new(None);
static LISTENERS: Mutex<Vec<UnboundedSender<String>>> = Mutex::new(Vec::new());
static FRONT: Mutex<Option<Front>> = Mutex::new(None);
static WATCHERS: Mutex<Vec<UnboundedSender<()>>> = Mutex::new(Vec::new());
/// Somebody in this process tells.
static TOLD: AtomicBool = AtomicBool::new(false);

/// What has the focus. Dopamisk's own windows leave it as it was, for what's
/// over the game to stay while it's set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Front {
    /// Another program, or nothing.
    Other,
    /// An EVE client, of nobody before the game.
    Eve(Option<String>),
}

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
    in_front(title);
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

fn in_front(title: Option<&str>) {
    let Some(now) = front_by(title) else {
        return;
    };
    let mut front = FRONT.lock().unwrap_or_else(|e| e.into_inner());
    if front.as_ref() == Some(&now) {
        return;
    }
    *front = Some(now);
    let mut watchers = WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    watchers.retain(|watcher| watcher.unbounded_send(()).is_ok());
}

/// None for a window of Dopamisk's.
fn front_by(title: Option<&str>) -> Option<Front> {
    let Some(title) = title else {
        return Some(Front::Other);
    };
    if title == "EVE" || title.starts_with("EVE - ") {
        return Some(Front::Eve(character(title).map(str::to_string)));
    }
    (!focus_keeps_previews(Some(title))).then_some(Front::Other)
}

/// What has the focus, while somebody tells.
pub fn front() -> Option<Front> {
    let front = FRONT.lock().unwrap_or_else(|e| e.into_inner());
    front.clone().filter(|_| is_told())
}

/// Something each time [`front`] changes.
pub fn watch_front() -> UnboundedReceiver<()> {
    let (tx, rx) = unbounded();
    WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
    rx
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

    #[test]
    fn what_is_in_front() {
        let ana = Some(Front::Eve(Some("Ana Prime".into())));
        assert_eq!(front_by(Some("EVE - Ana Prime")), ana);
        assert_eq!(front_by(Some("EVE")), Some(Front::Eve(None)));
        assert_eq!(front_by(Some("EVE Launcher")), Some(Front::Other));
        assert_eq!(front_by(None), Some(Front::Other));
        let own = format!("{}Settings", crate::preview_common::WINDOW_TITLE_PREFIX);
        assert_eq!(front_by(Some(&own)), None);
    }
}
