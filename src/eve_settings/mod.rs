//! Settings sync between EVE characters: copy a main's settings to its
//! alts, keeping each alt's own ship and drone setup, and copy graphics
//! between launcher settings profiles. Driven from the config panel's
//! Sync tab. Ported from the `eve-copy-settings` and `eve-settings-merge`
//! scripts.
//!
//! Nothing here writes while an EVE client runs: EVE rewrites its settings
//! files about once a minute, and when it exits. Every write is preceded by a
//! backup of every settings profile, which can be restored.

pub mod accounts;
pub mod backup;
pub mod brackets;
pub mod choose;
pub mod confirmations;
pub mod detect;
pub mod drones;
pub mod edit;
pub mod graphics;
pub mod later;
pub mod layout;
pub mod marshal;
pub mod merge;
pub mod overview;
pub mod overview_setup;
pub mod sync;
pub mod windows;

#[cfg(test)]
mod parity;
