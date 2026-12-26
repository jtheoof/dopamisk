//! EVE Sans Neue, the game's UI font, for the gpui windows (the config
//! panel and the map). CCP's font can't be shipped with Dopamisk, so it's
//! read from the local EVE install at start-up (`crate::eve_fonts`), as
//! Rift does. Without it they fall back to gpui's default sans.

/// The font files to hand gpui, and the family name to ask for.
pub struct EveFont {
    pub family: String,
    pub files: Vec<Vec<u8>>,
}

/// The same files, for what gpui can't draw with them.
pub struct Outlines {
    pub regular: Vec<u8>,
    pub bold: Option<Vec<u8>>,
}

impl gpui::Global for Outlines {}

/// Regular is required and names the family. Bold is optional: without
/// it, bold labels may be drawn in regular.
const REGULAR: &str = "evesansneue-regular";
const BOLD: &str = "evesansneue-bold";

pub fn load() -> Result<EveFont, String> {
    let regular = read(REGULAR)?;
    let family = family_name(&regular).ok_or("no family name in EVE's font")?;
    let mut files = vec![regular];
    match read(BOLD) {
        Ok(bold) => files.push(bold),
        Err(e) => eprintln!("EVE's bold font not found ({e}); using regular"),
    }
    Ok(EveFont { family, files })
}

fn read(name: &str) -> Result<Vec<u8>, String> {
    let path = crate::eve_fonts::resolve(name).map_err(|e| e.to_string())?;
    std::fs::read(&path).map_err(|e| format!("can't read {}: {e}", path.display()))
}

/// EVE's font, or `None` (logged, `who` first) where EVE isn't installed.
pub fn load_or_log(who: &str) -> Option<EveFont> {
    match load() {
        Ok(font) => Some(font),
        Err(e) => {
            eprintln!("{who}: EVE's font not found ({e}); using the system font");
            None
        }
    }
}

/// Hand EVE's font to gpui; the family to ask for, the system font's
/// without it.
pub fn register(font: Option<EveFont>, who: &str, cx: &mut gpui::App) -> gpui::SharedString {
    let Some(font) = font else {
        return ".SystemUIFont".into();
    };
    let files = font.files.iter().cloned().map(std::borrow::Cow::Owned);
    match cx.text_system().add_fonts(files.collect()) {
        Ok(()) => {
            let mut files = font.files.into_iter();
            if let Some(regular) = files.next() {
                let bold = files.next();
                cx.set_global(Outlines { regular, bold });
            }
            font.family.into()
        }
        Err(e) => {
            eprintln!("{who}: couldn't load EVE's font ({e}); using the system font");
            ".SystemUIFont".into()
        }
    }
}

/// The typographic family (name ID 16), else the family (name ID 1):
/// what the font calls itself, and so what gpui will know it by
/// ("Eve Sans Neue" today).
fn family_name(font: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(font, 0).ok()?;
    let names = face.names();
    let find = |id| {
        names
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| n.to_string())
    };
    find(ttf_parser::name_id::TYPOGRAPHIC_FAMILY).or_else(|| find(ttf_parser::name_id::FAMILY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_family_in_what_isnt_a_font() {
        assert_eq!(family_name(b"not a font"), None);
    }

    /// Only where EVE is installed: CCP's font can't be a test fixture.
    #[test]
    #[ignore = "needs a local EVE install"]
    fn loads_eve_sans_neue() {
        let font = load().unwrap();
        assert_eq!(font.family, "Eve Sans Neue");
        assert_eq!(font.files.len(), 2);
    }
}
