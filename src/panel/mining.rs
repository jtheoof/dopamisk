//! Sites to mine, for the screens: what `crate::mining` knows, kept on the
//! UI thread for as long as the app runs, and in a file between two runs.
//! Screens observe the entity; it also tells them when a site is back.

pub mod sources;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, EventEmitter};

use self::sources::Sources;
use super::crew::Took;
use super::intel::Intel;
use super::store::Store;
use crate::eve_data::contents::{Full, Known};
use crate::eve_data::{contents, universe};
use crate::intel::positions::now;
use crate::mining::book::{count, security_of, Book, Site, Source, Undo};
use crate::mining::copied::{Copied, Scan};
use crate::mining::full::all_of;
use crate::mining::learned::{Before, Learned, News, There};
use crate::mining::log::Mined;
use crate::mining::price::Terms;
use crate::mining::sessions::{self, Fresh, Sessions};
use crate::mining::survey::Survey;
use crate::mining::tally;
use crate::notify::{self, Urgency};

/// How often it's looked whether a site is back. A timer that ends then
/// would be late after the computer slept.
const TICK: Duration = Duration::from_secs(10);
/// How often the file is read again by a map that runs by itself, next to a
/// Dopamisk that writes it.
const READ_AGAIN: i64 = 60;
/// How often what's mined goes to its file, for after the logs lost it.
const KEEP: i64 = 60;

/// What to put on the clipboard, and how.
pub const COPIES: &str = "What to copy, in EVE or on a page:\n\
                          • Survey scan: expand all ores in the results, click one, Ctrl+A, \
                          Ctrl+C\n\
                          • Mining hold: click in it in the Inventory, Ctrl+A, Ctrl+C\n\
                          • Probe Scanner: click one of its results, Ctrl+A, Ctrl+C\n\
                          • Sovereignty hub: the upgrades in its window, Ctrl+A, Ctrl+C\n\
                          • Page with mining sites: select its table, Ctrl+C";

/// What was copied or removed last, to take it back.
pub struct Taken {
    /// "5 sites in Jita copied."
    pub says: String,
    at: i64,
    undo: Undo,
}

/// The player said what a kind of site holds, or that their scans don't.
pub struct Taught {
    /// The tab they did it in.
    pub tab: u64,
    pub says: String,
    at: i64,
    before: Before,
    /// What its session was called after, if they said what site it is.
    kind: Option<Option<String>>,
}

/// How long it can be.
const UNDO: i64 = 10 * 60;

/// The tab of all the sites: no session has this ID either.
pub const SITES: u64 = u64::MAX - 1;

/// The tab of a site from the map: no session has this ID.
pub const FULL: u64 = u64::MAX;

/// A site none of the player's characters scanned yet.
#[derive(Debug, Clone, PartialEq)]
pub struct FullSite {
    pub site: Site,
    /// Its system, by its EVE ID.
    pub place: u32,
    pub holds: Arc<Full>,
}

pub struct Mining {
    intel: Entity<Intel>,
    /// What my characters mined, and what's left.
    pub sessions: Sessions,
    /// The session picked in the Mining window. None is the newest, also when
    /// another begins.
    picked: Option<u64>,
    /// A site opened from the map, as it is when it's full: a tab, but no
    /// session.
    full: Option<FullSite>,
    /// The Mining window is open: it needs the game logs.
    pub watched: bool,
    /// The sessions as they're in their file, and since when.
    kept: sessions::Stamp,
    kept_at: i64,
    /// Their file is there, but can't be read or set aside.
    locked: bool,
    /// Where my characters were when it last looked.
    seen: Rc<Vec<(String, usize)>>,
    path: PathBuf,
    book: Book,
    /// By the system's index in the universe.
    pub sites: Rc<HashMap<usize, Vec<Site>>>,
    /// When `sites` changes by itself.
    next: Option<i64>,
    pub taken: Option<Taken>,
    /// A scan nobody knows the system of: the user has to say.
    pub asking: Option<Scan>,
    /// What full sites hold, from the player's scans. None if its file can't
    /// be read: then it stays as it is.
    learned: Option<Learned>,
    pub taught: Option<Taught>,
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

impl EventEmitter<Took> for Mining {}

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
                sessions: Sessions::default(),
                picked: None,
                full: None,
                watched: false,
                kept: Default::default(),
                kept_at: 0,
                locked: false,
                seen: Rc::default(),
                path,
                book: Book::default(),
                sites: Rc::default(),
                next: None,
                taken: None,
                asking: None,
                learned: None,
                taught: None,
                follows,
                sources: Sources::start(store, follows, cx),
                loaded: false,
                read: now(),
                saving: false,
                unsaved: false,
            };
            mining.load(cx);
            if !follows {
                // Small, and it has to be there before the logs are.
                match Sessions::load(&mining.sessions_path()) {
                    Ok(Some(kept)) => {
                        mining.kept = kept.stamp();
                        mining.sessions = kept;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("Mining: the sessions can't be read, nor written now: {e}");
                        mining.locked = true;
                    }
                }
                mining.settings_changed(store, cx);
                cx.observe(store, |m, store, cx| {
                    if m.settings_changed(&store, cx) {
                        cx.notify();
                    }
                })
                .detach();
                cx.observe(intel, |m, _, cx| m.look_where(false, cx))
                    .detach();
            }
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

    /// What sessions have from the settings. Whether they're called
    /// something else now.
    fn settings_changed(&mut self, store: &Entity<Store>, cx: &App) -> bool {
        let settings = &store.read(cx).config().mining;
        self.sessions.usual = settings.terms();
        let renamed = self.sessions.form != settings.names;
        if renamed {
            self.sessions.form.clone_from(&settings.names);
        }
        renamed
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (path, learned) = (self.path.clone(), self.learned_path());
        let book = cx.background_spawn(async move {
            // They take a moment the first time.
            crate::eve_data::sites();
            let learned = Learned::load(&learned).map_err(|e| {
                eprintln!("Mining: what your scans taught can't be read, nor written now: {e}");
            });
            (Book::load(&path), learned.ok())
        });
        cx.spawn(async move |this, cx| {
            let (book, learned) = book.await;
            let _ = this.update(cx, |m, cx| {
                m.learned = learned;
                // Something may have come while it was read.
                if m.follows || m.book == Book::default() {
                    m.book = book;
                }
                m.refresh(cx);
                m.learn(cx);
                m.loaded = true;
                m.sync_sources(cx);
            });
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.tick_sources(cx);
        let now = now();
        if !self.sessions.is_over(now) && now - self.kept_at >= KEEP {
            self.write_sessions();
        }
        if self.follows && now - self.read >= READ_AGAIN {
            self.read = now;
            self.load(cx);
        }
        if self.taught.take_if(|t| now - t.at >= UNDO).is_some() {
            cx.notify();
        }
        if self.taken.take_if(|t| now - t.at >= UNDO).is_some() {
            cx.notify();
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
        let mut sites = self.book.sites(now);
        if let Some(learned) = &self.learned {
            for (system, sites) in &mut sites {
                let security = security_of(*system);
                for site in sites {
                    site.holds = learned.full(&site.name, security, site.holds.take());
                }
            }
        }
        let sites = sites.into_iter();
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
        if !matches!(copied, Copied::Hold(_) | Copied::Unclear) {
            cx.emit(Took);
        }
        match copied {
            Copied::Scan(scan) => {
                let positions = self.intel.read(cx).positions.clone();
                match system_of(character, &positions) {
                    Some(system) => self.scanned(scan, system, cx),
                    None => {
                        self.asking = Some(scan);
                        tell(
                            "Which system is this scan from?",
                            "Answer in the Mining window.",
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
                self.took(what, undo, cx);
            }
            Copied::Survey(survey) => self.surveyed(survey, character, cx),
            // The reminder counts those.
            Copied::Hold(_) => {}
            Copied::Unclear => tell(
                "Not all of this table could be read",
                "Nothing was added to the map. Set up the page in Dopamisk's settings, under \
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
                self.took(what, undo, cx);
            }
        }
    }

    pub fn watch(&mut self, watched: bool, cx: &mut Context<Self>) {
        self.watched = watched;
        if watched {
            self.picked = first(self.picked, self.sessions.is_over(now()));
        }
        cx.notify();
    }

    /// Open an empty session, unless the newest is one, and show it.
    pub fn new_session(&mut self, cx: &mut Context<Self>) {
        self.sessions.begin(now());
        self.picked = None;
        self.keep_sessions(cx);
        cx.notify();
    }

    /// Show the one that goes on, or an empty one if there's none: something
    /// was said of a hold, and that's where the holds are.
    pub fn show_holds(&mut self, cx: &mut Context<Self>) {
        match self.sessions.current() {
            Some(_) => self.picked = None,
            None => self.new_session(cx),
        }
        cx.notify();
    }

    pub fn pick(&mut self, id: u64, cx: &mut Context<Self>) {
        let newest = self.sessions.tabs(now()).last().map(|tab| tab.id);
        self.picked = Some(id).filter(|id| Some(*id) != newest);
        cx.notify();
    }

    /// Of the systems with something the player copied, by their EVE IDs.
    pub fn copied_in(&self) -> HashSet<u32> {
        self.book.copied_in()
    }

    /// Take `site` out of what was copied: from this source, or from all.
    pub fn remove_site(
        &mut self,
        site: &Site,
        place: u32,
        source: Option<&Source>,
        cx: &mut Context<Self>,
    ) {
        let words = site.words.iter();
        let words = words.filter(|w| source.is_none_or(|source| w.source == *source));
        let undo = self.book.remove(place, &words.cloned().collect::<Vec<_>>());
        self.removed(format!("{} removed.", site.name), undo, cx);
    }

    /// Take all that was copied in a system out.
    pub fn remove_in(&mut self, place: u32, cx: &mut Context<Self>) {
        let undo = self.book.remove_in(place);
        self.removed(
            format!("Data copied in {} removed.", name_of(place)),
            undo,
            cx,
        );
    }

    fn removed(&mut self, says: String, undo: Undo, cx: &mut Context<Self>) {
        self.taken = Some(Taken {
            says,
            at: now(),
            undo,
        });
        self.changed(cx);
    }

    /// The sessions, oldest first, and then the site from the map.
    pub fn tabs(&self, now: i64) -> Vec<sessions::Tab> {
        let mut tabs = self.sessions.tabs(now);
        tabs.extend(self.full.as_ref().map(|full| {
            let title = self.sessions.title_of(full.place, &full.holds.name);
            sessions::Tab {
                id: FULL,
                usual: title.text.clone(),
                title,
                is_named: false,
                site: None,
                place: Some(full.place),
                began: None,
            }
        }));
        tabs
    }

    /// The site from the map, if it's what's shown.
    pub fn shown_full(&self) -> Option<&FullSite> {
        self.full.as_ref().filter(|_| self.shown() == FULL)
    }

    /// The session of a site of the map, by its system's EVE ID.
    pub fn session_of(&self, site: &Site, place: u32) -> Option<u64> {
        let name = site.holds.as_ref().map_or(&site.name, |full| &full.name);
        self.sessions.of_site(place, name, now())
    }

    /// Show a site of the map: its session, or else what a full one holds.
    pub fn open_site(&mut self, site: Site, place: u32, cx: &mut Context<Self>) {
        if let Some(id) = self.session_of(&site, place) {
            return self.pick(id, cx);
        }
        if let Some(holds) = site.holds.clone() {
            self.full = Some(FullSite { site, place, holds });
            self.pick(FULL, cx);
        }
    }

    /// There's a session where the site from the map is.
    fn drop_full(&mut self, place: Option<u32>) {
        let there = |full: &mut FullSite| place.is_none_or(|place| place == full.place);
        if self.full.take_if(there).is_some() && self.picked == Some(FULL) {
            self.picked = None;
        }
    }

    /// The tab shown.
    pub fn shown(&self) -> u64 {
        if self.picked == Some(SITES) {
            return SITES;
        }
        let tabs = self.tabs(now());
        let picked = tabs.iter().find(|tab| Some(tab.id) == self.picked);
        // Unless it's picked, the site from the map isn't it.
        let newest = tabs.iter().rfind(|tab| tab.id != FULL);
        picked.or(newest).map_or(SITES, |tab| tab.id)
    }

    /// See [`Sessions::rename`].
    pub fn rename_session(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        self.sessions.rename(id, name);
        self.write_sessions();
        cx.notify();
    }

    /// What was said of a session was read, or: it's the same site.
    pub fn told_heard(&mut self, id: u64, cx: &mut Context<Self>) {
        self.sessions.heard(id);
        self.write_sessions();
        cx.notify();
    }

    /// What came since it was asked is of another site: show that.
    pub fn split_session(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(new) = self.sessions.split(id, now()) {
            self.keep_sessions(cx);
            self.pick(new, cx);
        }
    }

    /// Take that back.
    pub fn join_session(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(whole) = self.sessions.join(id) {
            self.keep_sessions(cx);
            self.pick(whole, cx);
        }
    }

    /// What a session's ore is sold at.
    pub fn set_terms(&mut self, id: u64, terms: Terms, cx: &mut Context<Self>) {
        self.sessions.set_terms(id, terms);
        self.write_sessions();
        cx.notify();
    }

    /// Remove these for good. What's in the holds stays known.
    pub fn close_sessions(&mut self, ids: &[u64], cx: &mut Context<Self>) {
        let tabs = self.tabs(now());
        // The one left of it is shown next, as in the Intel Scanner.
        if let Some(shown) = Some(self.shown()).filter(|id| ids.contains(id)) {
            let at = tabs.iter().position(|tab| tab.id == shown).unwrap_or(0);
            let stays = |tab: &&sessions::Tab| !ids.contains(&tab.id);
            let next = tabs[..at].iter().rev().chain(&tabs[at..]).find(stays);
            self.picked = next.map(|tab| tab.id);
        }
        for id in ids {
            match *id {
                FULL => self.full = None,
                id => self.sessions.close(id, now()),
            }
        }
        if let Some(id) = self.picked {
            self.pick(id, cx);
        }
        self.keep_sessions(cx);
        cx.notify();
    }

    fn sessions_path(&self) -> PathBuf {
        self.path.with_file_name("mining-sessions.json")
    }

    /// Write the sessions to their file, if it's more than a bit of ore.
    fn keep_sessions(&mut self, cx: &mut Context<Self>) {
        let stamp = self.sessions.stamp();
        if stamp != self.kept {
            self.kept = stamp;
            self.write_sessions();
            cx.notify();
        }
    }

    /// Another Dopamisk takes over: write the sessions, to the last bit of
    /// ore, and leave the port of the pages to it.
    pub fn let_go(&mut self) {
        self.write_sessions();
        self.sources.stop_listening();
    }

    /// Whether the sites are being written, or a source's keys.
    pub fn is_saving(&self) -> bool {
        self.saving || self.sources.keeper.is_changing()
    }

    fn write_sessions(&mut self) {
        if self.follows || self.locked {
            return;
        }
        self.kept_at = now();
        // Small, and rare: done at once, so that a later one stays later.
        if let Err(e) = Sessions::save(&self.sessions_path(), &self.sessions.text()) {
            eprintln!("Mining: the sessions can't be kept: {e}");
        }
    }

    /// Something was mined just now.
    pub fn mined(&mut self, mined: &Mined, cx: &mut Context<Self>) {
        let before = self.sessions.current();
        self.sessions.add(mined);
        if self.sessions.current() != before {
            if let Some(place) = self.sessions.place() {
                self.drop_full(Some(place));
            }
        }
        self.keep_sessions(cx);
    }

    /// What was mined before Dopamisk started, by time.
    pub fn mined_earlier(&mut self, lines: &[Mined], cx: &mut Context<Self>) {
        self.sessions.earlier(lines, now());
        self.look_where(true, cx);
    }

    fn surveyed(&mut self, survey: Survey, character: Option<&str>, cx: &mut Context<Self>) {
        let positions = self.intel.read(cx).positions.clone();
        let system = system_of(character, &positions).map(|i| universe().systems[i].id);
        let by = character.map(str::to_string);
        self.sessions.scanned(tally::Scan::new(survey, by, system));
        self.drop_full(system);
        self.picked = None;
        self.learn(cx);
        self.keep_sessions(cx);
        cx.notify();
    }

    fn learned_path(&self) -> PathBuf {
        self.path.with_file_name("mining-learned.json")
    }

    /// Keep what the last survey scan says of a full site, if it's sure which
    /// site that was.
    fn learn(&mut self, cx: &mut Context<Self>) {
        let Some((scan, site)) = self.sessions.scanned_site().filter(|_| !self.follows) else {
            return;
        };
        let (Some(system), Some(learned)) = (scan.system, &mut self.learned) else {
            return;
        };
        let there = there(&site.name, &site.id, system);
        if learned.learn(&there, &scan.survey) {
            self.keep_learned(cx);
        }
    }

    fn keep_learned(&mut self, cx: &mut Context<Self>) {
        let Some(learned) = &self.learned else {
            return;
        };
        // Small, and it's rare.
        if let Err(e) = learned.save(&self.learned_path()) {
            eprintln!("Mining: what your scans taught can't be saved: {e}");
        }
        // The one that's open, too.
        if let Some(full) = &mut self.full {
            let security = security_of(full.place);
            let name = full.holds.name.clone();
            let table = contents().at(&name, security).cloned();
            let holds = learned.full(&name, security, table);
            full.holds = holds.unwrap_or_else(|| {
                Arc::new(Full {
                    ores: Vec::new(),
                    known: Known::Table,
                    ..Full::clone(&full.holds)
                })
            });
        }
        self.refresh(cx);
    }

    /// What the site of a session holds when it's full, if that's known.
    pub fn full_of(&self, id: u64) -> Option<Arc<Full>> {
        let (site, system) = self.sessions.site_of(id)?;
        let there = there(site, "", system);
        let table = contents().at(there.site, there.security).cloned();
        match &self.learned {
            Some(learned) => learned.full(there.site, there.security, table),
            None => table,
        }
    }

    /// The scan of a session that can be kept as what a full site holds, and
    /// what it would tell. None if it can't be, or if it's known already.
    pub fn teaches(&self, id: u64) -> Option<(Fresh, News)> {
        let learned = self.learned.as_ref().filter(|_| !self.follows)?;
        let fresh = self.sessions.fresh(id)?;
        let news = match &fresh.site {
            Some(site) => {
                let there = there(site, &fresh.id, fresh.scan.system?);
                let table = contents().at(there.site, there.security).cloned();
                learned.news(&there, &fresh.scan.survey, table)
            }
            None => News::More,
        };
        (news != News::None).then_some((fresh, news))
    }

    /// A session's scan is of a full site, says the player, and of that
    /// `kind` if nobody else told.
    pub fn use_as_full(&mut self, id: u64, kind: Option<String>, cx: &mut Context<Self>) {
        let Some((fresh, _)) = self.teaches(id) else {
            return;
        };
        let (Some(site), Some(system)) = (fresh.site.as_ref().or(kind.as_ref()), fresh.scan.system)
        else {
            return;
        };
        let there = there(site, &fresh.id, system);
        let Some(learned) = &mut self.learned else {
            return;
        };
        let before = learned.confirm(&there, &fresh.scan.survey);
        let says = format!("Amounts kept for {}.", all_of(there.site));
        let named = fresh
            .site
            .is_none()
            .then(|| self.sessions.set_kind(id, kind));
        self.taught = Some(Taught {
            tab: id,
            says,
            at: now(),
            before,
            kind: named,
        });
        self.write_sessions();
        self.keep_learned(cx);
    }

    /// What was scanned of the site that's open from the map doesn't count.
    pub fn forget_scanned(&mut self, cx: &mut Context<Self>) {
        let (Some(full), Some(learned)) = (&self.full, &mut self.learned) else {
            return;
        };
        let (name, security) = (&full.holds.name, security_of(full.place));
        let Some(before) = learned.forget(name, security) else {
            return;
        };
        self.taught = Some(Taught {
            tab: FULL,
            says: format!("Scanned amounts forgotten for {}.", all_of(name)),
            at: now(),
            before,
            kind: None,
        });
        self.keep_learned(cx);
    }

    /// Take back what was said last.
    pub fn undo_taught(&mut self, _: u64, cx: &mut Context<Self>) {
        let (Some(taught), Some(learned)) = (self.taught.take(), &mut self.learned) else {
            return;
        };
        learned.take_back(taught.before);
        if let Some(kind) = taught.kind {
            self.sessions.set_kind(taught.tab, kind);
            self.write_sessions();
        }
        self.keep_learned(cx);
    }

    /// It stays as it is.
    pub fn taught_heard(&mut self, _: u64, cx: &mut Context<Self>) {
        self.taught = None;
        cx.notify();
    }

    /// Its scan isn't to be kept.
    pub fn decline(&mut self, id: u64, cx: &mut Context<Self>) {
        self.sessions.decline(id);
        self.write_sessions();
        cx.notify();
    }

    /// Tell the tally where my characters are, if that changed or `anew`.
    fn look_where(&mut self, anew: bool, cx: &mut Context<Self>) {
        let positions = self.intel.read(cx).positions.clone();
        if positions == self.seen && !anew {
            return;
        }
        let systems = &universe().systems;
        let ids = positions.iter().map(|(n, i)| (n.clone(), systems[*i].id));
        self.sessions.at(&ids.collect::<Vec<_>>(), now());
        self.seen = positions;
        self.keep_sessions(cx);
    }

    /// `scan` is of `system`, an index in the universe.
    pub fn scanned(&mut self, scan: Scan, system: usize, cx: &mut Context<Self>) {
        let id = universe().systems[system].id;
        if let Some(site) = scan.near.clone() {
            self.sessions.probed(site, id, scan.heard);
            self.learn(cx);
            self.keep_sessions(cx);
        }
        let reports = scan.reports(id);
        let what = format!("{} in {}", in_words(reports.len()), name_of(id));
        let undo = if scan.single {
            self.book.add(&Source::Scan, reports)
        } else {
            self.book.replace_in(&Source::Scan, &[id], reports)
        };
        if scan.whole {
            self.book.is_whole(&Source::Scan, id, scan.heard);
        }
        self.asking = None;
        self.took(what, undo, cx);
    }

    /// The scan waiting for a system isn't wanted.
    pub fn drop_scan(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        cx.notify();
    }

    fn took(&mut self, what: String, undo: Undo, cx: &mut Context<Self>) {
        tell(
            &what,
            "It's on the map now. You can undo this in the Mining window, under Sites.",
        );
        self.taken = Some(Taken {
            says: format!("{what} copied."),
            at: now(),
            undo,
        });
        self.changed(cx);
    }

    /// Take back what was copied or removed last.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(taken) = self.taken.take() {
            self.book.take_back(taken.undo);
            self.changed(cx);
        }
    }

    /// It stays as it is.
    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.taken = None;
        cx.notify();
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

/// The tab that's shown first as the window opens: `picked`, by the map or
/// before, or else the session, and once it's over the sites.
fn first(picked: Option<u64>, is_over: bool) -> Option<u64> {
    match picked {
        None | Some(SITES) => is_over.then_some(SITES),
        picked => picked,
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

/// Where a scan is of, as the game calls it.
fn there<'a>(site: &'a str, id: &'a str, system: u32) -> There<'a> {
    let security = security_of(system);
    There {
        site: contents().in_game(site, security).unwrap_or(site),
        id,
        system,
        security,
    }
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
    fn the_sites_are_first_without_a_session() {
        assert_eq!(first(None, false), None);
        assert_eq!(first(None, true), Some(SITES));
        assert_eq!(first(Some(SITES), false), None);
        assert_eq!(first(Some(FULL), true), Some(FULL));
        assert_eq!(first(Some(7), false), Some(7));
    }

    #[test]
    fn systems_are_found_by_id() {
        let systems = &universe().systems;
        assert!(systems.is_sorted_by_key(|s| s.id));
        assert_eq!(name_of(30000142), "Jita");
        assert_eq!(name_of(1), "");
    }
}
