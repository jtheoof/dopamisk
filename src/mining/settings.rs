//! `[mining]` in config.toml.

use super::columns::Picks;
use super::names;
use super::price::{Priced, Terms};
use super::reminder::{Reminder, When};
use super::rows::{Column, MinerColumn, OreColumn, Sort};
use crate::eve_data::sites::Kind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSettings {
    /// Take what's copied: Probe Scanner results, a sovereignty hub's
    /// upgrades, tables, survey scans and what's in a hold.
    pub watch_copies: bool,
    /// What a new session's ore is sold at, and `prices` the map's too.
    #[serde(skip_serializing_if = "is_first")]
    pub prices: Priced,
    /// In percent.
    #[serde(skip_serializing_if = "is_all")]
    pub buyer_pays: u32,
    /// What sessions are called: see `super::names`.
    #[serde(skip_serializing_if = "is_usual_name")]
    pub names: String,
    /// The reminder to compress.
    #[serde(skip_serializing_if = "Reminder::is_default")]
    pub hold_reminder: Reminder,
    /// `[[mining.sources]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceSettings>,
    /// How the Mining window's tables are sorted.
    #[serde(skip_serializing_if = "is_usual")]
    pub ores: Sort<OreColumn>,
    #[serde(skip_serializing_if = "is_usual")]
    pub miners: Sort<MinerColumn>,
    /// Which sites its Sites tab lists.
    #[serde(skip_serializing_if = "is_every")]
    pub sites: Filter,
    /// And at most so many jumps from the player's characters. 0 is any
    /// distance.
    #[serde(skip_serializing_if = "is_usual_way")]
    pub sites_within: u32,
}

/// How far a site can be to be listed.
pub const WITHINS: [u32; 5] = [0, 3, 5, 10, 20];
const WITHIN: u32 = 10;

fn is_every(filter: &Filter) -> bool {
    *filter == Filter::All
}

fn is_usual_way(jumps: &u32) -> bool {
    *jumps == WITHIN
}

fn is_first(prices: &Priced) -> bool {
    *prices == Priced::default()
}

fn is_all(percent: &u32) -> bool {
    *percent == 100
}

fn is_usual_name(form: &str) -> bool {
    form == names::USUAL
}

impl MiningSettings {
    pub fn terms(&self) -> Terms {
        Terms {
            prices: self.prices,
            buyer_pays: self.buyer_pays,
        }
    }

    /// The game logs are only followed if something needs them.
    pub fn needs_game_logs(&self) -> bool {
        self.hold_reminder.when != When::Off
    }
}

fn is_usual<C: Column + Default>(sort: &Sort<C>) -> bool {
    *sort == Sort::default()
}

impl Default for MiningSettings {
    fn default() -> Self {
        MiningSettings {
            watch_copies: true,
            prices: Priced::default(),
            buyer_pays: 100,
            names: names::USUAL.into(),
            hold_reminder: Reminder::default(),
            sources: Vec::new(),
            ores: Sort::default(),
            miners: Sort::default(),
            sites: Filter::All,
            sites_within: WITHIN,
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
        settings.prices = Priced::Raw;
        settings.buyer_pays = 90;
        let text = toml::to_string(&settings).unwrap();
        let says = "watch_copies = true\nprices = \"raw\"\nbuyer_pays = 90\n";
        assert_eq!(text, says);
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
