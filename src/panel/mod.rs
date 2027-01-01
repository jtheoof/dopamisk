//! The config panel, on gpui: `dopamisk start` runs it on the main
//! thread, next to the daemon's worker thread, and `dopamisk panel`
//! opens the window alone. Looks: docs/design.md. Pattern: this comment
//! and docs/gpui-panel.md.
//!
//! - `app`: the window's lifecycle, the tray, tray and daemon requests,
//!   the store's timers.
//! - `main_window`: the list of the features, with Settings, About and
//!   Quit. `about`: the version, the licence and the thanks.
//! - `chrome`: the settings' window, its tabs in the title bar, and what
//!   every window has: our own decorations and the action bar.
//! - `theme`, `tokens`, `eve_theme`: colours from the main's EVE theme,
//!   the type scale and spacing. The only places with colour and size
//!   literals: a test in `literals` fails on one anywhere else.
//! - `kit`: the widgets. `store`: config.toml and eve_accounts.toml.
//! - `screens`: one file per screen, a tab of the settings or a part of
//!   one (`screens::group`).
//! - `intel`: what the intel channels say, followed in the background.
//! - `dock`: the Main Window's list as a bar along a screen's edge, as
//!   EVE's Neocom.
//! - `order`: the order of the features' icons, there and in the Main
//!   Window.
//! - `lineup`: the order of the player's characters, in every list of them.
//! - `logins`: who is logged in with EVE, and logging in and out.
//! - `timers`: the timers of Sovereignty Hubs, while something needs them.
//! - `structures`: the structures of the systems looked at on the map.
//! - `waypoints`: setting destinations in the game, and how it went.
//! - `places`: what my characters have where, for the map.
//! - `routes`: what menus have for that, and whose routes it's about.
//! - `mining`: sites to mine, from all their sources.
//! - `layer`: windows over the game, and the screens they can be on.
//! - `history`: back and forward in each window, from where its screens
//!   say they are.
//! - `windows`: features in windows of their own, opened from the
//!   Main Window or the dock. They're screens as well, listed in `screens::windows`: a
//!   view fills its window, and scrolls what needs it itself.
//!
//! # The screen pattern
//!
//! A screen is two types in its own file under `screens/`:
//!
//! - **The state** (`impl Screen`): built once when the panel starts, it
//!   lives as long as the app, window open or not. It holds what the
//!   screen knows (often a toolkit-neutral model, like `sync_model`),
//!   handles messages in plain methods, runs background jobs and timers,
//!   and saves. Nothing about widgets.
//! - **The view** (`Screen::View`, `impl Render`): built each time the
//!   window opens. It holds the widgets that keep state of their own
//!   (`kit::TextInput`'s `InputState`, `kit::Dropdown`'s `Choices`,
//!   `kit::Slider`'s `SliderState`) and draws the screen with the kit.
//!
//! Widgets that keep their own state are kept in step both ways, always
//! the same way:
//!
//! - widget → state: the view subscribes to the widget's events
//!   (`cx.subscribe_in`) and calls a method of the state;
//! - state → widget: the view observes the state and the store
//!   (`cx.observe_in`) and writes values back with guarded setters
//!   (`kit::set_text`, `Choices::set`) that do nothing when the widget
//!   already shows the value, so typing and open lists aren't disturbed.
//!
//! Stateless widgets (`Button`, `Checkbox`, `Radios`) take their value
//! from the state on every render and report through a closure that
//! updates the state entity. `render` only reads.
//!
//! Config: `shared.config(cx)` reads it; `shared.edit(cx, move |c| ...)`
//! changes it. An edit sets only what changed (it runs again on the file
//! as it is on disk when written, so the daemon's and anyone else's
//! changes survive), shows at once to every screen that observes
//! `shared.store`, and is written once edits stop for 300 ms. Accounts:
//! `shared.accounts(cx)`, and `store.edit_accounts` to change them.
//!
//! Live settings: `shared.live(|l| l.preview_width = w)` changes what the
//! previews show right away; `edit` the config as well to keep it.
//!
//! Background jobs: `cx.background_spawn` the work in the state, then
//! `cx.spawn` to await it and update the state. While a job writes,
//! `Screen::busy` returns what it does: the window won't close and the
//! panel won't quit meanwhile.
//!
//! Tray requests meant for screens (`UiRequest::ClientsStopping`,
//! `RegionPicked`) arrive in `Screen::request`; `Screen::shown` says when
//! the screen is seen, for work that only matters then.
//!
//! Back and forward: a screen with more than one place to be, such as tabs or
//! a form that takes its whole room, says in `Screen::place` which one is
//! shown, from its state, and goes to one in `Screen::go`. Nothing else: the
//! window sees by itself when that changed. See `history`.
//!
//! See `screens/sync.rs` for a full example and docs/gpui-panel.md for a
//! minimal one.

mod about;
mod app;
mod chrome;
mod contracts;
mod copying;
mod crew;
mod dock;
mod eve_flags;
mod eve_notifications;
mod eve_theme;
mod happened;
mod history;
mod intel;
mod intel_sources;
mod kit;
mod layer;
mod leave;
mod lineup;
#[cfg(test)]
mod literals;
mod logins;
mod main_window;
mod mining;
mod motion;
mod order;
mod pilots;
mod places;
mod projects;
mod reopen;
mod routes;
mod screens;
mod sources;
mod standings;
pub mod store;
mod structures;
mod tackled;
mod theme;
mod timers;
pub mod tokens;
mod waypoints;
mod windows;
#[cfg(test)]
mod wording;

pub use app::{run, Mode};
pub use theme::read_seeds;
pub use windows::APP_ID;
