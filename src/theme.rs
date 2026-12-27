//! Colour themes of the client list window and the Linux (Wayland)
//! preview chrome: those of Dopamisk's windows (`crate::panel::theme`),
//! wherever they come from, unless `theme` is set here.
//!
//! Configured in config.toml:
//!
//! ```toml
//! theme = "nord"                  # dopamisk | nord | nord-dark | nord-light
//!
//! [preview_colors]                # optional preview-chrome overrides
//! active = "#88C0D0"
//! commander = "#FFE02E"           # the mark of a fleet's commanders
//! ```
//!
//! `preview_theme` is accepted as an older name for `theme`. Nord colours
//! are from the official palette (<https://www.nordtheme.com>): Polar Night
//! nord0–3, Snow Storm nord4–6, Frost nord7–10.

use crate::config::PreviewColors;
use crate::panel::tokens::{self, Seeds, Tokens};

/// An sRGB colour.
pub type Rgb = (u8, u8, u8);

/// Who commands a fleet, wing or squad: the yellow of EVE's own chevrons.
pub const COMMANDER: Rgb = (0xff, 0xe0, 0x2e);

/// The colours to choose from for them. None is what a preview has already for
/// something else: blue and red for the active client, green for one that runs.
pub const COMMANDERS: [(&str, Rgb); 6] = [
    ("Yellow", COMMANDER),
    ("Orange", (0xff, 0x9d, 0x3c)),
    ("Pink", (0xff, 0x86, 0xc8)),
    ("Magenta", (0xe0, 0x4f, 0xe0)),
    ("Violet", (0xb0, 0x8c, 0xff)),
    ("White", (0xff, 0xff, 0xff)),
];

/// Colours of a preview's chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Only the Linux Wayland previews draw with this today.
#[cfg_attr(not(unix), allow(dead_code))]
pub struct PreviewTheme {
    /// Title strip and border of the focused client's preview.
    pub active: Rgb,
    /// Title text on `active`.
    pub active_text: Rgb,
    /// Title strip and border of other previews.
    pub inactive: Rgb,
    /// Title text on `inactive`.
    pub text: Rgb,
    /// Thumbnail area before the first frame arrives.
    pub background: Rgb,
}

/// Colours of the client list window, by role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPalette {
    /// The window.
    pub background: Rgb,
    /// Characters' names.
    pub text: Rgb,
    /// Title strip, and the focused client.
    pub accent: Rgb,
    /// Text drawn on `accent`.
    pub on_accent: Rgb,
    /// Outlines, and what stands back.
    pub subtle: Rgb,
}

/// A complete app theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    // Read only by the Linux preview path.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub preview: PreviewTheme,
    pub list: ListPalette,
}

mod nord {
    use super::Rgb;
    pub const NORD0: Rgb = (0x2e, 0x34, 0x40);
    pub const NORD1: Rgb = (0x3b, 0x42, 0x52);
    pub const NORD3: Rgb = (0x4c, 0x56, 0x6a);
    pub const NORD4: Rgb = (0xd8, 0xde, 0xe9);
    pub const NORD5: Rgb = (0xe5, 0xe9, 0xf0);
    pub const NORD6: Rgb = (0xec, 0xef, 0xf4);
    pub const NORD8: Rgb = (0x88, 0xc0, 0xd0);
    pub const NORD10: Rgb = (0x5e, 0x81, 0xac);
}

const DOPAMISK_RED: Rgb = (196, 30, 58);
const DOPAMISK_CREAM: Rgb = (252, 250, 242);
const DOPAMISK_BLACK: Rgb = (30, 30, 30);
const DOPAMISK_GOLD: Rgb = (180, 155, 105);

impl Theme {
    /// The original Dopamisk look.
    pub const DOPAMISK: Self = Self {
        preview: PreviewTheme {
            active: DOPAMISK_RED,
            active_text: DOPAMISK_CREAM,
            inactive: DOPAMISK_BLACK,
            text: DOPAMISK_CREAM,
            background: (0, 0, 0),
        },
        list: ListPalette {
            background: DOPAMISK_CREAM,
            text: DOPAMISK_BLACK,
            accent: DOPAMISK_RED,
            on_accent: DOPAMISK_CREAM,
            subtle: DOPAMISK_GOLD,
        },
    };

    /// Nord dark: Polar Night surfaces, Snow Storm text, Frost accent.
    pub const NORD_DARK: Self = Self {
        preview: PreviewTheme {
            active: nord::NORD8,
            active_text: nord::NORD0,
            inactive: nord::NORD1,
            text: nord::NORD6,
            background: nord::NORD0,
        },
        list: ListPalette {
            background: nord::NORD0,
            text: nord::NORD4,
            accent: nord::NORD8,
            on_accent: nord::NORD0,
            subtle: nord::NORD3,
        },
    };

    /// Nord light: Snow Storm surfaces, Polar Night text, deep Frost accent.
    pub const NORD_LIGHT: Self = Self {
        preview: PreviewTheme {
            active: nord::NORD10,
            active_text: nord::NORD6,
            inactive: nord::NORD4,
            text: nord::NORD0,
            background: nord::NORD5,
        },
        list: ListPalette {
            background: nord::NORD6,
            text: nord::NORD0,
            accent: nord::NORD10,
            on_accent: nord::NORD6,
            subtle: nord::NORD4,
        },
    };

    /// After a theme of Dopamisk's windows.
    pub fn of(seeds: &Seeds) -> Self {
        let t = Tokens::tinted(&seeds.readable());
        let rgb = |c: tokens::Rgb| -> Rgb { c.channels().into() };
        // What's read best on a bright bar, or a dark one.
        let on_accent = [t.surface, t.text_strong]
            .into_iter()
            .max_by(|a, b| a.contrast(t.primary).total_cmp(&b.contrast(t.primary)))
            .unwrap_or(t.surface);
        Theme {
            preview: PreviewTheme {
                active: rgb(t.primary),
                active_text: rgb(on_accent),
                inactive: rgb(t.surface),
                text: rgb(t.text),
                background: (0, 0, 0),
            },
            list: ListPalette {
                background: rgb(t.surface),
                text: rgb(t.text),
                accent: rgb(t.primary),
                on_accent: rgb(on_accent),
                subtle: rgb(t.border_control),
            },
        }
    }

    pub fn preset(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            // "nicotine" is the name from before the rename.
            "dopamisk" | "nicotine" | "default" => Some(Self::DOPAMISK),
            "nord" | "nord-dark" | "nord_dark" => Some(Self::NORD_DARK),
            "nord-light" | "nord_light" => Some(Self::NORD_LIGHT),
            _ => None,
        }
    }

    /// The one called this, or `dopamisk` for unknown names:
    /// `Config::preview_theme_problems` tells of those.
    pub fn named(name: &str) -> Self {
        Self::preset(name).unwrap_or(Self::DOPAMISK)
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
impl PreviewTheme {
    /// These, with any `[preview_colors]` overrides, but for malformed ones.
    /// The active title keeps a text that's read on it, if none is set.
    pub fn with(mut self, overrides: Option<&PreviewColors>) -> Self {
        let preview = &mut self;
        if let Some(o) = overrides {
            for (value, slot) in [
                (&o.active, &mut preview.active),
                (&o.active_text, &mut preview.active_text),
                (&o.inactive, &mut preview.inactive),
                (&o.text, &mut preview.text),
                (&o.background, &mut preview.background),
            ] {
                if let Some(rgb) = value.as_deref().and_then(parse_hex) {
                    *slot = rgb;
                }
            }
            let contrast = |c: Rgb| tokens::Rgb::from(c).contrast(self.active.into());
            let set = o.active_text.as_deref().and_then(parse_hex).is_some();
            if !set && contrast(self.active_text) < 4.5 {
                self.active_text = [self.active_text, self.text, self.inactive]
                    .into_iter()
                    .max_by(|a, b| contrast(*a).total_cmp(&contrast(*b)))
                    .unwrap_or(self.active_text);
            }
        }
        self
    }

    /// Strip/border colour and text colour for a preview.
    pub fn chrome(&self, active: bool) -> (Rgb, Rgb) {
        if active {
            (self.active, self.active_text)
        } else {
            (self.inactive, self.text)
        }
    }
}

/// What parses back to it.
pub fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Parse `#RRGGBB`, `RRGGBB` or `#RGB`.
pub fn parse_hex(s: &str) -> Option<Rgb> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let len = match hex.len() {
        6 => 2,
        3 => 1,
        _ => return None,
    };
    let channel = |i: usize| {
        let v = u8::from_str_radix(&hex[i * len..(i + 1) * len], 16).ok()?;
        Some(if len == 1 { v * 17 } else { v })
    };
    Some((channel(0)?, channel(1)?, channel(2)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colours() {
        assert_eq!(parse_hex("#88C0D0"), Some((0x88, 0xc0, 0xd0)));
        assert_eq!(parse_hex("2e3440"), Some((0x2e, 0x34, 0x40)));
        assert_eq!(parse_hex("#fff"), Some((255, 255, 255)));
        assert_eq!(parse_hex(" #ECEFF4 "), Some((0xec, 0xef, 0xf4)));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#gggggg"), None);
        assert_eq!(parse_hex("red"), None);
    }

    #[test]
    fn presets_by_name() {
        assert_eq!(Theme::preset("dopamisk"), Some(Theme::DOPAMISK));
        assert_eq!(Theme::preset("nicotine"), Some(Theme::DOPAMISK));
        assert_eq!(Theme::preset("Nord"), Some(Theme::NORD_DARK));
        assert_eq!(Theme::preset("nord-dark"), Some(Theme::NORD_DARK));
        assert_eq!(Theme::preset("nord-light"), Some(Theme::NORD_LIGHT));
        assert_eq!(Theme::preset("solarized"), None);
    }

    #[test]
    fn nord_uses_official_palette() {
        let d = Theme::NORD_DARK;
        assert_eq!(d.preview.active, parse_hex("#88C0D0").unwrap());
        assert_eq!(d.preview.inactive, parse_hex("#3B4252").unwrap());
        assert_eq!(d.preview.text, parse_hex("#ECEFF4").unwrap());
        assert_eq!(d.list.background, parse_hex("#2E3440").unwrap());
        assert_eq!(d.list.text, parse_hex("#D8DEE9").unwrap());
        assert_eq!(d.list.accent, parse_hex("#88C0D0").unwrap());
        let l = Theme::NORD_LIGHT;
        assert_eq!(l.preview.active, parse_hex("#5E81AC").unwrap());
        assert_eq!(l.preview.inactive, parse_hex("#D8DEE9").unwrap());
        assert_eq!(l.preview.text, parse_hex("#2E3440").unwrap());
        assert_eq!(l.list.background, parse_hex("#ECEFF4").unwrap());
        assert_eq!(l.list.accent, parse_hex("#5E81AC").unwrap());
    }

    #[test]
    fn dopamisk_list_matches_original_brand_colours() {
        let p = Theme::DOPAMISK.list;
        assert_eq!(p.accent, (196, 30, 58));
        assert_eq!(p.background, (252, 250, 242));
        assert_eq!(p.subtle, (180, 155, 105));
    }

    #[test]
    fn unknown_names_fall_back_to_dopamisk() {
        let theme = Theme::named("nope");
        assert_eq!(theme, Theme::DOPAMISK);
        assert_eq!(theme.preview.with(None), Theme::DOPAMISK.preview);
    }

    #[test]
    fn overrides_apply_on_top_of_preset() {
        let o = PreviewColors {
            active: Some("#BF616A".into()),
            text: Some("not a colour".into()),
            ..Default::default()
        };
        let t = Theme::named("nord").preview.with(Some(&o));
        assert_eq!(t.active, (0xbf, 0x61, 0x6a));
        // Malformed override is ignored; preset value kept.
        assert_eq!(t.text, Theme::NORD_DARK.preview.text);
        assert_eq!(t.inactive, Theme::NORD_DARK.preview.inactive);
    }

    #[test]
    fn the_text_is_read_on_an_active_colour_of_the_players() {
        let photon = Theme::of(&tokens::PHOTON.seeds).preview;
        let with = |active: &str, text: Option<&str>| {
            photon.with(Some(&PreviewColors {
                active: Some(active.into()),
                active_text: text.map(String::from),
                ..PreviewColors::default()
            }))
        };
        // Dark on Photon's blue: light on a dark red, dark still on a yellow.
        assert_eq!(with("#8B0000", None).active_text, photon.text);
        assert_eq!(with("#FFE02E", None).active_text, photon.active_text);
        // What the player sets stays.
        assert_eq!(with("#8B0000", Some("#101010")).active_text, (16, 16, 16));
    }

    #[test]
    fn one_after_the_windows_theme_is_readable() {
        for preset in tokens::PRESETS {
            let t = Theme::of(&preset.seeds);
            let contrast = |a: Rgb, b: Rgb| tokens::Rgb::from(a).contrast(b.into());
            let (p, l) = (t.preview, t.list);
            assert!(contrast(p.active, p.active_text) >= 4.5, "{}", preset.name);
            assert!(contrast(p.inactive, p.text) >= 4.5, "{}", preset.name);
            assert!(contrast(l.accent, l.on_accent) >= 4.5, "{}", preset.name);
        }
    }

    #[test]
    fn chrome_picks_state_colours() {
        let t = Theme::NORD_DARK.preview;
        assert_eq!(t.chrome(true), (t.active, t.active_text));
        assert_eq!(t.chrome(false), (t.inactive, t.text));
    }
}
