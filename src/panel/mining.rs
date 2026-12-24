//! Sites to mine, for the screens: what `crate::mining` knows, kept on the
//! UI thread for as long as the app runs, and in a file between two runs.
//! Screens observe the entity; it also tells them when a site is back.

pub mod sources;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity};

use self::sources::Sources;
use super::intel::Intel;
use super::store::Store;
use crate::eve_data::universe;
use crate::intel::positions::now;
use crate::mining::book::{count, Book, Site, Source, Undo};
use crate::mining::copied::{Copied, Scan};
use crate::notify::{self, Urgency};

/// How often it's looked whether a site is back. A timer that ends then
/// would be late after the computer slept.
const TICK: Duration = Duration::from_secs(10);
/// How often the file is read again by a map that runs by itself, next to a
/// Dopamisk that writes it.
const READ_AGAIN: i64 = 60;

/// What was copied last, to take it back.
pub struct Taken {
    pub source: Source,
    /// "5 sites in Jita".
    pub what: String,
    pub at: i64,
    undo: Undo,
}

pub struct Mining {
    intel: Entity<Intel>,
    path: PathBuf,
    book: Book,
    /// By the system's index in the universe.
    pub sites: Rc<HashMap<usize, Vec<Site>>>,
    /// When `sites` changes by itself.
    next: Option<i64>,
    pub taken: Option<Taken>,
    /// A scan nobody knows the system of: the user has to say.
    pub asking: Option<Scan>,
    /// Only what another Dopamisk writes is shown.
    follows: bool,
    /// The websites.
    pub sources: Sources,
    /// The file was read.
    loaded: bool,
    read: i64,
    saving: bool,
    /// It changed since it was last saved.
    unsaved: bool,
}

impl Mining {
    /// `follows`: for a map that runs by itself.
    pub fn start(
        store: &Entity<Store>,
        intel: &Entity<Intel>,
        follows: bool,
        cx: &mut App,
    ) -> Entity<Mining> {
        let path = crate::paths::log_dir().join("mining.json");
        cx.new(|cx| {
            let mut mining = Mining {
                intel: intel.clone(),
                path,
                book: Book::default(),
                sites: Rc::default(),
                next: None,
                taken: None,
                asking: None,
                follows,
                sources: Sources::start(store, follows, cx),
                loaded: false,
                read: now(),
                saving: false,
                unsaved: false,
            };
            mining.load(cx);
            mining.sync_sources(cx);
            cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |m: &mut Mining, cx| m.tick(cx)).is_err() {
                    break;
                }
            })
            .detach();
            mining
        })
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let book = cx.background_spawn(async move {
            // They take a moment the first time.
            crate::eve_data::sites();
            Book::load(&path)
        });
        cx.spawn(async move |this, cx| {
            let book = book.await;
            let _ = this.update(cx, |m, cx| {
                // Something may have come while it was read.
                if m.follows || m.book == Book::default() {
                    m.book = book;
                    m.refresh(cx);
                }
                m.loaded = true;
                m.sync_sources(cx);
            });
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.tick_sources(cx);
        let now = now();
        if self.follows && now - self.read >= READ_AGAIN {
            self.read = now;
            self.load(cx);
        }
        if self.next.is_some_and(|next| next <= now) {
            if self.book.expire(now) {
                self.save(cx);
            }
            self.refresh(cx);
        }
    }

    /// Work out what's shown.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = now();
        let systems = &universe().systems;
        let index = |id: u32| systems.binary_search_by_key(&id, |s| s.id).ok();
        let sites = self.book.sites(now).into_iter();
        self.sites = Rc::new(sites.filter_map(|(id, s)| Some((index(id)?, s))).collect());
        self.next = self.book.next_change(now);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        self.refresh(cx);
    }

    /// One at a time, off the UI thread.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.follows {
            return;
        }
        self.unsaved = true;
        if self.saving {
            return;
        }
        self.saving = true;
        cx.spawn(async move |this, cx| loop {
            let next = this.update(cx, |m, _| {
                m.saving = std::mem::take(&mut m.unsaved);
                m.saving.then(|| (m.book.clone(), m.path.clone()))
            });
            let Ok(Some((book, path))) = next else { break };
            let saved = cx.background_spawn(async move { book.save(&path) });
            if let Err(e) = saved.await {
                eprintln!("Mining: the sites can't be saved: {e}");
            }
        })
        .detach();
    }

    /// `copied` was copied, by `character` if it was in the game.
    pub fn copied(&mut self, copied: Copied, character: Option<&str>, cx: &mut Context<Self>) {
        match copied {
            Copied::Scan(scan) => {
                let positions = self.intel.read(cx).positions.clone();
                match system_of(character, &positions) {
                    Some(system) => self.scanned(scan, system, cx),
                    None => {
                        self.asking = Some(scan);
                        tell(
                            "Which system is this scan of?",
                            "Say it in Dopamisk's settings, under Mining.",
                        );
                        cx.notify();
                    }
                }
            }
            Copied::Hub { system, reports } => {
                // Nothing to mine, now or before.
                let before = self.book.count_in(&Source::Hub, system);
                if reports.is_empty() && before == 0 {
                    return;
                }
                let what = match reports.len() {
                    1 => "1 mining upgrade".to_string(),
                    n => format!("{n} mining upgrades"),
                };
                let what = format!("{what} in {}", name_of(system));
                let undo = self.book.replace_in(&Source::Hub, &[system], reports);
                self.took(Source::Hub, what, undo, cx);
            }
            Copied::Unclear => tell(
                "Not all of this table could be read",
                "So none of it is on the map. Set its page up in Dopamisk's settings, under \
                 Mining: New Website.",
            ),
            Copied::Table(reports) => {
                let (sites, systems) = count(&reports);
                let what = match systems {
                    1 => format!("{} in {}", in_words(sites), name_of(reports[0].system)),
                    n => format!("{} in {n} systems", in_words(sites)),
                };
                let mut systems: Vec<u32> = reports.iter().map(|r| r.system).collect();
                systems.sort_unstable();
                systems.dedup();
                let undo = self.book.replace_in(&Source::Copied, &systems, reports);
                self.took(Source::Copied, what, undo, cx);
            }
        }
    }

    /// `scan` is of `system`, an index in the universe.
    pub fn scanned(&mut self, scan: Scan, system: usize, cx: &mut Context<Self>) {
        let id = universe().systems[system].id;
        let reports = scan.reports(id);
        let what = format!("{} in {}", in_words(reports.len()), name_of(id));
        let undo = if scan.single {
            self.book.add(&Source::Scan, reports)
        } else {
            self.book.replace_in(&Source::Scan, &[id], reports)
        };
        self.asking = None;
        self.took(Source::Scan, what, undo, cx);
    }

    /// The scan waiting for a system isn't wanted.
    pub fn drop_scan(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        cx.notify();
    }

    fn took(&mut self, source: Source, what: String, undo: Undo, cx: &mut Context<Self>) {
        tell(
            &what,
            "On the map, as copied. Undo it in the settings, under Mining.",
        );
        self.taken = Some(Taken {
            source,
            what,
            at: now(),
            undo,
        });
        self.changed(cx);
    }

    /// Take back what was copied last.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(taken) = self.taken.take() {
            self.book.take_back(taken.undo);
            self.changed(cx);
        }
    }

    pub fn forget(&mut self, source: &Source, cx: &mut Context<Self>) {
        self.taken.take_if(|t| t.source == *source);
        self.book.forget(source);
        self.changed(cx);
    }

    /// When `source` last told something.
    pub fn heard(&self, source: &Source) -> Option<i64> {
        self.book.heard(source)
    }

    /// How many sites `source` told of, and in how many systems.
    pub fn count(&self, source: &Source) -> (usize, usize) {
        self.book.count(source)
    }
}

fn tell(title: &str, body: &str) {
    notify::send(title, body, Urgency::Normal);
}

pub fn in_words(sites: usize) -> String {
    match sites {
        1 => "1 site".into(),
        n => format!("{n} sites"),
    }
}

fn name_of(system: u32) -> &'static str {
    let systems = &universe().systems;
    let at = systems.binary_search_by_key(&system, |s| s.id);
    at.map_or("", |i| systems[i].name.as_str())
}

/// Where the character who copied is. If nobody knows who it was, it's
/// where they all are, if that's one place.
fn system_of(character: Option<&str>, positions: &[(String, usize)]) -> Option<usize> {
    if let Some(character) = character {
        let there = positions.iter().find(|(name, _)| name == character);
        return there.map(|&(_, system)| system);
    }
    let (_, first) = positions.first()?;
    positions.iter().all(|(_, s)| s == first).then_some(*first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_scan_is_from() {
        let at = |list: &[(&str, usize)]| -> Vec<(String, usize)> {
            list.iter().map(|&(n, s)| (n.to_string(), s)).collect()
        };
        let apart = at(&[("Ana Prime", 4), ("Bob Prime", 5)]);
        assert_eq!(system_of(Some("Bob Prime"), &apart), Some(5));
        assert_eq!(system_of(Some("Cleo Prime"), &apart), None);
        assert_eq!(system_of(None, &apart), None);
        let together = at(&[("Ana Prime", 4), ("Bob Prime", 4)]);
        assert_eq!(system_of(None, &together), Some(4));
        assert_eq!(system_of(None, &[]), None);
    }

    #[test]
    fn systems_are_found_by_id() {
        let systems = &universe().systems;
        assert!(systems.is_sorted_by_key(|s| s.id));
        assert_eq!(name_of(30000142), "Jita");
        assert_eq!(name_of(1), "");
    }
}
