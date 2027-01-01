//! The panel's colours: every token of docs/design.md ("Colour tokens"),
//! derived from the four seeds of an EVE colour theme with the mixes the
//! design measured. This is the only place with colour values; screens
//! and widgets read a [`Tokens`] (see `super::theme`).
//!
//! No UI toolkit here, so the derivation and the contrast rules are unit
//! tested in every build.

/// An opaque sRGB colour, `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

pub const WHITE: Rgb = Rgb(0xffffff);
pub const BLACK: Rgb = Rgb(0x000000);

impl From<crate::theme::Rgb> for Rgb {
    fn from((r, g, b): crate::theme::Rgb) -> Rgb {
        Rgb::from_channels([r, g, b])
    }
}

impl Rgb {
    pub fn channels(self) -> [u8; 3] {
        [(self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8]
    }

    pub fn from_channels([r, g, b]: [u8; 3]) -> Rgb {
        Rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
    }

    /// "#58A7BF".
    pub fn hex(self) -> String {
        format!("#{:06X}", self.0)
    }

    /// Read "#58A7BF", with all of its digits, or without the "#".
    pub fn parse(text: &str) -> Option<Rgb> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Rgb)
    }

    /// `top` blended over this colour at `amount` (0 to 1), as the client
    /// draws a translucent colour over a surface.
    pub fn mix(self, top: Rgb, amount: f32) -> Rgb {
        let (a, b) = (self.channels(), top.channels());
        let ch = |i: usize| {
            let v = a[i] as f32 + (b[i] as f32 - a[i] as f32) * amount;
            v.round().clamp(0.0, 255.0) as u8
        };
        Rgb::from_channels([ch(0), ch(1), ch(2)])
    }

    /// Whether they're hard to tell apart, side by side.
    fn is_like(self, other: Rgb) -> bool {
        let (a, b) = (self.channels(), other.channels());
        let apart = a.iter().zip(b).map(|(x, y)| (*x as f32 - y as f32).powi(2));
        apart.sum::<f32>().sqrt() < 60.
    }

    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        let lin = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b] = self.channels();
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    /// WCAG contrast ratio between two colours, 1 to 21.
    pub fn contrast(self, other: Rgb) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// The four colours of an EVE colour theme, under our names (EVE's keys in
/// brackets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seeds {
    /// Selection, checks, sliders, primary action, focus (`accent`).
    pub primary: Rgb,
    /// Second accent: card headers, links (`focus`). Not a text colour:
    /// too dark on some themes' surfaces (Minmatar's).
    pub secondary: Rgb,
    /// The window background tint (`tint`).
    pub background: Rgb,
    /// Warning, alert, destructive (the 4th key). Not a text colour
    /// either (Nord's is a dark red).
    pub warning: Rgb,
}

impl Seeds {
    /// The one line that EVE's Edit Theme copies and pastes:
    /// "#58A7BF,#58A7BF,#060A0C,#F39058".
    pub fn line(&self) -> String {
        self.all().map(Rgb::hex).join(",")
    }

    /// Read it back.
    pub fn parse(line: &str) -> Option<Seeds> {
        let mut colours = line.split(',').map(|c| Rgb::parse(c.trim()));
        let mut next = || colours.next().flatten();
        let seeds = Seeds::of([next()?, next()?, next()?, next()?]);
        colours.next().is_none().then_some(seeds)
    }

    /// In EVE's order: Primary, Accent, Background Tint, Alert.
    pub fn all(&self) -> [Rgb; 4] {
        [self.primary, self.secondary, self.background, self.warning]
    }

    pub fn of([primary, secondary, background, warning]: [Rgb; 4]) -> Seeds {
        Seeds {
            primary,
            secondary,
            background,
            warning,
        }
    }

    /// These, but for those that would make something unreadable. The text is
    /// a light grey in every theme, so a background is darkened until it's
    /// read on it, and the others are lightened until they're seen on that.
    /// EVE's own aren't changed, nor is Nord: all of them were measured.
    pub fn readable(&self) -> Seeds {
        if *self == NORD || PRESETS.iter().any(|p| p.seeds == *self) {
            return *self;
        }
        let darker = |c: Rgb| c.mix(BLACK, STEP);
        let lighter = |c: Rgb| c.mix(WHITE, STEP);
        let on = |primary, background| Tokens::mixed(&Seeds { primary, ..*self }, background, 1.0);
        let mut background = self.background;
        while !on(WHITE, background).reads_text() {
            background = darker(background);
        }
        let mut primary = self.primary;
        // An unfocused window's may be another.
        let each = [background, NEUTRAL_BACKGROUND];
        while !each.iter().all(|b| on(primary, *b).reads_primary()) {
            primary = lighter(primary);
        }
        let surface = on(primary, background).surface;
        let seen = |mut c: Rgb, least: f32| {
            while c.contrast(surface) < least {
                c = lighter(c);
            }
            c
        };
        Seeds {
            primary,
            secondary: seen(self.secondary, SEEN),
            background,
            warning: seen(self.warning, ICON),
        }
    }
}

/// How much closer to black or white a colour gets at a time.
const STEP: f32 = 0.05;
/// The contrast of text with what it's on.
const READ: f32 = 4.5;
/// And of an icon, or a warning.
const ICON: f32 = 3.0;
/// The least of what says nothing by itself.
const SEEN: f32 = 1.5;

/// The custom theme in docs/design.md, as its settings file has it.
pub const NORD: Seeds = Seeds {
    primary: Rgb(0x88c0d0),
    secondary: Rgb(0x88c0d0),
    background: Rgb(0x1f2126),
    warning: Rgb(0x803018),
};

/// One of EVE's preset colour themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    /// Its `wndColorThemeID` in `core_char_<id>.dat`.
    pub id: &'static str,
    pub seeds: Seeds,
}

const fn preset(
    name: &'static str,
    id: &'static str,
    [primary, secondary, background, warning]: [u32; 4],
) -> Preset {
    Preset {
        name,
        id,
        seeds: Seeds {
            primary: Rgb(primary),
            secondary: Rgb(secondary),
            background: Rgb(background),
            warning: Rgb(warning),
        },
    }
}

/// EVE's presets, measured from the theme picker (docs/design.md). The
/// IDs of Photon and Servant Sisters of EVE are confirmed from settings
/// files; the others are assumed to follow `UI/ColorThemes/<Name>` like
/// Photon, which isn't confirmed (SOE shows a preset's ID can differ
/// from its name). An unknown ID falls back to Photon.
pub const PRESETS: [Preset; 8] = [
    preset(
        "Amarr",
        "UI/ColorThemes/Amarr",
        [0xa38264, 0xffee93, 0x07030d, 0xf39058],
    ),
    preset(
        "Caldari",
        "UI/ColorThemes/Caldari",
        [0x9ad2e3, 0x48c7bf, 0x030e0e, 0xdc8c2e],
    ),
    preset(
        "Carbon",
        "UI/ColorThemes/Carbon",
        [0xe5e5e5, 0xe0e0e0, 0x000000, 0xf39058],
    ),
    preset(
        "Gallente",
        "UI/ColorThemes/Gallente",
        [0x58bf9a, 0x6db09e, 0x0a090f, 0xf39058],
    ),
    preset(
        "Minmatar",
        "UI/ColorThemes/Minmatar",
        [0xd05c3b, 0x9d452d, 0x030909, 0xf39058],
    ),
    preset(
        "ORE",
        "UI/ColorThemes/ORE",
        [0xddb825, 0x55999c, 0x030805, 0xde8b78],
    ),
    preset(
        "Photon",
        "UI/ColorThemes/Photon",
        [0x58a7bf, 0x58a7bf, 0x060a0c, 0xf39058],
    ),
    preset(
        "Servant Sisters of EVE",
        "UI/ColorThemes/SOE",
        [0xe55252, 0xa1dde0, 0x070d11, 0xc0b337],
    ),
];

/// EVE's default theme, and ours when the main's can't be read.
pub const PHOTON: Preset = PRESETS[6];

/// The preset with this `wndColorThemeID`.
pub fn preset_by_id(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id.eq_ignore_ascii_case(id))
}

/// The background seed of an unfocused window when "Only tint active
/// window's background" is on: neutral, chosen so `surface` lands on the
/// `#0d0d0d` measured on an unfocused EVE window.
pub const NEUTRAL_BACKGROUND: Rgb = Rgb(0x060606);

/// Every colour token of docs/design.md, for one theme and one focus
/// state. Field names are the design's token names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    // Seeds, for what has no token of its own (check marks, the slider
    // handle: `primary` exactly). Neither `secondary` nor `warning` is a
    // text colour: on some themes they don't reach 4.5.
    pub primary: Rgb,
    pub secondary: Rgb,

    // Surfaces.
    pub surface: Rgb,
    pub surface_raised: Rgb,
    pub surface_header: Rgb,
    pub surface_sunken: Rgb,
    pub surface_popup: Rgb,
    pub surface_menu: Rgb,
    pub surface_tooltip: Rgb,

    // The map, the same in every theme.
    pub map_background: Rgb,
    /// A system, when its colour says nothing.
    pub map_system: Rgb,
    pub map_gate: Rgb,
    /// An Ansiblex, exactly as on the client's own map.
    pub map_bridge: Rgb,

    /// What to act on, the same in every theme: a theme's `warning` can be too
    /// dark to read. And what's written on it.
    pub act_on: Rgb,
    pub act_on_ink: Rgb,
    /// The red of one of mine who's held.
    pub alarm: Rgb,

    // Lines.
    pub border_field: Rgb,
    pub border_popup: Rgb,
    pub divider: Rgb,
    pub border_control: Rgb,
    pub border_primary: Rgb,
    pub checkbox_border: Rgb,
    /// The inside of a checkbox or radio button.
    pub checkbox_fill: Rgb,
    pub slider_track: Rgb,

    // Text.
    pub text_strong: Rgb,
    pub text: Rgb,
    /// Subtitles, help, placeholders, captions, unselected tabs (the
    /// design's `text-muted`, measured a step darker, is this one).
    pub text_secondary: Rgb,
    pub text_disabled: Rgb,
    pub text_disabled_label: Rgb,

    // State.
    pub hover: Rgb,
    /// A control held down, until it's released.
    pub pressed: Rgb,
    pub selected: Rgb,
    pub selected_item: Rgb,
    /// The bar a section's title is in. Only `text_strong` is read on it.
    pub section_bar: Rgb,
    pub control_fill: Rgb,
    pub control_fill_neutral: Rgb,
    pub primary_fill: Rgb,
    /// The primary button under the pointer.
    pub primary_hover: Rgb,
    pub selected_bar: Rgb,
    pub tab_underline: Rgb,
    /// The slider handle when disabled: primary at 45%.
    pub primary_disabled: Rgb,

    // Meaning.
    pub positive: Rgb,
    pub negative: Rgb,
    pub warning: Rgb,
    /// Who's with me: names, counts and ships, never without a sign or a
    /// word that says so too.
    pub friend: Rgb,
    /// What my characters mined, clearly another colour than `primary`, in
    /// which what's left is, and what others did, which is gone: a grey.
    pub mine: Rgb,
    pub others: Rgb,
}

/// The colours of an opportunity's card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardInk {
    pub tint: Rgb,
    pub fill: Rgb,
    /// Under its last line.
    pub last: Rgb,
    /// Its quieter words.
    pub dim: Rgb,
    /// Under its round marks.
    pub mark: Rgb,
    pub ring: Rgb,
}

impl CardInk {
    /// How strong the shape behind a card is.
    pub const SHAPE: f32 = 0.09;

    /// All that its words are on: its ground, its last line, and both with
    /// the shape.
    fn grounds(tint: Rgb, fill: Rgb, last: Rgb) -> [Rgb; 4] {
        let shape = |under: Rgb| under.mix(tint, Self::SHAPE);
        [fill, last, shape(fill), shape(last)]
    }
}

impl Tokens {
    /// How strong the end of a row's bar is. Only `text` and `text_strong` are
    /// read on it.
    pub const ROW_BAR: f32 = 0.22;

    /// For what's written on `hover` or `selected`: dim and coloured text
    /// doesn't have enough contrast there.
    pub fn on_fill(self) -> Tokens {
        Tokens {
            primary: self.text,
            text_secondary: self.text,
            positive: self.text,
            negative: self.text,
            friend: self.text,
            ..self
        }
    }

    /// An opportunity's card, `light` (0 to 1) of the way to being lit, green
    /// if it's `done`.
    pub fn card(self, done: bool, light: f32, held: bool) -> CardInk {
        let tint = if done { self.positive } else { self.primary };
        let fill = match held {
            true => self.surface.mix(tint, 0.25),
            false => self.surface.mix(tint, 0.08 + 0.11 * light),
        };
        let under = |fill: Rgb| fill.mix(self.text_strong, 0.04);
        // Bright tints are close to the words.
        let least = |ink: Rgb, fill: Rgb| {
            let grounds = CardInk::grounds(tint, fill, under(fill));
            grounds
                .map(|on| ink.contrast(on))
                .into_iter()
                .fold(f32::MAX, f32::min)
        };
        let is_read = |fill: &Rgb| least(self.text, *fill) >= 4.5;
        let fill = (0..10).map(|step| fill.mix(self.surface, step as f32 / 10.));
        let fill = fill.into_iter().find(is_read).unwrap_or(self.surface);
        let last = under(fill);
        let clear = |step: &i32| {
            let ink = self.text_secondary.mix(self.text, *step as f32 / 10.);
            least(ink, fill) >= 4.5
        };
        let step = (0..10).find(clear).unwrap_or(10);
        CardInk {
            tint,
            fill,
            last,
            dim: self.text_secondary.mix(self.text, step as f32 / 10.),
            mark: self.surface.mix(tint, 0.38),
            ring: tint.mix(self.text_strong, 0.2),
        }
    }

    /// Red as it lies under words, `amount` of it: what's held by, over a
    /// d-scan. Only `text` and `text_strong` are read on that.
    pub fn alarmed(self, amount: f32) -> Rgb {
        self.surface.mix(self.alarm, amount)
    }

    /// `negative` for words on [`ATTACKED`], which is a bit red itself.
    pub fn attacked_ink(self) -> Rgb {
        self.negative.mix(self.text_strong, 0.25)
    }

    /// For what's written on `surface_menu`, which is a step lighter than the
    /// other surfaces: so is dim text.
    pub fn on_menu(self) -> Tokens {
        Tokens {
            text_secondary: self.text_secondary.mix(self.text, 0.15),
            ..self
        }
    }

    /// The tokens of a focused window (or of every window when "Only tint
    /// active window's background" is off).
    pub fn tinted(seeds: &Seeds) -> Tokens {
        Tokens::derive(seeds, seeds.background)
    }

    /// The tokens of an unfocused window when "Only tint active window's
    /// background" is on: the same accents over a neutral background.
    pub fn neutral(seeds: &Seeds) -> Tokens {
        Tokens::derive(seeds, NEUTRAL_BACKGROUND)
    }

    /// With what's lit in a bright `primary` toned down until its text is read.
    fn derive(seeds: &Seeds, background: Rgb) -> Tokens {
        let mut strength = 1.0;
        loop {
            let tokens = Tokens::mixed(seeds, background, strength);
            if strength <= 0.0 || tokens.reads_fills() {
                return tokens;
            }
            strength -= STEP;
        }
    }

    /// Whether what doesn't depend on the theme is read on its surfaces.
    fn reads_text(&self) -> bool {
        let dim = self.on_menu().text_secondary;
        let inks = [
            self.text_secondary,
            self.positive,
            self.negative,
            self.friend,
        ];
        let read = |ink: Rgb, on: Rgb| ink.contrast(on) >= READ;
        (self.plain().into_iter()).all(|on| inks.iter().all(|ink| read(*ink, on)))
            && read(dim, self.surface_menu)
            && read(dim, self.surface_raised)
            && read(self.text, self.surface.mix(self.primary, Self::ROW_BAR))
    }

    fn reads_primary(&self) -> bool {
        let on = self.plain().into_iter().chain([self.surface_raised]);
        on.into_iter().all(|on| self.primary.contrast(on) >= READ)
    }

    fn reads_fills(&self) -> bool {
        let lit = [self.hover, self.pressed, self.selected];
        let faint = [self.selected_item, self.section_bar, self.control_fill];
        let strong = [self.primary_fill, self.primary_hover];
        lit.iter()
            .chain(&faint)
            .all(|on| self.text.contrast(*on) >= READ)
            && (strong.iter()).all(|on| self.text_strong.contrast(*on) >= READ)
            && lit.iter().all(|on| self.primary.contrast(*on) >= ICON)
    }

    /// What dim and coloured text is on.
    fn plain(&self) -> [Rgb; 5] {
        [
            self.surface,
            self.surface_header,
            self.surface_sunken,
            self.surface_popup,
            self.surface_tooltip,
        ]
    }

    /// The letters a search found, on any row of a list: `primary` with as
    /// little of `text` as it takes to read them.
    pub fn found(&self) -> Rgb {
        let rows = [
            self.surface_menu,
            self.hover,
            self.selected,
            self.selected_item,
        ];
        let found = |step: u8| self.primary.mix(self.text, f32::from(step) * 0.15);
        let reads = |ink: &Rgb| rows.iter().all(|row| ink.contrast(*row) >= 4.5);
        (1..=6).map(found).find(reads).unwrap_or(self.text)
    }

    /// `strength`: how much there is of `primary` in what's lit.
    fn mixed(seeds: &Seeds, background: Rgb, strength: f32) -> Tokens {
        let primary = seeds.primary;
        let lit = |on: Rgb, amount: f32| on.mix(primary, amount * strength);
        let surface = background.mix(WHITE, 0.03);
        let surface_raised = background.mix(WHITE, 0.05);
        let surface_popup = surface;
        Tokens {
            primary,
            secondary: seeds.secondary,

            surface,
            surface_raised,
            surface_header: surface.mix(BLACK, 0.10),
            surface_sunken: surface.mix(BLACK, 0.10),
            surface_popup,
            surface_menu: surface.mix(WHITE, 0.02),
            surface_tooltip: background.mix(BLACK, 0.85),

            map_background: BLACK,
            map_system: Rgb(0x878787),
            map_gate: Rgb(0x767674),
            map_bridge: Rgb(0x00ff00),

            act_on: Rgb(0xf39058),
            act_on_ink: Rgb(0x0b0e14),
            alarm: Rgb(0xff5056),

            border_field: surface.mix(WHITE, 0.08),
            border_popup: surface.mix(WHITE, 0.09),
            divider: surface.mix(WHITE, 0.06),
            border_control: surface.mix(primary, 0.38),
            border_primary: primary,
            checkbox_border: Rgb(0x303030),
            checkbox_fill: BLACK,
            slider_track: Rgb(0x0e0e0f),

            // Text is neutral grey in every theme, as in the client.
            text_strong: Rgb(0xe9eaea),
            text: Rgb(0xc6c6c6),
            text_secondary: Rgb(0x919292),
            text_disabled: Rgb(0x636364),
            text_disabled_label: Rgb(0x757676),

            hover: lit(surface, 0.16),
            pressed: lit(surface, 0.25),
            selected: lit(surface_raised, 0.25),
            selected_item: lit(surface_popup, 0.12),
            // For a plain grey one: `surface.mix(WHITE, 0.05)`.
            section_bar: lit(surface, 0.12),
            control_fill: lit(surface, 0.08),
            control_fill_neutral: surface.mix(WHITE, 0.05),
            primary_fill: lit(surface, 0.33),
            primary_hover: lit(surface, 0.40),
            selected_bar: primary,
            tab_underline: Rgb(0xb0b0b0),
            primary_disabled: surface.mix(primary, 0.45),

            positive: Rgb(0x8dc169),
            // Measured #ff454b (4.4 on Nord's surface); a step lighter.
            negative: Rgb(0xff5056),
            warning: seeds.warning,
            // EVE's own blues are too dark to read.
            friend: Rgb(0x6ea8ff),
            mine: mine_beside(primary),
            others: Rgb(0xa3a8aa),
        }
    }
}

/// Violet, which no preset has, unless a theme of the player's own does.
fn mine_beside(primary: Rgb) -> Rgb {
    const VIOLET: Rgb = Rgb(0xb48cf0);
    match VIOLET.is_like(primary) {
        true => Rgb(0x5fd39a),
        false => VIOLET,
    }
}

/// How much of `alarm` the line over a d-scan of one who's held has, on the
/// left and on the right, and how much a ship in it that may hold them.
pub const HELD_LINE: (f32, f32) = (0.22, 0.06);
pub const HELD_SHIP: f32 = 0.16;
/// The same of an attack in Notifications, which is red to be read.
pub const ATTACKED: (f32, f32) = (0.10, 0.02);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_land_where_the_design_measured() {
        // "Nord #1f2126 → #252629, measured #232425": within a few steps.
        let t = Tokens::tinted(&NORD);
        let close = |a: Rgb, b: Rgb| {
            a.channels()
                .iter()
                .zip(b.channels())
                .all(|(x, y)| x.abs_diff(y) <= 4)
        };
        assert!(close(t.surface, Rgb(0x252629)), "{:06x}", t.surface.0);
        assert!(close(Tokens::tinted(&PHOTON.seeds).surface, Rgb(0x0d1113)));
        // Seeds go through untouched where the design says "exactly".
        assert_eq!(t.border_primary, NORD.primary);
        assert_eq!(t.selected_bar, NORD.primary);
        assert_eq!(t.warning, NORD.warning);
        // Hover and selection are tinted with the accent.
        assert_ne!(t.hover, t.surface);
        assert_ne!(t.selected, t.surface_raised);
    }

    #[test]
    fn an_unfocused_window_is_neutral_near_black() {
        let t = Tokens::neutral(&NORD);
        assert_eq!(t.surface, Rgb(0x0d0d0d));
        assert_eq!(t.primary, NORD.primary);
        assert_eq!(Tokens::neutral(&PHOTON.seeds).surface, Rgb(0x0d0d0d));
    }

    #[test]
    fn mix_and_contrast() {
        assert_eq!(BLACK.mix(WHITE, 0.5), Rgb(0x808080));
        assert_eq!(Rgb(0x123456).mix(WHITE, 0.0), Rgb(0x123456));
        assert!((WHITE.contrast(BLACK) - 21.0).abs() < 0.01);
        assert!((Rgb(0x777777).contrast(Rgb(0x777777)) - 1.0).abs() < 0.01);
    }

    #[test]
    fn presets_by_id() {
        assert_eq!(
            preset_by_id("UI/ColorThemes/Photon").unwrap().name,
            "Photon"
        );
        assert_eq!(
            preset_by_id("UI/ColorThemes/SOE").unwrap().name,
            "Servant Sisters of EVE"
        );
        assert!(preset_by_id("a5bc3bf9-15ce-49e6-bc02-2eab1ff44e4a").is_none());
    }

    /// Text meant to be read keeps 4.5 against each surface it's drawn on
    /// (docs/design.md, Accessibility). Disabled text is exempt.
    fn check_contrast(name: &str, t: &Tokens) {
        let mut failures = Vec::new();
        let mut need = |text: (&str, Rgb), on: &[(&str, Rgb)]| {
            for (surface, bg) in on {
                let c = text.1.contrast(*bg);
                if c < 4.5 {
                    failures.push(format!("{} on {surface}: {c:.2}", text.0));
                }
            }
        };
        let everywhere = [
            ("surface", t.surface),
            ("surface_raised", t.surface_raised),
            ("surface_header", t.surface_header),
            ("surface_sunken", t.surface_sunken),
            ("surface_popup", t.surface_popup),
            ("surface_menu", t.surface_menu),
            ("surface_tooltip", t.surface_tooltip),
            ("hover", t.hover),
            ("pressed", t.pressed),
            ("selected", t.selected),
            ("selected_item", t.selected_item),
            ("section_bar", t.section_bar),
            ("control_fill", t.control_fill),
            ("control_fill_neutral", t.control_fill_neutral),
            ("map_background", t.map_background),
        ];
        need(("text_strong", t.text_strong), &everywhere);
        // The primary button's label is text_strong.
        need(
            ("text_strong", t.text_strong),
            &[
                ("primary_fill", t.primary_fill),
                ("primary_hover", t.primary_hover),
            ],
        );
        need(("text", t.text), &everywhere);
        // Subtitles, help, placeholders, captions: on the window, bars,
        // fields, popups and tooltips, never on a selection.
        let plain = [
            ("surface", t.surface),
            ("surface_header", t.surface_header),
            ("surface_sunken", t.surface_sunken),
            ("surface_popup", t.surface_popup),
            ("surface_tooltip", t.surface_tooltip),
            ("map_background", t.map_background),
        ];
        need(("text_secondary", t.text_secondary), &plain);
        // Names and links.
        need(("primary", t.primary), &plain);
        // What a search found, in a list: on its rows too.
        let rows = [
            ("surface_popup", t.surface_popup),
            ("surface_menu", t.surface_menu),
            ("hover", t.hover),
            ("selected", t.selected),
            ("selected_item", t.selected_item),
        ];
        need(("found", t.found()), &rows);
        // Statuses are words in colour.
        need(("positive", t.positive), &plain);
        need(("negative", t.negative), &plain);
        need(("friend", t.friend), &plain);
        need(("others", t.others), &plain);
        need(("mine", t.mine), &plain);
        assert!(
            !t.mine.is_like(t.primary),
            "{name}: mine beside what's left"
        );
        assert!(!t.mine.is_like(t.others), "{name}: mine beside others'");
        // Numbers on a row's bar.
        let bars =
            [t.primary, t.mine].map(|ink| ("a row's bar", t.surface.mix(ink, Tokens::ROW_BAR)));
        need(("text", t.text), &bars);
        // Nearly full, an old scan.
        need(("act_on", t.act_on), &plain);
        // The label of a full hold.
        need(("act_on_ink", t.act_on_ink), &[("act_on", t.act_on)]);
        // The word, on a notification's card.
        let popup = [("surface_popup", t.surface_popup)];
        need(("alarm", t.alarm), &popup);
        need(("act_on", t.act_on), &popup);
        // Who's held, over a d-scan, and the ships that may be the holder's.
        let red = [HELD_LINE.0, HELD_LINE.1, HELD_SHIP];
        let red = red.map(|amount| ("alarmed", t.alarmed(amount)));
        need(("text", t.text), &red);
        need(("text_strong", t.text_strong), &red);
        // What goes on, over the other notifications.
        let red = [ATTACKED.0, ATTACKED.1].map(|amount| ("attacked", t.alarmed(amount)));
        need(("text", t.text), &red);
        need(("text_strong", t.text_strong), &red);
        need(("attacked_ink", t.attacked_ink()), &red);
        // An opportunity's card.
        let cards = [false, true].map(|done| {
            [(0., false), (1., false), (1., true)].map(|(light, held)| t.card(done, light, held))
        });
        for card in cards.as_flattened() {
            let [fill, last, shape, both] = CardInk::grounds(card.tint, card.fill, card.last);
            let on = [
                ("card", fill),
                ("card's last line", last),
                ("card's shape", shape),
                ("shape on the last line", both),
            ];
            need(("text", t.text), &on);
            need(("text_strong", t.text_strong), &on);
            need(("dim on a card", card.dim), &on);
        }
        // The scanner's tag.
        let tag = [("alarm", t.alarm)];
        need(("map_background", t.map_background), &tag);
        let menu = [("surface_menu", t.surface_menu)];
        let dim = t.on_menu().text_secondary;
        need(("text_secondary on a menu", dim), &menu);
        // An account's card, and who's the main on it.
        let card = [("surface_raised", t.surface_raised)];
        need(("text_secondary on a card", dim), &card);
        need(("primary", t.primary), &card);
        for on in [t.hover, t.pressed, t.selected] {
            assert!(t.primary.contrast(on) >= 3.0, "{name}: an icon on a row");
        }
        let t = t.on_fill();
        let fills = [("hover", t.hover), ("selected", t.selected)];
        need(("primary on a fill", t.primary), &fills);
        need(("text_secondary on a fill", t.text_secondary), &fills);
        assert!(failures.is_empty(), "{name}: {failures:#?}");
    }

    #[test]
    fn text_is_readable_whatever_is_picked() {
        let some = [
            0x000000, 0xffffff, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x010101,
            0x1f2126, 0x400000,
        ];
        for primary in some {
            for background in some {
                let [primary, background] = [primary, background].map(Rgb);
                let picked = Seeds::of([primary, primary, background, background]);
                let seeds = picked.readable();
                let name = picked.line();
                check_contrast(&name, &Tokens::tinted(&seeds));
                check_contrast(&format!("{name} unfocused"), &Tokens::neutral(&seeds));
                assert_eq!(seeds.readable(), seeds, "{name}: it stays so");
                let on = Tokens::tinted(&seeds).surface;
                assert!(seeds.warning.contrast(on) >= ICON, "{name}: Alert");
            }
        }
        let gone = Seeds::of([BLACK; 4]).readable();
        assert_eq!(gone.background, BLACK);
        assert!([gone.primary, gone.secondary, gone.warning]
            .iter()
            .all(|c| *c != BLACK));
    }

    #[test]
    fn eves_own_are_as_they_are() {
        for seeds in PRESETS.iter().map(|p| p.seeds).chain([NORD]) {
            assert_eq!(seeds.readable(), seeds);
            for background in [seeds.background, NEUTRAL_BACKGROUND] {
                let whole = Tokens::mixed(&seeds, background, 1.0);
                assert_eq!(Tokens::derive(&seeds, background), whole);
            }
        }
    }

    #[test]
    fn reads_and_writes_the_line_eve_copies() {
        let line = "#58A7BF,#58A7BF,#060A0C,#F39058";
        assert_eq!(Seeds::parse(line), Some(PHOTON.seeds));
        assert_eq!(PHOTON.seeds.line(), line);
        let loose = " 58a7bf, #58a7bf,#060a0c , #f39058\n";
        assert_eq!(Seeds::parse(loose), Some(PHOTON.seeds));
        for bad in ["", "#58A7BF", "#58A7BF,#58A7BF,#060A0C,#F39", "é"] {
            assert_eq!(Seeds::parse(bad), None, "{bad}");
        }
        assert_eq!(Seeds::parse(&format!("{line},#000000")), None);
    }

    #[test]
    fn text_is_readable_on_its_surfaces_in_every_theme() {
        let themes = PRESETS
            .iter()
            .map(|p| (p.name, p.seeds))
            .chain([("Nord", NORD)]);
        for (name, seeds) in themes {
            check_contrast(name, &Tokens::tinted(&seeds));
            check_contrast(&format!("{name} unfocused"), &Tokens::neutral(&seeds));
        }
    }
}
