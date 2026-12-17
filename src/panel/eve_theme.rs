//! The main character's EVE colour theme, read from EVE's settings files
//! (docs/design.md, "Following the EVE theme"):
//!
//! - `core_char_<character id>.dat`: `wndColorThemeID`, a preset's path
//!   (`UI/ColorThemes/Photon`) or a custom theme's UUID, and
//!   `only_tint_active_window`, a boolean.
//! - `core_user_<account id>.dat`: `custom_color_themes` =
//!   `{version, themes: [{id: <uuid>, name, tint, accent, focus, <4th>}]}`,
//!   colours as `#AARRGGBB` strings.
//!
//! Photon is the fallback whenever something is missing or unreadable.
//! Finding the files (`locate`) reads the game logs for character names,
//! so it's done once per main; reading them (`read`) is cheap, and
//! `Source::stamp` tells when to read again.

// Without the panel, only the tests use this.
#![cfg_attr(not(feature = "panel-gpui"), allow(dead_code))]

use std::path::PathBuf;
use std::time::SystemTime;

use super::tokens::{preset_by_id, Rgb, Seeds, PHOTON};
use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::eve_settings::layout::{Layout, DEFAULT_PROFILE};
use crate::eve_settings::marshal::{self, Node};

/// The theme Dopamisk follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EveTheme {
    /// The preset's or the custom theme's name, for display.
    pub name: String,
    pub seeds: Seeds,
    /// EVE's "Only tint active window's background".
    pub only_tint_active: bool,
}

impl Default for EveTheme {
    fn default() -> Self {
        EveTheme {
            name: PHOTON.name.to_string(),
            seeds: PHOTON.seeds,
            only_tint_active: false,
        }
    }
}

/// The settings files the main character's theme is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub char_file: PathBuf,
    /// Account files that may hold its custom theme: its account's if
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

/// Find the main character's settings files. Slow (it reads the game
/// logs for names): call it off the UI thread, once per main and folder.
pub fn locate(config: &Config) -> Result<Source, String> {
    let main = config
        .main_character
        .as_deref()
        .ok_or("no main character")?;
    let layout = Layout::discover(config.eve_settings_dir.as_deref())?;
    let id = layout
        .names()
        .into_iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(main))
        .map(|(id, _)| id)
        .ok_or_else(|| format!("no game log names {main}"))?;
    let accounts = Accounts::load().unwrap_or_default();
    let account = accounts.of(main);
    let profile = account.map_or(DEFAULT_PROFILE, |a| a.profile_name());
    let dir = layout.profile_dir(profile);
    let char_file = layout
        .existing(&dir.join(format!("core_char_{id}.dat")))
        .ok_or_else(|| format!("no settings file for {main}"))?;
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

/// The theme in `source`'s files; Photon for what can't be read.
pub fn read(source: &Source) -> EveTheme {
    let Ok(data) = std::fs::read(&source.char_file) else {
        return EveTheme::default();
    };
    let Ok(choice) = character_choice(&data) else {
        return EveTheme::default();
    };
    let only_tint_active = choice.only_tint_active.unwrap_or(false);
    let (name, seeds) = match choice.theme_id.as_deref() {
        None => (PHOTON.name.to_string(), PHOTON.seeds),
        Some(id) => match preset_by_id(id) {
            Some(p) => (p.name.to_string(), p.seeds),
            None => source
                .user_files
                .iter()
                .find_map(|f| custom_theme(&std::fs::read(f).ok()?, id))
                .unwrap_or_else(|| (PHOTON.name.to_string(), PHOTON.seeds)),
        },
    };
    EveTheme {
        name,
        seeds,
        only_tint_active,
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
    let themes = get(setting(&root, "custom_color_themes")?, "themes")?;
    let theme = match themes {
        Node::Seq { items, .. } => items
            .iter()
            .find(|t| get(t, "id").and_then(Node::key_str) == Some(uuid))?,
        dict => get(dict, uuid)?,
    };
    let Node::Dict(items) = theme else {
        return None;
    };
    let colour = |key: &str| get(theme, key).and_then(Node::key_str).and_then(parse_argb);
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
    let name = get(theme, "name")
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

/// The value of a dict entry by string key.
fn get<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    let Node::Dict(items) = node else {
        return None;
    };
    items
        .iter()
        .find(|(k, _)| k.key_str() == Some(key))
        .map(|(_, v)| v)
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
    ui_first.into_iter().find_map(|(_, group)| {
        let value = get(group, key)?;
        Some(match value {
            Node::Seq { op: 0x2C, items } if items.len() == 2 => &items[1],
            other => other,
        })
    })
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

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dopamisk-theme-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn follows_the_files_and_falls_back_to_photon() {
        let dir = temp_dir();
        let char_file = dir.join("core_char_1.dat");
        let user_file = dir.join("core_user_2.dat");
        std::fs::write(&user_file, nord_user_file()).unwrap();
        let source = Source {
            char_file: char_file.clone(),
            user_files: vec![user_file],
        };
        // No file: Photon.
        assert_eq!(read(&source), EveTheme::default());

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
        std::fs::write(&char_file, b"not a settings file").unwrap();
        assert_eq!(read(&source), EveTheme::default());
    }
}
