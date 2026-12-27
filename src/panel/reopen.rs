//! The windows that were open when Dopamisk stopped, killed or not, opened
//! again at the next start: see [`open_windows`](crate::open_windows).

use std::collections::HashMap;

use gpui::{AppContext as _, Context};

use super::app::{Mode, Panel};
use super::windows::{Own, APP_ID};
use crate::config::{self, DockSide};
use crate::open_windows::{self, OpenWindow, Place};

/// How often it's looked at where the windows are, in slow ticks: they may
/// have been moved.
const LOOK: u32 = 5;

/// What the next start is told.
#[derive(Default)]
pub struct Reopen {
    /// What the file has. None until something was written.
    kept: Option<Vec<OpenWindow>>,
    /// Where the windows were last seen, by their keys.
    places: HashMap<String, Place>,
    /// They're being opened again now.
    pub under_way: bool,
    /// Dopamisk is quitting: what closes now was open.
    stopped: bool,
    looking: bool,
    ticks: u32,
}

impl Reopen {
    pub fn stop(&mut self) {
        self.stopped = true;
    }
}

impl Panel {
    /// Open the windows that were open when Dopamisk stopped, unless it's to
    /// start `hidden`: `dopamisk restart` goes on where it was anyway. False
    /// if it's to show itself as it does the first time.
    pub fn reopen(&mut self, hidden: bool, cx: &mut Context<Self>) -> bool {
        let restarted = self.mode == Mode::Restarted;
        let config = self.shared.config(cx);
        // Without either there would be no way back to a window.
        let without = self.has_tray() || config.dock.side != DockSide::Off;
        if !self.mode.with_daemon()
            || !config.reopen_windows
            || config::was_created()
            || (hidden && !restarted)
        {
            return false;
        }
        let Some(open) = open_windows::load(&open_windows::path()) else {
            return false;
        };
        let open: Vec<OpenWindow> = (open.into_iter())
            .filter(|w| self.title_of(&w.key, cx).is_some())
            .collect();
        if open.is_empty() {
            return restarted && without;
        }
        #[cfg(unix)]
        {
            let titled = open.iter().filter_map(|w| {
                let title = self.title_of(&w.key, cx)?;
                Some((title, w.place.clone()))
            });
            let titled: Vec<_> = titled.collect();
            if let Err(e) = crate::window_places::open_again(&titled) {
                eprintln!("Panel: the windows open anywhere, maybe with the focus: {e:#}");
            }
        }
        self.reopen.under_way = true;
        #[cfg(unix)]
        let count = open.len();
        for OpenWindow { key, place } in open {
            if let Some(own) = Own::ALL.into_iter().find(|own| own.key() == key) {
                self.open_own(own, cx);
            } else if let Some(id) = self.feature_by_key(&key) {
                self.open_feature(id, cx);
            }
            if let Some(place) = place {
                self.reopen.places.insert(key, place);
            }
        }
        self.reopen.under_way = false;
        #[cfg(unix)]
        self.settle(count, cx);
        true
    }

    /// Once the `count` windows opened again are on the screen, they and the
    /// next one are as any other to the compositor.
    #[cfg(unix)]
    fn settle(&self, count: usize, cx: &mut Context<Self>) {
        let wait = cx.background_spawn(async move { crate::window_places::wait_for(count) });
        cx.spawn(async move |this, cx| {
            if !wait.await {
                return;
            }
            let _ = this.update(cx, |panel, cx| {
                for window in panel.open_windows() {
                    let _ = window.update(cx, |_, window, _| window.set_app_id(APP_ID));
                }
            });
        })
        .detach();
    }

    /// Write down which windows are open, if that changed.
    pub fn keep_open(&mut self, cx: &mut Context<Self>) {
        if !self.mode.with_daemon() || self.reopen.stopped || !self.shared.config(cx).reopen_windows
        {
            return;
        }
        let open = self.open_keys().into_iter().map(|key| OpenWindow {
            place: self.reopen.places.get(key).cloned(),
            key: key.to_string(),
        });
        let open: Vec<OpenWindow> = open.collect();
        if self.reopen.kept.as_ref() == Some(&open) {
            return;
        }
        // Small, and rare: done at once, as Dopamisk may be killed next.
        if let Err(e) = open_windows::save(&open_windows::path(), &open) {
            eprintln!("Panel: the open windows can't be kept: {e}");
        }
        self.reopen.kept = Some(open);
    }

    /// Look where the windows are, now and then, and keep that.
    #[cfg(unix)]
    pub fn look_where(&mut self, cx: &mut Context<Self>) {
        self.keep_open(cx);
        self.reopen.ticks = self.reopen.ticks.wrapping_add(1);
        if !self.reopen.ticks.is_multiple_of(LOOK)
            || self.reopen.looking
            || !self.mode.with_daemon()
            || !self.has_window()
            || !self.shared.config(cx).reopen_windows
        {
            return;
        }
        self.reopen.looking = true;
        let look = cx.background_spawn(async { crate::window_places::look() });
        cx.spawn(async move |this, cx| {
            let seen = look.await;
            let _ = this.update(cx, |panel, cx| {
                panel.reopen.looking = false;
                let Some(seen) = seen else { return };
                for key in panel.open_keys() {
                    let title = panel.title_of(key, cx);
                    if let Some(place) = title.and_then(|t| seen.get(&t)) {
                        (panel.reopen.places).insert(key.to_string(), place.clone());
                    }
                }
                panel.keep_open(cx);
            });
        })
        .detach();
    }

    #[cfg(not(unix))]
    pub fn look_where(&mut self, cx: &mut Context<Self>) {
        self.keep_open(cx);
    }
}
