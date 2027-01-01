//! Whether an overview says "Nothing Found", as it does when its list is
//! empty. What looks like entries then is something else: a menu or a label
//! in space over the list, a jagged hull behind the window.
//!
//! In another language, at another UI scale, covered, or without EVE's font
//! it isn't found: nothing is known then, and the entries count.

use std::panic::catch_unwind;

use image::RgbImage;

use super::super::overview::Line;
use super::letters::{Letters, Strip};

const TEXT: &str = "Nothing Found";
/// The letters' size at 100% UI scale, and how solid they are.
const SIZE: f32 = 23.2;
const OPACITY: f32 = 0.5;
/// They stand this far below the selected tab's line, give or take
/// a pixel...
const BELOW: i64 = 72;
/// ...in the middle of the window, which the box's is this close to.
const ASIDE: u32 = 8;
/// So many of the 12 may be covered, or lost in what's behind.
const LOST: usize = 5;

pub struct Nothing(Letters);

impl Nothing {
    /// None without EVE's font, or for a file that's no font.
    pub fn load() -> Option<Nothing> {
        let font = super::font();
        let font = font.map_err(|e| eprintln!("Grid scan: can't read \"{TEXT}\": {e:#}"));
        let font = font.ok()?;
        // A bug in there must not end the scan.
        let letters = catch_unwind(|| Letters::new(&font, SIZE, TEXT));
        letters.ok().flatten().map(Nothing)
    }

    /// Whether the overview in `crop` says it, its selected tab's line
    /// being `line`.
    pub fn is_in(&self, crop: &RgbImage, line: &Line) -> bool {
        let Some(room) = crop.width().checked_sub(self.0.wide(TEXT)) else {
            return false;
        };
        let starts = (room / 2).saturating_sub(ASIDE)..=room / 2 + ASIDE;
        (BELOW - 1..=BELOW + 1).any(|below| {
            let baseline = i64::from(line.y) + below;
            let strip = Strip::new(crop, &self.0, baseline, (0, crop.width()), OPACITY);
            let is_at = |strip: &Strip, x| self.0.is_there(strip, TEXT, x as usize, LOST);
            strip.is_some_and(|s| starts.clone().any(|x| is_at(&s, x)))
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::letters::tests::FONT;
    use super::*;

    /// With the font of the tests.
    pub fn nothing() -> Nothing {
        Nothing(Letters::new(FONT, SIZE, TEXT).unwrap())
    }

    /// Write it where the client does.
    pub fn write(picture: &mut RgbImage, line: u32) {
        let letters = nothing().0;
        let x = (picture.width() - letters.wide(TEXT)) / 2;
        letters.draw_on(picture, TEXT, (x, i64::from(line) + BELOW), OPACITY);
    }
}
