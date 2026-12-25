//! Small live pictures of the EVE clients, for the tiles of the preview layout
//! in Settings.
//!
//! They're taken from the windows a few times a second, as the threat
//! watchers' frames are (`local_scan::capture_wayland`), and only while
//! somebody looks. Where the compositor doesn't hand windows' frames out (X11,
//! KDE Plasma, GNOME), [`watch`] fails.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::Result;
use image::RgbaImage;

use crate::local_scan::capture_wayland::{spawn_for, Frame, Taker};

/// How often each client's is taken: enough to see that it's live, as every
/// frame comes whole from the graphics card.
const EVERY: Duration = Duration::from_millis(200);

/// The pictures, while it's kept.
pub struct Tiles {
    /// How wide they are, at most.
    width: AtomicU32,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    running: Vec<String>,
    /// Those that weren't collected yet.
    new: HashMap<String, RgbaImage>,
}

/// Start taking them, until the answer is dropped.
pub fn watch() -> Result<Arc<Tiles>> {
    let tiles = Arc::new(Tiles {
        width: AtomicU32::new(0),
        seen: Mutex::default(),
    });
    spawn_for(Box::new(ForTiles(Arc::downgrade(&tiles))))?;
    Ok(tiles)
}

impl Tiles {
    /// How wide a tile is, in the screen's pixels. None is taken at 0.
    pub fn set_width(&self, width: u32) {
        self.width.store(width, Ordering::Relaxed);
    }

    /// The characters with a client, and the pictures since the last time, by
    /// character. Their colours are in gpui's order: blue first.
    pub fn collect(&self) -> (Vec<String>, HashMap<String, RgbaImage>) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        (seen.running.clone(), std::mem::take(&mut seen.new))
    }
}

struct ForTiles(Weak<Tiles>);

impl Taker for ForTiles {
    fn windows(&mut self, characters: Vec<String>) {
        if let Some(tiles) = self.0.upgrade() {
            let mut seen = tiles.seen.lock().unwrap_or_else(|e| e.into_inner());
            seen.running = characters;
        }
    }

    fn over(&self) -> bool {
        self.0.strong_count() == 0
    }

    fn due(&self, _: &str, since: Duration, _: Duration) -> bool {
        let wanted = |t: Arc<Tiles>| t.width.load(Ordering::Relaxed) > 0;
        since >= EVERY && self.0.upgrade().is_some_and(wanted)
    }

    fn took(&mut self, frame: Frame) {
        let Some(tiles) = self.0.upgrade() else {
            return;
        };
        let width = tiles.width.load(Ordering::Relaxed);
        if let Some(picture) = smaller(frame.bgrx, (frame.width, frame.height), width) {
            let mut seen = tiles.seen.lock().unwrap_or_else(|e| e.into_inner());
            seen.new.insert(frame.character.to_string(), picture);
        }
    }
}

/// The frame at `width` at most, in its shape. Each pixel is the mean of four
/// of the frame's: all of them would take too long.
fn smaller(bgrx: &[u8], (w, h): (u32, u32), width: u32) -> Option<RgbaImage> {
    let width = width.min(w);
    if width == 0 || h == 0 || bgrx.len() < w as usize * h as usize * 4 {
        return None;
    }
    let height = (u64::from(h) * u64::from(width) / u64::from(w)).max(1) as u32;
    // The middle of each quarter of what a pixel stands for.
    let at =
        |i: u32, all: u32, of: u32| (u64::from(i) * u64::from(all) / (4 * u64::from(of))) as usize;
    let columns: Vec<[usize; 2]> = (0..width)
        .map(|x| [at(4 * x + 1, w, width), at(4 * x + 3, w, width)])
        .collect();
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let rows = [at(4 * y + 1, h, height), at(4 * y + 3, h, height)];
        for xs in &columns {
            let mut sum = [0u16; 3];
            for row in rows {
                for x in xs {
                    let from = (row * w as usize + x) * 4;
                    for (sum, part) in sum.iter_mut().zip(&bgrx[from..from + 3]) {
                        *sum += u16::from(*part);
                    }
                }
            }
            out.extend(sum.map(|s| (s / 4) as u8));
            out.push(255);
        }
    }
    RgbaImage::from_raw(width, height, out)
}

#[cfg(test)]
mod tests {
    use super::smaller;

    #[test]
    fn halves_a_frame() {
        // Two rows of four: dark at the left, light at the right.
        let row = [
            [0, 10, 20, 0],
            [0, 10, 20, 0],
            [100, 110, 120, 0],
            [100, 110, 120, 0],
        ];
        let frame: Vec<u8> = [row, row].into_iter().flatten().flatten().collect();
        let small = smaller(&frame, (4, 2), 2).unwrap();
        assert_eq!(small.dimensions(), (2, 1));
        assert_eq!(small.get_pixel(0, 0).0, [0, 10, 20, 255]);
        assert_eq!(small.get_pixel(1, 0).0, [100, 110, 120, 255]);
    }

    #[test]
    fn never_grows_one() {
        let small = smaller(&[7; 2 * 2 * 4], (2, 2), 50).unwrap();
        assert_eq!(small.dimensions(), (2, 2));
        assert!(smaller(&[], (4, 4), 2).is_none());
    }
}
