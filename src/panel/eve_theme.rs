//! A character's EVE colour theme, read from EVE's settings files
//! (docs/design.md, "A character's in-game theme"):
//!
//! - `core_char_<character id>.dat`: `wndColorThemeID`, a preset's path
//!   (`UI/ColorThemes/Photon`) or a custom theme's UUID, and
//!   `only_tint_active_window`, a boolean.
//! - `core_user_<account id>.dat`: `custom_color_themes` =
//!   `{version, themes: [{id: <uuid>, name, tint, accent, focus, <4th>}]}`,
//!   colours as `#AARRGGBB` strings.
//!
//!   The colours of its overview's flags are there too: see
//!   `super::eve_flags`.
//!
//! Photon is the fallback whenever something is missing or unreadable.
//! Finding the files (`locate`) reads the game logs for character names,
//! so it's done when who's followed, the folder or the known accounts change;
//! reading them (`read`) is cheap, and
//! `Source::stamp` tells when to read again.

use std::path::PathBuf;
use std::time::SystemTime;

use super::eve_flags::Flags;
use super::tokens::{preset_by_id, Rgb, Seeds, PHOTON};
use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::eve_settings::layout::{Layout, DEFAULT_PROFILE};
use crate::eve_settings::marshal::{self, Node};

/// The theme of Dopamisk's windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EveTheme {
    /// The preset's or the custom theme's name, for display.
    pub name: String,
    pub seeds: Seeds,
    /// EVE's "Only tint active window's background".
    pub only_tint_active: bool,
    /// Its overview's, for our own flags.
    pub flags: Flags,
    /// Its `wndColorThemeID`, for the log.
    pub id: Option<String>,
    /// Why it's Photon in the place of the character's own.
    pub trouble: Option<Trouble>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The character's file can't be read.
    Unread,
    /// It's a theme that Dopamisk doesn't know.
    Unknown,
}

impl Default for EveTheme {
    fn default() -> Self {
        EveTheme {
            name: PHOTON.name.to_string(),
            seeds: PHOTON.seeds,
            only_tint_active: false,
            flags: Flags::default(),
            id: None,
            trouble: None,
        }
    }
}

/// The settings files a character's theme is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub char_file: PathBuf,
    /// Account files that may hold a custom theme of it: its account's if
    /// known, else every account's in its profile and in Default.
    pub user_files: Vec<PathBuf>,
}

impl Source {
    /// The files' modification times: read again when they change.
    pub fn stamp(&self) -> Vec<Option<SystemTime>> {
        std::iter::once(&self.char_file)
            .chain(&self.user_files)
            .map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
            .collect()
    }
}

/// Find the settings files of a character. Slow (it reads the game
/// logs for names): call it off the UI thread, and only when who it is,
/// the folder or the known accounts change.
pub fn locate(config: &Config, name: &str) -> Result<Source, String> {
    let layout = Layout::discover(config.eve_settings_dir.as_deref())?;
    let id = id_of(layout.names(), name).ok_or_else(|| format!("no game log names {name}"))?;
    let accounts = Accounts::load().unwrap_or_default();
    let account = accounts.of(name);
    let profile = account.map_or(DEFAULT_PROFILE, |a| a.profile_name());
    let dir = layout.profile_dir(profile);
    let char_file = layout
        .existing(&dir.join(format!("core_char_{id}.dat")))
        .ok_or_else(|| format!("no settings file for {name}"))?;
    let user_files = match account {
        Some(a) => layout
            .existing(&dir.join(format!("core_user_{}.dat", a.id)))
            .into_iter()
            .collect(),
        None => layout
            .files("core_user_")
            .into_iter()
            .map(|(_, file)| file)
            .filter(|f| {
                f.parent()
                    .is_some_and(|d| d == dir || d == layout.default_dir())
            })
            .collect(),
    };
    Ok(Source {
        char_file,
        user_files,
    })
}

/// Whose ID it is, of the characters the game logs name.
fn id_of<I>(names: impl IntoIterator<Item = (I, String)>, name: &str) -> Option<I> {
    let mut names = names.into_iter();
    let found = names.find(|(_, other)| other.eq_ignore_ascii_case(name));
    found.map(|(id, _)| id)
}

/// The theme in `source`'s files; Photon and EVE's own flags for what can't
/// be read.
pub fn read(source: &Source) -> EveTheme {
    let flags = Flags::read(&source.user_files);
    let choice = std::fs::read(&source.char_file).ok();
    let Some(choice) = choice.and_then(|data| character_choice(&data).ok()) else {
        return EveTheme {
            flags,
            trouble: Some(Trouble::Unread),
            ..EveTheme::default()
        };
    };
    let only_tint_active = choice.only_tint_active.unwrap_or(false);
    let theme = |id: &str| match preset_by_id(id) {
        Some(p) => Some((p.name.to_string(), p.seeds)),
        None => (source.user_files.iter()).find_map(|f| custom_theme(&std::fs::read(f).ok()?, id)),
    };
    let photon = || (PHOTON.name.to_string(), PHOTON.seeds);
    let known = match choice.theme_id.as_deref() {
        None => Some(photon()),
        Some(id) => theme(id),
    };
    let trouble = known.is_none().then_some(Trouble::Unknown);
    let (name, seeds) = known.unwrap_or_else(photon);
    EveTheme {
        name,
        seeds,
        only_tint_active,
        flags,
        id: choice.theme_id,
        trouble,
    }
}

/// What a character's settings say about colours.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CharacterChoice {
    /// `wndColorThemeID`: a preset path or a custom theme UUID.
    pub theme_id: Option<String>,
    pub only_tint_active: Option<bool>,
}

/// Read `core_char_<id>.dat`'s colour settings.
pub fn character_choice(data: &[u8]) -> Result<CharacterChoice, String> {
    let root = marshal::load(data).map_err(|e| e.to_string())?;
    Ok(CharacterChoice {
        theme_id: setting(&root, "wndColorThemeID")
            .and_then(Node::key_str)
            .map(str::to_string),
        only_tint_active: setting(&root, "only_tint_active_window").and_then(boolean),
    })
}

/// A custom theme's name and colours from `core_user_<id>.dat`. The
/// themes are a list of dicts, each with its UUID under `id` (older
/// files may key them by UUID instead). Two of a theme's keys are
/// interned strings the decoder doesn't name: its name and its 4th colour,
/// told apart by their values.
pub fn custom_theme(data: &[u8], uuid: &str) -> Option<(String, Seeds)> {
    let root = marshal::load(data).ok()?;
    let themes = setting(&root, "custom_color_themes")?.get("themes")?;
    let theme = match themes {
        Node::Seq { items, .. } => items
            .iter()
            .find(|t| t.get("id").and_then(Node::key_str) == Some(uuid))?,
        dict => dict.get(uuid)?,
    };
    let Node::Dict(items) = theme else {
        return None;
    };
    let colour = |key: &str| theme.get(key).and_then(Node::key_str).and_then(parse_argb);
    let known = ["tint", "accent", "focus", "name", "id"];
    let unnamed: Vec<&str> = items
        .iter()
        .filter(|(k, _)| !k.key_str().is_some_and(|k| known.contains(&k)))
        .filter_map(|(_, v)| v.key_str())
        .collect();
    let warning = unnamed
        .iter()
        .find_map(|v| parse_argb(v))
        .unwrap_or(PHOTON.seeds.warning);
    let name = theme
        .get("name")
        .and_then(Node::key_str)
        .or_else(|| unnamed.iter().copied().find(|v| parse_argb(v).is_none()))
        .unwrap_or("Custom")
        .to_string();
    Some((
        name,
        Seeds {
            primary: colour("accent")?,
            secondary: colour("focus")?,
            background: colour("tint")?,
            warning,
        },
    ))
}

/// `#AARRGGBB` (or `#RRGGBB`) as an opaque colour; alpha is dropped.
pub fn parse_argb(s: &str) -> Option<Rgb> {
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|v| Rgb(v & 0xff_ffff))
}

/// A setting's value, in whichever group holds it (`ui` first). A
/// setting is stored as (last access time, value).
fn setting<'a>(root: &'a Node, key: &str) -> Option<&'a Node> {
    let Node::Dict(groups) = root else {
        return None;
    };
    let ui_first = groups
        .iter()
        .filter(|(k, _)| k.key_str() == Some("ui"))
        .chain(groups.iter().filter(|(k, _)| k.key_str() != Some("ui")));
    ui_first
        .into_iter()
        .find_map(|(_, group)| Some(group.get(key)?.value()))
}

/// A boolean: marshal's True and False, or an integer.
fn boolean(node: &Node) -> Option<bool> {
    match node.op() {
        Some(0x1F) => Some(true),
        Some(0x20) => Some(false),
        _ => match node.key() {
            Some(marshal::Key::Int(n)) => Some(*n != 0),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_character_that_is_followed() {
        let names = || [(1, "Ana Prime".to_string()), (2, "Bram Testpilot".into())];
        assert_eq!(id_of(names(), "bram testpilot"), Some(2));
        assert_eq!(id_of(names(), "Ana Prime"), Some(1));
        assert_eq!(id_of(names(), "Cleo Prime"), None);
    }
    use crate::eve_settings::marshal::test_util::{dict, i, setting as entry, u};

    const NORD_UUID: &str = "a5bc3bf9-15ce-49e6-bc02-2eab1ff44e4a";

    fn raw(op: u8) -> Node {
        Node::Raw {
            bytes: vec![op],
            key: None,
        }
    }

    /// A settings file: groups of settings.
    fn file(groups: Vec<(&str, Vec<(&str, Node)>)>) -> Vec<u8> {
        let groups = groups
            .into_iter()
            .map(|(g, items)| {
                let items = items.into_iter().map(|(k, v)| (u(k), entry(v))).collect();
                (u(g), dict(items))
            })
            .collect();
        marshal::dump(&dict(groups))
    }

    /// An interned string: a key the decoder can't name.
    fn interned(n: u8) -> Node {
        Node::Raw {
            bytes: vec![0x11, n],
            key: None,
        }
    }

    /// Nord as EVE saves it: a list of themes, each with its `id`; the
    /// name and the 4th colour under interned keys.
    fn nord_user_file() -> Vec<u8> {
        let theme = dict(vec![
            (u("tint"), u("#ff1f2126")),
            (interned(0x34), u("Nord")),
            (u("accent"), u("#ff88c0d0")),
            (u("focus"), u("#ff88c0d0")),
            (interned(0x35), u("#ff803018")),
            (u("id"), u(NORD_UUID)),
        ]);
        let value = dict(vec![
            (
                u("themes"),
                Node::Seq {
                    op: 0x27,
                    items: vec![theme],
                },
            ),
            (u("version"), i(1)),
        ]);
        file(vec![("ui", vec![("custom_color_themes", value)])])
    }

    #[test]
    fn reads_a_preset_and_the_tint_choice() {
        let data = file(vec![(
            "ui",
            vec![
                ("wndColorThemeID", u("UI/ColorThemes/SOE")),
                ("only_tint_active_window", raw(0x1F)),
            ],
        )]);
        let choice = character_choice(&data).unwrap();
        assert_eq!(choice.theme_id.as_deref(), Some("UI/ColorThemes/SOE"));
        assert_eq!(choice.only_tint_active, Some(true));
    }

    #[test]
    fn booleans_may_be_integers_and_settings_any_group() {
        let data = file(vec![
            ("windows", vec![("only_tint_active_window", i(0))]),
            ("ui", vec![("other", i(3))]),
        ]);
        let choice = character_choice(&data).unwrap();
        assert_eq!(choice.only_tint_active, Some(false));
        assert_eq!(choice.theme_id, None);
    }

    #[test]
    fn reads_a_custom_theme() {
        let (name, seeds) = custom_theme(&nord_user_file(), NORD_UUID).unwrap();
        assert_eq!(name, "Nord");
        assert_eq!(seeds.primary, Rgb(0x88c0d0));
        assert_eq!(seeds.secondary, Rgb(0x88c0d0));
        assert_eq!(seeds.background, Rgb(0x1f2126));
        assert_eq!(seeds.warning, Rgb(0x803018));
        assert!(custom_theme(&nord_user_file(), "another").is_none());
    }

    #[test]
    fn reads_themes_keyed_by_uuid_too() {
        let theme = dict(vec![
            (u("name"), u("Mine")),
            (u("tint"), u("#ff010203")),
            (u("accent"), u("#ff040506")),
            (u("focus"), u("#ff070809")),
        ]);
        let value = dict(vec![(u("themes"), dict(vec![(u("uuid"), theme)]))]);
        let data = file(vec![("ui", vec![("custom_color_themes", value)])]);
        let (name, seeds) = custom_theme(&data, "uuid").unwrap();
        assert_eq!(name, "Mine");
        assert_eq!(seeds.secondary, Rgb(0x070809));
        assert_eq!(seeds.warning, PHOTON.seeds.warning);
    }

    #[test]
    fn parses_colours() {
        assert_eq!(parse_argb("#ff88c0d0"), Some(Rgb(0x88c0d0)));
        assert_eq!(parse_argb("#88c0d0"), Some(Rgb(0x88c0d0)));
        assert_eq!(parse_argb("88c0d0"), None);
        assert_eq!(parse_argb("#ff88c"), None);
        assert_eq!(parse_argb("#gg88c0d0"), None);
    }

    #[test]
    fn follows_the_files_and_falls_back_to_photon() {
        let dir = crate::test_dir::TestDir::new();
        let char_file = dir.join("core_char_1.dat");
        let user_file = dir.join("core_user_2.dat");
        std::fs::write(&user_file, nord_user_file()).unwrap();
        let source = Source {
            char_file: char_file.clone(),
            user_files: vec![user_file],
        };
        // No file: Photon.
        let unread = EveTheme {
            trouble: Some(Trouble::Unread),
            ..EveTheme::default()
        };
        assert_eq!(read(&source), unread);

        let custom = file(vec![(
            "ui",
            vec![
                ("wndColorThemeID", u(NORD_UUID)),
                ("only_tint_active_window", raw(0x1F)),
            ],
        )]);
        std::fs::write(&char_file, custom).unwrap();
        let theme = read(&source);
        assert_eq!(theme.name, "Nord");
        assert_eq!(theme.seeds.background, Rgb(0x1f2126));
        assert!(theme.only_tint_active);

        let preset = file(vec![(
            "ui",
            vec![("wndColorThemeID", u("UI/ColorThemes/SOE"))],
        )]);
        std::fs::write(&char_file, preset).unwrap();
        assert_eq!(read(&source).name, "Servant Sisters of EVE");

        // An unknown ID, or a broken file: Photon.
        let unknown = file(vec![(
            "ui",
            vec![("wndColorThemeID", u("UI/ColorThemes/New"))],
        )]);
        std::fs::write(&char_file, unknown).unwrap();
        assert_eq!(read(&source).name, "Photon");
        assert_eq!(read(&source).trouble, Some(Trouble::Unknown));
        std::fs::write(&char_file, b"not a settings file").unwrap();
        assert_eq!(read(&source), unread);
    }
}
