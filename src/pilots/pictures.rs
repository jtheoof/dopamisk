//! Portraits, logos and ships from EVE's image server, kept on disk: the
//! same few are looked at again and again.

use super::ask::Asker;
use image::imageops::FilterType;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What's asked for, in pixels a side: the server has 32, 64, 128...
const SIDE: u32 = 64;
const DAY: Duration = Duration::from_secs(24 * 3600);
/// Pilots change their portraits, the rest stays the same.
const PORTRAIT_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long a file is kept.
const AGE: Duration = Duration::from_secs(30 * 24 * 3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    Pilot(u64),
    Corporation(u64),
    Alliance(u64),
    Ship(u32),
}

/// A square of pixels, four bytes each: blue, green, red, opacity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub side: u32,
    pub bytes: Vec<u8>,
}

impl Picture {
    fn path(self) -> String {
        let path = match self {
            Picture::Pilot(id) => format!("characters/{id}/portrait"),
            Picture::Corporation(id) => format!("corporations/{id}/logo"),
            Picture::Alliance(id) => format!("alliances/{id}/logo"),
            Picture::Ship(id) => format!("types/{id}/icon"),
        };
        format!("{path}?size={SIDE}")
    }

    fn file(self, dir: &Path) -> PathBuf {
        dir.join(match self {
            Picture::Pilot(id) => format!("pilot-{id}"),
            Picture::Corporation(id) => format!("corporation-{id}"),
            Picture::Alliance(id) => format!("alliance-{id}"),
            Picture::Ship(id) => format!("ship-{id}"),
        })
    }

    /// The picture, `side` pixels a side. None: no answer.
    pub fn load(self, side: u32, ask: &Asker) -> Option<Pixels> {
        let file = self.file(&folder());
        let portrait = matches!(self, Picture::Pilot(_));
        let good_for = if portrait { PORTRAIT_AGE } else { AGE };
        let kept = || std::fs::read(&file).ok();
        let fresh = age(&file).is_some_and(|age| age < good_for);
        let fresh = fresh.then(kept).flatten();
        if let Some(pixels) = fresh.and_then(|bytes| pixels(&bytes, side)) {
            return Some(pixels);
        }
        let Some(bytes) = ask.insist(|| ask.api.image(&self.path())) else {
            // An old one beats none.
            return pixels(&kept()?, side);
        };
        let pixels = pixels(&bytes, side)?;
        if let Err(e) = keep(&file, &bytes) {
            eprintln!("Couldn't keep a picture: {e}");
        }
        Some(pixels)
    }
}

fn folder() -> PathBuf {
    let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
    dir.join("dopamisk").join("pictures")
}

fn age(file: &Path) -> Option<Duration> {
    let written = std::fs::metadata(file).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(written).unwrap_or(DAY))
}

/// Whole, or not at all: another window may read it.
fn keep(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, file)
}

/// Drop the files nobody asked for in a month.
pub fn tidy() {
    let files = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    for file in files.map(|f| f.path()) {
        if age(&file).is_some_and(|age| age > AGE) {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Made small here, once: drawn smaller than it is, a picture shimmers.
fn pixels(bytes: &[u8], side: u32) -> Option<Pixels> {
    let picture = image::load_from_memory(bytes).ok()?;
    let picture = picture.resize_exact(side, side, FilterType::Triangle);
    let mut bytes = picture.into_rgba8().into_raw();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Pixels { side, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_it_small() {
        let red = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 10, 20, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        red.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let small = pixels(png.get_ref(), 20).unwrap();
        assert_eq!((small.side, small.bytes.len()), (20, 1600));
        assert_eq!(small.bytes[..4], [20, 10, 200, 255]);
        assert_eq!(pixels(b"not a picture", 20), None);
    }

    #[test]
    fn asks_by_id_only() {
        assert_eq!(Picture::Pilot(7).path(), "characters/7/portrait?size=64");
        assert_eq!(Picture::Ship(22456).path(), "types/22456/icon?size=64");
    }
}
