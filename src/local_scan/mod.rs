//! Threats: watch two parts of every EVE client's window and warn.
//!
//! - Local: the Local member list. Warns when someone who isn't friendly
//!   is in a character's system.
//! - Grid: the overview. Warns when it lists a new entry (ship or rat),
//!   while a tab ticked to alert (by default the first, e.g. Combat) is
//!   the selected one. Its tabs are set up when its region is applied.
//!
//! - `systems` knows which system each character is in, from the Local
//!   chat logs.
//! - `capture_wayland` grabs one client's frame per system every
//!   `CAPTURE` or so (the clients of a system take turns) and crops
//!   the region (`[local_scan] region`, or a per-character one from
//!   `[local_scan.regions]`), scaled to the client's frame size. With the
//!   grid scan on, every client is also captured about once a
//!   second, and the frame cropped to `[grid_scan]`'s region too: each
//!   client may be on its own grid.
//! - `detect` counts the hostile standing flags in the crop, and
//!   `flag_colours` knows their colours in each client.
//! - `overview` reads the overview's crop: where is the selected tab's
//!   line, and how many entries does it list.
//! - `alerts` turns the threat counts into one notification per system,
//!   and a new one when more threats show up; `grid_alerts` does the
//!   same for each client's overview entries, without the rats for the
//!   alerts that leave them out (`who::rats` tells them apart).
//! - `judge` says which of the user's alerts a threat sets off, and what
//!   they do.
//! - `who` reads the names next to the flags, and the pilots and ships of
//!   the overview, from the same crops.
//! - `picker` is the box the user drags over a client's Local member
//!   list, or its overview, to set a region (the panel's Threats tab
//!   opens it). While it is open that watcher looks at the box instead,
//!   and the box shows what it finds.
//!
//! Notify-only: nothing is ever sent to the clients.
//!
//! A snapshot (Threats tab, or `dopamisk local-scan-snapshot`) saves every
//! client's next frame, and the regions with what they found boxed,
//! under `$XDG_STATE_HOME/dopamisk/scan` (see `scan_dir`).

pub mod alerts;
#[cfg(unix)]
pub mod capture_wayland;
pub mod detect;
mod flag_colours;
pub mod grid_alerts;
mod judge;
pub mod overview;
#[cfg(unix)]
pub mod picker;
mod scans;
pub mod systems;
#[cfg(unix)]
pub mod who;

#[cfg(unix)]
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use image::RgbImage;

use crate::alerts::rules::AlertSettings;
use crate::alerts::sound;
use crate::clock::LocalTime;
use crate::config::{Config, OverviewTab, ScanRegion, ScanSettings};
use crate::eve_data;
use crate::eve_settings::layout::Layout;
use crate::notify::{self, Urgency};
use alerts::{Alerts, Client, Samples, HOLD};
use grid_alerts::Count;
use judge::Judge;
use systems::SystemTracker;
#[cfg(unix)]
use who::nothing::Nothing;
#[cfg(unix)]
use who::rats;

/// How often each system's Local is captured (one of its clients at a
/// time, in turn), plus up to `JITTER_MS`. Often enough that a blinking flag
/// is seen in its bright phase within `alerts::HOLD`; the jitter keeps the
/// captures from locking onto the blink's rhythm.
pub const CAPTURE: Duration = Duration::from_millis(333);
const JITTER_MS: u64 = 100;
/// How often every client's overview is captured, at least. Entries don't
/// blink away like flags: once a second is quick enough, and a client
/// seeing one takes a capture or two to alert.
pub const GRID_CAPTURE: Duration = Duration::from_secs(1);
/// How often the config, the systems and the alerts are checked.
const CHECK: Duration = Duration::from_secs(1);
/// A client with no frame for this long is blind: it doesn't count.
pub const STALE: Duration = Duration::from_secs(5);
/// A client with no frame for this long is gone (closed).
const GONE: Duration = Duration::from_secs(60);
/// A selected tab's line is under a set-up tab when its middle is within
/// this many client window units of the tab's label.
const TAB_SLACK: f32 = 8.0;
/// How long a client's selected tab label is trusted while its line
/// stays put (it is read to tell whether the tabs changed).
const RELABEL: Duration = Duration::from_secs(5);
/// How long after a jump Local isn't told of: a client's count looks back
/// for `HOLD`.
const ARRIVING: Duration = Duration::from_secs(3);
/// How often config.toml is re-read.
const RELOAD: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(30);

/// `CAPTURE` plus a random part of `JITTER_MS`.
pub fn capture_gap() -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    CAPTURE + Duration::from_millis(u64::from(nanos / 1000) % (JITTER_MS + 1))
}

/// One of the two watchers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Watch {
    /// The Local member list's standing flags.
    Local,
    /// The overview's entries: what is on the grid.
    #[serde(rename = "overview")]
    Grid,
}

impl Watch {
    pub const ALL: [Watch; 2] = [Watch::Local, Watch::Grid];
}

/// What the scanner last saw in one client's Local.
#[derive(Debug, Clone)]
pub struct ClientStatus {
    pub system: Option<String>,
    /// Hostile flags in the latest frame; `None` when the region is
    /// unset or outside the frame.
    pub threats: Option<u32>,
    /// Those flags, as (x, y, width, height) in client window units,
    /// relative to the region's top-left corner.
    #[cfg_attr(not(unix), allow(dead_code))] // drawn by the Wayland picker
    pub flags: Vec<[f32; 4]>,
    pub last_shot: Instant,
    /// How old `last_shot` may be before the client counts as showing no
    /// frames: longer when it takes turns with others in its system.
    pub fresh_for: Duration,
}

/// What a client's overview shows, as the grid scan understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridView {
    /// The region is unset or outside the frame.
    Outside,
    /// The tabs aren't set up: the region was applied without a
    /// selected tab in the box, or by an older Dopamisk.
    NotSetUp,
    /// No selected tab's line in the box.
    NoTab,
    /// The selected tab's line isn't under any of the tabs set up.
    UnknownTab,
    /// The tab over the line doesn't look as it did when the tabs were
    /// set up: they changed in the game.
    Changed {
        /// Its place among the tabs, from 0 on the left.
        index: usize,
        name: String,
    },
    /// A tab is selected.
    Tab {
        /// Its place among the tabs, from 0 on the left.
        index: usize,
        /// Its name, or "Tab N" (N = index + 1).
        name: String,
        /// Whether its new entries alert.
        alert: bool,
        entries: u32,
    },
}

impl GridView {
    /// How the panel and the picker put it: "Combat: 3 entries",
    /// "Friendly: no alert".
    pub fn describe(&self) -> String {
        match self {
            GridView::Outside => "box outside the frame".into(),
            GridView::NotSetUp => {
                "tabs not set up: press Change Region with the tabs in the box".into()
            }
            GridView::NoTab => "no tab selected in the box".into(),
            GridView::UnknownTab => {
                "a tab that wasn't set up: press Change Region to set the tabs up again".into()
            }
            GridView::Changed { name, .. } => {
                format!("{name} looks different: tabs changed? Press Change Region to set them up again")
            }
            GridView::Tab {
                name,
                alert: true,
                entries,
                ..
            } => format!("{name}: {}", entries_label(*entries)),
            GridView::Tab { name, .. } => format!("{name}: no alert"),
        }
    }
}

/// A tab of the overview, as read in the picker's box: what setting the
/// tabs up saves.
#[derive(Debug, Clone)]
pub struct SeenTab {
    pub label: overview::Label,
    /// Its label's left and right edges, in client window units from the
    /// region's left.
    pub span: [u32; 2],
    /// The label as the client drew it.
    pub picture: RgbImage,
}

/// What the picker's box showed in one client: the box, its selected
/// tab's line (client window units below the box's top), and the tabs.
type Strip = (ScanRegion, u32, Vec<SeenTab>);

/// What the scanner last saw in one client's overview.
#[derive(Debug, Clone)]
pub struct GridStatus {
    pub system: Option<String>,
    pub view: GridView,
    /// The tabs in the picker's box, while it is open.
    #[cfg_attr(not(unix), allow(dead_code))] // shown by the Wayland picker
    pub picked: usize,
    /// The selected tab's line and the entries it found, as (x, y, width,
    /// height) in client window units, relative to the region's top-left
    /// corner.
    #[cfg_attr(not(unix), allow(dead_code))] // drawn by the Wayland picker
    pub marks: Vec<[f32; 4]>,
    pub last_shot: Instant,
}

impl GridStatus {
    /// Whether it saw the overview lately.
    pub fn fresh(&self) -> bool {
        self.last_shot.elapsed() < GRID_CAPTURE + STALE
    }
}

/// State the scanner shares with the capture thread, the region picker
/// and the panel.
pub struct Shared {
    settings: Mutex<ScanSettings>,
    grid: Mutex<ScanSettings>,
    /// The user's alerts: what's watched, and what's done about it.
    alerts: Mutex<AlertSettings>,
    /// The panel tells of them, sooner than the file has them. It reads what
    /// others write there.
    told_alerts: AtomicBool,
    /// What a screen shows now: it's watched as well, without alerting.
    looking: Mutex<Vec<Watch>>,
    /// The picker's box while it is open, and for which watcher: looked at
    /// instead of that watcher's regions, and it sends no alerts.
    trial: Mutex<Option<(Watch, ScanRegion)>>,
    status: Mutex<HashMap<String, ClientStatus>>,
    grid_status: Mutex<HashMap<String, GridStatus>>,
    /// While the picker is open: the strip each client showed in the box.
    picked_tabs: Mutex<HashMap<String, Strip>>,
    /// The character whose client the picker's box was over when it was
    /// applied, and the tabs it had, for the panel to save (`take_set_up`).
    set_up: Mutex<Option<(String, Vec<SeenTab>)>>,
    /// Set by a snapshot request; the grabber sends every client's
    /// whole frame with its next shot.
    snapshot: AtomicBool,
    /// The capture thread is running.
    capturing: AtomicBool,
    /// The desktop has no way to.
    cant_capture: AtomicBool,
    /// Characters the grabber skips this round: every client in a system
    /// sees the same Local, so one of them at a time is enough.
    resting: Mutex<HashSet<String>>,
    /// Why each watcher's last names couldn't be read.
    #[cfg(unix)]
    pub unnamed: who::Troubles,
    /// An alert leaves out rats, and in some client none of what's listed could
    /// be told from them.
    pub rats_untold: AtomicBool,
    /// The characters whose client has a window, seen or not.
    #[cfg(unix)]
    windows: Mutex<HashSet<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn new(config: &Config) -> Shared {
        Shared {
            settings: Mutex::new(config.local_scan.clone()),
            grid: Mutex::new(config.grid_scan.clone()),
            alerts: Mutex::new(config.alerts.clone()),
            told_alerts: AtomicBool::new(false),
            looking: Mutex::default(),
            trial: Mutex::new(None),
            status: Mutex::new(HashMap::new()),
            grid_status: Mutex::new(HashMap::new()),
            picked_tabs: Mutex::new(HashMap::new()),
            set_up: Mutex::new(None),
            snapshot: AtomicBool::new(false),
            capturing: AtomicBool::new(false),
            cant_capture: AtomicBool::new(false),
            resting: Mutex::new(HashSet::new()),
            #[cfg(unix)]
            unnamed: who::Troubles::default(),
            rats_untold: AtomicBool::new(false),
            #[cfg(unix)]
            windows: Mutex::default(),
        }
    }

    /// Read the config again, with `load`.
    fn reload(&self, load: impl FnOnce() -> Option<Config>) {
        // Held while it's read, so that what's told meanwhile comes after.
        let mut alerts = lock(&self.alerts);
        let Some(config) = load() else {
            return;
        };
        if !self.told_alerts.load(Ordering::Relaxed) {
            *alerts = config.alerts;
        }
        drop(alerts);
        *lock(&self.settings) = config.local_scan;
        *lock(&self.grid) = config.grid_scan;
    }

    /// The alerts from now on. `by_panel`: they may not be in the file yet,
    /// and the panel tells of every change.
    pub fn set_alerts(&self, now: &AlertSettings, by_panel: bool) {
        let mut alerts = lock(&self.alerts);
        if by_panel {
            self.told_alerts.store(true, Ordering::Relaxed);
        }
        if *alerts != *now {
            *alerts = now.clone();
        }
    }

    /// The Local watcher's settings.
    pub fn settings(&self) -> ScanSettings {
        lock(&self.settings).clone()
    }

    pub fn grid_settings(&self) -> ScanSettings {
        lock(&self.grid).clone()
    }

    fn settings_of(&self, watch: Watch) -> ScanSettings {
        match watch {
            Watch::Local => self.settings(),
            Watch::Grid => self.grid_settings(),
        }
    }

    /// The picker's box, if it is open for `watch`.
    pub fn trial(&self, watch: Watch) -> Option<ScanRegion> {
        lock(&self.trial).and_then(|(w, r)| (w == watch).then_some(r))
    }

    /// Set the picker's box for `watch`, or clear it (`None`).
    #[cfg_attr(not(unix), allow(dead_code))] // set by the Wayland picker
    pub fn set_trial(&self, watch: Watch, region: Option<ScanRegion>) {
        *lock(&self.trial) = region.map(|r| (watch, r));
    }

    /// Every client's latest Local status, by character.
    pub fn status(&self) -> HashMap<String, ClientStatus> {
        lock(&self.status).clone()
    }

    /// Every client's latest overview status, by character.
    pub fn grid_status(&self) -> HashMap<String, GridStatus> {
        lock(&self.grid_status).clone()
    }

    /// The picker was applied with `region` over `character`'s client:
    /// the tabs are set up from what the box showed there. Returns the
    /// region with the selected tab line's row (`None` when the box had
    /// no selected tab), and how many tabs it had.
    #[cfg_attr(not(unix), allow(dead_code))] // called by the Wayland picker
    pub fn set_up_tabs(&self, character: &str, mut region: ScanRegion) -> (ScanRegion, usize) {
        let mut picked = lock(&self.picked_tabs);
        let strip = picked.remove(character);
        picked.clear();
        region.tab_line = None;
        let tabs = match strip {
            Some((r, line, tabs)) if r == region && !tabs.is_empty() => {
                region.tab_line = Some(line);
                tabs
            }
            _ => Vec::new(),
        };
        let n = tabs.len();
        *lock(&self.set_up) = Some((character.to_string(), tabs));
        (region, n)
    }

    /// Whose client the last Apply was over, and the tabs the box had (none
    /// without a selected one), once.
    pub fn take_set_up(&self) -> Option<(String, Vec<SeenTab>)> {
        lock(&self.set_up).take()
    }

    pub fn capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    /// The region of `watch` to crop in `character`'s client right now,
    /// and whether it is the picker's box.
    #[cfg_attr(not(unix), allow(dead_code))] // only the Wayland grabber crops
    fn region_for(&self, watch: Watch, character: &str) -> Option<(ScanRegion, bool)> {
        if let Some(trial) = self.trial(watch) {
            return Some((trial, true));
        }
        self.settings_of(watch)
            .region_for(character)
            .map(|r| (r, false))
    }

    /// Whether `character`'s client sits this round out.
    #[cfg_attr(not(unix), allow(dead_code))]
    fn resting(&self, character: &str) -> bool {
        lock(&self.resting).contains(character)
    }

    /// Whether an alert is on for what `watch` sees.
    fn alerting(&self, watch: Watch) -> bool {
        lock(&self.alerts).threats(watch).next().is_some()
    }

    /// Whether an alert is on for the overview that leaves out rats (or one that
    /// doesn't).
    fn grid_alerting(&self, no_rats: bool) -> bool {
        let alerts = lock(&self.alerts);
        let mut its = alerts.threats(Watch::Grid);
        its.any(|r| r.leaves_out_rats(Watch::Grid) == no_rats)
    }

    /// Whether `watch` wants frames. With an alert on also without a region:
    /// a snapshot shows where it is, for who has to write it by hand.
    fn watching(&self, watch: Watch) -> bool {
        let looking = || lock(&self.looking).contains(&watch);
        let shown = || self.settings_of(watch).has_region() && looking();
        self.trial(watch).is_some() || self.alerting(watch) || shown()
    }

    /// A screen shows what these see now.
    pub fn look(&self, watches: Vec<Watch>) {
        *lock(&self.looking) = watches;
    }

    /// Whether an alert that's on has the names `watch` sees looked up.
    #[cfg(unix)]
    fn names(&self, watch: Watch) -> bool {
        lock(&self.alerts).threats(watch).any(|r| r.looks_up())
    }

    /// Whether what `watch` sees is read after an alert. On the overview always:
    /// what there is can be said without looking anybody up.
    #[cfg(unix)]
    fn reads(&self, watch: Watch) -> bool {
        self.names(watch) || (watch == Watch::Grid && self.alerting(watch))
    }

    /// Whether frames are wanted at all.
    fn wanted(&self) -> bool {
        self.watching(Watch::Local) || self.watching(Watch::Grid)
    }

    /// How long a client may go without a capture while the overview is
    /// watched: quicker while the picker shows what it finds.
    #[cfg_attr(not(unix), allow(dead_code))]
    fn grid_gap(&self) -> Option<Duration> {
        if self.trial(Watch::Grid).is_some() {
            Some(CAPTURE)
        } else {
            self.watching(Watch::Grid).then_some(GRID_CAPTURE)
        }
    }
}

/// A watcher's region of a frame.
pub struct Crop {
    /// `None` when no region is set or it misses the frame.
    pub image: Option<RgbImage>,
    /// Frame pixels per client window unit, in x and y.
    pub scale: (f32, f32),
    /// The crop is the picker's box, not a configured region.
    pub trial: bool,
    /// The region it was cropped to.
    pub region: Option<ScanRegion>,
}

/// One client frame.
pub struct Shot {
    pub character: String,
    /// The frame's size in pixels.
    pub size: (u32, u32),
    /// The Local region, when Local is watched.
    pub local: Option<Crop>,
    /// The overview region, when the overview is watched.
    pub grid: Option<Crop>,
    /// The whole frame, when a snapshot was asked for.
    pub full: Option<RgbImage>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

/// The running scanner's shared state (none before `spawn`, or when the
/// daemon runs in another process).
pub fn shared() -> Option<Arc<Shared>> {
    SHARED.get().cloned()
}

/// Why nothing can be watched from here, if so.
pub fn blocked() -> Option<&'static str> {
    #[cfg(unix)]
    {
        use crate::window_manager::{detect_display_server, DisplayServer};
        if detect_display_server() != DisplayServer::Wayland {
            return Some("Threats can only be watched on Wayland for now.");
        }
    }
    let cant = |s: Arc<Shared>| s.cant_capture.load(Ordering::Relaxed);
    if shared().is_some_and(cant) {
        return Some("This desktop doesn't let Dopamisk see the clients' windows.");
    }
    let elsewhere = "This window isn't the one that watches your clients. Start Dopamisk with \
                     “dopamisk start” to set this up.";
    shared().is_none().then_some(elsewhere)
}

/// Whether the region's box can be opened on this desktop: see `picker`.
pub fn can_pick() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

/// Ask for a snapshot of every client. False when nothing is captured.
pub fn request_snapshot() -> bool {
    match SHARED.get() {
        Some(shared) if shared.capturing() && shared.wanted() => {
            shared.snapshot.store(true, Ordering::Relaxed);
            true
        }
        _ => false,
    }
}

/// Whether a panel in this process shows cards.
fn has_cards() -> bool {
    #[cfg(unix)]
    return who::has_cards();
    #[cfg(not(unix))]
    return false;
}

/// Where what the watchers saw is saved: each alert's region, and
/// snapshots, as `scan-local-<character>-<time>-<kind>.png` or
/// `scan-grid-…` (`scan-frame-<character>-<time>.png` for a whole frame),
/// until `scans` deletes them.
pub fn scan_dir() -> PathBuf {
    state_dir().join("scan")
}

/// `$XDG_STATE_HOME/dopamisk`.
fn state_dir() -> PathBuf {
    #[cfg(unix)]
    return crate::paths::log_dir();
    #[cfg(not(unix))]
    return std::env::temp_dir().join("dopamisk");
}

/// Where the set-up tabs' label pictures are kept for the panel, as
/// `<look>.png` (`Label::grid_hex`).
fn tab_pictures_dir() -> PathBuf {
    state_dir().join("overview-tabs")
}

/// Keep the label pictures of the tabs just set up, and only those.
pub fn save_tab_pictures(tabs: &[SeenTab]) {
    let dir = tab_pictures_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Grid scan: can't create {}: {e}", dir.display());
        return;
    }
    let keep: HashSet<String> = tabs
        .iter()
        .map(|t| format!("{}.png", t.label.grid_hex()))
        .collect();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".png") && !keep.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    for t in tabs {
        let path = dir.join(format!("{}.png", t.label.grid_hex()));
        if let Err(e) = t.picture.save(&path) {
            eprintln!("Grid scan: can't save {}: {e}", path.display());
        }
    }
}

/// The label picture of the set-up tab whose look is `grid`.
pub fn tab_picture(grid: &str) -> Option<RgbImage> {
    let path = tab_pictures_dir().join(format!("{grid}.png"));
    image::open(path).ok().map(|i| i.to_rgb8())
}

/// Start the scanner in the background.
pub fn spawn(config: &Config) {
    let eve_settings_dir = config.eve_settings_dir.clone();
    let shared = Arc::new(Shared::new(config));
    let _ = SHARED.set(Arc::clone(&shared));
    scans::keep_clean(scan_dir());
    std::thread::Builder::new()
        .name("local-scan".into())
        .spawn(move || Scanner::new(shared).run(eve_settings_dir))
        .expect("spawn local-scan thread");
}

/// Who listens to how many hostiles are in Local, by the system's index in
/// the universe.
static LOCALS: Mutex<Option<UnboundedSender<BTreeMap<usize, u32>>>> = Mutex::new(None);

/// How many hostiles the Local of each system has that a client shows now,
/// while there's an alert for it: once a second, in place of who listened
/// before.
pub fn locals() -> UnboundedReceiver<BTreeMap<usize, u32>> {
    let (send, receive) = unbounded();
    *lock(&LOCALS) = Some(send);
    receive
}

/// All of a system see the same Local: the most that any of them has, as one
/// may be covered.
fn most(locals: impl IntoIterator<Item = (usize, u32)>) -> BTreeMap<usize, u32> {
    let mut most = BTreeMap::new();
    for (system, hostiles) in locals {
        let there: &mut u32 = most.entry(system).or_default();
        *there = hostiles.max(*there);
    }
    most
}

/// A threat, as it's told of.
struct Told<'a> {
    watch: Watch,
    /// The system, or the character who saw it if that isn't known.
    place: &'a str,
    #[cfg_attr(not(unix), allow(dead_code))]
    known_system: bool,
    #[cfg_attr(not(unix), allow(dead_code))]
    count: u32,
    /// "3 hostiles", "2 entries on Combat".
    #[cfg_attr(not(unix), allow(dead_code))]
    what: String,
    /// How many of them are known to be rats.
    #[cfg_attr(not(unix), allow(dead_code))]
    rats: u32,
    /// Others were there already.
    #[cfg_attr(not(unix), allow(dead_code))]
    grows: bool,
    /// Who sees it.
    of: &'a [String],
    /// Only for the alerts that leave out rats: there's more than those.
    no_rats: bool,
}

/// What was done about it, for the panel.
#[cfg(unix)]
struct Done {
    /// The alerts, a sentence each.
    because: Vec<String>,
    /// They were resting: nothing was.
    held_back: bool,
    card: bool,
    /// Have the names read.
    names: bool,
    desktop: bool,
    urgency: Urgency,
}

#[derive(Default)]
struct ClientState {
    samples: Samples,
    /// Any frame, for either watcher.
    last_shot: Option<Instant>,
    /// When the character was last seen to enter a system.
    moved: Option<Instant>,
    /// Logged that the region misses the frame, once per frame size.
    warned_size: Option<(u32, u32)>,
    /// The region with the most hostile flags over the last `HOLD` (when,
    /// the crop, its flags): saved when an alert fires, to show what it
    /// was about.
    last_hit: Option<(Instant, RgbImage, Vec<detect::Flag>)>,
    /// See `ClientStatus::fresh_for`.
    fresh_for: Duration,
    grid: GridState,
}

/// A client's overview, as the grid scan sees it.
#[derive(Default)]
struct GridState {
    /// Entry counts while a tab that alerts is selected...
    samples: Samples,
    /// ...that tab, by its name.
    tab: Option<String>,
    /// The selected tab's line and its label, and when the label was read:
    /// read again when the line moves (another tab), or after `RELABEL`.
    label: Option<(overview::Line, Instant, Option<overview::Label>)>,
    last_shot: Option<Instant>,
    /// As `ClientState::warned_size`.
    warned_size: Option<(u32, u32)>,
    /// The region with the most entries over the last `HOLD` (when, the
    /// crop, the boxes): saved when an alert fires.
    last_hit: Option<(Instant, RgbImage, Vec<detect::Flag>)>,
    /// The last one in which rats were told apart.
    #[cfg(unix)]
    read: Option<rats::Reading>,
}

impl GridState {
    /// What the tab that alerts lists, with the rats told apart if they're to
    /// be left out. None if that wasn't seen lately.
    fn count(&self, no_rats: bool) -> Option<Count> {
        let is_fresh = |at: Instant| at.elapsed() < GRID_CAPTURE + STALE;
        #[cfg(unix)]
        if no_rats {
            return self.reading().map(|r| r.count);
        }
        let _ = no_rats;
        let count = || self.samples.count().map(Count::untold);
        self.last_shot
            .filter(|at| is_fresh(*at))
            .and_then(|_| count())
    }

    /// The last one of the tab that alerts, if it's not old.
    #[cfg(unix)]
    fn reading(&self) -> Option<&rats::Reading> {
        let is_now = |r: &&rats::Reading| {
            r.at.elapsed() < GRID_CAPTURE + STALE && self.tab.as_ref() == Some(&r.tab)
        };
        self.read.as_ref().filter(is_now)
    }
}

impl ClientState {
    fn fresh(&self) -> bool {
        self.last_shot
            .is_some_and(|t| t.elapsed() < self.fresh_for.max(STALE))
    }
}

struct Scanner {
    shared: Arc<Shared>,
    clients: HashMap<String, ClientState>,
    alerts: Alerts,
    grid_alerts: grid_alerts::Alerts,
    /// For those that leave out rats, which tells them apart.
    no_rats: grid_alerts::Alerts,
    #[cfg(unix)]
    rats: Option<rats::Reader>,
    judge: Judge,
    /// Once EVE's settings are found.
    overviews: Option<flag_colours::Overviews>,
    /// How many alerts there were.
    #[cfg(unix)]
    told: u64,
    /// System -> rounds so far, to rotate which of its clients is captured.
    turns: HashMap<String, usize>,
    /// Reads the names, apart.
    #[cfg(unix)]
    who: who::Feed,
    /// Tells an empty overview. Loaded when there's first something on one.
    #[cfg(unix)]
    nothing: OnceCell<Option<Nothing>>,
}

impl Scanner {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            clients: HashMap::new(),
            alerts: Alerts::default(),
            grid_alerts: grid_alerts::Alerts::default(),
            no_rats: grid_alerts::Alerts::default(),
            #[cfg(unix)]
            rats: None,
            judge: Judge::default(),
            overviews: None,
            #[cfg(unix)]
            told: 0,
            turns: HashMap::new(),
            #[cfg(unix)]
            who: who::Feed::default(),
            #[cfg(unix)]
            nothing: OnceCell::new(),
        }
    }

    fn run(mut self, eve_settings_dir: Option<PathBuf>) {
        let mut tracker = loop {
            match Layout::discover(eve_settings_dir.as_deref()) {
                Ok(layout) => {
                    let dir = SystemTracker::chatlogs_dir(&layout.logs);
                    self.overviews = Some(flag_colours::Overviews::new(layout));
                    println!("Local scan: following Local chat logs in {}", dir.display());
                    break SystemTracker::new(dir);
                }
                Err(e) => {
                    eprintln!("Local scan: {e}; retrying in {}s", RETRY.as_secs());
                    std::thread::sleep(RETRY);
                }
            }
        };

        let (tx, shots) = std::sync::mpsc::channel::<Shot>();
        let mut capture_tried = false;
        let mut last_reload = Instant::now();
        let mut last_check = Instant::now();
        let mut last_turn = Instant::now();
        let mut turn_gap = CAPTURE;
        loop {
            if last_reload.elapsed() >= RELOAD {
                last_reload = Instant::now();
                self.shared.reload(|| Config::load().ok());
                let local = self.shared.watching(Watch::Local);
                if let Some(overviews) = self.overviews.as_mut().filter(|_| local) {
                    overviews.refresh();
                }
                #[cfg(unix)]
                if Watch::ALL.map(|w| self.shared.reads(w)).contains(&true) {
                    self.who.start(&self.shared);
                }
            }
            self.forget_what_is_off();
            if !capture_tried && self.shared.wanted() {
                capture_tried = true;
                self.start_capture(tx.clone());
            }

            if let Ok(shot) = shots.recv_timeout(Duration::from_millis(50)) {
                self.on_shot(shot, &tracker);
            }
            #[cfg(unix)]
            self.take_readings(&tracker);

            if last_turn.elapsed() >= turn_gap {
                last_turn = Instant::now();
                turn_gap = capture_gap();
                self.take_turns(&tracker);
            }

            if last_check.elapsed() >= CHECK {
                last_check = Instant::now();
                for change in tracker.poll() {
                    println!("Local scan: {} is in {}", change.character, change.system);
                    if let Some(client) = self.clients.get_mut(&change.character) {
                        client.moved = Some(Instant::now());
                    }
                    if let Some(s) = lock(&self.shared.status).get_mut(&change.character) {
                        s.system = Some(change.system.clone());
                    }
                    if let Some(s) = lock(&self.shared.grid_status).get_mut(&change.character) {
                        s.system = Some(change.system.clone());
                    }
                }
                self.check_all(&tracker);
            }
        }
    }

    /// Alert for all that's new, in Local and on the overviews.
    fn check_all(&mut self, tracker: &SystemTracker) {
        self.check(tracker);
        self.check_grid(false, tracker);
        // Also without a reading: there's none if nobody can read.
        self.check_grid(true, tracker);
        self.tell_locals(tracker);
    }

    #[cfg(unix)]
    fn start_capture(&mut self, tx: std::sync::mpsc::Sender<Shot>) {
        use crate::window_manager::{detect_display_server, DisplayServer};
        if detect_display_server() != DisplayServer::Wayland {
            eprintln!("Local scan: only Wayland sessions are supported for now");
            return;
        }
        match capture_wayland::spawn(Arc::clone(&self.shared), tx) {
            Ok(()) => {
                self.shared.capturing.store(true, Ordering::Relaxed);
                println!("Local scan: capturing EVE clients");
            }
            Err(e) => {
                self.shared.cant_capture.store(true, Ordering::Relaxed);
                eprintln!("Local scan: can't capture EVE clients: {e:#}");
            }
        }
    }

    #[cfg(not(unix))]
    fn start_capture(&mut self, _tx: std::sync::mpsc::Sender<Shot>) {
        eprintln!("Local scan: not supported on this platform yet");
    }

    fn on_shot(&mut self, shot: Shot, tracker: &SystemTracker) {
        let state = self.clients.entry(shot.character.clone()).or_default();
        let now = Instant::now();
        state.last_shot = Some(now);
        if shot.local.is_none() && !self.shared.watching(Watch::Local) {
            // Old by the time it's watched again.
            state.samples.clear();
        }
        let system = tracker.system_of(&shot.character).map(str::to_string);
        let flags = shot
            .local
            .as_ref()
            .map(|crop| self.on_local(&shot.character, shot.size, crop, system.clone(), now));
        let marks = shot
            .grid
            .as_ref()
            .map(|crop| self.on_grid(&shot.character, shot.size, crop, system, now));
        #[cfg(unix)]
        self.read_names(&shot, flags.as_ref(), marks.as_ref(), tracker);
        if let Some(full) = &shot.full {
            let stamp = LocalTime::now().file_stamp();
            save_snapshot(
                &shot.character,
                &stamp,
                full,
                shot.local.as_ref(),
                flags.flatten(),
            );
            if let (
                Some(Crop {
                    image: Some(crop), ..
                }),
                Some(Some(marks)),
            ) = (&shot.grid, &marks)
            {
                let name = format!("scan-grid-{}-{stamp}-snapshot", shot.character);
                save_region(&name, crop, marks, false);
            }
        }
    }

    /// After an alert, have the names of the next frames read as well:
    /// `flags` and `marks` are what was found in them.
    #[cfg(unix)]
    fn read_names(
        &mut self,
        shot: &Shot,
        flags: Option<&Option<Vec<detect::Flag>>>,
        marks: Option<&Option<Vec<detect::Flag>>>,
        tracker: &SystemTracker,
    ) {
        let character = &shot.character;
        let alerting = || {
            let status = lock(&self.shared.grid_status);
            let view = status.get(character).map(|s| &s.view);
            matches!(view, Some(GridView::Tab { alert: true, .. }))
        };
        // The tab's line is the first of the marks.
        let marks = marks.filter(|_| alerting());
        let marks = marks.and_then(|m| m.as_ref()?.get(1..));
        let flags = flags.and_then(|f| f.as_deref());
        let seen = [
            (Watch::Local, &shot.local, flags),
            (Watch::Grid, &shot.grid, marks),
        ];
        for (watch, crop, rows) in seen {
            let crop = crop.as_ref().filter(|c| !c.trial);
            let (Some(image), Some(rows)) = (crop.and_then(|c| c.image.as_ref()), rows) else {
                continue;
            };
            if self.shared.reads(watch) && self.who.is_open(watch, character) {
                let clients = self.played(tracker);
                self.who.saw(watch, character, image, rows, clients);
            }
        }
    }

    /// The characters played on this computer.
    #[cfg(unix)]
    fn played(&self, tracker: &SystemTracker) -> Vec<String> {
        let windows = lock(&self.shared.windows).clone();
        let played = self.clients.keys().chain(tracker.characters()).cloned();
        windows.into_iter().chain(played).collect()
    }

    /// Do what the alerts say about a threat, at once: nothing here waits.
    /// `title` and `body` are for the desktop.
    fn alert(&mut self, told: &Told, title: &str, body: &str, tracker: &SystemTracker) {
        let settings = lock(&self.shared.alerts).clone();
        // Each character has its own grid.
        let places = match told.watch {
            Watch::Local => vec![told.place.to_string()],
            Watch::Grid => told.of.to_vec(),
        };
        let does = (self.judge).judge(&settings, told.watch, told.no_rats, &places, Instant::now());
        let Some(does) = does else {
            #[cfg(unix)]
            self.rested(
                told,
                judge::reasons(&settings, told.watch, told.no_rats),
                tracker,
            );
            return;
        };
        // Where there's no panel to show ours, the desktop's takes its place.
        let popup = does.popup && has_cards();
        if does.desktop || (does.popup && !popup) {
            notify::send(title, body, does.urgency);
        }
        if let Some(cue) = &does.sound {
            let volume = cue.volume.unwrap_or(settings.volume);
            let problem = sound::play(&cue.sound, volume);
            if !does.popup && !does.desktop {
                // All there is: what it's about is said if it isn't heard.
                let (title, body) = (title.to_string(), body.to_string());
                let heard = move || {
                    if futures::executor::block_on(problem).is_ok() {
                        notify::send(&title, &body, does.urgency);
                    }
                };
                let _ = std::thread::Builder::new().spawn(heard);
            }
        }
        #[cfg(unix)]
        self.tell_panel(
            told,
            Done {
                because: does.because,
                held_back: false,
                card: popup,
                // Only where the notification they were chosen for shows.
                names: does.names && popup,
                desktop: does.desktop,
                urgency: does.urgency,
            },
            tracker,
        );
        #[cfg(not(unix))]
        let _ = tracker;
    }

    /// A threat that nothing was done about, as the alerts for it rest: the
    /// Intel window has it all the same.
    #[cfg(unix)]
    fn rested(&mut self, told: &Told, because: Vec<String>, tracker: &SystemTracker) {
        if because.is_empty() {
            return;
        }
        let done = Done {
            because,
            held_back: true,
            card: false,
            names: false,
            desktop: false,
            urgency: Urgency::Normal,
        };
        self.tell_panel(told, done, tracker);
    }

    /// Have the panel keep it in the Intel window, and show a card if it's to, and
    /// the names read of those it's about.
    #[cfg(unix)]
    fn tell_panel(&mut self, told: &Told, done: Done, tracker: &SystemTracker) {
        let watch = told.watch;
        let hit = |character: &str| {
            let client = self.clients.get(character)?;
            let hit = match watch {
                Watch::Local => &client.last_hit,
                Watch::Grid => &client.grid.last_hit,
            };
            let (_, crop, boxes) = hit.as_ref()?;
            let rows = match watch {
                Watch::Local => &boxes[..],
                // Without the tab's line.
                Watch::Grid => boxes.get(1..)?,
            };
            Some((crop, rows))
        };
        let hits = (told.of.iter()).filter_map(|c| Some((c, hit(c)?)));
        let best = hits.max_by_key(|(_, hit)| hit.1.len());
        let seen_by = best.map(|(c, _)| c).or(told.of.first());
        let Some(seen_by) = seen_by.cloned() else {
            return;
        };
        self.told += 1;
        let told_of = who::Told {
            alert: self.told,
            watch,
            place: told.place.to_string(),
            known_system: told.known_system,
            seen_by: seen_by.clone(),
            time: crate::intel::positions::now(),
            count: told.count,
            what: told.what.clone(),
            rats: told.rats,
            names: done.names,
            because: done.because,
            grows: told.grows,
            held_back: done.held_back,
            card: done.card,
            desktop: done.desktop,
            urgency: done.urgency,
        };
        who::tell(who::News::Counted(told_of.clone()));
        let is_read = done.names || (watch == Watch::Grid && done.card);
        let Some((_, seen)) = best.filter(|_| is_read) else {
            return;
        };
        // All of a system see the same Local, but each its own grid.
        let of = match watch {
            Watch::Local => told.of.to_vec(),
            Watch::Grid => vec![seen_by],
        };
        let clients = self.played(tracker);
        self.who.alerted(told_of, of, Some(seen), clients);
    }

    /// Count the hostile flags in a client's Local crop; returns them.
    fn on_local(
        &mut self,
        character: &str,
        size: (u32, u32),
        crop: &Crop,
        system: Option<String>,
        now: Instant,
    ) -> Option<Vec<detect::Flag>> {
        let rule = (self.overviews.as_ref()).map_or_else(Default::default, |o| o.rule(character));
        let state = self.clients.get_mut(character)?;
        let flags = (crop.image.as_ref()).map(|image| detect::hostile_flags(image, &rule));
        match &flags {
            // The picker's box doesn't feed the alerts.
            Some(_) if crop.trial => state.samples.clear(),
            Some(flags) => {
                state.samples.push(now, flags.len() as u32);
                state.warned_size = None;
                let better = match &state.last_hit {
                    Some((at, _, best)) => flags.len() >= best.len() || at.elapsed() > HOLD,
                    None => true,
                };
                if let (false, true, Some(image)) = (flags.is_empty(), better, &crop.image) {
                    state.last_hit = Some((now, image.clone(), flags.clone()));
                }
            }
            None => {
                state.samples.clear();
                if state.warned_size != Some(size) {
                    state.warned_size = Some(size);
                    eprintln!(
                        "Local scan '{character}': no Local region inside its {}x{} frame",
                        size.0, size.1
                    );
                }
            }
        }
        lock(&self.shared.status).insert(
            character.to_string(),
            ClientStatus {
                system,
                threats: flags.as_ref().map(|f| f.len() as u32),
                flags: flags
                    .iter()
                    .flatten()
                    .map(|f| to_client(f, crop.scale))
                    .collect(),
                last_shot: now,
                fresh_for: state.fresh_for.max(STALE),
            },
        );
        flags
    }

    /// Read a client's overview crop; returns what it found, boxed.
    fn on_grid(
        &mut self,
        character: &str,
        size: (u32, u32),
        crop: &Crop,
        system: Option<String>,
        now: Instant,
    ) -> Option<Vec<detect::Flag>> {
        let settings = self.shared.grid_settings();
        let mut picked = 0;
        let state = &mut self.clients.get_mut(character)?.grid;
        state.last_shot = Some(now);
        // The picker's box is where the tabs get set up: the line may be
        // anywhere in it. Set up, it is at its row; not set up, nothing
        // is read.
        let at = match (crop.trial, crop.region.and_then(|r| r.tab_line)) {
            (true, _) => Some(None),
            (false, Some(y)) => Some(Some((y as f32 * crop.scale.1).round() as u32)),
            (false, None) => None,
        };
        let reading = crop
            .image
            .as_ref()
            .zip(at)
            .map(|(image, at)| overview::read(image, at));
        #[cfg(unix)]
        let reading = (crop.image.as_ref().zip(reading))
            .map(|(image, r)| without_lookalikes(image, r, &self.nothing));
        let marks: Option<Vec<detect::Flag>> = crop
            .image
            .as_ref()
            .zip(reading.as_ref())
            .map(|(image, r)| overview_marks(r, image.width()));
        let view = match (&crop.image, &reading) {
            (None, _) => GridView::Outside,
            (Some(_), None) => GridView::NotSetUp,
            (Some(_), Some(overview::Reading::NoTab)) => GridView::NoTab,
            (Some(image), Some(overview::Reading::Tab { line, entries })) => {
                // In the picker's box, the tabs are its strip, as Apply
                // would set them up; otherwise those set up.
                let tabs = if crop.trial {
                    let strip = strip_tabs(image, line, crop.scale);
                    picked = strip.len();
                    let tabs = merge_tabs(&settings.tabs, &strip);
                    if let Some(region) = crop.region {
                        let row = (line.y as f32 / crop.scale.1).round() as u32;
                        lock(&self.shared.picked_tabs)
                            .insert(character.to_string(), (region, row, strip));
                    }
                    tabs
                } else {
                    settings.tabs.clone()
                };
                let middle = (line.x as f32 + line.width as f32 / 2.0) / crop.scale.0;
                match tab_at(&tabs, middle) {
                    None => GridView::UnknownTab,
                    Some(index) => {
                        let name = tab_name(&tabs, index);
                        // Its label, as read when the line got there or
                        // last `RELABEL`: still the tab's look?
                        let changed = !crop.trial && {
                            let label = match state.label {
                                Some((l, at, label)) if l == *line && at.elapsed() < RELABEL => {
                                    label
                                }
                                _ => {
                                    let label = overview::label(image, line);
                                    state.label = Some((*line, now, label));
                                    label
                                }
                            };
                            label
                                .zip(tab_label(&tabs[index]))
                                .is_some_and(|(seen, set_up)| !seen.matches(&set_up))
                        };
                        if changed {
                            GridView::Changed { index, name }
                        } else {
                            GridView::Tab {
                                index,
                                alert: alerts_on(&tabs, index),
                                name,
                                entries: entries.len() as u32,
                            }
                        }
                    }
                }
            }
        };
        // Another tab: its counts start over.
        let tab = match &view {
            GridView::Tab { name, .. } => Some(name.clone()),
            _ => None,
        };
        if state.tab != tab {
            state.samples.clear();
            state.tab = tab;
        }
        match &view {
            GridView::Tab {
                alert: true,
                entries,
                ..
            } if !crop.trial => {
                let n = *entries;
                state.samples.push(now, n);
                // The boxes are the tab's line and then the entries.
                let better = match &state.last_hit {
                    Some((at, _, best)) => n as usize + 1 >= best.len() || at.elapsed() > HOLD,
                    None => true,
                };
                if let (true, true, Some(image)) = (n > 0, better, &crop.image) {
                    let boxes = marks.clone().unwrap_or_default();
                    state.last_hit = Some((now, image.clone(), boxes));
                }
                #[cfg(unix)]
                if let (true, Some(image), Some(tab)) =
                    (self.shared.grid_alerting(true), &crop.image, &state.tab)
                {
                    let look = rats::Look {
                        character: character.to_string(),
                        tab: tab.clone(),
                        picture: image.clone(),
                        boxes: marks.clone().unwrap_or_default(),
                    };
                    let reader = self.rats.get_or_insert_with(rats::Reader::start);
                    if let Err(look) = reader.read(look) {
                        // Nobody reads: everything alerts.
                        self.rats = None;
                        state.read = Some(rats::Reading::untold(look));
                    }
                }
            }
            // A tab that doesn't alert, no tab, or the picker's box.
            _ => state.samples.clear(),
        }
        if view == GridView::Outside {
            if state.warned_size != Some(size) {
                state.warned_size = Some(size);
                eprintln!(
                    "Grid scan '{character}': no overview region inside its {}x{} frame",
                    size.0, size.1
                );
            }
        } else {
            state.warned_size = None;
        }
        lock(&self.shared.grid_status).insert(
            character.to_string(),
            GridStatus {
                system,
                view,
                picked,
                marks: marks
                    .iter()
                    .flatten()
                    .map(|f| to_client(f, crop.scale))
                    .collect(),
                last_shot: now,
            },
        );
        marks
    }

    /// Pick which clients the grabber skips this round. Every client in a
    /// system sees the same Local, so each system's clients take turns: one
    /// is captured every `CAPTURE` or so, a different one each time (which also
    /// varies the space scene behind the translucent window). A client
    /// whose frames stopped (minimized) never sits out, so it is noticed
    /// when they come back; the picker's box is shown in every client.
    fn take_turns(&mut self, tracker: &SystemTracker) {
        let mut systems: HashMap<&str, Vec<&String>> = HashMap::new();
        for character in self.clients.keys() {
            if let Some(system) = tracker.system_of(character) {
                systems.entry(system).or_default().push(character);
            }
        }
        let live: HashSet<String> = systems.keys().map(|s| s.to_string()).collect();
        let mut resting = HashSet::new();
        let mut fresh_for = HashMap::new();
        let trial = self.shared.trial(Watch::Local).is_some();
        for (system, mut members) in systems {
            members.sort();
            let window =
                (CAPTURE + Duration::from_millis(JITTER_MS)) * members.len() as u32 + STALE;
            for &m in &members {
                fresh_for.insert(m.clone(), window);
            }
            let healthy: Vec<&String> = members
                .into_iter()
                .filter(|m| {
                    self.clients[*m]
                        .last_shot
                        .is_some_and(|t| t.elapsed() < window)
                })
                .collect();
            if trial || healthy.len() < 2 {
                continue;
            }
            let turn = self.turns.entry(system.to_string()).or_default();
            *turn = turn.wrapping_add(1);
            let watcher = healthy[*turn % healthy.len()];
            resting.extend(healthy.into_iter().filter(|m| *m != watcher).cloned());
        }
        self.turns.retain(|system, _| live.contains(system));
        for (character, c) in &mut self.clients {
            c.fresh_for = fresh_for.get(character).copied().unwrap_or(STALE);
        }
        let mut status = lock(&self.shared.status);
        for (character, s) in status.iter_mut() {
            s.fresh_for = fresh_for.get(character).copied().unwrap_or(STALE);
        }
        drop(status);
        *lock(&self.shared.resting) = resting;
    }

    /// Tell the map who's in Local. Nothing while it isn't watched: what it
    /// has isn't how it is now, then.
    fn tell_locals(&mut self, tracker: &SystemTracker) {
        let listener = lock(&LOCALS);
        let Some(listener) = listener.as_ref() else {
            return;
        };
        let is_on = self.shared.alerting(Watch::Local) && self.shared.trial(Watch::Local).is_none();
        // What was seen lately may be the last system's.
        let settled = |c: &ClientState| c.moved.is_none_or(|at| at.elapsed() > ARRIVING);
        let read = self.clients.iter().filter(|(_, c)| c.fresh() && settled(c));
        let read = read.filter_map(|(character, c)| {
            let system = eve_data::universe().find(tracker.system_of(character)?)?;
            Some((system, c.samples.count()?))
        });
        let locals = if is_on { most(read) } else { BTreeMap::new() };
        let _ = listener.unbounded_send(locals);
    }

    /// What was seen for alerts that are off now: on again, they tell of who's
    /// there as after a start, and not of who left meanwhile. The picker's box
    /// turns none off.
    fn forget_what_is_off(&mut self) {
        if !self.shared.alerting(Watch::Local) {
            self.alerts = Alerts::default();
            for client in self.clients.values_mut() {
                client.samples.clear();
                client.last_hit = None;
            }
        }
        if !self.shared.alerting(Watch::Grid) {
            for client in self.clients.values_mut() {
                client.grid.samples.clear();
                client.grid.last_hit = None;
            }
        }
        if !self.shared.grid_alerting(false) {
            self.grid_alerts = grid_alerts::Alerts::default();
        }
        if !self.shared.grid_alerting(true) {
            self.no_rats = grid_alerts::Alerts::default();
            #[cfg(unix)]
            for client in self.clients.values_mut() {
                client.grid.read = None;
            }
        }
        self.judge.forget_what_is_off(&lock(&self.shared.alerts));
    }

    fn check(&mut self, tracker: &SystemTracker) {
        self.clients
            .retain(|_, c| c.last_shot.is_some_and(|t| t.elapsed() < GONE));
        lock(&self.shared.status).retain(|name, _| self.clients.contains_key(name));
        lock(&self.shared.grid_status).retain(|name, _| self.clients.contains_key(name));
        if !self.shared.alerting(Watch::Local) || self.shared.trial(Watch::Local).is_some() {
            return;
        }
        let mut clients: Vec<Client> = self
            .clients
            .iter()
            .map(|(character, c)| Client {
                character: character.clone(),
                system: tracker.system_of(character).map(str::to_string),
                threats: c.fresh().then(|| c.samples.count()).flatten(),
            })
            .collect();
        clients.sort_by(|a, b| a.character.cmp(&b.character));
        for alert in self.alerts.update(&clients, Instant::now()) {
            let body = if alert.known_system {
                format!(
                    "{} in {} ({})",
                    threats_label(alert.threats),
                    alert.place,
                    alert.characters.join(", ")
                )
            } else {
                format!(
                    "{} in {}'s Local",
                    threats_label(alert.threats),
                    alert.place
                )
            };
            println!("Local scan: danger in local: {body}");
            let told = Told {
                watch: Watch::Local,
                place: &alert.place,
                known_system: alert.known_system,
                count: alert.threats,
                what: threats_label(alert.threats),
                rats: 0,
                grows: alert.grows,
                of: &alert.characters,
                no_rats: false,
            };
            self.alert(&told, "Danger in Local", &body, tracker);
            let stamp = LocalTime::now().file_stamp();
            for character in &alert.characters {
                if let Some((_, crop, flags)) = self
                    .clients
                    .get(character)
                    .and_then(|c| c.last_hit.as_ref())
                {
                    let name = format!("scan-local-{character}-{stamp}-alert");
                    save_region(&name, crop, flags, true);
                }
            }
        }
    }

    /// Take what was read, and alert at once if there's more than rats.
    #[cfg(unix)]
    fn take_readings(&mut self, tracker: &SystemTracker) {
        let readings = self.rats.as_ref().map(rats::Reader::readings);
        let mut is_new = false;
        for reading in readings.into_iter().flatten() {
            if let Some(client) = self.clients.get_mut(&reading.character) {
                client.grid.read = Some(reading);
                is_new = true;
            }
        }
        if is_new {
            self.check_grid(true, tracker);
        }
    }

    /// Alert for what's new on the overviews: the alerts that leave out rats,
    /// or the others.
    fn check_grid(&mut self, no_rats: bool, tracker: &SystemTracker) {
        #[cfg(unix)]
        if no_rats {
            let mut readings = self.clients.values().filter_map(|c| c.grid.reading());
            let is_untold = readings.any(|r| r.count.all > 0 && !r.is_told);
            let rats_untold = &self.shared.rats_untold;
            rats_untold.store(is_untold, Ordering::Relaxed);
        }
        if !self.shared.grid_alerting(no_rats) || self.shared.trial(Watch::Grid).is_some() {
            return;
        }
        let mut clients: Vec<grid_alerts::Client> = self
            .clients
            .iter()
            .map(|(character, c)| grid_alerts::Client {
                character: character.clone(),
                system: tracker.system_of(character).map(str::to_string),
                tab: c.grid.tab.clone(),
                entries: c.grid.count(no_rats),
            })
            .collect();
        clients.sort_by(|a, b| a.character.cmp(&b.character));
        let alerts = match no_rats {
            true => &mut self.no_rats,
            false => &mut self.grid_alerts,
        };
        for alert in alerts.update(&clients, Instant::now()) {
            let what = match &alert.tab {
                Some(tab) => format!("{} on {tab}", alert.entries.words()),
                None => alert.entries.words(),
            };
            let body = if alert.known_system {
                format!(
                    "{what} in {} ({})",
                    alert.place,
                    alert.characters.join(", ")
                )
            } else {
                format!("{what}, {}'s grid", alert.place)
            };
            println!("Grid scan: new on grid: {body}");
            let told = Told {
                watch: Watch::Grid,
                place: &alert.place,
                known_system: alert.known_system,
                count: alert.entries.all,
                what,
                rats: alert.entries.rats,
                grows: alert.grows,
                of: &alert.characters,
                no_rats,
            };
            self.alert(&told, "New on grid", &body, tracker);
            let stamp = LocalTime::now().file_stamp();
            for character in &alert.characters {
                if let Some((_, crop, boxes)) = self
                    .clients
                    .get(character)
                    .and_then(|c| c.grid.last_hit.as_ref())
                {
                    let name = format!("scan-grid-{character}-{stamp}-alert");
                    save_region(&name, crop, boxes, true);
                }
            }
        }
    }
}

/// A box in crop pixels as (x, y, width, height) in client window units.
fn to_client(f: &detect::Flag, (sx, sy): (f32, f32)) -> [f32; 4] {
    [
        f.x as f32 / sx,
        f.y as f32 / sy,
        f.width as f32 / sx,
        f.height as f32 / sy,
    ]
}

/// `reading` without its entries when the overview says that there are none.
#[cfg(unix)]
fn without_lookalikes(
    image: &RgbImage,
    mut reading: overview::Reading,
    nothing: &OnceCell<Option<Nothing>>,
) -> overview::Reading {
    if let overview::Reading::Tab { line, entries } = &mut reading {
        let says_so = || nothing.get_or_init(Nothing::load).as_ref();
        if !entries.is_empty() && says_so().is_some_and(|n| n.is_in(image, line)) {
            entries.clear();
        }
    }
    reading
}

/// What an overview reading found, as boxes in its crop: the selected
/// tab's line, then each entry across the crop's `width`.
fn overview_marks(reading: &overview::Reading, width: u32) -> Vec<detect::Flag> {
    match reading {
        overview::Reading::NoTab => Vec::new(),
        overview::Reading::Tab { line, entries, .. } => std::iter::once(detect::Flag {
            x: line.x,
            y: line.y,
            width: line.width,
            height: 1,
        })
        .chain(entries.iter().map(|b| detect::Flag {
            x: 1,
            y: b.y,
            width: width.saturating_sub(2),
            height: b.height,
        }))
        .collect(),
    }
}

/// The tab strip above the selected tab's `line`, as tabs to set up.
fn strip_tabs(image: &RgbImage, line: &overview::Line, (sx, _): (f32, f32)) -> Vec<SeenTab> {
    let unit = |x: u32| (x as f32 / sx).round() as u32;
    overview::tab_labels(image, line)
        .iter()
        .filter_map(|l| {
            Some(SeenTab {
                label: overview::label(image, l)?,
                span: [unit(l.x), unit(l.x + l.width)],
                picture: overview::label_picture(image, l)?,
            })
        })
        .collect()
}

/// The tabs set up from `strip`, left to right: one saved before (the
/// same look) keeps its name and Alert tick.
pub fn merge_tabs(saved: &[OverviewTab], strip: &[SeenTab]) -> Vec<OverviewTab> {
    let mut left: Vec<&OverviewTab> = saved.iter().collect();
    strip
        .iter()
        .map(|t| {
            let old = left
                .iter()
                .enumerate()
                .filter_map(|(i, o)| Some((i, tab_label(o)?)))
                .filter(|(_, l)| l.matches(&t.label))
                .min_by_key(|(_, l)| l.distance(&t.label))
                .map(|(i, _)| left.remove(i));
            OverviewTab {
                name: old.map(|o| o.name.clone()).unwrap_or_default(),
                grid: t.label.grid_hex(),
                colour: t.label.colour,
                alert: old.is_some_and(|o| o.alert),
                version: overview::LABEL_VERSION,
                span: Some(t.span),
            }
        })
        .collect()
}

/// Which of the set-up `tabs` a selected tab's line is under: the one
/// whose label is over its `middle` (client window units from the
/// region's left), or the closest within `TAB_SLACK`.
fn tab_at(tabs: &[OverviewTab], middle: f32) -> Option<usize> {
    tabs.iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let [l, r] = t.span?.map(|x| x as f32);
            Some((i, (l - middle).max(middle - r).max(0.0)))
        })
        .filter(|&(_, off)| off <= TAB_SLACK)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// A tab's name in alerts: its own, or "Tab N" counting from the left.
pub fn tab_name(tabs: &[OverviewTab], index: usize) -> String {
    match tabs.get(index).map(|t| t.name.trim()) {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => format!("Tab {}", index + 1),
    }
}

/// A saved tab's look; `None` when it was read another way (an older
/// Dopamisk).
pub fn tab_label(t: &OverviewTab) -> Option<overview::Label> {
    (t.version == overview::LABEL_VERSION)
        .then(|| overview::Label::from_hex(&t.grid, t.colour))
        .flatten()
}

/// Whether new entries on the tab at `index` alert: the tabs ticked to
/// alert do; with none ticked, the first (leftmost) tab does.
fn alerts_on(tabs: &[OverviewTab], index: usize) -> bool {
    if tabs.iter().any(|t| t.alert) {
        tabs.get(index).is_some_and(|t| t.alert)
    } else {
        index == 0
    }
}

/// "1 entry", "3 entries".
pub fn entries_label(n: u32) -> String {
    match n {
        1 => "1 entry".to_string(),
        n => format!("{n} entries"),
    }
}

/// "1 hostile", "3 hostiles".
pub fn threats_label(n: u32) -> String {
    match n {
        1 => "1 hostile".to_string(),
        n => format!("{n} hostiles"),
    }
}

/// The scan directory, made if needed.
fn scan_files() -> Option<PathBuf> {
    let dir = scan_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Scan: can't create {}: {e}", dir.display());
        return None;
    }
    Some(dir)
}

/// Save a client's frame, and its Local region with the hostile flags
/// boxed.
fn save_snapshot(
    character: &str,
    stamp: &str,
    full: &RgbImage,
    local: Option<&Crop>,
    flags: Option<Vec<detect::Flag>>,
) {
    let Some(dir) = scan_files() else {
        return;
    };
    let path = dir.join(format!("scan-frame-{character}-{stamp}.png"));
    match full.save(&path) {
        Ok(()) => println!("Scan: saved {}", path.display()),
        Err(e) => eprintln!("Scan: can't save {}: {e}", path.display()),
    }
    scans::saved();
    if let (
        Some(Crop {
            image: Some(crop), ..
        }),
        Some(flags),
    ) = (local, flags)
    {
        save_region(
            &format!("scan-local-{character}-{stamp}-snapshot"),
            crop,
            &flags,
            false,
        );
    }
}

/// Save a client's region with what was found in it boxed (hostile flags,
/// overview entries), as `<name>.png` in the scan directory; with `raw`,
/// also as it was, without the boxes, as `<name>-raw.png` (the boxes hide
/// pixels the detectors looked at).
fn save_region(name: &str, crop: &RgbImage, flags: &[detect::Flag], raw: bool) {
    let Some(dir) = scan_files() else {
        return;
    };
    if raw {
        let path = dir.join(format!("{name}-raw.png"));
        if let Err(e) = crop.save(&path) {
            eprintln!("Scan: can't save {}: {e}", path.display());
        }
    }
    let mut boxed = crop.clone();
    for f in flags {
        draw_box(&mut boxed, f);
    }
    let path = dir.join(format!("{name}.png"));
    match boxed.save(&path) {
        Ok(()) => println!("Scan: saved {} ({} boxed)", path.display(), flags.len()),
        Err(e) => eprintln!("Scan: can't save {}: {e}", path.display()),
    }
    scans::saved();
}

/// A 1 px cyan outline one pixel outside `f`, clipped to the image.
fn draw_box(img: &mut RgbImage, f: &detect::Flag) {
    let cyan = image::Rgb([0, 255, 255]);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (x0, y0) = (f.x as i64 - 1, f.y as i64 - 1);
    let (x1, y1) = (f.x as i64 + f.width as i64, f.y as i64 + f.height as i64);
    let mut put = |x: i64, y: i64| {
        if (0..w).contains(&x) && (0..h).contains(&y) {
            img.put_pixel(x as u32, y as u32, cyan);
        }
    };
    for x in x0..=x1 {
        put(x, y0);
        put(x, y1);
    }
    for y in y0..=y1 {
        put(x0, y);
        put(x1, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::kind::Kind;
    #[cfg(unix)]
    use who::nothing::tests as written;

    /// How many entries an overview has, without EVE's font and with one.
    #[cfg(unix)]
    fn counts(picture: &RgbImage) -> [usize; 2] {
        [None, Some(written::nothing())].map(|nothing| {
            let reading = overview::read(picture, None);
            match without_lookalikes(picture, reading, &OnceCell::from(nothing)) {
                overview::Reading::Tab { entries, .. } => entries.len(),
                overview::Reading::NoTab => panic!("no tab"),
            }
        })
    }

    /// Streaks and specks behind the window, below the tabs.
    #[cfg(unix)]
    fn busy(mut picture: RgbImage) -> RgbImage {
        for (x, y, p) in picture.enumerate_pixels_mut().filter(|p| p.1 > 34) {
            let speck = (x * 7 + y * 31) % 211 == 0;
            let light = (x + 2 * y) / 9 % 5 * 6 + if speck { 90 } else { 0 };
            p.0 = p.0.map(|v| v.saturating_add(light as u8));
        }
        picture
    }

    #[cfg(unix)]
    #[test]
    fn nothing_found_means_no_entries() {
        for scene in [|p| p, busy] {
            // What looks like a row, and is one without the text.
            let mut picture = scene(overview::tests::overview(0, 1));
            assert_eq!(counts(&picture), [1, 1]);
            written::write(&mut picture, 30);
            assert_eq!(counts(&picture), [1, 0]);
            // Half of the text covered: it's not sure.
            for (_, _, p) in (picture.enumerate_pixels_mut())
                .filter(|(x, y, _)| *x > 140 && (82..110).contains(y))
            {
                p.0 = [40, 40, 40];
            }
            assert_eq!(counts(&picture), [1, 1]);
        }
    }

    fn tab(name: &str, label: overview::Label, alert: bool, version: u32) -> OverviewTab {
        OverviewTab {
            name: name.into(),
            grid: label.grid_hex(),
            colour: label.colour,
            alert,
            version,
            span: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn without_a_reader_all_entries_alert() {
        use crate::alerts::rules::{BuiltIn, Rule, Threat, When};
        let _one = lock(&who::ONE_TEST);
        let picture = overview::tests::overview(0, 2);
        let overview::Reading::Tab { line, .. } = overview::read(&picture, None) else {
            panic!("no tab");
        };
        let label = overview::label(&picture, &line).unwrap();
        let mut combat = tab("Combat", label, true, overview::LABEL_VERSION);
        combat.span = Some([line.x, line.x + line.width]);
        let when = When::Threat(Threat {
            of: vec![Watch::Grid],
            no_rats: true,
            ..Default::default()
        });
        // It only tells the Intel window: no sound, no card.
        let mut rule = Rule::new(when, BuiltIn::Alarm);
        (rule.sound, rule.popup, rule.desktop) = (None, false, false);
        let mut config = Config::build_default(1920, 1080);
        config.grid_scan.tabs = vec![combat];
        config.alerts.rules = vec![rule];
        let mut scanner = Scanner::new(Arc::new(Shared::new(&config)));
        let tracker = SystemTracker::new(PathBuf::new());
        let region = ScanRegion {
            x: 0,
            y: 0,
            width: picture.width(),
            height: picture.height(),
            client: None,
            tab_line: Some(line.y),
        };
        scanner.rats = Some(rats::Reader::gone());
        let shot = Shot {
            character: "Mia Hart".into(),
            size: picture.dimensions(),
            local: None,
            grid: Some(Crop {
                image: Some(picture),
                scale: (1.0, 1.0),
                trial: false,
                region: Some(region),
            }),
            full: None,
        };
        scanner.on_shot(shot, &tracker);
        // No picture of it is to be saved.
        scanner.clients.get_mut("Mia Hart").unwrap().grid.last_hit = None;
        scanner.check_all(&tracker);
        assert_eq!(scanner.told, 1);
        let is_untold = |scanner: &Scanner| scanner.shared.rats_untold.load(Ordering::Relaxed);
        assert!(is_untold(&scanner));

        // Another client's that's read doesn't hide that.
        let read = |is_told| {
            let mut client = ClientState {
                last_shot: Some(Instant::now()),
                ..Default::default()
            };
            client.grid.tab = Some("Combat".into());
            client.grid.read = Some(rats::Reading {
                character: String::new(),
                tab: "Combat".into(),
                at: Instant::now(),
                count: Count::untold(1),
                is_told,
            });
            client
        };
        scanner.clients.insert("Jane Example".into(), read(true));
        scanner.check_all(&tracker);
        assert!(is_untold(&scanner));
        scanner.clients.insert("Mia Hart".into(), read(true));
        scanner.check_all(&tracker);
        assert!(!is_untold(&scanner));
    }

    #[test]
    fn what_the_panel_says_of_alerts_counts_before_the_file_has_it() {
        let mut file = Config::build_default(1920, 1080);
        let shared = Shared::new(&file);
        let is_on = || lock(&shared.alerts).is_kind_on(Kind::Threat);
        // Written without a panel, and by hand.
        for on in [false, true] {
            file.alerts.switch_kind(Kind::Threat, on);
            shared.set_alerts(&file.alerts, false);
            assert_eq!(is_on(), on);
            shared.reload(|| Some(file.clone()));
            assert_eq!(is_on(), on);
        }
        file.alerts.switch_kind(Kind::Threat, false);
        shared.reload(|| Some(file.clone()));
        assert!(!is_on());
        // The file is behind the panel.
        let mut now = file.alerts.clone();
        now.switch_kind(Kind::Threat, true);
        shared.set_alerts(&now, true);
        file.local_scan.region = Some(ScanRegion {
            x: 12,
            y: 340,
            width: 420,
            height: 300,
            client: None,
            tab_line: None,
        });
        shared.reload(|| Some(file.clone()));
        assert!(is_on());
        assert!(shared.settings().has_region(), "the rest is read");
        shared.reload(|| None);
        assert!(is_on());
    }

    /// A scanner that sees one client, and how often it alerted. Its alerts only
    /// reach the Intel window: no sound, no card.
    #[cfg(unix)]
    struct Seen {
        scanner: Scanner,
        tracker: SystemTracker,
        alerts: AlertSettings,
    }

    #[cfg(unix)]
    impl Seen {
        fn new(no_rats: bool) -> Seen {
            use crate::alerts::rules::{BuiltIn, Rule, Threat, When};
            let when = When::Threat(Threat {
                of: Watch::ALL.to_vec(),
                no_rats,
                ..Default::default()
            });
            let mut rule = Rule::new(when, BuiltIn::Alarm);
            (rule.sound, rule.popup, rule.desktop) = (None, false, false);
            rule.repeat_secs = 600;
            let alerts = AlertSettings {
                rules: vec![rule],
                ..Default::default()
            };
            let shared = Shared::new(&Config::build_default(1920, 1080));
            let mut seen = Seen {
                scanner: Scanner::new(Arc::new(shared)),
                tracker: SystemTracker::new(PathBuf::new()),
                alerts,
            };
            let client = ClientState::default();
            seen.scanner.clients.insert("Mia Hart".into(), client);
            seen.tell();
            seen
        }

        /// The settings are as they are now.
        fn tell(&mut self) {
            self.scanner.shared.set_alerts(&self.alerts, true);
            self.scanner.forget_what_is_off();
        }

        fn off_and_on(&mut self, by_bell: bool) {
            for on in [false, true] {
                match by_bell {
                    true => self.alerts.switch_kind(Kind::Threat, on),
                    false => self.alerts.rules[0].enabled = on,
                }
                self.tell();
            }
        }

        /// So many hostiles are in Local, and this is on the overview.
        fn sees(&mut self, hostiles: u32, listed: Count) {
            let now = Instant::now();
            let client = self.scanner.clients.get_mut("Mia Hart").unwrap();
            client.last_shot = Some(now);
            client.samples.push(now, hostiles);
            client.grid.last_shot = Some(now);
            client.grid.tab = Some("Combat".into());
            client.grid.samples.push(now, listed.all);
            client.grid.read = Some(rats::Reading {
                character: "Mia Hart".into(),
                tab: "Combat".into(),
                at: now,
                count: listed,
                is_told: true,
            });
        }

        /// How many alerts go off now.
        fn alerts(&mut self) -> u64 {
            let before = self.scanner.told;
            self.scanner.forget_what_is_off();
            self.scanner.check_all(&self.tracker);
            self.scanner.told - before
        }
    }

    #[cfg(unix)]
    const PILOT: Count = Count {
        all: 3,
        ships: 1,
        rats: 2,
    };

    #[cfg(unix)]
    #[test]
    fn who_is_there_when_alerts_come_back_on_is_news() {
        let _one = lock(&who::ONE_TEST);
        let mut news = who::listen();
        for (no_rats, by_bell) in [(false, true), (false, false), (true, true), (true, false)] {
            let mut seen = Seen::new(no_rats);
            seen.sees(1, PILOT);
            assert_eq!(seen.alerts(), 2, "Local and the overview");
            assert_eq!(seen.alerts(), 0);
            // Within the pause of both.
            seen.off_and_on(by_bell);
            seen.sees(1, PILOT);
            assert_eq!(seen.alerts(), 2, "no_rats {no_rats}, by_bell {by_bell}");
            assert_eq!(seen.alerts(), 0);
        }
        let mut told_of = 0;
        while let Ok(news) = news.try_recv() {
            let who::News::Counted(told) = news else {
                continue;
            };
            assert!(!told.grows && !told.held_back, "{told:?}");
            told_of += 1;
        }
        assert_eq!(told_of, 16);
    }

    #[cfg(unix)]
    #[test]
    fn nobody_there_is_no_news_when_alerts_come_back_on() {
        let _one = lock(&who::ONE_TEST);
        let mut seen = Seen::new(true);
        seen.sees(1, PILOT);
        assert_eq!(seen.alerts(), 2);
        seen.off_and_on(true);
        // Before the first picture: who was seen before may have left.
        assert_eq!(seen.alerts(), 0);
        seen.sees(0, Count::default());
        assert_eq!(seen.alerts(), 0);
        // Rats alone, for an alert that leaves them out.
        seen.off_and_on(true);
        let (all, ships, rats) = (3, 0, 3);
        seen.sees(0, Count { all, ships, rats });
        assert_eq!(seen.alerts(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn who_is_there_is_told_of_once_while_alerts_stay_on() {
        let _one = lock(&who::ONE_TEST);
        let mut seen = Seen::new(false);
        seen.sees(1, PILOT);
        assert_eq!(seen.alerts(), 2);
        // Another setting of the alert.
        seen.alerts.rules[0].volume = Some(30);
        seen.tell();
        seen.sees(1, PILOT);
        assert_eq!(seen.alerts(), 0);
        // The picker is opened, and closed.
        let region = ScanRegion {
            x: 12,
            y: 340,
            width: 420,
            height: 300,
            client: None,
            tab_line: None,
        };
        for watch in Watch::ALL {
            seen.scanner.shared.set_trial(watch, Some(region));
            seen.alerts();
            seen.scanner.shared.set_trial(watch, None);
            seen.sees(1, PILOT);
            assert_eq!(seen.alerts(), 0);
        }
    }

    #[test]
    fn several_clients_in_a_system_are_one_local() {
        let most = most([(1, 2), (2, 0), (1, 3), (1, 0)]);
        assert_eq!(most, BTreeMap::from([(1, 3), (2, 0)]));
    }

    #[test]
    fn tabs_set_up_keep_their_names_and_are_found_by_place() {
        let look = |bits, colour| overview::Label { bits, colour };
        let combat = look([u64::MAX, 0, u64::MAX, 0], [230, 90, 90]);
        let targets = look([u64::MAX, u64::MAX, 0, 0], [230, 230, 60]);
        let friendly = look([0, u64::MAX, 0, u64::MAX], [90, 180, 230]);
        let seen = |label, span| SeenTab {
            label,
            span,
            picture: RgbImage::new(1, 1),
        };
        let strip = [
            seen(combat, [10, 50]),
            seen(targets, [70, 110]),
            seen(friendly, [130, 170]),
        ];
        let v = overview::LABEL_VERSION;
        // Named before: Friendly ticked, and Combat by an older Dopamisk.
        let saved = [
            tab("Friendly", friendly, true, v),
            tab("Combat", combat, true, 0),
        ];
        let tabs = merge_tabs(&saved, &strip);
        let names: Vec<String> = (0..3).map(|i| tab_name(&tabs, i)).collect();
        assert_eq!(names, ["Tab 1", "Tab 2", "Friendly"]);
        assert_eq!(
            tabs.iter().map(|t| t.alert).collect::<Vec<_>>(),
            [false, false, true]
        );
        assert_eq!(tabs[1].span, Some([70, 110]));
        assert_eq!(tab_label(&tabs[1]), Some(targets));
        // The tab over the line's middle, a little off its label too; not
        // between two tabs.
        assert_eq!(tab_at(&tabs, 30.0), Some(0));
        assert_eq!(tab_at(&tabs, 115.0), Some(1));
        assert_eq!(tab_at(&tabs, 60.0), None);
        assert_eq!(tab_at(&tabs, 300.0), None);
        // Friendly ticked: only it alerts. None ticked: the first one.
        assert!(alerts_on(&tabs, 2) && !alerts_on(&tabs, 0));
        let mut none = tabs.clone();
        none[2].alert = false;
        assert!(alerts_on(&none, 0) && !alerts_on(&none, 1));
    }
}
