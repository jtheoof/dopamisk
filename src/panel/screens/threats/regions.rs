//! Where the watchers look, and what they see there now: the box dragged
//! over an EVE client to set a region (see `local_scan::picker`), and each
//! client's status. The box is one for all screens that can open it.
//!
//! It hands its region back through `panel_bridge`
//! (`UiRequest::RegionPicked`), which the Threats screen passes on.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Context, Entity, RenderImage};

use super::model::{self, Seen};
use super::Threats;
use crate::alerts::docked::whether_docked;
use crate::config::{OverviewTab, ScanRegion};
use crate::eve_login::Logins;
use crate::local_scan::{self, Watch};
use crate::panel::lineup::Lineup;
use crate::panel::screens::Screen;
use crate::panel::store::Store;
use crate::panel_bridge::UiRequest;

/// How often the clients' status is read while it's shown or the box is
/// open: it changes on its own.
const POLL: Duration = Duration::from_secs(1);

/// How often EVE is asked whether those without an overview tab are docked.
const ASK_DOCKED: Duration = Duration::from_secs(10);

pub struct Regions {
    store: Entity<Store>,
    lineup: Entity<Lineup>,
    /// The box is open, for this watcher.
    pub picking: Option<Watch>,
    /// The screen it's opened from, by its title: it goes with it.
    pub from: &'static str,
    /// The last thing to report, and under which watcher: Ok(info) or
    /// Err(problem).
    pub note: Option<(Watch, Result<String, String>)>,
    /// What the scanner showed at the last poll.
    pub seen: Seen,
    /// Whether they're docked, of the characters without an overview tab
    /// that EVE told of.
    docked: HashMap<String, bool>,
    /// Since when those have had no tab.
    no_tab_since: HashMap<String, Instant>,
    /// When EVE was last asked that, and whether it hasn't answered yet.
    asked: Option<Instant>,
    asking: bool,
    /// The tabs' label pictures, by the label's grid (see
    /// `local_scan::tab_picture`); `None` when there is none. Loaded
    /// once: a new image every render would upload it again each time.
    pub pictures: HashMap<String, Option<Arc<RenderImage>>>,
    /// The screens that show it now, by their titles, and which watchers.
    viewers: Vec<(&'static str, Vec<Watch>)>,
    polling: bool,
}

impl Regions {
    pub fn new(store: &Entity<Store>, lineup: &Entity<Lineup>, cx: &mut Context<Self>) -> Self {
        cx.observe(lineup, |s: &mut Regions, _, cx| {
            if s.watching() {
                s.refresh(cx);
            }
        })
        .detach();
        Regions {
            store: store.clone(),
            lineup: lineup.clone(),
            picking: None,
            from: "",
            note: None,
            seen: Seen::default(),
            docked: HashMap::new(),
            no_tab_since: HashMap::new(),
            asked: None,
            asking: false,
            pictures: HashMap::new(),
            viewers: Vec::new(),
            polling: false,
        }
    }

    /// The screen `viewer` shows what these see from now on, or nothing of
    /// it any more. They watch as long, also without an alert.
    pub fn shown(
        &mut self,
        viewer: &'static str,
        watches: Option<Vec<Watch>>,
        cx: &mut Context<Self>,
    ) {
        let shows = |w: &Watch| watches.as_ref().is_some_and(|s| s.contains(w));
        if self.from == viewer && self.picking.is_some_and(|w| !shows(&w)) {
            // It's told of once it's closed.
            picker_send(false);
        }
        self.viewers.retain(|(v, _)| *v != viewer);
        self.viewers.extend(watches.map(|w| (viewer, w)));
        if let Some(shared) = local_scan::shared() {
            let seen = |w: &Watch| self.viewers.iter().any(|(_, shown)| shown.contains(w));
            shared.look(Watch::ALL.into_iter().filter(seen).collect());
        }
        if !self.lists_clients() {
            // By the next time, they may have undocked.
            self.docked.clear();
            self.no_tab_since.clear();
            self.asked = None;
        }
        self.refresh(cx);
        self.poll(cx);
    }

    /// Whether the Threats screen shows, with what each client sees.
    fn lists_clients(&self) -> bool {
        self.viewers.iter().any(|(v, _)| *v == Threats::TITLE)
    }

    /// Open the box for `watch` over an EVE client, from that screen.
    pub fn pick(&mut self, watch: Watch, from: &'static str, cx: &mut Context<Self>) {
        if self.picking.is_some() {
            return;
        }
        let saved = model::settings(self.store.read(cx).config(), watch).region;
        match open_picker(watch, saved) {
            Ok(()) => {
                self.picking = Some(watch);
                self.from = from;
                self.note = None;
            }
            Err(e) => self.note = Some((watch, Err(e))),
        }
        self.poll(cx);
        cx.notify();
    }

    /// The box closed: save its region, or nothing if it was only closed, or
    /// would lose the overview's tabs.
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
            let set_up = local_scan::shared().and_then(|s| s.take_set_up());
            let (character, strip) = set_up.unzip();
            let strip = strip.filter(|s| !s.is_empty());
            let saved = &self.store.read(cx).config().grid_scan;
            let docked = character.filter(|name| self.docked.get(name) == Some(&true));
            if let Some(why) = model::refused(saved, &r, docked.as_deref()) {
                self.note = Some((watch, Err(why)));
                self.refresh(cx);
                cx.notify();
                return;
            }
            let (merged, said) = model::grid_picked(&saved.tabs, &r, strip.as_deref());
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
            Err("Nothing is captured: set a region first, or make an alert that's on.".into())
        };
        self.note = Some((watch, note));
        cx.notify();
    }

    /// Read what the scanner sees now, and the tabs' pictures not loaded
    /// yet; redraw if anything changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let order = &self.lineup.read(cx).order;
        let seen = Seen::read(local_scan::shared().as_deref(), &self.docked, order);
        // The next time they have none, it may be for another reason.
        let has_none = |name: &String| seen.no_tab.iter().any(|(n, _)| n == name);
        self.docked.retain(|name, _| has_none(name));
        self.no_tab_since.retain(|name, _| has_none(name));
        for (name, _) in &seen.no_tab {
            let since = self.no_tab_since.entry(name.clone());
            since.or_insert_with(Instant::now);
        }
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
        self.ask_docked(cx);
    }

    /// Ask EVE whether those without an overview tab are docked, now and
    /// then while the Threats screen lists them. The answers come through
    /// the same cache as the alerts'.
    fn ask_docked(&mut self, cx: &mut Context<Self>) {
        let lately = self.asked.is_some_and(|at| at.elapsed() < ASK_DOCKED);
        if !self.lists_clients() || self.asking || lately || self.seen.no_tab.is_empty() {
            return;
        }
        self.asking = true;
        let asked = Instant::now();
        self.asked = Some(asked);
        let who = self.seen.no_tab.clone();
        let found = cx.background_spawn(async move { whether_docked(Logins::shared(), who) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |s, cx| {
                s.asking = false;
                // None if the screen was closed meanwhile.
                if s.asked == Some(asked) {
                    s.docked = model::believed(found, &s.no_tab_since, asked);
                }
                s.refresh(cx);
            });
        })
        .detach();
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
