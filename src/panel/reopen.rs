//! The windows that were open when Dopamisk stopped, killed or not, opened
//! again at the next start: see [`open_windows`](crate::open_windows).

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, AsyncApp, Context};

use super::app::{Mode, Panel};
use super::kit;
use super::windows::{Own, APP_ID};
use crate::config::{self, DockSide};
use crate::eve_login::Logins;
use crate::open_windows::{self, OpenWindow, Place};
use crate::panel_bridge::{self, Saved, UiRequest, SAVING};

/// How often it's looked at where the windows are, in slow ticks: they may
/// have been moved.
const LOOK: u32 = 5;
/// How often it's looked at whether something is still being written.
const MOMENT: Duration = Duration::from_millis(10);
/// How long the old Dopamisk waits to be stopped once all is saved.
const STOPPED: Duration = Duration::from_secs(3);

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
        let restarted = matches!(self.mode, Mode::Restarted(_));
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
        // Else `hand_over` said where they open, and moves them.
        #[cfg(unix)]
        if !matches!(self.mode, Mode::Restarted(Some(_))) {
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
        let mode = self.mode;
        let wait = cx.background_spawn(async move {
            if let Mode::Restarted(Some(old)) = mode {
                crate::hand_over::see_off(old);
            }
            let others = crate::window_places::wait_for(count);
            if let Mode::Restarted(Some(_)) = mode {
                // One may have come late.
                crate::hand_over::show_own();
            }
            others
        });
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

    /// Save everything for the Dopamisk that takes over, and do nothing
    /// more: it stops this one next.
    pub fn hand_over(&mut self, cx: &mut Context<Self>) {
        if self.busy(cx).is_some() {
            panel_bridge::handed_over(Saved::Busy);
            return;
        }
        for window in self.open_windows() {
            let _ = window.update(cx, |_, window, cx| kit::commit_typing(window, cx));
        }
        let mining = self.shared.mining.clone();
        let sources = self.shared.sources.clone();
        let end = Instant::now() + SAVING;
        // What was being typed is in the config only after this.
        cx.spawn(async move |this, cx| {
            let changes = |cx: &mut AsyncApp| {
                mining.read_with(cx, |m, _| m.is_saving())
                    || sources.read_with(cx, |s, _| s.keeper.is_changing())
            };
            // A renewed token has to be kept, too: none is asked for from here on.
            let (held, is_held) = mpsc::channel();
            let (go_on, ended) = mpsc::channel();
            std::thread::spawn(move || Logins::shared().hold(&held, &ended, SAVING + STOPPED));
            while is_held.try_recv().is_err() {
                if Instant::now() > end {
                    return;
                }
                cx.background_executor().timer(MOMENT).await;
            }
            loop {
                while changes(cx) {
                    if Instant::now() > end {
                        return;
                    }
                    cx.background_executor().timer(MOMENT).await;
                }
                let cookies = sources.update(cx, |s, cx| s.save_last_cookies(cx));
                cookies.await;
                if !changes(cx) {
                    break;
                }
            }
            if Instant::now() > end {
                return;
            }
            let _ = this.update(cx, |panel, cx| {
                // One may have begun to write since. From here on none can.
                if panel.busy(cx).is_some()
                    || mining.read(cx).is_saving()
                    || sources.read(cx).keeper.is_changing()
                {
                    panel_bridge::handed_over(Saved::Busy);
                    return;
                }
                for screen in &panel.screens {
                    screen.request(&UiRequest::HandOver, cx);
                }
                panel.keep_open(cx);
                panel.flush(cx);
                mining.update(cx, |m, _| m.let_go());
                if panel_bridge::handed_over(Saved::Yes) {
                    // Nothing may change now.
                    std::thread::sleep(STOPPED);
                }
                // Nobody stopped it after all: it goes on.
                drop(go_on);
                mining.update(cx, |m, cx| m.sync_sources(cx));
            });
        })
        .detach();
    }

    /// The dock comes once the one of the old Dopamisk is gone: two of them
    /// would take twice the room from the other windows.
    #[cfg(unix)]
    pub fn wait_for_old(&mut self, cx: &mut Context<Self>) {
        let Mode::Restarted(Some(old)) = self.mode else {
            return;
        };
        let gone = cx.background_spawn(async move { crate::hand_over::see_off(old) });
        cx.spawn(async move |this, cx| {
            gone.await;
            let _ = this.update(cx, |panel, cx| {
                panel.mode = Mode::Restarted(None);
                panel.sync_dock(cx);
            });
        })
        .detach();
    }

    #[cfg(not(unix))]
    pub fn wait_for_old(&mut self, _: &mut Context<Self>) {}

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
                if matches!(panel.mode, Mode::Restarted(Some(_))) {
                    // They aren't in their places yet.
                    return;
                }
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
