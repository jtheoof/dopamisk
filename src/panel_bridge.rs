//! Requests to the config panel from outside its UI toolkit: the tray
//! icon's menu (on the tray's own thread) and the daemon's `show` IPC
//! command (sent when Dopamisk is launched again while running).
//!
//! The panel installs the channel when it starts and drains it as a
//! stream, in a task on its main thread. Requests then run through the
//! panel's normal update logic (e.g. a tray "toggle previews" is persisted
//! exactly like the checkbox). Nothing here depends on the toolkit.

use futures::channel::mpsc;
use futures::stream::{self, BoxStream, StreamExt};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiRequest {
    /// Show Dopamisk: its Main Window, or its settings where there's a dock.
    Open,
    /// Show Dopamisk's settings. (Only the Linux tray has that entry.)
    #[cfg_attr(windows, allow(dead_code))]
    OpenSettings,
    /// Show a system or a region, by its EVE ID, on the map, opening its
    /// window if it's closed; without one, where the main character is.
    ShowOnMap(Option<u32>),
    /// Open a feature's window, by its title, if it isn't open. One that
    /// is stays where it is, without taking the focus from the game.
    OpenFeature(&'static str),
    /// Show the Intel window: it's opened, or raised. With a system, by its
    /// EVE ID, on that system's messages alone.
    ShowHistory(Option<u32>),
    /// Show the Assets window, opened or raised, with what's in a system, by
    /// its EVE ID.
    ShowAssets(u32),
    /// Show the Mining window, opened or raised.
    ShowMining,
    /// Show the Notifications window, opened or raised.
    ShowNotifications,
    /// Show the Contracts window, opened or raised, with a contract's page, by
    /// its ID.
    ShowContract(u64),
    /// Show Settings > EVE > Sync, opened or raised.
    ShowSync,
    /// Edit the alert that a notification is from, by its card's ID.
    EditAlert(usize),
    /// Edit the alert that an entry of the Intel window is from, by its ID.
    EditAlertOf(u64),
    /// The page of the Tackled alert.
    EditTackled,
    /// Start an alert for intel in a system, by its EVE ID.
    NewAlertFor(u32),
    /// Open an intel website's form, ready for another key or cookie: by
    /// its source's `panel::intel_sources::mark`.
    LogInAgain(u64),
    /// Flip preview-window visibility.
    TogglePreviews,
    /// Switch the In-Game Threat alerts off, or on again.
    ToggleThreats,
    /// Make an alert for what a watcher sees.
    NewThreatAlert(crate::local_scan::Watch),
    /// The alert for something EVE notifies of, or a new one for it.
    AlertForEve(crate::eve_notifications::kinds::Pick),
    /// Save everything, then tell [`handed_over`].
    #[cfg_attr(windows, allow(dead_code))]
    HandOver,
    /// The desktop's tray went, or it's back.
    #[cfg_attr(windows, allow(dead_code))]
    TrayChanged,
    /// Quit Dopamisk.
    Quit,
    /// "Stop EVE Clients" was sent from the tray: Sync may copy settings
    /// once they have all closed. (Only the Linux tray has that entry.)
    #[cfg_attr(windows, allow(dead_code))]
    ClientsStopping,
    /// A watcher's region picker closed: the region on Apply, `None` on
    /// Cancel. (Wayland only.)
    #[cfg_attr(windows, allow(dead_code))]
    RegionPicked(crate::local_scan::Watch, Option<crate::config::ScanRegion>),
}

static SENDER: OnceLock<mpsc::UnboundedSender<UiRequest>> = OnceLock::new();
static RECEIVER: Mutex<Option<mpsc::UnboundedReceiver<UiRequest>>> = Mutex::new(None);

/// Create the channel. Called once by the panel before its runtime starts.
pub fn install() {
    let (tx, rx) = mpsc::unbounded();
    if SENDER.set(tx).is_ok() {
        *RECEIVER.lock().unwrap() = Some(rx);
    }
}

/// Send a request to the panel. Returns false when no panel is running in
/// this process to receive it.
pub fn request(req: UiRequest) -> bool {
    SENDER
        .get()
        .is_some_and(|tx| tx.unbounded_send(req).is_ok())
}

/// How long the panel has to save everything.
pub const SAVING: std::time::Duration = std::time::Duration::from_secs(4);

/// Whether everything is saved, for another Dopamisk to take over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Yes,
    /// Something is being written that mustn't be left half done.
    Busy,
    /// Not in time.
    #[cfg_attr(windows, allow(dead_code))]
    No,
}

/// Whoever waits for the panel to save everything.
static SAVED: Mutex<Option<std::sync::mpsc::Sender<Saved>>> = Mutex::new(None);

/// Have the panel save everything, for another Dopamisk to take over.
#[cfg(unix)]
pub fn hand_over() -> Saved {
    let (tx, rx) = std::sync::mpsc::channel();
    *SAVED.lock().unwrap() = Some(tx);
    if !request(UiRequest::HandOver) {
        return Saved::No;
    }
    rx.recv_timeout(SAVING).unwrap_or(Saved::No)
}

/// Answer that. False if nobody waits for it any more.
pub fn handed_over(saved: Saved) -> bool {
    let waits = SAVED.lock().unwrap().take();
    waits.is_some_and(|tx| tx.send(saved).is_ok())
}

/// The panel's side of the channel. The receiver can only be taken once;
/// later calls get an empty stream.
pub fn requests() -> BoxStream<'static, UiRequest> {
    match RECEIVER.lock().unwrap().take() {
        Some(rx) => rx.boxed(),
        None => stream::empty().boxed(),
    }
}
