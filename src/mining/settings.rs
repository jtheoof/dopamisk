//! `[mining]` in config.toml.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSettings {
    /// Take sites from what's copied: Probe Scanner results, a sovereignty
    /// hub's upgrades, tables.
    pub watch_copies: bool,
}

impl Default for MiningSettings {
    fn default() -> Self {
        MiningSettings { watch_copies: true }
    }
}
