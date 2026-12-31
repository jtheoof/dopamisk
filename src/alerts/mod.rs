//! Intel Alerts, after Rift (see `docs/rift-features.md`): rules the user
//! writes, "when this happens, do that".
//!
//! - `kind`: the kinds of alerts, each under a header of its own.
//! - `rules`: a rule, as it's kept in config.toml, and as a sentence.
//! - `engine`: which rules something new sets off, and what to show.
//! - `docked`: whether characters are, for the rules about undocked ones.
//! - `game_log`: what happens to a character, from EVE's game logs.
//! - `watch` follows the game logs and the chat on a thread, for
//!   `panel::screens::alerts`, which has the screen and does what the
//!   rules say. Intel comes from `panel::intel`.
//! - `shortcut`: the key that switches In-Game Threat.
//! - `sound`: the sounds of our own, and how all are played.
//! - `installed`: those installed on the system.

pub mod docked;
pub mod engine;
pub mod game_log;
pub mod installed;
pub mod kind;
pub mod overviews;
pub mod rules;
pub mod shortcut;
pub mod sound;
pub mod watch;
