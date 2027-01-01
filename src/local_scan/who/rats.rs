//! Tells the rats on the overview from the rest, for the alerts that leave
//! them out. On a thread of its own: a full list takes a fifth of a second,
//! and neither Local nor the other alerts wait for it.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use image::RgbImage;

use super::letters::{Letters, ANY};
use super::rows::{Entry, Rats, SIZE};
use crate::eve_data;
use crate::local_scan::detect::Flag;
use crate::local_scan::grid_alerts::Count;

/// How often EVE's font is looked for, while there's none.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// A client's overview.
pub struct Look {
    pub character: String,
    /// The selected tab's name.
    pub tab: String,
    pub picture: RgbImage,
    /// The tab's line, then the entries.
    pub boxes: Vec<Flag>,
}

/// What was read of one.
pub struct Reading {
    pub character: String,
    pub tab: String,
    /// When it was read: that may take a while with many clients, and is no
    /// reason not to alert.
    pub at: Instant,
    pub count: Count,
    /// Some of it could be read.
    pub is_told: bool,
}

impl Reading {
    /// Without knowing what the entries are.
    pub fn untold(look: Look) -> Reading {
        Reading {
            count: Count::untold(look.boxes.len().saturating_sub(1) as u32),
            character: look.character,
            tab: look.tab,
            at: Instant::now(),
            is_told: false,
        }
    }
}

pub struct Reader {
    looks: Sender<Look>,
    readings: Receiver<Reading>,
}

impl Reader {
    pub fn start() -> Reader {
        let (looks, waiting) = channel();
        let (send, readings) = channel();
        let thread = std::thread::Builder::new().name("rats".into());
        // Without one, `read` gives back what it's handed.
        if let Err(e) = thread.spawn(move || run(&waiting, &send)) {
            eprintln!("Grid scan: can't tell rats apart: {e}");
        }
        Reader { looks, readings }
    }

    /// One whose thread couldn't start.
    #[cfg(test)]
    pub fn gone() -> Reader {
        let (looks, readings) = (channel().0, channel().1);
        Reader { looks, readings }
    }

    /// Have it read. It comes back if nobody does.
    pub fn read(&self, look: Look) -> Result<(), Look> {
        self.looks.send(look).map_err(|e| e.0)
    }

    /// What was read since.
    pub fn readings(&self) -> Vec<Reading> {
        self.readings.try_iter().collect()
    }
}

fn run(looks: &Receiver<Look>, readings: &Sender<Reading>) {
    let (mut known, mut letters, mut looked) = (Rats::default(), None, None::<Instant>);
    let mut waiting: Vec<Look> = Vec::new();
    loop {
        if waiting.is_empty() {
            let Ok(look) = looks.recv() else { return };
            waiting.push(look);
        }
        // The last picture of each client, in turn.
        for look in looks.try_iter() {
            match waiting.iter_mut().find(|w| w.character == look.character) {
                Some(old) => *old = look,
                None => waiting.push(look),
            }
        }
        if letters.is_none() && looked.is_none_or(|at| at.elapsed() > LOOK_AGAIN) {
            looked = Some(Instant::now());
            letters =
                catch_unwind(|| Letters::new(&super::font().ok()?, SIZE, ANY)).unwrap_or(None);
        }
        let look = waiting.remove(0);
        // A bug in here must only cost telling them apart.
        let read = || Some(count(&look, &mut known, letters.as_ref()?));
        let read = catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| {
            eprintln!("Grid scan: telling rats apart failed; all entries alert");
            None
        });
        let mut reading = Reading::untold(look);
        if let Some((count, is_told)) = read {
            (reading.count, reading.is_told) = (count, is_told);
        }
        if readings.send(reading).is_err() {
            return;
        }
    }
}

fn count(look: &Look, known: &mut Rats, letters: &Letters) -> (Count, bool) {
    let rows = look.boxes.get(1..).unwrap_or_default();
    let entries = known.on_grid(&look.picture, rows, letters, eve_data::types());
    let many = |is: fn(&Entry) -> bool| entries.iter().filter(|e| is(e)).count() as u32;
    let count = Count {
        all: rows.len() as u32,
        ships: many(|e| matches!(e, Entry::Pilot(_))),
        rats: many(|e| *e == Entry::Rat),
    };
    (count, many(|e| *e != Entry::Unread) > 0)
}
