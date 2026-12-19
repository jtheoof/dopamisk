//! A try-out, not part of Dopamisk: can the names in Local and in the
//! overview be read from pictures of the client? See `reader`.
//!
//! Give it the pictures the Threats tab keeps of its alerts (those
//! without boxes, `*-alert-raw.png`). They show real people's names, which
//! it prints: they're for the one who took the pictures.
//!
//!     cargo run --release --example read_names -- local scan-local-*-alert-raw.png
//!     cargo run --release --example read_names -- rows scan-local-*-alert-raw.png
//!     cargo run --release --example read_names -- grid scan-grid-*-alert-raw.png
//!     cargo run --release --example read_names -- made-up 0 14 *-alert-raw.png
//!
//! - `local`: the names with a hostile flag.
//! - `rows`: every name in Local, whatever its flag.
//! - `grid`: the cells of every overview entry.
//! - `made-up`: how many made-up names it reads over what's behind the
//!   windows in these pictures, made brighter by a share from 0 to 1, with
//!   letters of a size (14 at 100% UI scale).
//!
//! The first three print, between tabs: the picture, the row the letters
//! stand on, the time it took in ms, and each text as
//! `start-end:worst:margin:text`, with a `?` before those not read for
//! sure.

#[allow(dead_code)]
#[path = "../../src/local_scan/detect.rs"]
mod detect;
#[allow(dead_code)]
#[path = "../../src/eve_fonts.rs"]
mod eve_fonts;
#[allow(dead_code)]
#[path = "../../src/local_scan/overview.rs"]
mod overview;
mod reader;

use image::RgbImage;
use reader::{Letters, Line, Strip, ANY, PILOT};
use std::sync::Mutex;
use std::time::Instant;

/// At 100% UI scale.
const SIZE: f32 = 14.0;
/// How solid the text is.
const LOCAL: f32 = 0.745;
const OVERVIEW: f32 = 0.9;
/// Local's rows are this far apart in a compact list.
const ROW: usize = 17;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let font = std::fs::read(eve_fonts::resolve("evesansneue-regular")?)?;
    let letters = |size, set| Letters::new(&font, size, set).expect("EVE's font can't be drawn");
    match args.first().map(String::as_str) {
        Some("local") => {
            let letters = letters(SIZE, PILOT);
            each(&args[1..], |picture| local(picture, &letters));
        }
        Some("rows") => {
            let letters = letters(SIZE, PILOT);
            each(&args[1..], |picture| rows(picture, &letters));
        }
        Some("grid") => {
            let letters = letters(SIZE, ANY);
            each(&args[1..], |picture| grid(picture, &letters));
        }
        Some("made-up") if args.len() > 3 => {
            let size: f32 = args[2].parse()?;
            made_up(&letters(size, PILOT), args[1].parse()?, size, &args[3..]);
        }
        _ => println!("local|rows|grid PICTURES, or made-up VEIL SIZE PICTURES"),
    }
    Ok(())
}

/// Four pictures at a time.
fn each(files: &[String], work: impl Fn(&RgbImage) -> Vec<String> + Sync) {
    std::thread::scope(|s| {
        for part in 0..4 {
            let work = &work;
            s.spawn(move || {
                for file in files.iter().skip(part).step_by(4) {
                    let name = file.rsplit('/').next().unwrap_or(file);
                    match image::open(file) {
                        Ok(picture) => {
                            let lines = work(&picture.to_rgb8());
                            let lines: String =
                                lines.iter().map(|l| format!("{name}\t{l}\n")).collect();
                            print!("{lines}");
                        }
                        Err(e) => eprintln!("{name}: {e}"),
                    }
                }
            });
        }
    });
}

fn show(baseline: i64, line: &Line, left: u32, since: Instant) -> String {
    let cells: Vec<String> = line
        .cells
        .iter()
        .map(|c| {
            format!(
                "{}{}-{}:{:.1}:{:.0}:{}",
                if c.sure() { "" } else { "?" },
                c.start + left as usize,
                c.end + left as usize,
                c.worst,
                c.margin,
                c.text
            )
        })
        .collect();
    let time = since.elapsed().as_secs_f32() * 1000.0;
    format!("{baseline}\t{time:.1}\t{}", cells.join("|"))
}

fn local(picture: &RgbImage, letters: &Letters) -> Vec<String> {
    detect::hostile_flags(picture)
        .into_iter()
        .map(|flag| {
            let since = Instant::now();
            // Names start 4 px after the flag, and stand on its bottom.
            let (baseline, left) = ((flag.y + flag.height) as i64, flag.x + flag.width + 1);
            let line = Strip::new(
                picture,
                letters,
                baseline,
                (left, picture.width() - 24),
                LOCAL,
            )
            .and_then(|strip| letters.read(&strip, false));
            match line {
                Some(line) => show(baseline, &line, left, since),
                None => format!("{baseline}\t0\tnothing"),
            }
        })
        .collect()
}

fn rows(picture: &RgbImage, letters: &Letters) -> Vec<String> {
    const LEFT: u32 = 21;
    let read = |baseline: usize| {
        let since = Instant::now();
        let across = (LEFT, picture.width() - 24);
        let strip = Strip::new(picture, letters, baseline as i64, across, LOCAL)?;
        let line = letters.read(&strip, false)?;
        (line.off < 25.0).then_some((line, since))
    };
    // The list may be scrolled by a part of a row.
    let fit = |baseline: usize| -> i32 {
        (0..4)
            .filter_map(|i| read(baseline + i * ROW))
            .map(|(line, _)| 100 - line.off as i32)
            .sum()
    };
    let Some(first) = (72..72 + ROW).max_by_key(|&b| fit(b)) else {
        return Vec::new();
    };
    (first..picture.height() as usize - 34)
        .step_by(ROW)
        .filter_map(|b| read(b).map(|(line, since)| show(b as i64, &line, LEFT, since)))
        .collect()
}

fn grid(picture: &RgbImage, letters: &Letters) -> Vec<String> {
    // After the ship's icon; the distance ends at 112.
    const LEFT: u32 = 40;
    const DISTANCE: u32 = 115;
    let overview::Reading::Tab { entries, .. } = overview::read(picture, None) else {
        return vec!["0\t0\tno tab".into()];
    };
    entries
        .into_iter()
        .map(|entry| {
            let since = Instant::now();
            let read = |baseline: u32, right| {
                let strip = Strip::new(picture, letters, baseline as i64, (LEFT, right), OVERVIEW)?;
                letters.read(&strip, true)
            };
            // The entry's band may reach down to a "y" or up to a "[".
            let baseline = (entry.y + 9..=entry.y + 12)
                .filter_map(|b| read(b, DISTANCE).map(|line| (line.off, b)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let line = baseline.and_then(|(_, b)| Some((b, read(b, picture.width() - 26)?)));
            match line {
                Some((b, line)) => show(b as i64, &line, LEFT, since),
                None => format!("{}\t0\tcut", entry.y),
            }
        })
        .collect()
}

/// Letters at random, so that a wrong one can't be guessed, where the
/// pictures have no text.
fn made_up(letters: &Letters, veil: f32, size: f32, files: &[String]) {
    const NAMES: usize = 4;
    let results: Mutex<Vec<(f32, Option<bool>)>> = Mutex::default();
    std::thread::scope(|s| {
        for part in 0..2 {
            let results = &results;
            s.spawn(move || {
                let mut random = Random(977 * size as u64 + part as u64 + 1);
                for file in files.iter().skip(part).step_by(2) {
                    let Ok(picture) = image::open(file) else {
                        continue;
                    };
                    let picture = picture.to_rgb8();
                    for _ in 0..NAMES {
                        let name = random.name();
                        let baseline = 250 + random.below(170) as i64;
                        let left = 20 + random.below(120) as u32;
                        let right = picture.width().min(left + 440);
                        let strip = Strip::new(&picture, letters, baseline, (left, right), LOCAL);
                        let Some(mut strip) = strip else {
                            continue;
                        };
                        if strip.busy() {
                            continue;
                        }
                        strip.lift(veil);
                        let light = strip.light();
                        letters.draw(&mut strip, &name, 3);
                        let right = letters
                            .read(&strip, false)
                            .filter(|l| l.cells.iter().all(|c| c.sure()))
                            .map(|l| l.text == name);
                        results.lock().unwrap().push((light, right));
                    }
                }
            });
        }
    });
    let results = results.into_inner().unwrap();
    for from in (0..250).step_by(50) {
        let range = from as f32..from as f32 + 50.0;
        let here = || results.iter().filter(|r| range.contains(&r.0));
        if here().next().is_some() {
            let count = |v| here().filter(|r| r.1 == v).count();
            println!(
                "{size} px, behind {from} to {}: {} right, {} wrong, {} not sure",
                from + 50,
                count(Some(true)),
                count(Some(false)),
                count(None)
            );
        }
    }
}

/// A xorshift, the same each time.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }

    fn name(&mut self) -> String {
        let set: Vec<char> = PILOT
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let mut word = |n| -> String { (0..n).map(|_| set[self.below(set.len())]).collect() };
        format!("{} {}", word(6), word(8))
    }
}
