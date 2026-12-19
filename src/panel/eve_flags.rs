//! The colours of the flags before pilots' names (`kit::flag`): those of
//! the main's overview in EVE, or EVE's own.
//!
//! Who has which flag is for `crate::standings` to say, not for these.

use std::path::PathBuf;

use super::tokens::{Rgb, BLACK, WHITE};
use crate::eve_settings::overview::{Colortags, Colour, State, YELLOW};
use crate::standings::Flag;

/// How strongly the client draws a flag, over what's nearly black.
const STRENGTH: f32 = 0.75;
/// How well the white sign is to be seen on it, at least. It is on all that
/// EVE has to pick from, if only just on the yellow.
const SIGN: f32 = 3.0;

/// What's behind the sign of each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flags {
    corporation: Rgb,
    alliance: Rgb,
    excellent: Rgb,
    good: Rgb,
    neutral: Rgb,
    bad: Rgb,
    terrible: Rgb,
}

impl Default for Flags {
    /// EVE's own.
    fn default() -> Self {
        Flags::of(&Colortags::default())
    }
}

impl Flags {
    fn of(tags: &Colortags) -> Flags {
        let own = Colortags::default();
        // In EVE a flag may be off, grey or black. Here it's always to be
        // seen, so then it's EVE's own.
        let or = |state, own| {
            let tag = tags.of(state);
            drawn(match tag.on && is_coloured(tag.colour) {
                true => tag.colour,
                false => own,
            })
        };
        let flag = |state| or(state, own.of(state).colour);
        Flags {
            corporation: flag(State::Corporation),
            alliance: flag(State::Alliance),
            excellent: flag(State::ExcellentStanding),
            good: flag(State::GoodStanding),
            // EVE's own is grey.
            neutral: or(State::NoStanding, YELLOW),
            bad: flag(State::BadStanding),
            terrible: flag(State::TerribleStanding),
        }
    }

    /// Those in account files: of the main's account, or of all if it isn't
    /// known which that is. Then they have to agree.
    pub fn read(files: &[PathBuf]) -> Flags {
        let read = |file: &PathBuf| {
            let tags = Colortags::read(&std::fs::read(file).ok()?).ok()?;
            Some(Flags::of(&tags))
        };
        let mut all = files.iter().filter_map(read);
        match all.next() {
            Some(first) if all.all(|f| f == first) => first,
            _ => Flags::default(),
        }
    }

    pub fn fill(&self, flag: Flag) -> Rgb {
        match flag {
            Flag::Mine | Flag::Corporation => self.corporation,
            Flag::Alliance => self.alliance,
            Flag::Excellent => self.excellent,
            Flag::Good => self.good,
            Flag::Neutral => self.neutral,
            Flag::Bad => self.bad,
            Flag::Terrible => self.terrible,
        }
    }
}

/// Neither grey nor black.
fn is_coloured(colour: Colour) -> bool {
    let most = colour.into_iter().max().unwrap_or(0);
    let least = colour.into_iter().min().unwrap_or(0);
    most >= 64 && least < most / 2
}

/// As the client draws it, but for what's too bright for a white sign.
fn drawn([r, g, b]: Colour) -> Rgb {
    let full = Rgb(u32::from_be_bytes([0, r, g, b]));
    let mut darker = (0..=100).map(|by| BLACK.mix(full, STRENGTH - by as f32 * STRENGTH / 100.));
    let seen = |fill: &Rgb| fill.contrast(WHITE) >= SIGN;
    darker.find(seen).unwrap_or(BLACK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::marshal::test_util::{overview_file as file, rgba};

    const GREEN: [f64; 3] = [0.1, 0.6, 0.1];
    const GREY: [f64; 3] = [0.7, 0.7, 0.7];

    #[test]
    fn they_are_those_of_the_overview() {
        let dir = crate::test_dir::TestDir::new();
        let write = |name: &str, data: Vec<u8>| {
            let path = dir.join(name);
            std::fs::write(&path, data).unwrap();
            path
        };
        let own = Flags::default();
        // Terrible is green, and bad is grey.
        let colours = vec![(19, rgba(GREEN)), (18, rgba(GREY))];
        let set = write("a", file(Some(&[18, 19, 48]), colours.clone()));
        let flags = Flags::read(std::slice::from_ref(&set));
        assert_eq!(flags.terrible, own.corporation);
        assert_eq!(flags.bad, own.bad);
        // Switched off, so its colour doesn't count either.
        let off = write("b", file(Some(&[18]), colours));
        assert_eq!(Flags::read(std::slice::from_ref(&off)), own);

        // Several, as it isn't known whose the main's is.
        let same = write("c", std::fs::read(&set).unwrap());
        assert_eq!(Flags::read(&[set.clone(), same]), flags);
        assert_eq!(Flags::read(&[set.clone(), off]), own);
        // One that can't be read says nothing.
        let broken = write("d", b"not a settings file".to_vec());
        assert_eq!(Flags::read(&[broken, set, dir.join("none")]), flags);
        assert_eq!(Flags::read(&[]), own);
    }

    #[test]
    fn no_standing_is_never_grey() {
        assert_ne!(Flags::default().neutral, drawn([179; 3]));
        assert_eq!(Flags::default().neutral, drawn(YELLOW));
    }

    #[test]
    fn eve_s_own_colours_are_as_in_the_client() {
        for tag in Colortags::default().iter() {
            let [r, g, b] = tag.colour;
            let client = BLACK.mix(Rgb(u32::from_be_bytes([0, r, g, b])), STRENGTH);
            let fill = drawn(tag.colour);
            assert!(fill.contrast(WHITE) >= SIGN, "{:?}", tag.state);
            assert_eq!(fill, client, "{:?}", tag.state);
        }
        // Another that's too bright is darker.
        assert!(drawn([255; 3]).contrast(WHITE) >= SIGN);
    }
}
