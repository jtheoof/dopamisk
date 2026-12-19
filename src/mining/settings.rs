//! `[mining]` in config.toml.

use super::columns::Picks;
use crate::eve_data::sites::Kind;
use reqwest::Url;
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

/// Why an address can't be one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadAddress {
    NotOne,
    NotHttps,
    /// It would end up in config.toml.
    Password,
}

impl std::fmt::Display for BadAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            BadAddress::NotOne => "This isn't a web address. It starts with https://.",
            BadAddress::NotHttps => "It has to start with https://, or the key could be read.",
            BadAddress::Password => "Leave the name and password out of the address.",
        })
    }
}

/// The address the user gave, as a browser writes it, without what's after
/// a `#`. `local`: to try it with a made-up site on this computer.
pub fn address(text: &str, way: Way, local: bool) -> Result<Url, BadAddress> {
    let text = text.trim();
    let full = match text.contains("://") {
        true => text.to_string(),
        false => format!("https://{text}"),
    };
    let mut url = Url::parse(&full).map_err(|_| BadAddress::NotOne)?;
    let host = url.host_str().unwrap_or_default();
    if !matches!(url.scheme(), "http" | "https") || !(host.contains('.') || host == "localhost") {
        return Err(BadAddress::NotOne);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(BadAddress::Password);
    }
    let here = local && matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
    if way == Way::Json && url.scheme() != "https" && !here {
        return Err(BadAddress::NotHttps);
    }
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let page = |text| address(text, Way::Page, false).map(String::from);
        let whole = Ok("https://mining.example/timers".to_string());
        assert_eq!(page(" mining.example/timers#top "), whole);
        assert_eq!(
            page("http://mining.example").unwrap(),
            "http://mining.example/"
        );
        for text in [
            "",
            "timers",
            "javascript://x.y/",
            "file:///etc/passwd",
            "https://",
        ] {
            assert_eq!(page(text), Err(BadAddress::NotOne), "{text}");
        }
        assert_eq!(page("https://a:b@x.example"), Err(BadAddress::Password));
        let json = |text, local| address(text, Way::Json, local).map(|_| ());
        assert_eq!(json("http://x.example", false), Err(BadAddress::NotHttps));
        assert_eq!(
            json("http://127.0.0.1:8000", false),
            Err(BadAddress::NotHttps)
        );
        assert_eq!(json("http://127.0.0.1:8000", true), Ok(()));
        assert_eq!(json("http://x.example", true), Err(BadAddress::NotHttps));
    }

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
