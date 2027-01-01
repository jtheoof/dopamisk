//! Portraits, logos, ships and other items from EVE's image server, kept on
//! disk: the same few are looked at again and again.

use super::ask::Asker;
use image::{imageops::FilterType, DynamicImage};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// What's asked for, in pixels a side: the server has 32, 64, 128...
pub const SIDE: u32 = 64;
const LARGE: u32 = 512;
const LARGE_LOGO: u32 = 256;
const DAY: Duration = Duration::from_secs(24 * 3600);
/// Pilots change their portraits, the rest stays the same.
const PORTRAIT_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long a file is kept.
const AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// How many times one is asked for.
const TRIES: usize = 2;
/// Not again if it took this long to hear nothing: others wait.
const SLOW: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    Pilot(u64),
    Corporation(u64),
    Alliance(u64),
    /// A ship or any other item, by its type.
    Item(u32),
    /// The same of ore, ice and gas, without the empty edges it has there: a
    /// rock is small in its square, and nothing to see at 18 px.
    Ore(u32),
    /// A ship in space, to be drawn large.
    Render(u32),
    Blueprint(u32),
    BlueprintCopy(u32),
    /// What Triglavians and Sleepers left, which is taken apart.
    Relic(u32),
    /// A logo with more pixels, for where it's drawn large.
    Large(Look, u64),
    /// One of what's private, by its ID: it's read from the disk if it's
    /// there for something else, but never kept there.
    Private(Look, u64),
}

/// What a private picture is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look {
    Pilot,
    Corporation,
    Alliance,
    Icon,
    Blueprint,
    BlueprintCopy,
    Relic,
}

/// A square of pixels, four bytes each: blue, green, red, opacity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub side: u32,
    pub bytes: Vec<u8>,
}

impl Picture {
    /// The one that others see, of a private one.
    fn open(self) -> Picture {
        let Picture::Private(look, id) = self else {
            return self;
        };
        let item = id as u32;
        match look {
            Look::Pilot => Picture::Pilot(id),
            Look::Corporation => Picture::Corporation(id),
            Look::Alliance => Picture::Alliance(id),
            Look::Icon => Picture::Item(item),
            Look::Blueprint => Picture::Blueprint(item),
            Look::BlueprintCopy => Picture::BlueprintCopy(item),
            Look::Relic => Picture::Relic(item),
        }
    }

    /// The same of somebody, without keeping it.
    pub fn private(self) -> Picture {
        match self {
            Picture::Pilot(id) => Picture::Private(Look::Pilot, id),
            Picture::Corporation(id) => Picture::Private(Look::Corporation, id),
            Picture::Alliance(id) => Picture::Private(Look::Alliance, id),
            other => other,
        }
    }

    pub fn is_pilot(self) -> bool {
        matches!(self.open(), Picture::Pilot(_))
    }

    fn path(self) -> String {
        let path = match self {
            Picture::Private(..) => return self.open().path(),
            Picture::Large(look, id) => {
                let small = Picture::Private(look, id).path();
                let logo = small.split('?').next().unwrap_or(&small);
                return format!("{logo}?size={LARGE_LOGO}");
            }
            Picture::Pilot(id) => format!("characters/{id}/portrait"),
            Picture::Corporation(id) => format!("corporations/{id}/logo"),
            Picture::Alliance(id) => format!("alliances/{id}/logo"),
            Picture::Item(id) | Picture::Ore(id) => format!("types/{id}/icon"),
            Picture::Render(id) => format!("types/{id}/render"),
            Picture::Blueprint(id) => format!("types/{id}/bp"),
            Picture::BlueprintCopy(id) => format!("types/{id}/bpc"),
            Picture::Relic(id) => format!("types/{id}/relic"),
        };
        let side = if matches!(self, Picture::Render(_)) {
            LARGE
        } else {
            SIDE
        };
        format!("{path}?size={side}")
    }

    fn file(self, dir: &Path) -> PathBuf {
        dir.join(match self {
            Picture::Private(..) => return self.open().file(dir),
            Picture::Large(Look::Alliance, id) => format!("alliance-large-{id}"),
            Picture::Large(_, id) => format!("corporation-large-{id}"),
            Picture::Pilot(id) => format!("pilot-{id}"),
            Picture::Corporation(id) => format!("corporation-{id}"),
            Picture::Alliance(id) => format!("alliance-{id}"),
            Picture::Item(id) | Picture::Ore(id) => format!("item-{id}"),
            Picture::Render(id) => format!("render-{id}"),
            Picture::Blueprint(id) => format!("blueprint-{id}"),
            Picture::BlueprintCopy(id) => format!("copy-{id}"),
            Picture::Relic(id) => format!("relic-{id}"),
        })
    }

    /// Whether it's on disk, and still good.
    pub fn is_kept(self) -> bool {
        self.is_fresh(&self.file(&folder()))
    }

    fn is_fresh(self, file: &Path) -> bool {
        let good_for = if self.is_pilot() { PORTRAIT_AGE } else { AGE };
        age(file).is_some_and(|age| age < good_for)
    }

    /// The picture, `side` pixels a side. None: no answer, or there's none.
    pub fn load(self, side: u32, ask: &Asker) -> Option<Pixels> {
        let file = self.file(&folder());
        let pixels = |bytes: &[u8], side| pixels(bytes, side, matches!(self, Picture::Ore(_)));
        let real = |bytes| self.without_star(bytes, |nobody| star(nobody, ask));
        let kept = || std::fs::read(&file).ok().map(real);
        if let Some(bytes) = self.is_fresh(&file).then(kept).flatten() {
            // An empty file: the server has none.
            if bytes.is_empty() {
                return None;
            }
            if let Some(pixels) = pixels(&bytes, side) {
                return Some(pixels);
            }
        }
        // Not waiting for the servers to be ready again: those on disk can
        // be shown meanwhile.
        let began = Instant::now();
        let may = || {
            let slow = began.elapsed() > SLOW;
            !slow && !ask.is_stopped() && ask.api.quiet_for().is_none()
        };
        let mut answers = (0..TRIES).map_while(|_| may().then(|| ask.api.image(&self.path())));
        let Some(bytes) = answers.find_map(|answer| answer) else {
            // An old one beats none.
            return pixels(&kept()?, side);
        };
        let bytes = real(bytes);
        let pixels = pixels(&bytes, side);
        let is_private = matches!(self, Picture::Private(..));
        if !is_private && (pixels.is_some() || bytes.is_empty()) {
            if let Err(e) = keep(&file, &bytes) {
                eprintln!("Couldn't keep a picture: {e}");
            }
        }
        pixels
    }
}

/// A corporation there isn't.
const NOBODY: Picture = Picture::Corporation(1);
const NOBODY_LARGE: Picture = Picture::Large(Look::Corporation, 1);

impl Picture {
    /// The server has a star for each corporation and faction without a
    /// logo, which says nothing: none then, as for an ID it doesn't know.
    /// `star` gets it, by asking for nobody's.
    fn without_star(
        self,
        bytes: Vec<u8>,
        star: impl FnOnce(Picture) -> Option<Vec<u8>>,
    ) -> Vec<u8> {
        let (id, nobody) = match self.open() {
            Picture::Corporation(id) => (id, NOBODY),
            Picture::Large(Look::Corporation, id) => (id, NOBODY_LARGE),
            _ => return bytes,
        };
        // Those of players all have one.
        let may_have_none = matches!(id, 500_000..600_000 | 1_000_000..2_000_000);
        if bytes.is_empty() || !may_have_none || star(nobody).as_ref() != Some(&bytes) {
            return bytes;
        }
        Vec::new()
    }
}

/// The logo of `nobody`, asked for once.
fn star(nobody: Picture, ask: &Asker) -> Option<Vec<u8>> {
    let file = nobody.file(&folder());
    let kept = nobody.is_fresh(&file).then(|| std::fs::read(&file).ok());
    kept.flatten().or_else(|| {
        let star = ask.api.image(&nobody.path())?;
        if let Err(e) = keep(&file, &star) {
            eprintln!("Couldn't keep a picture: {e}");
        }
        Some(star)
    })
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
fn pixels(bytes: &[u8], side: u32, trim: bool) -> Option<Pixels> {
    let mut picture = image::load_from_memory(bytes).ok()?;
    if trim {
        picture = trimmed(picture);
    }
    let picture = picture.resize_exact(side, side, FilterType::Triangle);
    let mut bytes = picture.into_rgba8().into_raw();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Pixels { side, bytes })
}

/// Without its empty edges, in the smallest square that has the rest.
fn trimmed(picture: DynamicImage) -> DynamicImage {
    /// What's fainter is its shadow.
    const SEEN: u8 = 60;
    let all = picture.to_rgba8();
    let mut seen: Option<[u32; 4]> = None;
    for (x, y, _) in all.enumerate_pixels().filter(|(.., p)| p[3] > SEEN) {
        let [left, top, right, bottom] = seen.unwrap_or([x, y, x, y]);
        seen = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
    }
    let Some([left, top, right, bottom]) = seen else {
        return picture;
    };
    let (w, h) = (right - left + 1, bottom - top + 1);
    let side = w.max(h);
    let part = image::imageops::crop_imm(&all, left, top, w, h).to_image();
    let mut square = image::RgbaImage::new(side, side);
    let (x, y) = ((side - w) / 2, (side - h) / 2);
    image::imageops::replace(&mut square, &part, x.into(), y.into());
    square.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_it_small() {
        let red = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 10, 20, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        red.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let small = pixels(png.get_ref(), 20, false).unwrap();
        assert_eq!((small.side, small.bytes.len()), (20, 1600));
        assert_eq!(small.bytes[..4], [20, 10, 200, 255]);
        assert_eq!(pixels(b"not a picture", 20, true), None);
    }

    #[test]
    fn an_ore_fills_its_square() {
        let mut rock = image::RgbaImage::new(64, 64);
        for (x, y) in (20..40).flat_map(|x| (30..40).map(move |y| (x, y))) {
            rock.put_pixel(x, y, image::Rgba([9, 9, 9, 255]));
        }
        // Its shadow doesn't count.
        rock.put_pixel(2, 2, image::Rgba([0, 0, 0, 40]));
        let small = trimmed(rock.into()).to_rgba8();
        assert_eq!(small.dimensions(), (20, 20));
        let rows = (0..20).filter(|y| small.get_pixel(0, *y)[3] == 255);
        assert_eq!(rows.collect::<Vec<_>>(), (5..15).collect::<Vec<_>>());
        // Nothing to see: as it is.
        let none = trimmed(image::RgbaImage::new(64, 64).into());
        assert_eq!(none.width(), 64);
        // It's the item's own, asked for and kept once.
        let private = Picture::Private(Look::BlueprintCopy, 1230);
        assert_eq!(private.path(), "types/1230/bpc?size=64");
        let dir = Path::new("there");
        assert_eq!(private.file(dir), Picture::BlueprintCopy(1230).file(dir));
        let (them, theirs) = (Picture::Pilot(7), Picture::Pilot(7).private());
        assert!(theirs != them && theirs.is_pilot());
        assert_eq!(
            (theirs.path(), theirs.file(dir)),
            (them.path(), them.file(dir))
        );
        let (ore, item) = (Picture::Ore(1230), Picture::Item(1230));
        assert_eq!(ore.path(), item.path());
        assert_eq!(ore.file(Path::new("/")), item.file(Path::new("/")));
    }

    /// It's kept as none, or it would be asked for again and again.
    #[test]
    fn a_star_is_no_logo() {
        let star = |nobody: Picture| Some(nobody.path().into_bytes());
        for (picture, size) in [
            (Picture::Corporation(500_018), 64),
            (Picture::Large(Look::Corporation, 500_018), 256),
            (Picture::Private(Look::Corporation, 1_000_125), 64),
        ] {
            let same = format!("corporations/1/logo?size={size}").into_bytes();
            assert!(picture.without_star(same.clone(), star).is_empty());
            assert_eq!(picture.without_star(vec![7], star), [7]);
            // Nobody knows what it looks like.
            assert_eq!(picture.without_star(same.clone(), |_| None), same);
        }
        let unasked = |_| panic!("those of players have one");
        for picture in [
            Picture::Corporation(98_000_004),
            Picture::Alliance(99_000_001),
        ] {
            assert_eq!(picture.without_star(vec![7], unasked), [7]);
        }
    }

    #[test]
    fn asks_by_id_only() {
        assert_eq!(Picture::Pilot(7).path(), "characters/7/portrait?size=64");
        let large = Picture::Large(Look::Alliance, 99);
        assert_eq!(large.path(), "alliances/99/logo?size=256");
        let dir = Path::new("/");
        assert_ne!(large.file(dir), Picture::Alliance(99).file(dir));
        assert_eq!(Picture::Item(22456).path(), "types/22456/icon?size=64");
        assert_eq!(Picture::BlueprintCopy(691).path(), "types/691/bpc?size=64");
    }
}
