use crate::alerts::rules::{AlertSettings, BuiltIn, Rule, Threat, When};
use crate::assets::filter::AssetSettings;
use crate::local_scan::Watch;
use crate::mining::settings::{Filter, MiningSettings};
use crate::panel::tokens::{Seeds, PRESETS};
use crate::preview_layout::Monitor;
use crate::scanner::dscan;
use crate::theme::{self, Rgb, Theme};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::eve_settings::choose::{Group, Own};
use crate::eve_settings::sync::ChannelRule;

static WAS_CREATED: AtomicBool = AtomicBool::new(false);

/// Whether there was no config.toml until this process made one: Dopamisk
/// runs for the first time.
pub fn was_created() -> bool {
    WAS_CREATED.load(Ordering::Relaxed)
}

/// A single per-character hotkey binding. `vk` is a Win32 Virtual-Key
/// code (or evdev code on Linux); `modifier` is an optional second VK
/// that must be held down (typically Shift/Ctrl/Alt).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct CharacterHotkey {
    pub vk: u16,
    #[serde(default)]
    pub modifier: Option<u16>,
}

/// How the visible-at-a-glance view of clients is rendered.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// One DWM thumbnail window per EVE client (default).
    Previews,
    /// A single always-on-top window listing each character name. Active
    /// character shown in Dopamisk red with a marker.
    List,
}

/// Settings that components watch for *live* changes — e.g. the preview
/// manager resizes windows as soon as these change, without waiting for a
/// save-to-disk + hot-reload cycle. Shared via Arc<Mutex<>> between the
/// config panel (writer) and the preview manager (reader).
// LiveSettings fields are read by the Windows preview manager only.
// On Linux they're allocated and written by `from_config` but never
// read, so suppress the unused-field lint there.
#[derive(Debug, Clone)]
#[cfg_attr(unix, allow(dead_code))]
pub struct LiveSettings {
    pub preview_width: u32,
    pub preview_height: u32,
    pub preview_opacity: u32,
    /// Mirror of `config.preview_fps`.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub preview_fps: u32,
    /// The fastest monitor's refresh rate, the most `preview_fps` can be,
    /// published by the Wayland preview manager. `None` where the setting
    /// doesn't apply (the panel hides it).
    pub preview_fps_max: Option<u32>,
    /// `DOPAMISK_PREVIEW_FPS`, which wins over `preview_fps`; published
    /// with `preview_fps_max` so the panel can say so.
    pub preview_fps_override: Option<u32>,
    pub display_mode: DisplayMode,
    /// When true, both preview windows and the client-list window
    /// ignore mouse drags so they can't accidentally be knocked out of
    /// position mid-game. Click-to-activate still works on previews.
    pub positions_locked: bool,
    /// Mirror of `config.show_previews`, updated by the panel toggle so
    /// the preview manager can self-gate live (tear down its windows
    /// when false, spawn them when flipped back on) without a daemon
    /// restart.
    pub show_previews: bool,
    /// When true, the preview of the currently-active EVE client is
    /// hidden (you're already looking at that client full-size). On
    /// cycle, the newly-active client's preview hides and the one cycled
    /// away from reappears. Read live so the toggle takes effect without
    /// a restart.
    pub hide_active_preview: bool,
    /// The colour of the mark on whoever commands a fleet, wing or squad;
    /// `None` = they aren't marked. Read live.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub commander_color: Option<Rgb>,
    /// The colours of the previews and the client list, None until those of
    /// Dopamisk's windows are read from EVE's settings. Read live.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub theme: Option<Theme>,
    /// When true, previews (and the list) are hidden while neither an
    /// EVE client nor Dopamisk's own panel has focus. Read live.
    pub hide_previews_unless_eve_focused: bool,
    /// Monitor (connector name, e.g. "DP-1") previews are placed on;
    /// `None` = auto (each preview follows its EVE client's monitor).
    /// Applied live by the Wayland preview manager.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub preview_output: Option<String>,
    /// Monitors previews can be placed on, published by the Wayland
    /// preview manager for the panel's picker. Empty where per-monitor
    /// placement isn't supported (the panel hides the picker).
    pub outputs: Vec<OutputChoice>,
    /// The monitors as the previews' positions have them, published by the
    /// preview manager for the layout in the panel. Empty until it runs.
    pub monitors: Vec<Monitor>,
    /// The characters with an EVE client running, published by the daemon.
    pub running: Vec<String>,
}

/// A monitor the preview manager can place previews on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChoice {
    /// Connector name, stored in config (`preview_output`).
    pub name: String,
    /// Human-readable label for the picker, e.g. "DP-3 · LG ULTRAGEAR+".
    pub label: String,
}

impl LiveSettings {
    pub fn from_config(config: &Config) -> Arc<Mutex<Self>> {
        config.log_preview_theme();
        Arc::new(Mutex::new(Self {
            preview_width: config.preview_width,
            preview_height: config.preview_height,
            preview_opacity: config.preview_opacity,
            preview_fps: config.preview_fps,
            preview_fps_max: None,
            preview_fps_override: None,
            display_mode: config.display_mode,
            positions_locked: config.positions_locked,
            show_previews: config.show_previews,
            hide_active_preview: config.hide_active_preview,
            commander_color: config.commander_mark(),
            theme: config.preview_theme(None),
            hide_previews_unless_eve_focused: config.hide_previews_unless_eve_focused,
            preview_output: config.preview_output.clone(),
            outputs: Vec::new(),
            monitors: Vec::new(),
            running: Vec::new(),
        }))
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Config {
    pub display_width: u32,
    pub display_height: u32,
    pub panel_height: u32,
    pub eve_width: u32,
    pub eve_height: u32,
    #[serde(default = "default_enable_mouse")]
    pub enable_mouse_buttons: bool,
    #[serde(default = "default_forward_button")]
    pub forward_button: u16, // BTN_SIDE (mouse button 9)
    #[serde(default = "default_backward_button")]
    pub backward_button: u16, // BTN_EXTRA (mouse button 8)
    #[serde(default = "default_enable_keyboard")]
    pub enable_keyboard_buttons: bool,
    #[serde(default = "default_forward_key")]
    pub forward_key: u16, // KEY_TAB (15) - Tab for forward, Shift+Tab for backward
    #[serde(default = "default_backward_key")]
    pub backward_key: u16, // KEY_TAB (15) - Track SHIFT modifier internally
    #[serde(default = "default_mouse_device_name")]
    pub mouse_device_name: Option<String>,
    #[serde(default = "default_mouse_device_path")]
    pub mouse_device_path: Option<String>,
    #[serde(default = "default_minimize_inactive")]
    pub minimize_inactive: bool,
    #[serde(default = "default_keyboard_device_path")]
    pub keyboard_device_path: Option<String>,
    /// Modifier (Shift/Ctrl/Alt, as a platform key code) that must be
    /// held with `forward_key`. `None` = the bare key cycles forward.
    #[serde(default)]
    pub forward_modifier: Option<u16>,
    /// Modifier that must be held with `backward_key`, e.g. Shift with
    /// Tab on both keys for Tab / Shift+Tab cycling.
    #[serde(default)]
    pub backward_modifier: Option<u16>,
    /// Old single modifier, which applied to `backward_key` only when it
    /// matched `forward_key`. Read so `load` can move it to
    /// `backward_modifier`, never written back.
    #[serde(default, skip_serializing)]
    pub modifier_key: Option<u16>,
    /// Width of preview windows in pixels (Windows only). Single global value
    /// — every preview gets the same size. Aspect ratio is preserved on the
    /// thumbnail; the window is sized exactly as configured.
    #[serde(default = "default_preview_width")]
    pub preview_width: u32,
    /// Height of preview windows in pixels (Windows only).
    #[serde(default = "default_preview_height")]
    pub preview_height: u32,
    /// Preview-window opacity as a percentage, 10–100 (100 = fully opaque).
    #[serde(default = "default_preview_opacity")]
    pub preview_opacity: u32,
    /// How many times a second each preview is refreshed, at most (Wayland
    /// previews; X11 and Windows ones follow the client by themselves).
    /// Between `MIN_PREVIEW_FPS` and the fastest monitor's refresh rate.
    #[serde(default = "default_preview_fps")]
    pub preview_fps: u32,
    /// Whether DWM preview windows are spawned at all (Windows only). When
    /// false, the daemon runs headless and you cycle via hotkeys / CLI only.
    #[serde(default = "default_show_previews")]
    pub show_previews: bool,
    /// When true, hide the preview of whichever EVE client is currently
    /// active — its thumbnail is redundant while you're looking at the
    /// real window. Cycling moves the hidden preview to follow the active
    /// client.
    #[serde(default = "default_hide_active_preview")]
    pub hide_active_preview: bool,
    /// Mark who commands a fleet, wing or squad, on the previews and in the
    /// list, in `preview_colors.commander`.
    #[serde(default = "default_mark_fleet_commanders")]
    pub mark_fleet_commanders: bool,
    /// When true, hide the previews (and the list) while another app has
    /// focus, so they only float over EVE. Dopamisk's own panel counts
    /// as EVE here, so preview settings can still be tuned.
    #[serde(default)]
    pub hide_previews_unless_eve_focused: bool,
    /// When true, the config panel locks preview width and height to a
    /// single aspect ratio and offers one "size" slider instead of
    /// separate width/height sliders. Purely a panel-side concern — the
    /// preview managers still just read `preview_width`/`preview_height`.
    #[serde(default = "default_constrain_aspect")]
    pub constrain_aspect: bool,
    /// Optional global hotkey (platform key code — evdev on Linux, Win32
    /// VK on Windows) that toggles preview-window visibility, i.e. flips
    /// `show_previews`. `None` = unbound. Bound via the panel's Shortcuts
    /// tab just like the cycle keys.
    #[serde(default)]
    pub toggle_previews_key: Option<u16>,
    /// Optional modifier (Shift/Ctrl/Alt, as a platform key code) that
    /// must be held with `toggle_previews_key` for the toggle to fire.
    /// `None` = no modifier (the bare key toggles).
    #[serde(default)]
    pub toggle_previews_modifier: Option<u16>,
    /// Optional global hotkey that switches the In-Game Threat alerts off,
    /// or on again: `kinds_off` in `[alerts]`.
    #[serde(default)]
    pub toggle_threats_key: Option<u16>,
    /// Optional modifier for `toggle_threats_key`.
    #[serde(default)]
    pub toggle_threats_modifier: Option<u16>,
    /// Keyboard hotkeys (cycling, character jumps, preview toggle) act
    /// only while an EVE client has focus, so the same keys stay free in
    /// other apps.
    #[serde(default)]
    pub hotkeys_eve_focus_only: bool,
    /// Ordered list of EVE character names. Forward/backward cycling
    /// traverses this order; `switch N` maps target N to entry N-1.
    /// Empty list = cycle through whatever order the window manager
    /// reports (no stable ordering).
    #[serde(default)]
    pub characters: Vec<String>,
    /// Which on-screen representation of running clients Dopamisk shows.
    #[serde(default = "default_display_mode")]
    pub display_mode: DisplayMode,
    /// When true, drag is disabled on preview windows and the client
    /// list so they can't accidentally move during gameplay.
    #[serde(default)]
    pub positions_locked: bool,
    /// Map of character name → hotkey for jump-to-character. When the
    /// configured key (plus optional modifier) fires, Dopamisk activates
    /// that EVE client directly — independent of the forward/backward
    /// cycle. Keyed by name so bindings follow reorders and renames
    /// without reassigning keys.
    #[serde(default)]
    pub character_hotkeys: HashMap<String, CharacterHotkey>,
    /// Config-panel window size in logical pixels. Persisted so a manual
    /// resize of the panel survives restarts; the default has
    /// room for two columns.
    #[serde(default = "default_window_width")]
    pub window_width: u32,
    #[serde(default = "default_window_height")]
    pub window_height: u32,
    /// The tab of the settings window opened last, by its title. A screen's
    /// that's a part of a tab does as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// Font for preview title text (Linux, Wayland previews): a font file
    /// path, a fontconfig family name (e.g. "Noto Sans"), or
    /// `eve:<font>` to use a font from the local EVE install, e.g.
    /// `eve:evesansneue-regular`. Unset uses the bundled JetBrains Mono.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_font: Option<String>,
    /// Preview title font size in pixels per em.
    #[serde(default = "default_preview_font_size")]
    pub preview_font_size: f32,
    /// Preview title antialiasing: "auto" (subpixel when the monitor
    /// reports an RGB/BGR layout, else grayscale), "grayscale", "rgb" or
    /// "bgr".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_font_antialias: Option<String>,
    /// The colour theme of Dopamisk's windows.
    #[serde(default, skip_serializing_if = "is_default")]
    pub window_theme: WindowTheme,
    /// Colour theme of the (Linux, Wayland) previews and client list:
    /// "dopamisk", "nord" / "nord-dark", or "nord-light". Unset: that of
    /// Dopamisk's windows, wherever it comes from.
    /// `preview_theme` is accepted as an older name.
    #[serde(
        default,
        alias = "preview_theme",
        skip_serializing_if = "Option::is_none"
    )]
    pub theme: Option<String>,
    /// Per-colour preview-chrome overrides on top of `theme`, as "#RRGGBB".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_colors: Option<PreviewColors>,
    /// Monitor previews are placed on, by connector name (e.g. "DP-1").
    /// Unset = auto: each preview stays on its EVE client's monitor and
    /// follows it if the client moves. Linux Wayland previews only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_output: Option<String>,
    /// The Main Window's list as a bar along a screen's edge.
    #[serde(default)]
    pub dock: DockSettings,
    /// Keep Dopamisk running with a tray icon when the panel window is
    /// closed, instead of quitting. Needs a system tray (on Linux, a
    /// StatusNotifierItem host); without one, closing quits as before,
    /// unless the dock is on.
    #[serde(default)]
    pub close_to_tray: bool,
    /// With `close_to_tray`, start with only the tray icon and no panel
    /// window (e.g. for autostart).
    #[serde(default)]
    pub start_in_tray: bool,
    /// Ask GitHub for a newer version when Dopamisk starts. Off: GitHub is
    /// never asked.
    #[serde(default = "default_check_for_new_versions")]
    pub check_for_new_versions: bool,
    /// Open the windows at the start that were open when Dopamisk stopped.
    #[serde(default = "default_true")]
    pub reopen_windows: bool,
    /// The character whose settings the Sync tab copies to the others
    /// (the "main" box in the Characters tab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_character: Option<String>,
    /// Whose route Set Destination and the like change, by name. Unset:
    /// everyone who has an EVE client open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_characters: Option<Vec<String>>,
    /// EVE's settings folder (`<install>_tq_tranquility`, holding the
    /// `settings_<profile>` folders) for the Sync tab. Unset: found
    /// automatically (the Proton prefix on Linux, %LOCALAPPDATA% on
    /// Windows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eve_settings_dir: Option<PathBuf>,
    /// The page of the EVE tab opened last, by its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eve_settings_page: Option<String>,
    /// The Sync tab's choices, kept so "sync after Stop EVE Clients" can
    /// run them with no one at the panel.
    #[serde(default)]
    pub sync: SyncSettings,
    /// Watch the Local member list and alert on non-friendly pilots.
    #[serde(default)]
    pub local_scan: ScanSettings,
    /// Grid scan: watch the overview and alert on new entries.
    #[serde(default)]
    pub grid_scan: ScanSettings,
    /// Intel: which chat channels it's read from, and for how long.
    #[serde(default = "no_intel_windows")]
    pub intel: IntelSettings,
    /// Intel Alerts: the rules, and how loud they are.
    #[serde(default)]
    pub alerts: AlertSettings,
    /// `[feed]`, up to 1.x: see `migrate_intel`.
    #[serde(default, rename = "feed", skip_serializing)]
    old_feed: Option<OldFeed>,
    /// How the map was left.
    #[serde(default)]
    pub map: MapSettings,
    /// The Intel Scanner: when it opens, whom it leaves out, its table.
    #[serde(default)]
    pub scanner: ScannerSettings,
    /// Sites to mine: where they're from.
    #[serde(default)]
    pub mining: MiningSettings,
    /// The Notifications window.
    #[serde(default)]
    pub notifications: NotificationSettings,
    /// The Opportunities window.
    #[serde(default)]
    pub opportunities: OpportunitySettings,
    /// The Contracts window.
    #[serde(default)]
    pub contracts: ContractSettings,
    /// The filters in Assets.
    #[serde(default)]
    pub assets: AssetSettings,
    /// The size each feature's window was left at, by its title.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub windows: BTreeMap<String, (u32, u32)>,
}

/// `[dock]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockSettings {
    pub side: DockSide,
    /// The monitor it's on, by connector name (e.g. "DP-1"). Unset, or
    /// while that one isn't connected, the first from the left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// Whether tiled and maximized windows make room for it, EVE clients
    /// included. Otherwise it lies over them. Full screen ones stay as
    /// they are either way.
    pub reserve: bool,
    /// Whether it's only there while the workspace shown on its monitor has
    /// an EVE client. Where there's no telling, it's always there: see
    /// `eve_workspaces`.
    pub only_on_eve_workspaces: bool,
    /// Whether its icons can't be dragged.
    pub locked: bool,
    /// The features' icons from the top down, by their keys ("map"), here
    /// and in the Main Window. Empty for the default order: see
    /// `panel::order`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            side: DockSide::Off,
            monitor: None,
            reserve: true,
            only_on_eve_workspaces: false,
            locked: false,
            order: Vec::new(),
        }
    }
}

/// The edge the dock is along.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockSide {
    /// No dock: the features are in the Main Window alone.
    #[default]
    Off,
    Left,
    Right,
}

/// `[intel]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelSettings {
    /// How long a piece of intel counts after it's reported, in seconds,
    /// at most a day.
    pub expire_secs: u32,
    /// Whether the kills zKillboard gets are intel too.
    pub kills: bool,
    /// How long a pilot's last known ship is shown after the report, in
    /// seconds, never shorter than `expire_secs`: 0 for not at all.
    #[serde(skip_serializing_if = "is_an_hour")]
    pub ships_secs: u32,
    /// How long a wormhole counts after it's reported, in seconds, at most a
    /// day: 0 for as long as the rest.
    #[serde(skip_serializing_if = "is_a_day")]
    pub wormhole_secs: u32,
    /// The intel channels, `[[intel.channels]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<IntelChannel>,
    /// The websites that tell who's in Local where somebody watches,
    /// `[[intel.sources]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<IntelSource>,
    /// `[intel.reports]` and `[intel.feed]`, up to 1.x: see `migrate_intel`.
    #[serde(rename = "reports", skip_serializing)]
    old_reports: Option<OldReports>,
    #[serde(rename = "feed", skip_serializing)]
    old_feed: Option<OldIntelFeed>,
    /// What each Intel window shows, `[[intel.windows]]`: the main one is
    /// always there. A file from before has none (see `migrate_intel`).
    #[serde(default)]
    pub windows: Vec<IntelWindow>,
}

/// A website of `docs/intel-sources.md`. Its key, or the value of its
/// cookie, is in the keyring.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelSource {
    /// Made up when it's added.
    pub id: String,
    pub name: String,
    pub address: String,
    pub paused: bool,
    #[serde(skip_serializing_if = "LogIn::is_key")]
    pub log_in: LogIn,
    /// The name of the cookie, with [`LogIn::Cookie`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cookie: String,
    /// How often it's asked, in seconds, if not as usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
    /// The systems it doesn't alert for, by their IDs: all others do, those
    /// it starts to watch later too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_alerts: Vec<u32>,
}

/// How a website knows who asks it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogIn {
    /// Sent as `Authorization: Bearer`.
    #[default]
    Key,
    /// One of the website's own, as a browser that logged in sends it.
    Cookie,
}

impl LogIn {
    fn is_key(&self) -> bool {
        *self == LogIn::Key
    }
}

/// An Intel window: what it shows, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntelWindow {
    /// 1 is the main one's. Its choices are those of the map's list too.
    /// A `tab` that older versions wrote is left out.
    pub number: u32,
    /// Which systems, by how near they are, and how many jumps away at
    /// most with `near = "jumps"`.
    pub near: Near,
    pub jumps: u32,
    /// The kinds of source that aren't shown, and the intel channels and
    /// websites, by name. Those that are new are shown.
    #[serde(deserialize_with = "those_known")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<IntelKind>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_channels: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_websites: Vec<String>,
    pub compact: bool,
    /// Ships, portraits, logos and tickers, from EVE's servers.
    pub pictures: bool,
    pub show_region: bool,
    /// The sources' names, next to their icons.
    pub show_sources: bool,
    /// The nearest system first, not the last reported.
    pub nearest_first: bool,
    /// The newest message at the bottom, as in the game's chat.
    pub newest_last: bool,
    pub show_reporter: bool,
}

/// Where intel comes from, but for the intel channels, which are chosen one
/// by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IntelKind {
    /// Chats that aren't intel channels, where an alert found something.
    OtherChats,
    #[serde(rename = "zkillboard")]
    ZKillboard,
    /// Local, the overview, and what happens to my characters.
    Threats,
    EveNotifications,
    /// Alerts about sovereignty timers.
    Sovereignty,
    Dopamisk,
    /// Wormholes that the player's characters found.
    OwnFinds,
}

/// How the Contracts window lists them. Nothing of the contracts themselves is
/// kept: see `crate::contracts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContractSettings {
    pub compact: bool,
    /// The types that aren't listed, of [`crate::contracts::Kind::ALL`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_types: Vec<crate::contracts::Kind>,
    /// Whose aren't listed, by their IDs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_characters: Vec<u64>,
}

impl ContractSettings {
    /// Whether contracts of this type are listed. One that can't be picked is
    /// there as long as all others are.
    pub fn lists(&self, kind: crate::contracts::Kind) -> bool {
        let all = crate::contracts::Kind::ALL;
        let is_in = |kind| !self.left_out_types.contains(&kind);
        match all.contains(&kind) {
            true => is_in(kind),
            false => all.into_iter().all(is_in),
        }
    }
}

/// How the Opportunities window lists the projects. Nothing of the projects
/// themselves is kept: see `crate::projects`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpportunitySettings {
    /// A line for each, not a card.
    pub list: bool,
    pub sort: OpportunitySort,
    /// The tab with those that a character contributed to.
    pub active: bool,
    /// The filters that are on: only those that pay ISK, that one contributed
    /// to, that still take something, and that are so many jumps away.
    pub pays: bool,
    pub given: bool,
    pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub within: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpportunitySort {
    #[default]
    Name,
    /// The nearest to its end first.
    Progress,
    /// The most ISK first.
    Reward,
    Distance,
    /// The first to expire first.
    Expires,
    Newest,
}

/// What the Notifications window lists, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub compact: bool,
    pub newest_last: bool,
    /// Those that say the same are one row.
    pub grouped: bool,
    /// Structures, logos and portraits, from EVE's servers.
    pub pictures: bool,
    /// What isn't listed: groups, and single types of the others, as EVE
    /// calls them. Those that are new are listed.
    #[serde(deserialize_with = "those_known")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<crate::eve_notifications::kinds::Group>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_types: Vec<String>,
    /// Whose aren't listed, by their IDs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_characters: Vec<u64>,
}

impl NotificationSettings {
    /// Whether notifications of this type are listed.
    pub fn lists(&self, group: crate::eve_notifications::kinds::Group, name: &str) -> bool {
        !crate::eve_notifications::kinds::has(&self.left_out, &self.left_out_types, group, name)
    }

    /// Whether what these were told is listed: one of them does.
    pub fn lists_whose(&self, to: &[(u64, String)]) -> bool {
        (to.iter()).any(|(id, _)| !self.left_out_characters.contains(id))
    }
}

impl Default for NotificationSettings {
    fn default() -> Self {
        NotificationSettings {
            compact: false,
            newest_last: false,
            grouped: true,
            pictures: true,
            left_out: Vec::new(),
            left_out_types: Vec::new(),
            left_out_characters: Vec::new(),
        }
    }
}

impl Default for IntelWindow {
    fn default() -> Self {
        IntelWindow {
            number: 1,
            near: Near::Jumps,
            jumps: 9,
            left_out: Vec::new(),
            left_out_channels: Vec::new(),
            left_out_websites: Vec::new(),
            compact: false,
            pictures: true,
            show_region: false,
            show_sources: true,
            nearest_first: false,
            newest_last: false,
            show_reporter: false,
        }
    }
}

impl IntelSettings {
    /// The regions a channel is about.
    pub fn regions_of(&self, channel: &str) -> Vec<String> {
        let its = self.channels.iter().filter(|c| c.name == channel);
        its.filter_map(|c| c.region.clone()).collect()
    }

    /// What the Intel window with this number shows.
    pub fn window(&self, number: u32) -> IntelWindow {
        let own = self.windows.iter().find(|w| w.number == number);
        own.cloned().unwrap_or_else(|| IntelWindow {
            number,
            ..IntelWindow::default()
        })
    }

    pub fn main(&self) -> IntelWindow {
        self.window(1)
    }
}

/// For a file without any `[intel]`: `migrate_intel` makes the window.
/// How long a pilot's last known ship is shown, unless it's set.
pub const SHIPS_SECS: u32 = 3600;

/// Most wormholes are gone after a day.
pub const WORMHOLE_SECS: u32 = 24 * 3600;

fn is_a_day(secs: &u32) -> bool {
    *secs == WORMHOLE_SECS
}

fn is_an_hour(secs: &u32) -> bool {
    *secs == SHIPS_SECS
}

fn no_intel_windows() -> IntelSettings {
    IntelSettings {
        windows: Vec::new(),
        ..IntelSettings::default()
    }
}

impl Default for IntelSettings {
    fn default() -> Self {
        IntelSettings {
            expire_secs: 300,
            kills: true,
            ships_secs: SHIPS_SECS,
            wormhole_secs: WORMHOLE_SECS,
            channels: Vec::new(),
            sources: Vec::new(),
            old_reports: None,
            old_feed: None,
            windows: vec![IntelWindow::default()],
        }
    }
}

/// What's still read of `[feed]`, which said what the Feed listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct OldFeed {
    intel: OldFeedIntel,
    show_intel: bool,
    show_kills: bool,
    show_threats: bool,
    show_eve: bool,
    show_dopamisk: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OldFeedIntel {
    Alerts,
    /// As near as `[intel.feed]` says.
    Near,
    All,
}

impl Default for OldFeed {
    fn default() -> Self {
        OldFeed {
            intel: OldFeedIntel::Near,
            show_intel: true,
            show_kills: true,
            show_threats: true,
            show_eve: true,
            show_dopamisk: true,
        }
    }
}

/// The same of `[intel.feed]`: how near intel was to count in the Feed, and
/// how it showed what was there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct OldIntelFeed {
    near: Near,
    jumps: u32,
    nearest_first: bool,
    compact: bool,
    pictures: bool,
    show_region: bool,
    show_kills: bool,
}

impl Default for OldIntelFeed {
    fn default() -> Self {
        OldIntelFeed {
            near: Near::Jumps,
            jumps: 9,
            nearest_first: false,
            compact: false,
            pictures: true,
            show_region: false,
            show_kills: true,
        }
    }
}

/// And of `[intel.reports]`: how Intel Reports showed the messages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct OldReports {
    newest_last: bool,
    show_reporter: bool,
}

/// `[map]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSettings {
    /// What systems are coloured by: `security`, `hostiles`, `jumps`,
    /// `kills`, `pods`, `npc-kills`, `sovereignty`, `sovereignty-timers`,
    /// `mining` or `jump-range`.
    pub colors: String,
    /// The regions open in tabs, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    /// How many jumps around a system Nearby shows.
    pub nearby_jumps: u32,
    /// How it shows them: `game`, where the game's map has them, or `rows`,
    /// a row per jump, which has a number of jumps of its own.
    pub nearby_view: String,
    pub nearby_rows: u32,
    /// Whether the gates between two systems of the same row are drawn.
    pub nearby_row_gates: bool,
    /// Whose jump range is shown: `capital`, `supercapital`, `lancer`,
    /// `black-ops`, `jump-freighter` or `rorqual`.
    pub ship: String,
    /// The level of Jump Drive Calibration, 0 to 5.
    pub jump_calibration: u8,
    /// Which sites are shown, with `mining`: `all`, `ore`, `ice` or
    /// `mercoxit`.
    pub sites: Filter,
    /// By a system's name, an icon of a site has the site's name after it.
    pub site_labels: bool,
    /// New intel opens its popup by itself.
    pub popups: bool,
    /// For how long, in seconds.
    pub popup_secs: u32,
    /// Portraits, logos and ships in the popups, from EVE's image server.
    pub pictures: bool,
    /// What zKillboard makes of the pilots: their tags, their danger.
    pub tags: bool,
    /// The ships reported, as symbols around the system.
    pub ships_around: bool,
    /// What's by the systems' names of my characters: their portraits, and
    /// where their assets, their home stations and jump clones are.
    pub portraits: bool,
    pub assets: bool,
    pub home_stations: bool,
    pub jump_clones: bool,
    /// Lines for the Ansiblexes that the characters logged in can see.
    pub ansiblex_routes: bool,
    /// A flag by a system whose Sovereignty Hub is fought over, or will
    /// be, and with `sovereignty` a list of them.
    pub sovereignty_timers: bool,
    /// Still read: it was for both, up to 1.0.0.
    #[serde(rename = "homes", skip_serializing)]
    pub old_homes: Option<bool>,
    pub legend: bool,
    /// What a system's menu leaves out of the places to set a destination
    /// to: `NPC Stations`, or types such as `Ansiblex`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out_places: Vec<String>,
    /// The tab opened last: `new-eden`, `regions`, `nearby`, or a region by its
    /// name.
    /// Unset, it's the main character's region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    /// The map goes where the character `following` says goes.
    pub follow: bool,
    #[serde(skip_serializing_if = "Following::is_main")]
    pub following: Following,
    /// The system that Nearby is about while the map doesn't follow, and the
    /// one that jumps are counted from, by name. Unset, the first is where the
    /// main character is at the start, and the second wherever they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub around: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The intel is listed over it, and the options are shown.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub feed_open: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub options_open: bool,
    /// With `sovereignty`, it has the timers and lists them, not who holds
    /// what.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub timers_open: bool,
    /// Where the button that lists the intel was moved to. Unset, it's at
    /// the top right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed_at: Option<FeedAt>,
}

/// Whom the map follows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Following {
    /// The main character: the one configured, else the first logged in.
    #[default]
    Main,
    /// The character of the EVE client that had the focus last.
    Flying,
    /// One by name.
    Character(String),
}

impl Following {
    pub fn is_main(&self) -> bool {
        *self == Following::Main
    }
}

/// A place on the map's canvas: a corner, and how far from it in pixels,
/// so that it keeps to that corner when the window changes size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedAt {
    pub corner: Corner,
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl MapSettings {
    fn migrate_homes(&mut self) {
        if let Some(on) = self.old_homes.take() {
            (self.home_stations, self.jump_clones) = (on, on);
        }
    }
}

impl Default for MapSettings {
    fn default() -> Self {
        MapSettings {
            colors: "security".into(),
            regions: Vec::new(),
            nearby_jumps: 5,
            nearby_view: "game".into(),
            nearby_rows: 3,
            nearby_row_gates: true,
            ship: "capital".into(),
            jump_calibration: 5,
            sites: Filter::All,
            site_labels: true,
            popups: true,
            popup_secs: 60,
            pictures: true,
            tags: true,
            ships_around: true,
            portraits: true,
            // In so many systems that they'd fill the map.
            assets: false,
            home_stations: true,
            jump_clones: true,
            ansiblex_routes: true,
            sovereignty_timers: true,
            old_homes: None,
            legend: true,
            left_out_places: Vec::new(),
            tab: None,
            follow: true,
            following: Following::Main,
            around: None,
            from: None,
            feed_open: false,
            options_open: false,
            timers_open: false,
            feed_at: None,
        }
    }
}

/// How near intel is to count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Near {
    /// Within some jumps of any of my characters.
    #[default]
    Jumps,
    /// In a region one of them is in.
    Regions,
    /// In a region open on the map, the main character's included.
    Map,
    Everywhere,
    /// Only what alerts ask for, in an Intel window.
    Alerts,
}

/// `[scanner]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScannerSettings {
    /// Scan a list of pilots as soon as it's copied in the game.
    pub watch_pilots: bool,
    /// The same of a d-scan.
    pub watch_dscans: bool,
    /// Leave out the characters Dopamisk knows as yours.
    pub leave_out_own: bool,
    /// Leave out those of your corporation, your alliance and your contacts
    /// in good standing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub leave_out_friends: bool,
    /// Pilots, corporations, alliances and militias left out, by name. The
    /// fleet isn't here: see `scanner::fleet`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// The pilots' table's columns, left to right; empty for the usual
    /// ones. Names in `scanner::pilots::Column::key`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    /// The column the pilots are sorted by.
    pub sort: String,
    pub largest_first: bool,
    /// In a narrow window, also how many fly for whom, not in one line.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub show_totals: bool,
    /// What's shown of a d-scan: `all`, `on-grid` or `off-grid`.
    pub grid: dscan::Filter,
    /// The parts of a d-scan that were opened or folded by hand, by
    /// `scanner::dscan::Section::key`, and whether they're folded.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub folded: BTreeMap<String, bool>,
}

impl Default for ScannerSettings {
    fn default() -> Self {
        ScannerSettings {
            watch_pilots: true,
            watch_dscans: true,
            leave_out_own: true,
            leave_out_friends: false,
            left_out: Vec::new(),
            columns: Vec::new(),
            sort: "standing".into(),
            largest_first: true,
            show_totals: false,
            grid: dscan::Filter::All,
            folded: BTreeMap::new(),
        }
    }
}

/// A chat channel intel is read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntelChannel {
    /// As its tab in the game.
    pub name: String,
    /// The region it covers: a name that could be two systems is the one
    /// there. Unset, all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

/// A rectangle of an EVE client's window (top-left origin), in the
/// window's size on screen when it was drawn (`client`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Width and height of the client window the region was drawn on.
    /// The region scales with each client's frame size; unset, it is in
    /// frame pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<[u32; 2]>,
    /// Grid scan only: how far below the region's top the overview's
    /// selected tab line is, in the region's units, as found when the
    /// region was applied. The scan looks for the line there only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_line: Option<u32>,
}

impl ScanRegion {
    /// The region in a `frame_w` x `frame_h` frame, clipped to it:
    /// (x, y, width, height) in frame pixels, `None` if nothing is left.
    #[cfg_attr(not(unix), allow(dead_code))] // only the Wayland grabber crops
    pub fn in_frame(&self, frame_w: u32, frame_h: u32) -> Option<(u32, u32, u32, u32)> {
        let (sx, sy) = match self.client {
            Some([cw, ch]) if cw > 0 && ch > 0 => {
                (frame_w as f64 / cw as f64, frame_h as f64 / ch as f64)
            }
            _ => (1.0, 1.0),
        };
        let x0 = (self.x as f64 * sx).round() as u32;
        let y0 = (self.y as f64 * sy).round() as u32;
        let x1 = (((self.x + self.width) as f64 * sx).round() as u32).min(frame_w);
        let y1 = (((self.y + self.height) as f64 * sy).round() as u32).min(frame_h);
        (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
    }
}

/// `[local_scan]` and `[grid_scan]` tables: a watcher of one part of
/// every client's window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanSettings {
    /// Up to 1.0.0: it's watched, and its alerts sent to the desktop. Now
    /// an alert says so: see [`Config::migrate_watchers`].
    #[serde(default, skip_serializing, rename = "enabled")]
    was_on: bool,
    /// The part of every client's frame to watch: the standing flags of
    /// the Local member list, or the overview's tabs and first
    /// columns. Clients share one layout (the Sync tab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<ScanRegion>,
    /// Per-character regions, for clients whose layout differs.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub regions: std::collections::HashMap<String, ScanRegion>,
    /// How urgent they were.
    #[serde(default, skip_serializing, rename = "urgency")]
    was_urgent: crate::notify::Urgency,
    /// Grid scan only: the overview's tabs, left to right, as found when
    /// the region was applied; their names and which of them alert. With
    /// none set to alert, the first (leftmost) tab does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<OverviewTab>,
}

/// `[[grid_scan.tabs]]`: an overview tab, known by where its label is in
/// the region and by the label's look (see `local_scan::overview::Label`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverviewTab {
    /// Its name in alerts; empty, "Tab N" (N counting from the left).
    #[serde(default)]
    pub name: String,
    /// Where the label's text is, on a 32x8 grid, as 64 hex digits.
    pub grid: String,
    /// The label text's average colour.
    pub colour: [u8; 3],
    /// New entries on this tab alert.
    #[serde(default)]
    pub alert: bool,
    /// How the look was read (`local_scan::overview::LABEL_VERSION`): one
    /// read another way is ignored until the tab is saved again.
    #[serde(default)]
    pub version: u32,
    /// Where its label is across the region: from its left to its right
    /// edge, in the region's units from the region's left. Unset, the tab
    /// was saved before the tabs were set up with the region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<[u32; 2]>,
}

impl ScanSettings {
    /// Whether it's known where to look, in any client.
    pub fn has_region(&self) -> bool {
        self.region.is_some() || !self.regions.is_empty()
    }

    /// Where to look in `character`'s client.
    #[cfg_attr(not(unix), allow(dead_code))] // only the Wayland grabber crops
    pub fn region_for(&self, character: &str) -> Option<ScanRegion> {
        self.regions.get(character).copied().or(self.region)
    }
}

/// `[window_theme]` table: the colours of Dopamisk's windows. The main's EVE
/// theme, unless there's something here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowTheme {
    /// One of EVE's presets or of `custom`, by its name: no character's then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Follow this character's instead of the main's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
    /// With `name`: only the focused window has its background.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub only_tint_active: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomTheme>,
}

/// `[[window_theme.custom]]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub name: String,
    /// Primary, Accent, Background Tint and Alert, in the line EVE copies:
    /// "#58A7BF,#58A7BF,#060A0C,#F39058".
    pub colors: String,
}

impl WindowTheme {
    /// The theme chosen, with its own name. None if a character's is followed,
    /// or there's none of that name.
    pub fn chosen(&self) -> Option<(&str, Seeds)> {
        let name = self.name.as_deref()?;
        let custom = self.custom.iter().find(|c| same_name(&c.name, name));
        match custom {
            Some(c) => Some((&c.name, Seeds::parse(&c.colors)?)),
            None => {
                let preset = PRESETS.iter().find(|p| same_name(p.name, name))?;
                Some((preset.name, preset.seeds))
            }
        }
    }

    /// Whether a custom theme could be called this. `index`: the one that is
    /// already, if there's one.
    pub fn is_free(&self, name: &str, index: Option<usize>) -> bool {
        let others = self.custom.iter().enumerate();
        let mut others = others.filter(|(i, _)| Some(*i) != index);
        !name.is_empty()
            && !PRESETS.iter().any(|p| same_name(p.name, name))
            && !others.any(|(_, c)| same_name(&c.name, name))
    }

    /// A name for a new one: "Custom", "Custom 2"...
    pub fn new_name(&self) -> String {
        let name = |n: usize| match n {
            1 => "Custom".to_string(),
            n => format!("Custom {n}"),
        };
        let free = (1..).map(name).find(|name| self.is_free(name, None));
        free.expect("there's always another number")
    }
}

/// The most characters in the name of a custom theme.
pub const THEME_NAME_MAX: usize = 40;

/// What's typed or pasted as a theme's name, without what can't be seen but
/// changes how text is shown: control characters, and those that turn its
/// direction.
pub fn theme_name(text: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    let kept: String = text.chars().filter(|c| !unseen(*c)).collect();
    kept.trim().to_string()
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn is_default<T: Default + PartialEq>(it: &T) -> bool {
    *it == T::default()
}

/// A list without what this version doesn't know: a newer one may have
/// written it. Not for what isn't synced: that would be copied then.
fn those_known<'de, D, T>(from: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Read<T> {
        Known(T),
        Unknown(serde::de::IgnoredAny),
    }
    let all = Vec::<Read<T>>::deserialize(from)?.into_iter();
    let known = all.filter_map(|one| match one {
        Read::Known(one) => Some(one),
        Read::Unknown(_) => None,
    });
    Ok(known.collect())
}

/// `[sync]` table: what the Sync tab copies from the main.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredSync", into = "StoredSync")]
pub struct SyncSettings {
    /// Sync automatically once every client has closed after Dopamisk's
    /// "Stop EVE Clients" (tray menu or Sync tab).
    pub after_stop: bool,
    /// What isn't copied: each character and account keeps its own.
    pub leave_out: Vec<Group>,
    /// What's copied too though it's each character's own: its ships' and
    /// drones' setup, its route...
    pub own: Vec<Own>,
    /// First unescape overview filter names saved with escaped tags in
    /// the main's own files.
    pub fix_tags: bool,
    /// Cycle-list characters not synced to.
    pub skip: Vec<String>,
    /// How many backups of every settings profile to keep (1 to 100);
    /// one is made before each write.
    pub backups: usize,
    /// Chat channels of the main's that not everybody gets.
    pub channels: Vec<ChannelRule>,
}

/// [`SyncSettings`] in the file: also those of before 2.1, which had one choice
/// between both files.
#[derive(Serialize, Deserialize)]
struct StoredSync {
    #[serde(default)]
    after_stop: bool,
    /// "both", "char-only" or "user-only".
    #[serde(default, skip_serializing)]
    what: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    leave_out: Vec<Group>,
    /// The colour theme is copied though Everything Else isn't: it was a part
    /// of that before, and still is where this isn't said.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    colour_theme: bool,
    /// All of what's now chosen by `own`.
    #[serde(default, skip_serializing)]
    full: bool,
    #[serde(default, deserialize_with = "those_known")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    own: Vec<Own>,
    #[serde(default = "default_true")]
    fix_tags: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skip: Vec<String>,
    #[serde(default = "default_backups")]
    backups: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    channels: Vec<ChannelRule>,
}

impl From<StoredSync> for SyncSettings {
    fn from(s: StoredSync) -> Self {
        let mut leave_out = match s.what.as_deref() {
            Some("char-only") => Group::ACCOUNT.to_vec(),
            Some("user-only") => Group::CHARACTER.to_vec(),
            _ => s.leave_out,
        };
        let theme = Group::ColourTheme;
        if leave_out.contains(&Group::OtherCharacter)
            && !leave_out.contains(&theme)
            && !s.colour_theme
        {
            leave_out.push(theme);
        }
        // Of the files that were copied alone.
        let whole = Own::ALL
            .iter()
            .copied()
            .filter(|o| match s.what.as_deref() {
                Some("char-only") => !o.in_account(),
                Some("user-only") => !o.in_character(),
                _ => true,
            });
        let own = match s.full {
            true => whole.collect(),
            false => s.own,
        };
        SyncSettings {
            after_stop: s.after_stop,
            leave_out,
            own,
            fix_tags: s.fix_tags,
            skip: s.skip,
            backups: s.backups,
            channels: s.channels,
        }
    }
}

impl From<SyncSettings> for StoredSync {
    fn from(s: SyncSettings) -> Self {
        let copies = |g: Group| !s.leave_out.contains(&g);
        StoredSync {
            colour_theme: copies(Group::ColourTheme) && !copies(Group::OtherCharacter),
            after_stop: s.after_stop,
            what: None,
            leave_out: s.leave_out,
            full: false,
            own: s.own,
            fix_tags: s.fix_tags,
            skip: s.skip,
            backups: s.backups,
            channels: s.channels,
        }
    }
}

fn default_backups() -> usize {
    crate::eve_settings::backup::DEFAULT_KEEP
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings {
            after_stop: false,
            leave_out: Vec::new(),
            own: Vec::new(),
            fix_tags: true,
            skip: Vec::new(),
            backups: default_backups(),
            channels: Vec::new(),
        }
    }
}

impl SyncSettings {
    pub fn skips(&self, name: &str) -> bool {
        self.skip.iter().any(|s| s.eq_ignore_ascii_case(name))
    }

    pub fn options(&self) -> crate::eve_settings::sync::Options {
        crate::eve_settings::sync::Options {
            own: self.own.clone(),
            fix_tags: self.fix_tags,
            left_out: self.leave_out.clone(),
            channels: self.channels.clone(),
        }
    }

    /// Where backups go, keeping `backups` of them.
    pub fn backups(&self) -> crate::eve_settings::backup::Store {
        crate::eve_settings::backup::Store::new(self.backups)
    }
}

fn default_true() -> bool {
    true
}

/// `[preview_colors]` table: optional "#RRGGBB" overrides for the preview
/// chrome theme. Unset keys keep the theme's colour.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewColors {
    /// Title strip and border of the focused client's preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Title text on the active strip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_text: Option<String>,
    /// Title strip and border of other previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive: Option<String>,
    /// Title text on inactive strips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Thumbnail area before the first frame arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// The mark of who commands a fleet, wing or squad.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commander: Option<String>,
}

#[cfg(unix)]
fn default_enable_mouse() -> bool {
    true
}

// Off by default on Windows — most users remap side buttons at the
// driver level (Logi Options+, etc.) and use Dopamisk's keyboard
// hotkeys instead. When the native hook is on, it intercepts XBUTTON1/2
// from games and browsers (back/forward) which surprises users who
// didn't ask for cycling there.
#[cfg(windows)]
fn default_enable_mouse() -> bool {
    false
}

#[cfg(unix)]
fn default_forward_button() -> u16 {
    276 // BTN_SIDE (forward button, mouse button 9) — evdev code
}

#[cfg(windows)]
fn default_forward_button() -> u16 {
    2 // XBUTTON2 (forward side button)
}

#[cfg(unix)]
fn default_backward_button() -> u16 {
    275 // BTN_EXTRA (backward button, mouse button 8) — evdev code
}

#[cfg(windows)]
fn default_backward_button() -> u16 {
    1 // XBUTTON1 (backward side button)
}

#[cfg(unix)]
fn default_enable_keyboard() -> bool {
    false // Disabled by default to avoid conflicts with games that use Tab
}

#[cfg(windows)]
fn default_enable_keyboard() -> bool {
    true // F10/F11 are uncommon enough to enable by default for cycling
}

#[cfg(unix)]
fn default_forward_key() -> u16 {
    15 // KEY_TAB — evdev code
}

#[cfg(windows)]
fn default_forward_key() -> u16 {
    0x7A // VK_F11
}

#[cfg(unix)]
fn default_backward_key() -> u16 {
    15 // KEY_TAB (Modifier applied if set) — evdev code
}

#[cfg(windows)]
fn default_backward_key() -> u16 {
    0x79 // VK_F10
}

fn default_mouse_device_name() -> Option<String> {
    None
}

fn default_mouse_device_path() -> Option<String> {
    None
}

fn default_minimize_inactive() -> bool {
    false
}

fn default_keyboard_device_path() -> Option<String> {
    None
}

fn default_preview_width() -> u32 {
    320
}

fn default_preview_height() -> u32 {
    180
}

fn default_preview_opacity() -> u32 {
    100
}

/// The fewest refreshes a second `preview_fps` can ask for.
pub const MIN_PREVIEW_FPS: u32 = 5;

/// Smooth enough to see what a client is doing, and cheap.
fn default_preview_fps() -> u32 {
    20
}

fn default_show_previews() -> bool {
    true
}

fn default_check_for_new_versions() -> bool {
    true
}

fn default_mark_fleet_commanders() -> bool {
    true
}

fn default_hide_active_preview() -> bool {
    false
}

fn default_constrain_aspect() -> bool {
    false
}

fn default_display_mode() -> DisplayMode {
    DisplayMode::Previews
}

fn default_window_width() -> u32 {
    // Two columns fit.
    960
}

fn default_window_height() -> u32 {
    724
}

fn default_preview_font_size() -> f32 {
    14.0
}

impl Config {
    /// The colours of the previews and of the client list: `theme`'s, or those
    /// of Dopamisk's windows. `in_game`: a character's, that the windows have
    /// if none is chosen for them. None if that's what it takes and it isn't
    /// known yet.
    pub fn preview_theme(&self, in_game: Option<&Seeds>) -> Option<Theme> {
        let chosen = || self.window_theme.chosen().map(|(_, seeds)| seeds);
        let theme = match &self.theme {
            Some(name) => Theme::named(name),
            None => Theme::of(&chosen().or(in_game.copied())?),
        };
        Some(Theme {
            preview: theme.preview.with(self.preview_colors.as_ref()),
            ..theme
        })
    }

    /// Say what's wrong with `theme` and `[preview_colors]`, when they're read
    /// or changed.
    pub fn log_preview_theme(&self) {
        for problem in self.preview_theme_problems() {
            eprintln!("{problem}");
        }
    }

    fn preview_theme_problems(&self) -> Vec<String> {
        let theme = self.theme.as_ref().filter(|n| Theme::preset(n).is_none());
        let theme = theme.map(|n| {
            format!(
                "Unknown theme {n:?} (expected dopamisk, nord, nord-dark or \
                 nord-light); using dopamisk"
            )
        });
        let colors = self.preview_colors.iter().flat_map(|c| {
            [
                ("active", &c.active),
                ("active_text", &c.active_text),
                ("inactive", &c.inactive),
                ("text", &c.text),
                ("background", &c.background),
            ]
        });
        let colors = colors.filter_map(|(key, value)| {
            let value = value.as_ref()?;
            theme::parse_hex(value).is_none().then(|| {
                format!("preview_colors.{key} = {value:?} isn't a #RRGGBB colour; ignoring")
            })
        });
        theme.into_iter().chain(colors).collect()
    }

    /// The colour of who commands a fleet, wing or squad.
    pub fn commander_color(&self) -> Rgb {
        let own = self.preview_colors.as_ref();
        let own = own.and_then(|c| theme::parse_hex(c.commander.as_ref()?));
        own.unwrap_or(theme::COMMANDER)
    }

    /// The same, or None if they aren't marked.
    pub fn commander_mark(&self) -> Option<Rgb> {
        self.mark_fleet_commanders.then(|| self.commander_color())
    }

    /// The one that's there anyway isn't written down.
    pub fn set_commander_color(&mut self, color: Rgb) {
        let mut colors = self.preview_colors.take().unwrap_or_default();
        colors.commander = (color != theme::COMMANDER).then(|| theme::hex(color));
        self.preview_colors = (colors != PreviewColors::default()).then_some(colors);
    }

    /// Resolve the directory holding `config.toml`. Production callers
    /// get the platform-standard config dir (XDG on Linux, Roaming
    /// APPDATA on Windows) under a `dopamisk` subdir.
    ///
    /// Integration tests set `DOPAMISK_CONFIG_DIR` to a private temp
    /// directory so the test daemon reads/writes a config isolated
    /// from the user's real one. Necessary because on Windows
    /// `dirs::config_dir()` uses `SHGetKnownFolderPath`, which
    /// returns the canonical user folder regardless of the `APPDATA`
    /// env var — so env-overriding APPDATA alone doesn't isolate.
    /// The override IS the full directory (no implicit `dopamisk`
    /// subdir suffix), matching the value the test fixture provides.
    pub(crate) fn config_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("DOPAMISK_CONFIG_DIR") {
            return PathBuf::from(dir);
        }
        let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        path.push("dopamisk");
        path
    }

    fn config_path() -> PathBuf {
        let mut path = Self::config_dir();
        path.push("config.toml");
        path
    }

    #[cfg(unix)]
    fn detect_display_size() -> (u32, u32) {
        if let Ok(output) = std::process::Command::new("xrandr")
            .args(["--current"])
            .output()
        {
            if let Ok(stdout) = String::from_utf8(output.stdout) {
                for line in stdout.lines() {
                    if line.contains("*") && line.contains("x") {
                        // Parse line like: "7680x2160     60.00*+"
                        if let Some(resolution) = line.split_whitespace().next() {
                            if let Some((w, h)) = resolution.split_once('x') {
                                if let (Ok(width), Ok(height)) = (w.parse(), h.parse()) {
                                    return (width, height);
                                }
                            }
                        }
                    }
                }
            }
        }
        (1920, 1080)
    }

    #[cfg(windows)]
    fn detect_display_size() -> (u32, u32) {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        if w > 0 && h > 0 {
            (w as u32, h as u32)
        } else {
            (1920, 1080)
        }
    }

    pub(crate) fn build_default(display_width: u32, display_height: u32) -> Self {
        Self {
            display_width,
            display_height,
            panel_height: 0,
            eve_width: (display_width as f32 * 0.54) as u32, // ~54% of width
            eve_height: display_height,
            enable_mouse_buttons: default_enable_mouse(),
            forward_button: default_forward_button(),
            backward_button: default_backward_button(),
            enable_keyboard_buttons: default_enable_keyboard(),
            forward_key: default_forward_key(),
            backward_key: default_backward_key(),
            mouse_device_name: default_mouse_device_name(),
            mouse_device_path: default_mouse_device_path(),
            minimize_inactive: default_minimize_inactive(),
            keyboard_device_path: default_keyboard_device_path(),
            forward_modifier: None,
            backward_modifier: None,
            modifier_key: None,
            preview_width: default_preview_width(),
            preview_height: default_preview_height(),
            preview_opacity: default_preview_opacity(),
            preview_fps: default_preview_fps(),
            show_previews: default_show_previews(),
            hide_active_preview: default_hide_active_preview(),
            mark_fleet_commanders: default_mark_fleet_commanders(),
            hide_previews_unless_eve_focused: false,
            constrain_aspect: default_constrain_aspect(),
            toggle_previews_key: None,
            toggle_previews_modifier: None,
            toggle_threats_key: None,
            toggle_threats_modifier: None,
            hotkeys_eve_focus_only: false,
            characters: Vec::new(),
            display_mode: default_display_mode(),
            positions_locked: false,
            character_hotkeys: HashMap::new(),
            window_width: default_window_width(),
            window_height: default_window_height(),
            screen: None,
            preview_font: None,
            preview_font_size: default_preview_font_size(),
            preview_font_antialias: None,
            theme: None,
            preview_colors: None,
            window_theme: WindowTheme::default(),
            preview_output: None,
            dock: DockSettings::default(),
            close_to_tray: false,
            start_in_tray: false,
            check_for_new_versions: true,
            reopen_windows: true,
            main_character: None,
            route_characters: None,
            eve_settings_dir: None,
            eve_settings_page: None,
            sync: SyncSettings::default(),
            local_scan: ScanSettings::default(),
            grid_scan: ScanSettings::default(),
            intel: IntelSettings::default(),
            alerts: AlertSettings::default(),
            old_feed: None,
            map: MapSettings::default(),
            scanner: ScannerSettings::default(),
            mining: MiningSettings::default(),
            notifications: NotificationSettings::default(),
            opportunities: OpportunitySettings::default(),
            contracts: ContractSettings::default(),
            assets: AssetSettings::default(),
            windows: BTreeMap::new(),
        }
    }

    pub fn load() -> Result<Self> {
        let config_path = Self::config_path();

        if let Ok(contents) = fs::read_to_string(&config_path) {
            return Self::parse(&contents);
        }

        println!("Generating config based on your display...");
        let (display_width, display_height) = Self::detect_display_size();
        println!("Detected display: {}x{}", display_width, display_height);

        let config = Self::build_default(display_width, display_height);

        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let contents = toml::to_string_pretty(&config)?;
        fs::write(&config_path, contents)?;
        WAS_CREATED.store(true, Ordering::Relaxed);
        println!("Created config: {}", config_path.display());
        println!("Edit it to customize window sizes and positions");

        Ok(config)
    }

    /// Read config.toml's text, migrating older settings as `load` does.
    pub(crate) fn parse(contents: &str) -> Result<Self> {
        let mut config: Self = toml::from_str(contents).context("Failed to parse config.toml")?;
        config.migrate_modifier_key();
        config.migrate_watchers();
        config.migrate_hold_reminder();
        config.migrate_intel();
        config.map.migrate_homes();
        Ok(config)
    }

    /// Up to 1.0.0 each watcher had a switch of its own, and sent its
    /// alerts to the desktop. One that was on becomes the rule that does
    /// the same. The file needn't be written for that: until it is, the
    /// same rule comes out of it each time, and then the switch is gone.
    fn migrate_watchers(&mut self) {
        let watchers = [
            (Watch::Local, &mut self.local_scan),
            (Watch::Grid, &mut self.grid_scan),
        ];
        for (watch, settings) in watchers {
            if !std::mem::take(&mut settings.was_on) {
                continue;
            }
            let when = When::Threat(Threat {
                of: vec![watch],
                ..Default::default()
            });
            let rule = Rule {
                popup: false,
                desktop: true,
                urgency: settings.was_urgent,
                sound: None,
                ..Rule::new(when, BuiltIn::Warning)
            };
            let rules = &mut self.alerts.rules;
            match rules.iter_mut().find(|r| r.same(&rule)) {
                Some(there) => there.enabled = true,
                None => rules.push(rule),
            }
        }
    }

    /// Up to 1.x the reminder to compress was a setting of Mining. As with
    /// the watchers, the same rule comes out of the file until it's written.
    fn migrate_hold_reminder(&mut self) {
        let volume = self.alerts.volume;
        let rule = self
            .mining
            .old_reminder
            .take()
            .and_then(|old| old.alert(volume));
        let Some(rule) = rule else { return };
        let rules = &mut self.alerts.rules;
        if !rules.iter().any(|r| r.same(&rule)) {
            rules.push(rule);
        }
    }

    /// The main Intel window takes over what was chosen in the Feed and in
    /// Intel Reports, which it replaces, the first time.
    ///
    /// The Feed listed what an alert asked for even of the kinds left out,
    /// and the window doesn't. So with neither intel nor kills, or only
    /// alerts, it's "Only Alerts" with all that they may ask for.
    fn migrate_intel(&mut self) {
        let history = self.old_feed.take().unwrap_or_default();
        let now = self.intel.old_feed.take().unwrap_or_default();
        let reports = self.intel.old_reports.take().unwrap_or_default();
        if self.intel.windows.iter().any(|w| w.number == 1) {
            return;
        }
        // The screen where the channels are chosen, before a window had its name.
        if self.screen.as_deref() == Some("Intel") {
            self.screen = Some("Intel Sources".into());
        }
        let near = match history.intel {
            _ if !history.show_intel && !history.show_kills => Near::Alerts,
            OldFeedIntel::Alerts => Near::Alerts,
            OldFeedIntel::Near => now.near,
            OldFeedIntel::All => Near::Everywhere,
        };
        let asked = near == Near::Alerts;
        let kills = history.show_kills && now.show_kills;
        let kinds = [
            (IntelKind::ZKillboard, asked || kills),
            (IntelKind::Threats, history.show_threats),
            (IntelKind::EveNotifications, asked || history.show_eve),
            (IntelKind::Dopamisk, history.show_dopamisk),
        ];
        let channels = self.intel.channels.iter().map(|c| c.name.clone());
        let main = IntelWindow {
            near,
            jumps: now.jumps,
            left_out: (kinds.into_iter().filter(|(_, shown)| !shown))
                .map(|(kind, _)| kind)
                .collect(),
            left_out_channels: channels.filter(|_| !asked && !history.show_intel).collect(),
            compact: now.compact,
            pictures: now.pictures,
            show_region: now.show_region,
            nearest_first: now.nearest_first,
            newest_last: reports.newest_last,
            show_reporter: reports.show_reporter,
            ..IntelWindow::default()
        };
        self.intel.windows.insert(0, main);
        let before = ["Feed", "Intel Reports"].map(|title| self.windows.remove(title));
        if let Some(size) = before.into_iter().flatten().next() {
            self.windows.entry("Intel".into()).or_insert(size);
        }
    }

    /// Move the old `modifier_key` to `backward_modifier`. It only ever
    /// did anything when both cycle keys were the same (Tab + Shift+Tab);
    /// with different keys the backward key fired with or without it, so
    /// it is dropped.
    fn migrate_modifier_key(&mut self) {
        if let Some(m) = self.modifier_key.take() {
            if self.backward_modifier.is_none() && self.forward_key == self.backward_key {
                self.backward_modifier = Some(m);
            }
        }
    }

    pub fn save_default() -> Result<()> {
        let config_path = Self::config_path();
        let (display_width, display_height) = Self::detect_display_size();

        let config = Self::build_default(display_width, display_height);

        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let contents = toml::to_string_pretty(&config)?;
        fs::write(&config_path, contents)?;
        println!("Created config: {}", config_path.display());
        Ok(())
    }

    pub fn eve_height_adjusted(&self) -> u32 {
        self.display_height - self.panel_height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_settings_are_kept() {
        let mut c = Config::build_default(1920, 1080);
        c.scanner.left_out = vec!["Ana Prime".into()];
        c.scanner.columns = vec!["pilot".into(), "kills".into()];
        c.scanner.watch_pilots = false;
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().scanner, c.scanner);
        // A file from before, or with only some of it.
        let mut file: toml::Table = toml::from_str(&text).unwrap();
        file.remove("scanner");
        let before = file.to_string();
        let old = Config::parse(&before).unwrap();
        assert_eq!(old.scanner, ScannerSettings::default());
        let some = Config::parse(&format!("{before}\n[scanner]\nsort = \"kills\"\n")).unwrap();
        assert_eq!(some.scanner.sort, "kills");
        assert!(some.scanner.watch_dscans);
    }

    #[test]
    fn how_long_ships_are_remembered_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        assert_eq!(c.intel.ships_secs, 3600);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("ships_secs"), "an hour isn't written");
        c.intel.ships_secs = 0;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("ships_secs = 0"));
        assert_eq!(Config::parse(&text).unwrap().intel, c.intel);
    }

    #[test]
    fn how_long_wormholes_count_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        assert_eq!(c.intel.wormhole_secs, 86_400);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("wormhole_secs"), "a day isn't written");
        c.intel.wormhole_secs = 0;
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().intel, c.intel);
    }

    #[test]
    fn how_long_the_maps_popups_stay_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        assert_eq!(c.map.popup_secs, 60);
        c.map.popup_secs = 300;
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().map, c.map);
        // A file from before: a minute, as it was then.
        let old = text.replace("popup_secs = 300\n", "");
        assert_ne!(old, text);
        assert_eq!(Config::parse(&old).unwrap().map, MapSettings::default());
    }

    #[test]
    fn the_map_keeps_how_nearby_is_shown() {
        let mut c = Config::build_default(1920, 1080);
        assert_eq!((c.map.nearby_view.as_str(), c.map.nearby_rows), ("game", 3));
        assert!(c.map.nearby_row_gates);
        (c.map.nearby_view, c.map.nearby_rows) = ("rows".into(), 4);
        c.map.nearby_row_gates = false;
        let text = toml::to_string(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().map, c.map);
        // As it was written before there were rows.
        let old = |l: &&str| !l.starts_with("nearby_view") && !l.starts_with("nearby_row");
        let old: Vec<&str> = text.lines().filter(old).collect();
        let old = Config::parse(&old.join("\n")).unwrap().map;
        assert_eq!(old, MapSettings::default());
        // One from another version still loads.
        let other = text.replace("\"rows\"", "\"columns\"");
        assert_eq!(Config::parse(&other).unwrap().map.nearby_view, "columns");
    }

    #[test]
    fn whether_sites_have_labels_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        c.map.site_labels = false;
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().map, c.map);
        // A file from before: they have.
        let old = text.replace("site_labels = false\n", "");
        assert_ne!(old, text);
        assert!(Config::parse(&old).unwrap().map.site_labels);
    }

    #[test]
    fn whom_the_map_follows_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("following"), "the main isn't written");
        // A file from before: following on or off means the main.
        let off = text.replace("follow = true", "follow = false");
        assert_ne!(off, text);
        let off = Config::parse(&off).unwrap().map;
        assert!(!off.follow && off.following == Following::Main);
        for following in [Following::Flying, Following::Character("Ana Prime".into())] {
            c.map.following = following;
            let text = toml::to_string_pretty(&c).unwrap();
            assert_eq!(Config::parse(&text).unwrap().map, c.map);
        }
    }

    #[test]
    fn intel_channels_are_kept() {
        let mut c = Config::build_default(1920, 1080);
        let old = toml::to_string_pretty(&c).unwrap();
        c.intel.channels = vec![
            IntelChannel {
                name: "Some Intel".into(),
                region: Some("Delve".into()),
            },
            IntelChannel {
                name: "Other Intel".into(),
                region: None,
            },
        ];
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap().intel, c.intel);
        // A file from before: no channels, five minutes.
        let mut old: toml::Table = toml::from_str(&old).unwrap();
        old.remove("intel");
        let old = toml::to_string_pretty(&old).unwrap();
        assert_eq!(Config::parse(&old).unwrap().intel, IntelSettings::default());
    }

    /// Each window as it was left: what's in a file from before still counts.
    #[test]
    fn how_the_windows_were_left_is_kept() {
        let mut c = Config::build_default(1920, 1080);
        let old = toml::to_string_pretty(&c).unwrap();
        for key in [
            "\nscreen",
            "options_open",
            "feed_open",
            "\naround",
            "channel =",
        ] {
            assert!(!old.contains(key), "{key} is only written once it's set");
        }
        c.screen = Some("Alerts".into());
        c.map = MapSettings {
            tab: Some("Catch".into()),
            follow: false,
            around: Some("HED-GP".into()),
            from: Some("Jita".into()),
            feed_open: true,
            options_open: true,
            ..MapSettings::default()
        };
        c.scanner.grid = dscan::Filter::OnGrid;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("grid = \"on-grid\""));
        let read = Config::parse(&text).unwrap();
        assert_eq!((&read.screen, &read.intel), (&c.screen, &c.intel));
        assert_eq!(read.map, c.map);
        assert_eq!(read.scanner, c.scanner);
        let before = old.replace("follow = true\n", "");
        assert!(Config::parse(&before).unwrap().map.follow);
    }

    /// A file from when there were a Feed and Intel Reports, with this at
    /// its end.
    fn before_intel(old: &str) -> Config {
        let mut c = Config::build_default(1920, 1080);
        c.intel.windows.clear();
        let text = toml::to_string_pretty(&c).unwrap();
        let mut file: toml::Table = toml::from_str(&text).unwrap();
        file.remove("intel");
        Config::parse(&format!("{file}\n{old}")).unwrap()
    }

    #[test]
    fn the_intel_window_takes_over_what_was_chosen() {
        let plain = before_intel("");
        assert_eq!(plain.intel.windows, [IntelWindow::default()]);
        assert!(plain.windows.is_empty());

        // With settings that nothing takes over, too.
        let c = before_intel(
            r#"
            [feed]
            tab = "now"
            options_open = true
            intel = "near"
            show_intel = false
            show_kills = true
            show_threats = true
            show_eve = false
            show_dopamisk = true
            [intel]
            expire_secs = 300
            kills = true
            [[intel.channels]]
            name = "Some Intel"
            [intel.reports]
            channel = "Some Intel"
            newest_last = true
            compact = false
            ship_classes = false
            show_reporter = true
            show_channel = true
            [intel.feed]
            near = "jumps"
            jumps = 5
            nearest_first = true
            compact = true
            pictures = false
            show_abyssal = true
            show_kills = false
            [windows]
            Feed = [500, 700]
            "Intel Reports" = [600, 400]
            "#,
        );
        let main = IntelWindow {
            jumps: 5,
            left_out: vec![IntelKind::ZKillboard, IntelKind::EveNotifications],
            left_out_channels: vec!["Some Intel".into()],
            compact: true,
            pictures: false,
            nearest_first: true,
            newest_last: true,
            show_reporter: true,
            ..IntelWindow::default()
        };
        assert_eq!(c.intel.windows, std::slice::from_ref(&main));
        // Nothing is left of the windows that are gone.
        let sizes: Vec<_> = c.windows.iter().collect();
        assert_eq!(sizes, [(&"Intel".to_string(), &(500, 700))]);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("left_out = [\n    \"zkillboard\","), "{text}");
        for old in ["[feed]", "[intel.feed]", "[intel.reports]"] {
            assert!(!text.contains(old), "{text}");
        }

        // Once it's there, the old ones count no more.
        let again = format!("{text}\n[feed]\nintel = \"all\"\n");
        assert_eq!(Config::parse(&again).unwrap().intel.windows, [main]);
    }

    #[test]
    fn the_hold_reminder_becomes_an_alert() {
        let config = Config::build_default(1920, 1080);
        let mut file = toml::to_string(&config).unwrap();
        file += "\n[mining.hold_reminder]\nwhen = \"nearly-full\"\npercent = 85\n";
        let config = Config::parse(&file).unwrap();
        assert_eq!(config.alerts.nearly_full(), Some(85));
        // Written, it's only there, and stays the one it is.
        let text = toml::to_string(&config).unwrap();
        assert!(!text.contains("hold_reminder"), "{text}");
        assert_eq!(Config::parse(&text).unwrap().alerts, config.alerts);
    }

    #[test]
    fn what_a_newer_version_left_out_is_skipped() {
        let text = toml::to_string_pretty(&Config::build_default(1920, 1080)).unwrap();
        let mut file: toml::Table = toml::from_str(&text).unwrap();
        for table in ["intel", "notifications", "sync"] {
            file.remove(table);
        }
        let with = |tables: &str| Config::parse(&format!("{file}\n{tables}"));
        let c = with(
            r#"
            [[intel.windows]]
            jumps = 5
            left_out = ["zkillboard", "from-the-future", "threats"]
            [notifications]
            left_out = ["from-the-future", "wars"]
            [sync]
            own = ["from-the-future"]
            "#,
        )
        .unwrap();
        let main = c.intel.main();
        assert_eq!(main.jumps, 5);
        assert_eq!(main.left_out, [IntelKind::ZKillboard, IntelKind::Threats]);
        let wars = crate::eve_notifications::kinds::Group::Wars;
        assert_eq!(c.notifications.left_out, [wars]);
        assert!(c.sync.own.is_empty());
        // Skipped, it would be copied after all.
        let synced = |what| with(&format!("[sync]\nleave_out = [\"{what}\"]"));
        assert!(synced("overview").is_ok());
        assert!(synced("from-the-future").is_err());
    }

    #[test]
    fn new_versions_are_checked_for_unless_it_is_turned_off() {
        let text = toml::to_string_pretty(&Config::build_default(1920, 1080)).unwrap();
        let mut file: toml::Table = toml::from_str(&text).unwrap();
        // A config from before the setting.
        file.remove("check_for_new_versions");
        let old = Config::parse(&file.to_string()).unwrap();
        assert!(old.check_for_new_versions);

        let off = Config {
            check_for_new_versions: false,
            ..old
        };
        let text = toml::to_string_pretty(&off).unwrap();
        assert!(!Config::parse(&text).unwrap().check_for_new_versions);
    }

    #[test]
    fn an_intel_window_saved_on_its_systems_tab_still_loads() {
        // As 2.x wrote it, before Systems went to the map.
        let old = "[map]\nfeed_open = true\n\n[intel]\n\n[[intel.windows]]\nnumber = 1\n\
                   tab = \"systems\"\nnear = \"jumps\"\njumps = 5\nnearest_first = true\n";
        let text = toml::to_string_pretty(&Config::build_default(1920, 1080)).unwrap();
        let mut file: toml::Table = toml::from_str(&text).unwrap();
        file.remove("intel");
        file.remove("map");
        let c = Config::parse(&format!("{file}\n{old}")).unwrap();
        let main = c.intel.main();
        assert_eq!(
            (main.near, main.jumps, main.nearest_first),
            (Near::Jumps, 5, true)
        );
        assert!(c.map.feed_open && c.map.feed_at.is_none());
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(!text.contains("tab = \"systems\""), "{text}");

        let moved = FeedAt {
            corner: Corner::BottomLeft,
            x: 12,
            y: 40,
        };
        let c = Config {
            map: MapSettings {
                feed_at: Some(moved),
                ..MapSettings::default()
            },
            ..c
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("corner = \"bottom-left\""), "{text}");
        assert_eq!(Config::parse(&text).unwrap().map.feed_at, Some(moved));
    }

    #[test]
    fn which_intel_is_what_the_feed_listed() {
        let near = |intel: &str, near: &str| {
            let old = format!("[feed]\nintel = \"{intel}\"\n[intel.feed]\nnear = \"{near}\"");
            before_intel(&old).intel.windows[0].near
        };
        assert_eq!(near("alerts", "jumps"), Near::Alerts);
        assert_eq!(near("near", "regions"), Near::Regions);
        assert_eq!(near("all", "regions"), Near::Everywhere);
        let c = before_intel("[windows]\n\"Intel Reports\" = [600, 400]");
        assert_eq!(c.windows.get("Intel"), Some(&(600, 400)));
        // Neither of them: only what alerts asked for, and all of that.
        let old = "[feed]\nshow_intel = false\nshow_kills = false\nshow_eve = false\n\
                   [[intel.channels]]\nname = \"Some Intel\"";
        let main = before_intel(old).intel.main();
        assert_eq!(main.near, Near::Alerts);
        assert!(main.left_out.is_empty() && main.left_out_channels.is_empty());
    }

    #[test]
    fn scan_region_scales_and_clips_to_the_frame() {
        let r = ScanRegion {
            x: 10,
            y: 100,
            width: 20,
            height: 300,
            client: Some([1280, 720]),
            tab_line: None,
        };
        // Same size: as is. Twice the pixels (UI scale 2): doubled.
        assert_eq!(r.in_frame(1280, 720), Some((10, 100, 20, 300)));
        assert_eq!(r.in_frame(2560, 1440), Some((20, 200, 40, 600)));
        // A smaller frame clips the bottom.
        let raw = ScanRegion { client: None, ..r };
        assert_eq!(raw.in_frame(1280, 250), Some((10, 100, 20, 150)));
        assert_eq!(raw.in_frame(5, 720), None);
    }

    #[test]
    fn test_eve_height_adjusted_with_panel() {
        let config = Config {
            display_width: 1920,
            display_height: 1080,
            panel_height: 40,
            window_width: 720,
            window_height: 680,
            screen: None,
            preview_font: None,
            preview_font_size: 14.0,
            preview_font_antialias: None,
            theme: None,
            preview_colors: None,
            window_theme: WindowTheme::default(),
            preview_output: None,
            dock: DockSettings::default(),
            close_to_tray: false,
            start_in_tray: false,
            check_for_new_versions: true,
            reopen_windows: true,
            main_character: None,
            route_characters: None,
            eve_settings_dir: None,
            eve_settings_page: None,
            sync: SyncSettings::default(),
            local_scan: ScanSettings::default(),
            grid_scan: ScanSettings::default(),
            intel: IntelSettings::default(),
            alerts: AlertSettings::default(),
            old_feed: None,
            map: MapSettings::default(),
            scanner: ScannerSettings::default(),
            mining: MiningSettings::default(),
            notifications: NotificationSettings::default(),
            opportunities: OpportunitySettings::default(),
            contracts: ContractSettings::default(),
            assets: AssetSettings::default(),
            windows: BTreeMap::new(),
            eve_width: 1000,
            eve_height: 1080,
            enable_mouse_buttons: true,
            forward_button: 276,
            backward_button: 275,
            enable_keyboard_buttons: false,
            forward_key: 15,
            backward_key: 15,
            mouse_device_name: None,
            mouse_device_path: None,
            minimize_inactive: false,
            keyboard_device_path: None,
            forward_modifier: None,
            backward_modifier: None,
            modifier_key: None,
            preview_width: 320,
            preview_height: 180,
            preview_opacity: 100,
            preview_fps: 20,
            show_previews: true,
            hide_active_preview: false,
            mark_fleet_commanders: true,
            hide_previews_unless_eve_focused: false,
            constrain_aspect: false,
            toggle_previews_key: None,
            toggle_previews_modifier: None,
            toggle_threats_key: None,
            toggle_threats_modifier: None,
            hotkeys_eve_focus_only: false,
            characters: Vec::new(),
            display_mode: DisplayMode::Previews,
            positions_locked: false,
            character_hotkeys: HashMap::new(),
        };

        // Height should be: 1080 - 40 = 1040
        assert_eq!(config.eve_height_adjusted(), 1040);
    }

    #[test]
    fn test_eve_height_adjusted_without_panel() {
        let config = Config {
            display_width: 1920,
            display_height: 1080,
            panel_height: 0,
            window_width: 720,
            window_height: 680,
            screen: None,
            preview_font: None,
            preview_font_size: 14.0,
            preview_font_antialias: None,
            theme: None,
            preview_colors: None,
            window_theme: WindowTheme::default(),
            preview_output: None,
            dock: DockSettings::default(),
            close_to_tray: false,
            start_in_tray: false,
            check_for_new_versions: true,
            reopen_windows: true,
            main_character: None,
            route_characters: None,
            eve_settings_dir: None,
            eve_settings_page: None,
            sync: SyncSettings::default(),
            local_scan: ScanSettings::default(),
            grid_scan: ScanSettings::default(),
            intel: IntelSettings::default(),
            alerts: AlertSettings::default(),
            old_feed: None,
            map: MapSettings::default(),
            scanner: ScannerSettings::default(),
            mining: MiningSettings::default(),
            notifications: NotificationSettings::default(),
            opportunities: OpportunitySettings::default(),
            contracts: ContractSettings::default(),
            assets: AssetSettings::default(),
            windows: BTreeMap::new(),
            eve_width: 1000,
            eve_height: 1080,
            enable_mouse_buttons: true,
            forward_button: 276,
            backward_button: 275,
            enable_keyboard_buttons: false,
            forward_key: 15,
            backward_key: 15,
            mouse_device_name: None,
            mouse_device_path: None,
            minimize_inactive: false,
            keyboard_device_path: None,
            forward_modifier: None,
            backward_modifier: None,
            modifier_key: None,
            preview_width: 320,
            preview_height: 180,
            preview_opacity: 100,
            preview_fps: 20,
            show_previews: true,
            hide_active_preview: false,
            mark_fleet_commanders: true,
            hide_previews_unless_eve_focused: false,
            constrain_aspect: false,
            toggle_previews_key: None,
            toggle_previews_modifier: None,
            toggle_threats_key: None,
            toggle_threats_modifier: None,
            hotkeys_eve_focus_only: false,
            characters: Vec::new(),
            display_mode: DisplayMode::Previews,
            positions_locked: false,
            character_hotkeys: HashMap::new(),
        };

        assert_eq!(config.eve_height_adjusted(), 1080);
    }

    #[test]
    fn test_config_serialization() {
        let config = Config {
            display_width: 7680,
            display_height: 2160,
            panel_height: 0,
            window_width: 900,
            window_height: 800,
            screen: None,
            preview_font: None,
            preview_font_size: 14.0,
            preview_font_antialias: None,
            theme: None,
            preview_colors: None,
            window_theme: WindowTheme::default(),
            preview_output: None,
            dock: DockSettings::default(),
            close_to_tray: false,
            start_in_tray: false,
            check_for_new_versions: true,
            reopen_windows: true,
            main_character: None,
            route_characters: None,
            eve_settings_dir: None,
            eve_settings_page: None,
            sync: SyncSettings::default(),
            local_scan: ScanSettings::default(),
            grid_scan: ScanSettings::default(),
            intel: IntelSettings::default(),
            alerts: AlertSettings::default(),
            old_feed: None,
            map: MapSettings::default(),
            scanner: ScannerSettings::default(),
            mining: MiningSettings::default(),
            notifications: NotificationSettings::default(),
            opportunities: OpportunitySettings::default(),
            contracts: ContractSettings::default(),
            assets: AssetSettings::default(),
            windows: BTreeMap::new(),
            eve_width: 4147,
            eve_height: 2160,
            enable_mouse_buttons: true,
            forward_button: 276,
            backward_button: 275,
            enable_keyboard_buttons: false,
            forward_key: 15,
            backward_key: 15,
            mouse_device_name: None,
            mouse_device_path: None,
            minimize_inactive: false,
            keyboard_device_path: None,
            forward_modifier: None,
            backward_modifier: None,
            modifier_key: None,
            preview_width: 320,
            preview_height: 180,
            preview_opacity: 55,
            preview_fps: 72,
            show_previews: true,
            hide_active_preview: true,
            mark_fleet_commanders: false,
            hide_previews_unless_eve_focused: true,
            constrain_aspect: true,
            toggle_previews_key: Some(67),
            toggle_previews_modifier: Some(42),
            toggle_threats_key: Some(20),
            toggle_threats_modifier: Some(125),
            hotkeys_eve_focus_only: false,
            characters: Vec::new(),
            display_mode: DisplayMode::Previews,
            positions_locked: false,
            character_hotkeys: HashMap::new(),
        };

        let toml_str = toml::to_string(&config).unwrap();
        let deserialized: Config = toml::from_str(&toml_str).unwrap();

        assert_eq!(deserialized.display_width, 7680);
        assert_eq!(deserialized.display_height, 2160);
        assert_eq!(deserialized.eve_width, 4147);
        // Non-default on purpose: proves the value is actually persisted,
        // not silently masked by the serde default on load.
        assert_eq!(deserialized.preview_opacity, 55);
        assert_eq!(deserialized.preview_fps, 72);
        assert!(
            !deserialized.mark_fleet_commanders,
            "mark_fleet_commanders must survive a save/load round-trip"
        );
        assert!(
            deserialized.hide_active_preview,
            "hide_active_preview must survive a save/load round-trip"
        );
        assert!(
            deserialized.hide_previews_unless_eve_focused,
            "hide_previews_unless_eve_focused must survive a save/load round-trip"
        );
        assert!(
            deserialized.constrain_aspect,
            "constrain_aspect must survive a save/load round-trip"
        );
        assert_eq!(
            deserialized.toggle_previews_key,
            Some(67),
            "toggle_previews_key binding must survive a save/load round-trip"
        );
        assert_eq!(
            (
                deserialized.toggle_threats_key,
                deserialized.toggle_threats_modifier
            ),
            (Some(20), Some(125)),
            "the threat toggle binding must survive a save/load round-trip"
        );
        assert_eq!(
            deserialized.toggle_previews_modifier,
            Some(42),
            "toggle_previews_modifier must survive a save/load round-trip"
        );
        assert_eq!(
            deserialized.window_width, 900,
            "window_width must survive a save/load round-trip"
        );
        assert_eq!(
            deserialized.window_height, 800,
            "window_height must survive a save/load round-trip"
        );
    }

    #[test]
    fn a_watcher_alerts_for_all_its_systems_but_those_turned_off() {
        let mut config = Config::build_default(2560, 1440);
        let source = IntelSource {
            id: "made-up".into(),
            name: "Tower".into(),
            address: "https://intel.example/".into(),
            ..Default::default()
        };
        config.intel.sources = vec![source.clone()];
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("no_alerts"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.intel.sources[0].no_alerts.is_empty());
        config.intel.sources[0].no_alerts = vec![30_000_001, 30_000_002];
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.intel.sources[0].no_alerts, [30_000_001, 30_000_002]);
    }

    #[test]
    fn theme_and_preview_colors_round_trip() {
        let mut config = Config::build_default(2560, 1440);
        config.theme = Some("nord-light".into());
        config.preview_colors = Some(PreviewColors {
            active: Some("#BF616A".into()),
            ..Default::default()
        });
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("[preview_colors]"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.theme.as_deref(), Some("nord-light"));
        assert_eq!(back.preview_colors, config.preview_colors);

        // Unset theme settings stay out of the file entirely.
        let plain = toml::to_string_pretty(&Config::build_default(2560, 1440)).unwrap();
        assert!(!plain.contains("theme") && !plain.contains("preview_colors"));
    }

    #[test]
    fn the_windows_theme_is_written_only_if_there_is_one() {
        let mut config = Config::build_default(1920, 1080);
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("window_theme"), "{text}");
        assert_eq!(
            toml::from_str::<Config>(&text).unwrap().window_theme,
            WindowTheme::default()
        );

        let line = "#B08CFF,#8F7AD0,#0B0812,#F39058";
        config.window_theme = WindowTheme {
            name: Some("Hauling".into()),
            custom: vec![CustomTheme {
                name: "Hauling".into(),
                colors: line.into(),
            }],
            ..WindowTheme::default()
        };
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.window_theme, config.window_theme);
        let chosen = Seeds::parse(line).unwrap();
        assert_eq!(back.window_theme.chosen(), Some(("Hauling", chosen)));
    }

    #[test]
    fn the_previews_have_the_windows_colours() {
        let seeds = |name| PRESETS.iter().find(|p| p.name == name).unwrap().seeds;
        let (gallente, ore) = (seeds("Gallente"), seeds("ORE"));
        let mut config = Config::build_default(1920, 1080);
        // A character's: none until it's read.
        assert_eq!(config.preview_theme(None), None);
        let shown = config.preview_theme(Some(&gallente));
        assert_eq!(shown, Some(Theme::of(&gallente)));
        // One chosen in Settings is known at once, and goes over it.
        config.window_theme.name = Some("ORE".into());
        for in_game in [None, Some(&gallente)] {
            assert_eq!(config.preview_theme(in_game), Some(Theme::of(&ore)));
        }
        // `theme` goes over both.
        config.theme = Some("nord".into());
        for in_game in [None, Some(&gallente)] {
            assert_eq!(config.preview_theme(in_game), Some(Theme::NORD_DARK));
        }
    }

    #[test]
    fn preview_colors_go_over_every_theme() {
        let gallente = PRESETS.iter().find(|p| p.name == "Gallente").unwrap();
        let mut config = Config::build_default(1920, 1080);
        config.preview_colors = Some(PreviewColors {
            active: Some("#BF616A".into()),
            ..PreviewColors::default()
        });
        assert_eq!(config.preview_theme(None), None);
        for (theme, window, under) in [
            (None, None, Theme::of(&gallente.seeds)),
            (None, Some("Gallente"), Theme::of(&gallente.seeds)),
            (Some("nord"), None, Theme::NORD_DARK),
        ] {
            config.theme = theme.map(String::from);
            config.window_theme.name = window.map(String::from);
            let now = config.preview_theme(Some(&gallente.seeds)).unwrap();
            assert_eq!(now.preview.active, (0xbf, 0x61, 0x6a));
            assert_eq!(now.preview.inactive, under.preview.inactive);
            assert_eq!(now.list, under.list);
        }
    }

    #[test]
    fn a_theme_name_is_only_what_is_seen() {
        assert_eq!(theme_name(" Hauling \n"), "Hauling");
        assert_eq!(theme_name("a\u{202e}b\u{7}\u{2066}c\u{feff}"), "abc");
        assert_eq!(theme_name("\u{200f}\t"), "");
        assert_eq!(theme_name("Déjà 2 · x"), "Déjà 2 · x");
    }

    #[test]
    fn says_what_is_wrong_with_the_previews_theme() {
        let mut config = Config::build_default(1920, 1080);
        assert!(config.preview_theme_problems().is_empty());
        config.theme = Some("no\nrd".into());
        config.preview_colors = Some(PreviewColors {
            active: Some("red".into()),
            text: Some("#FFFFFF".into()),
            ..PreviewColors::default()
        });
        let said = config.preview_theme_problems();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains(r"no\nrd") && said[1].contains("active"));
        assert!(said.iter().all(|line| !line.contains('\n')));
    }

    #[test]
    fn a_custom_theme_has_a_name_of_its_own() {
        let mut themes = WindowTheme::default();
        let add = |themes: &mut WindowTheme, name: &str| {
            themes.custom.push(CustomTheme {
                name: name.into(),
                colors: "no colours".into(),
            })
        };
        assert_eq!(themes.new_name(), "Custom");
        add(&mut themes, "Custom");
        assert_eq!(themes.new_name(), "Custom 2");
        assert!(!themes.is_free("custom", None) && themes.is_free("custom", Some(0)));
        assert!(!themes.is_free("ore", None) && !themes.is_free("", None));
        // One that can't be read, and one that's gone: a character's then.
        for name in ["Custom", "Gone"] {
            themes.name = Some(name.into());
            assert_eq!(themes.chosen(), None);
        }
        themes.name = Some("ore".into());
        assert_eq!(themes.chosen().map(|(name, _)| name), Some("ORE"));
    }

    #[test]
    fn the_commanders_colour_is_written_only_if_it_is_ones_own() {
        let mut config = Config::build_default(2560, 1440);
        assert_eq!(config.commander_mark(), Some(theme::COMMANDER));
        config.set_commander_color((1, 2, 255));
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("commander = \"#0102FF\""), "{text}");
        let mut back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.commander_color(), (1, 2, 255));
        back.set_commander_color(theme::COMMANDER);
        assert_eq!(back.preview_colors, None);
        back.mark_fleet_commanders = false;
        assert_eq!(back.commander_mark(), None);
    }

    #[test]
    fn preview_theme_is_accepted_as_old_name_for_theme() {
        let mut text = toml::to_string_pretty(&Config::build_default(2560, 1440)).unwrap();
        text.insert_str(0, "preview_theme = \"nord\"\n");
        let config: Config = toml::from_str(&text).unwrap();
        assert_eq!(config.theme.as_deref(), Some("nord"));
        // Saved back under the new name.
        let saved = toml::to_string_pretty(&config).unwrap();
        assert!(saved.contains("theme = \"nord\"") && !saved.contains("preview_theme"));
    }

    #[test]
    fn dock_is_off_unless_asked_for() {
        let mut config = Config::build_default(2560, 1440);
        assert_eq!(config.dock.side, DockSide::Off);

        config.dock = DockSettings {
            side: DockSide::Right,
            monitor: Some("DP-1".into()),
            reserve: false,
            only_on_eve_workspaces: true,
            locked: true,
            order: vec!["assets".into(), "map".into()],
        };
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.dock, config.dock);

        // A config from before the dock, and one with the side alone.
        let mut table: toml::Table = toml::from_str(&text).unwrap();
        table.remove("dock");
        let old: Config = toml::from_str(&toml::to_string(&table).unwrap()).unwrap();
        assert_eq!(old.dock, DockSettings::default());
        let dock: DockSettings = toml::from_str("side = \"left\"").unwrap();
        assert_eq!((dock.side, dock.monitor), (DockSide::Left, None));
        assert!(
            dock.reserve && !dock.only_on_eve_workspaces && !dock.locked && dock.order.is_empty()
        );
    }

    #[test]
    fn sync_settings_round_trip() {
        let mut config = Config::build_default(2560, 1440);
        config.main_character = Some("Main".into());
        config.sync = SyncSettings {
            after_stop: true,
            leave_out: vec![Group::Sound],
            own: vec![Own::Route],
            fix_tags: false,
            skip: vec!["Alt Two".into()],
            backups: 25,
            channels: vec![ChannelRule {
                id: "player_0a".into(),
                name: "Ana's Ops".into(),
                skip: vec!["Alt Two".into()],
            }],
        };
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(
            text.contains("[sync]") && text.contains("leave_out = [\"sound\"]"),
            "{text}"
        );
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.sync, config.sync);
        assert!(back.sync.skips("alt two"));
        assert_eq!(back.main_character.as_deref(), Some("Main"));

        // One of before the groups.
        let older = |what: &str| {
            let old = format!("what = \"{what}\"\nfull = true");
            toml::from_str::<SyncSettings>(&old).unwrap()
        };
        assert_eq!(older("both").leave_out, []);
        assert_eq!(older("both").own, Own::ALL);
        let characters = older("char-only");
        assert_eq!(characters.leave_out, Group::ACCOUNT);
        assert!(!characters.options().copies_accounts());
        let accounts = older("user-only");
        assert_eq!(accounts.leave_out, Group::CHARACTER);
        assert_eq!(accounts.own, [Own::HudPositions, Own::WeaponGroups]);
        assert!(!accounts.options().copies_characters());

        // The colour theme was a part of Everything Else.
        let read = |text: &str| toml::from_str::<SyncSettings>(text).unwrap();
        let other = "leave_out = [\"other-character\"]";
        let both = [Group::OtherCharacter, Group::ColourTheme];
        assert_eq!(read(other).leave_out, both);
        assert_eq!(read("leave_out = [\"sound\"]").leave_out, [Group::Sound]);
        // Copied alone since, that stays so.
        for leave_out in [vec![Group::OtherCharacter], vec![Group::ColourTheme]] {
            let alone = SyncSettings {
                leave_out,
                ..SyncSettings::default()
            };
            assert_eq!(read(&toml::to_string(&alone).unwrap()), alone);
        }

        // An older config without [sync] gets the defaults: fix tags on,
        // nothing automatic.
        let mut table: toml::Table = toml::from_str(&text).unwrap();
        table.remove("sync");
        let old: Config = toml::from_str(&toml::to_string(&table).unwrap()).unwrap();
        assert_eq!(old.sync, SyncSettings::default());
        assert!(old.sync.fix_tags && !old.sync.after_stop);
        assert_eq!(old.sync.backups, 10);
    }

    #[test]
    fn folded_parts_are_kept_and_unknown_ones_do_no_harm() {
        let old = "sort = \"kills\"\nleft_out = [\"Red Corp\"]\n";
        let mut scanner: ScannerSettings = toml::from_str(old).unwrap();
        assert!(scanner.folded.is_empty() && !scanner.leave_out_friends);
        scanner.folded.insert("later-version".into(), true);
        scanner.folded.insert("ships".into(), true);
        let text = toml::to_string_pretty(&scanner).unwrap();
        assert_eq!(toml::from_str::<ScannerSettings>(&text).unwrap(), scanner);
    }

    #[test]
    fn old_modifier_key_moves_to_backward_modifier_only_for_a_shared_key() {
        let mut text = toml::to_string_pretty(&Config::build_default(2560, 1440)).unwrap();
        assert!(!text.contains("modifier_key"), "never written back");
        text.insert_str(0, "modifier_key = 42\n");

        // Tab / Shift+Tab: the modifier was what made backward reachable.
        let mut shared: Config = toml::from_str(&text).unwrap();
        shared.forward_key = 15;
        shared.backward_key = 15;
        shared.migrate_modifier_key();
        assert_eq!(shared.backward_modifier, Some(42));
        assert_eq!(shared.forward_modifier, None);
        assert_eq!(shared.modifier_key, None);

        // Different keys: backward fired with or without it, so drop it.
        let mut distinct: Config = toml::from_str(&text).unwrap();
        distinct.forward_key = 27;
        distinct.backward_key = 26;
        distinct.migrate_modifier_key();
        assert_eq!(distinct.backward_modifier, None);
        assert_eq!(distinct.modifier_key, None);
    }

    /// The file of 1.0.0, with these lines under each watcher.
    fn of_1_0_0(local: &str, grid: &str) -> String {
        let mut file = Config::build_default(1920, 1080);
        file.local_scan.region = Some(ScanRegion {
            x: 20,
            y: 60,
            width: 230,
            height: 440,
            client: None,
            tab_line: None,
        });
        let text = toml::to_string_pretty(&file).unwrap();
        // It had no alerts.
        let mut table: toml::Table = toml::from_str(&text).unwrap();
        table.remove("alerts");
        for (name, lines) in [("local_scan", local), ("grid_scan", grid)] {
            let lines: toml::Table = toml::from_str(lines).unwrap();
            let scan = table[name].as_table_mut().unwrap();
            scan.extend(lines);
        }
        toml::to_string_pretty(&table).unwrap()
    }

    #[test]
    fn a_watcher_that_was_on_becomes_an_alert() {
        use crate::notify::Urgency;
        let old = of_1_0_0(
            "enabled = true\nurgency = \"critical\"",
            "enabled = true\nurgency = \"low\"",
        );
        let config = Config::parse(&old).unwrap();
        // What each did, and nothing else.
        let does = |r: &Rule| (r.popup, r.desktop, r.sound.is_some(), r.repeat_secs);
        let rules = &config.alerts.rules;
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.enabled));
        assert!(rules.iter().all(|r| does(r) == (false, true, false, 0)));
        let urgency = |watch| config.alerts.threats(watch).next().unwrap().urgency;
        assert_eq!(urgency(Watch::Local), Urgency::Critical);
        assert_eq!(urgency(Watch::Grid), Urgency::Low);
        // The same each time, as long as it isn't written.
        assert_eq!(Config::parse(&old).unwrap().alerts, config.alerts);
        // Written, the switch is gone and the rule is there once.
        let new = toml::to_string_pretty(&config).unwrap();
        let table: toml::Table = toml::from_str(&new).unwrap();
        for name in ["local_scan", "grid_scan"] {
            let scan = table[name].as_table().unwrap();
            assert!(!scan.contains_key("enabled") && !scan.contains_key("urgency"));
        }
        let mut again = Config::parse(&new).unwrap();
        assert_eq!(again.alerts, config.alerts);
        assert!(again.local_scan.has_region() && !again.grid_scan.has_region());
        // Removed, it stays so.
        again.alerts.rules.clear();
        let without = toml::to_string_pretty(&again).unwrap();
        assert!(Config::parse(&without).unwrap().alerts.rules.is_empty());
        // Switched on by hand where the rule is there already.
        let mut table = table;
        table["alerts"]["rules"][0]["enabled"] = false.into();
        let scan = table["local_scan"].as_table_mut().unwrap();
        scan.insert("enabled".into(), true.into());
        let both = Config::parse(&toml::to_string(&table).unwrap()).unwrap();
        assert_eq!(both.alerts, config.alerts);
    }

    #[test]
    fn a_watcher_that_was_off_is_no_alert() {
        let config = Config::parse(&of_1_0_0("enabled = false", "urgency = \"low\"")).unwrap();
        assert!(config.alerts.rules.is_empty());
        // Critical unless it said otherwise, and with a region or without.
        let config = Config::parse(&of_1_0_0("", "enabled = true")).unwrap();
        let rules = &config.alerts.rules;
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].urgency, crate::notify::Urgency::Critical);
    }

    #[test]
    fn the_tab_setup_reads_back() {
        let s: ScanSettings = toml::from_str(
            r#"
            [region]
            x = 1
            y = 2
            width = 300
            height = 400
            tab_line = 24

            [[tabs]]
            name = ""
            grid = "00"
            colour = [1, 2, 3]
            span = [5, 40]

            [[tabs]]
            name = "Combat"
            grid = "00"
            colour = [1, 2, 3]
            "#,
        )
        .unwrap();
        assert_eq!(s.region.unwrap().tab_line, Some(24));
        assert_eq!(s.tabs[0].span, Some([5, 40]));
        assert_eq!(s.tabs[1].span, None);
        let back: ScanSettings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn one_switch_for_homes_and_clones_becomes_two() {
        let mut config = Config::build_default(1920, 1080);
        let mut read = |old: &str| {
            config.map = MapSettings::default();
            let written = toml::to_string(&config).unwrap();
            let kept = |line: &&str| {
                !["home_stations", "jump_clones", "assets ="]
                    .iter()
                    .any(|key| line.starts_with(key))
            };
            let written: Vec<&str> = written.lines().filter(kept).collect();
            let old = format!("[map]\n{old}");
            Config::parse(&written.join("\n").replace("[map]", &old))
                .unwrap()
                .map
        };
        for on in [true, false] {
            let map = read(&format!("homes = {on}\nstations = true\nassets = true"));
            assert_eq!((map.home_stations, map.jump_clones), (on, on));
            assert!(map.assets && map.old_homes.is_none());
        }
        assert_eq!(read(""), MapSettings::default());
        let apart = read("home_stations = false\njump_clones = true");
        assert!(!apart.home_stations && apart.jump_clones && !apart.assets);
    }

    #[test]
    fn places_left_out_of_menus_are_kept() {
        let before: MapSettings = toml::from_str("colors = \"jumps\"").unwrap();
        assert!(before.left_out_places.is_empty(), "all are listed");
        assert!(!toml::to_string(&before).unwrap().contains("left_out"));
        let out = MapSettings {
            left_out_places: vec!["Ansiblex".into(), "NPC Stations".into()],
            ..before
        };
        let kept: MapSettings = toml::from_str(&toml::to_string(&out).unwrap()).unwrap();
        assert_eq!(kept, out);
    }
}
