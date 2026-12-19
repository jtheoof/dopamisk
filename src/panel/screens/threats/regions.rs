//! Where the watchers look, and what they see there now: the box dragged
//! over an EVE client to set a region (see `local_scan::picker`), and each
//! client's status. The box is one for all screens that can open it.
//!
//! It hands its region back through `panel_bridge`
//! (`UiRequest::RegionPicked`), which the Threats screen passes on.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, Entity, RenderImage};

use super::model::{self, Seen};
use crate::config::{OverviewTab, ScanRegion};
use crate::local_scan::{self, Watch};
use crate::panel::store::Store;
use crate::panel_bridge::UiRequest;

/// How often the clients' status is read while it's shown or the box is
/// open: it changes on its own.
const POLL: Duration = Duration::from_secs(1);

pub struct Regions {
    store: Entity<Store>,
    /// The box is open, for this watcher.
    pub picking: Option<Watch>,
    /// The last thing to report, and under which watcher: Ok(info) or
    /// Err(problem).
    pub note: Option<(Watch, Result<String, String>)>,
    /// What the scanner showed at the last poll.
    pub seen: Seen,
    /// The tabs' label pictures, by the label's grid (see
    /// `local_scan::tab_picture`); `None` when there is none. Loaded
    /// once: a new image every render would upload it again each time.
    pub pictures: HashMap<String, Option<Arc<RenderImage>>>,
    /// The screens that show it now, by their titles.
    viewers: Vec<&'static str>,
    polling: bool,
}

impl Regions {
    pub fn new(store: &Entity<Store>) -> Self {
        Regions {
            store: store.clone(),
            picking: None,
            note: None,
            seen: Seen::default(),
            pictures: HashMap::new(),
            viewers: Vec::new(),
            polling: false,
        }
    }

    /// The screen `viewer` shows it from now on, or doesn't any more.
    pub fn shown(&mut self, viewer: &'static str, visible: bool, cx: &mut Context<Self>) {
        self.viewers.retain(|v| *v != viewer);
        if visible {
            self.viewers.push(viewer);
            self.refresh(cx);
        }
        self.poll(cx);
    }

    /// Open the box for `watch` over an EVE client.
    pub fn pick(&mut self, watch: Watch, cx: &mut Context<Self>) {
        if self.picking.is_some() {
            return;
        }
        let saved = model::settings(self.store.read(cx).config(), watch).region;
        match open_picker(watch, saved) {
            Ok(()) => {
                self.picking = Some(watch);
                self.note = None;
            }
            Err(e) => self.note = Some((watch, Err(e))),
        }
        self.poll(cx);
        cx.notify();
    }

    /// The box closed: save its region, or nothing if it was only closed.
    pub fn picked(&mut self, watch: Watch, region: Option<ScanRegion>, cx: &mut Context<Self>) {
        self.picking = None;
        let Some(r) = region else {
            self.note = None;
            cx.notify();
            return;
        };
        let mut note = Ok("Region saved.".to_string());
        let mut tabs: Option<Vec<OverviewTab>> = None;
        if watch == Watch::Grid {
            // The tabs the box had: set up from now on.
            let strip = local_scan::shared().and_then(|s| s.take_set_up_tabs());
            let saved = self.store.read(cx).config().grid_scan.tabs.clone();
            let (merged, said) = model::grid_picked(&saved, &r, strip.as_deref());
            if let (Some(_), Some(strip)) = (&merged, &strip) {
                local_scan::save_tab_pictures(strip);
                self.pictures.clear();
            }
            tabs = merged;
            note = said;
        }
        self.store.update(cx, |store, cx| {
            store.edit(move |c| {
                let s = model::settings_mut(c, watch);
                s.region = Some(r);
                if let Some(tabs) = &tabs {
                    s.tabs = tabs.clone();
                }
            });
            cx.notify();
        });
        self.note = Some((watch, note));
        self.forget_unnamed(watch);
        self.refresh(cx);
        cx.notify();
    }

    /// What kept names from being read may be put right now.
    pub fn forget_unnamed(&self, watch: Watch) {
        #[cfg(unix)]
        if let Some(shared) = local_scan::shared() {
            shared.unnamed.forget(watch);
        }
        #[cfg(not(unix))]
        let _ = watch;
    }

    pub fn snapshot(&mut self, watch: Watch, cx: &mut Context<Self>) {
        let note = if local_scan::request_snapshot() {
            Ok(format!(
                "Saving every client's next frame to {}.",
                local_scan::scan_dir().display()
            ))
        } else {
            Err("Nothing is captured: turn a watch on (or set a region) first.".into())
        };
        self.note = Some((watch, note));
        cx.notify();
    }

    /// Lift the threat toggle hotkey's pause.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if let Some(shared) = local_scan::shared() {
            shared.set_paused(false);
        }
        self.refresh(cx);
    }

    /// Read what the scanner sees now, and the tabs' pictures not loaded
    /// yet; redraw if anything changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let seen = Seen::read(local_scan::shared().as_deref());
        let mut changed = seen != self.seen;
        self.seen = seen;
        for t in &self.store.read(cx).config().grid_scan.tabs {
            if !self.pictures.contains_key(&t.grid) {
                let picture = local_scan::tab_picture(&t.grid).map(|p| {
                    let frame = image::Frame::new(model::label_pixels(&p));
                    Arc::new(RenderImage::new([frame]))
                });
                self.pictures.insert(t.grid.clone(), picture);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// Read the scanner every second while it's shown or the box is open.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling || !self.watching() {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let go_on = this.update(cx, |s, cx| {
                if !s.watching() {
                    s.polling = false;
                    return false;
                }
                s.refresh(cx);
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    fn watching(&self) -> bool {
        !self.viewers.is_empty() || self.picking.is_some()
    }
}

/// Apply the open box, or close it.
pub fn picker_send(apply: bool) {
    #[cfg(unix)]
    {
        use local_scan::picker::{self, PickerCommand};
        picker::send(if apply {
            PickerCommand::Apply
        } else {
            PickerCommand::Cancel
        });
    }
    #[cfg(not(unix))]
    let _ = apply;
}

/// Open the box; its region comes back as `UiRequest::RegionPicked`.
#[cfg(unix)]
fn open_picker(watch: Watch, saved: Option<ScanRegion>) -> Result<(), String> {
    let shared =
        local_scan::shared().ok_or("The scanner isn't running in this process.".to_string())?;
    let done = move |region| {
        crate::panel_bridge::request(UiRequest::RegionPicked(watch, region));
    };
    local_scan::picker::open(shared, watch, saved, done)
}

#[cfg(not(unix))]
fn open_picker(_watch: Watch, _saved: Option<ScanRegion>) -> Result<(), String> {
    Err("Not supported on this platform yet.".into())
}
