//! `[mining]` in config.toml.

use super::columns::Picks;
use crate::eve_data::sites::Kind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSettings {
    /// Take sites from what's copied: Probe Scanner results, a sovereignty
    /// hub's upgrades, tables.
    pub watch_copies: bool,
    /// `[[mining.sources]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceSettings>,
}

impl Default for MiningSettings {
    fn default() -> Self {
        MiningSettings {
            watch_copies: true,
            sources: Vec::new(),
        }
    }
}

/// Which sites the map shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Filter {
    #[default]
    All,
    /// But Mercoxit, which takes other modules.
    Ore,
    Ice,
    Mercoxit,
}

impl Filter {
    pub const ALL: [(Filter, &str); 4] = [
        (Filter::All, "All Sites"),
        (Filter::Ore, "Ore"),
        (Filter::Ice, "Ice"),
        (Filter::Mercoxit, "Mercoxit"),
    ];

    pub fn takes(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Ore => kind == Kind::Ore,
            Filter::Ice => kind == Kind::Ice,
            Filter::Mercoxit => kind == Kind::Mercoxit,
        }
    }
}

/// How sites come from a website.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// A script in the user's browser sends the page's tables.
    #[default]
    Page,
    /// Dopamisk asks an address for JSON (`super::feed`).
    Json,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSettings {
    /// Made up when it's added.
    pub id: String,
    pub name: String,
    pub address: String,
    pub way: Way,
    pub paused: bool,
    /// The SHA-256 of the key its script has. Of a JSON address, the key
    /// itself is in the keyring.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub script: String,
    /// What the user corrected in its table.
    #[serde(skip_serializing_if = "is_default")]
    pub columns: Picks,
}

fn is_default(picks: &Picks) -> bool {
    *picks == Picks::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_short_and_read_back() {
        let mut settings = MiningSettings::default();
        assert_eq!(toml::to_string(&settings).unwrap(), "watch_copies = true\n");
        settings.sources.push(SourceSettings {
            id: "a1".into(),
            name: "Timers".into(),
            address: "https://mining.example/timers".into(),
            script: "00".into(),
            ..SourceSettings::default()
        });
        let text = toml::to_string(&settings).unwrap();
        assert!(!text.contains("columns"), "{text}");
        assert_eq!(toml::from_str::<MiningSettings>(&text).unwrap(), settings);
        settings.sources[0].columns.left = Some("Next".into());
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<MiningSettings>(&text).unwrap(), settings);
    }
}
