//! What the pages of Settings' EVE tab share: the accounts and
//! characters with settings on this computer, which one is picked, and
//! writing to their files, off the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, Task};

use super::sync::Sync;
use super::Shared;
use crate::eve_login::Login;
use crate::eve_match::running_client_pids;
use crate::eve_settings::accounts::Accounts;
use crate::eve_settings::layout::{Layout, DEFAULT_PROFILE};
use crate::eve_settings::sync::{self, undo_if, Applied, Scan, Staged, Undone};
use crate::panel::pilots::Viewer;
use crate::pilots::{ask::Asker, births::Births};
use crate::sync_model::undo_asks;

/// How often running EVE clients are counted while the window is open.
const POLL: Duration = Duration::from_secs(1);
/// A job over sooner shows nothing: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// Whose settings: EVE keeps some by account (`core_user`), some by
/// character (`core_char`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Account,
    #[allow(dead_code)] // Until a page is about characters.
    Character,
}

/// An account or a character, and its settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub id: u64,
    pub name: String,
    /// An account's characters, or a character's account.
    pub note: String,
    /// An account's characters.
    names: Vec<String>,
    /// The account it's in, or is. None for a character whose account isn't
    /// known.
    pub account: Option<u64>,
    /// The character whose portrait it has.
    pub face: Option<u64>,
    /// In the profile it plays with, and there.
    pub file: PathBuf,
}

impl Owner {
    /// Whether a character's name is known, by which accounts have it.
    pub fn is_named(&self) -> bool {
        self.name != self.id.to_string()
    }

    #[cfg(test)]
    pub fn made_up(id: u64, name: &str, file: &str) -> Owner {
        Owner {
            id,
            name: name.into(),
            note: String::new(),
            names: Vec::new(),
            account: None,
            face: Some(id),
            file: file.into(),
        }
    }

    /// Whether EVE has settings of it on this computer.
    pub fn has_settings(&self) -> bool {
        !self.file.as_os_str().is_empty()
    }
}

/// Changes of a page that aren't saved, to an account or a character.
pub struct Save {
    /// What the backup is called by, as in [`Files::write`].
    pub reason: &'static str,
    /// Stages them. It runs when those before it are written, so it has to
    /// read the file then.
    pub make: Make,
}

/// Stages something to write.
pub type Make = Box<dyn FnOnce() -> Result<Staged, String> + Send>;

/// What was found on the disk.
#[derive(Default)]
struct Loaded {
    /// The folder of the profiles, which backups are of.
    root: PathBuf,
    accounts: Vec<Owner>,
    characters: Vec<Owner>,
    /// What Sync's plans are made from.
    scan: Option<Scan>,
    known: Accounts,
}

pub struct Files {
    /// The page that's seen, by its title.
    page: Option<&'static str>,
    /// How many reads are under way.
    loads: usize,
    /// How often Dopamisk wrote: what's another without that is the game's.
    pub writes: usize,
    shared: Shared,
    /// What the Sync page shows. It outlives the window: the tray's Stop EVE
    /// Clients may sync too. A list of everyone has none.
    sync: Option<Entity<Sync>>,
    /// Also the characters without settings here, that the cycle order or a
    /// login has.
    everyone: bool,
    loaded: Option<Loaded>,
    /// Why nothing could be read.
    pub problem: Option<String>,
    account: Option<u64>,
    character: Option<u64>,
    /// Another number each time the files were looked at: they may have
    /// changed.
    pub revision: u64,
    /// EVE clients running.
    pub clients: usize,
    /// The Sync page writes.
    syncing: bool,
    /// What's being written.
    pub writing: Option<&'static str>,
    /// Reading or writing takes long enough to show it.
    busy_shown: bool,
    /// How many times something was read or written.
    jobs: usize,
    /// What the last write did, or why it didn't.
    pub result: Option<Result<String, String>>,
    applied: Option<Applied>,
    /// Undo was pressed, but would also take back what the game saved in
    /// these since.
    asks: Option<Vec<PathBuf>>,
    visible: bool,
    /// Whether to save is being asked, on any tab.
    asked: bool,
    polling: bool,
    /// Asking when the characters were created.
    asking: bool,
    /// When they were, as far as the order goes by it.
    births: HashMap<u64, i64>,
    /// The pointer is over a list of them: it stays in its order.
    pointed: bool,
    /// The character being dragged to another account.
    dragged: Option<u64>,
}

impl Files {
    pub fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let sync = cx.new(|cx| Sync::new(shared, cx));
        // What it wrote is newer than what's known here, and an Undo from
        // before would take it back too.
        let mut changes = 0;
        cx.observe(&sync, move |f, state, cx| {
            let sync = state.read(cx);
            f.syncing = sync.busy().is_some();
            let (now, done) = (sync.changes(), sync.has_later_done());
            if now != changes {
                changes = now;
                f.writes += 1;
                (f.applied, f.result, f.asks) = (None, None, None);
                if f.visible {
                    f.load(cx);
                }
            }
            if done {
                if let Some((result, applied)) = state.update(cx, |s, _| s.take_later_done()) {
                    (f.applied, f.result, f.asks) = (applied, Some(result), None);
                    cx.notify();
                }
            }
        })
        .detach();
        Files::with(shared, Some(sync))
    }

    fn with(shared: &Shared, sync: Option<Entity<Sync>>) -> Self {
        Files {
            page: None,
            loads: 0,
            writes: 0,
            shared: shared.clone(),
            sync,
            syncing: false,
            everyone: false,
            loaded: None,
            problem: None,
            account: None,
            character: None,
            revision: 0,
            clients: 0,
            writing: None,
            busy_shown: false,
            jobs: 0,
            result: None,
            applied: None,
            asks: None,
            visible: false,
            asked: false,
            polling: false,
            asking: false,
            births: HashMap::new(),
            pointed: false,
            dragged: None,
        }
    }

    /// With every character Dopamisk knows, whether it has settings here or
    /// not: only to look at.
    pub fn of_everyone(shared: &Shared) -> Self {
        Files {
            everyone: true,
            ..Files::with(shared, None)
        }
    }

    /// What the Sync page shows: for the pages, whose files aren't
    /// [of everyone](Files::of_everyone).
    pub fn sync(&self) -> &Entity<Sync> {
        self.sync.as_ref().expect("the EVE tab's files have it")
    }

    /// The folder of the launcher's settings profiles.
    pub fn root(&self) -> Option<&PathBuf> {
        self.loaded.as_ref().map(|l| &l.root)
    }

    /// What Sync's plans are made from.
    pub fn scan(&self) -> Option<(&Scan, &Accounts)> {
        let loaded = self.loaded.as_ref()?;
        Some((loaded.scan.as_ref()?, &loaded.known))
    }

    pub fn loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// All of them, the accounts by their oldest character, and the characters
    /// by account and then the oldest first.
    pub fn owners(&self, who: Who) -> &[Owner] {
        match (&self.loaded, who) {
            (None, _) => &[],
            (Some(l), Who::Account) => &l.accounts,
            (Some(l), Who::Character) => &l.characters,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Owner> {
        let characters = self.owners(Who::Character).iter();
        self.owners(Who::Account).iter().chain(characters)
    }

    /// The one picked beside the page: the first until another is.
    pub fn picked(&self, who: Who) -> Option<&Owner> {
        let id = match who {
            Who::Account => self.account,
            Who::Character => self.character,
        };
        let all = self.owners(who);
        all.iter().find(|o| Some(o.id) == id).or(all.first())
    }

    pub fn pick(&mut self, who: Who, id: u64, cx: &mut Context<Self>) {
        match who {
            Who::Account => self.account = Some(id),
            Who::Character => self.character = Some(id),
        }
        cx.notify();
    }

    /// Whether something may be written now.
    pub fn can_write(&self) -> bool {
        self.loaded() && self.clients == 0 && self.writing.is_none() && !self.syncing
    }

    pub fn can_undo(&self) -> bool {
        self.applied.is_some()
    }

    /// Another page is seen, or none.
    pub fn see(&mut self, page: Option<&'static str>, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            cx.notify();
        }
    }

    pub fn sees(&self, page: &str) -> bool {
        self.page == Some(page)
    }

    /// Whether what's in the files is known, and Dopamisk isn't writing them.
    pub fn settled(&self) -> bool {
        self.loaded() && self.loads == 0 && self.writing.is_none() && !self.syncing
    }

    pub fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.pointed = false;
        if visible {
            self.births = Births::shared().known();
            // EVE saves while it runs: they may have changed since.
            self.load(cx);
            self.ask_births(cx);
            if !self.everyone {
                self.poll(cx);
            }
        } else {
            let pilots = self.shared.pilots.clone();
            pilots.update(cx, |p, _| p.close(Viewer::EveSettings));
        }
    }

    /// Whether to save is asked now, or no longer: it can't be done while a
    /// client runs.
    pub fn asked(&mut self, asked: bool, cx: &mut Context<Self>) {
        self.asked = asked;
        if asked {
            self.poll(cx);
        }
    }

    /// A character is dragged now, or no longer.
    pub fn drag(&mut self, character: Option<u64>, cx: &mut Context<Self>) {
        self.dragged = character;
        cx.notify();
    }

    pub fn dragged(&self) -> Option<u64> {
        self.dragged
    }

    /// Say that a character is in `account`, or in none that's known: in the
    /// accounts that Sync has as well, not in EVE's files.
    pub fn move_to(&mut self, character: u64, account: Option<u64>, cx: &mut Context<Self>) {
        let of = |who, id| self.owners(who).iter().find(move |o| o.id == id);
        let Some(name) = of(Who::Character, character).filter(|o| o.is_named()) else {
            return;
        };
        let name = name.name.clone();
        // Of one that isn't listed yet: the profile its file is in.
        let profile = account.and_then(|id| {
            let dir = of(Who::Account, id)?.file.parent()?.file_name()?;
            Some(dir.to_str()?.strip_prefix("settings_")?.to_string())
        });
        let edited = self.shared.store.update(cx, |store, cx| {
            let edited = store.edit_accounts(|accounts| match account {
                Some(id) => {
                    if accounts.get(id).is_none() {
                        accounts.add(id);
                        accounts.set_profile(id, profile.as_deref().unwrap_or(DEFAULT_PROFILE));
                    }
                    accounts.assign(id, &name);
                }
                None => accounts.unassign(&name),
            });
            cx.notify();
            edited
        });
        match edited {
            Ok(_) => {
                self.load(cx);
                if let Some(sync) = &self.sync {
                    sync.update(cx, |s, cx| s.accounts_changed_elsewhere(cx));
                }
            }
            Err(e) => self.result = Some(Err(format!("Can't save the accounts: {e}"))),
        }
        cx.notify();
    }

    /// Look at the files again.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let dir = self.shared.config(cx).eve_settings_dir.clone();
        let accounts = self.shared.accounts(cx);
        let births = self.births.clone();
        let others = self.everyone.then(|| self.others(cx));
        if !self.loaded() {
            self.begin(cx);
        }
        self.loads += 1;
        let task = cx.background_spawn(async move {
            let scan = Layout::discover(dir.as_deref()).map(Scan::new);
            match others {
                None => Ok(found(&scan?, &accounts?, &births)),
                // They're there without EVE's settings as well.
                Some(others) => Ok(everyone(
                    scan.ok(),
                    &others,
                    &accounts.unwrap_or_default(),
                    &births,
                )),
            }
        });
        cx.spawn(async move |this, cx| {
            let loaded: Result<Loaded, String> = task.await;
            let _ = this.update(cx, |f, cx| {
                f.loads -= 1;
                f.revision += 1;
                match loaded {
                    Ok(loaded) => {
                        // The first stays picked when the order changes.
                        let first = |all: &[Owner]| all.first().map(|o| o.id);
                        f.account = f.account.or(first(&loaded.accounts));
                        f.character = f.character.or(first(&loaded.characters));
                        (f.loaded, f.problem) = (Some(loaded), None);
                    }
                    Err(e) => (f.loaded, f.problem) = (None, Some(e)),
                }
                f.order_menus(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn others(&self, cx: &gpui::App) -> Vec<Other> {
        let logins = self.shared.logins.read(cx).known.logins();
        others(logins, &self.shared.config(cx).characters)
    }

    /// Ask EVE when the characters were created, of those it wasn't asked
    /// about yet, and put them in order once all have answered.
    fn ask_births(&mut self, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        self.asking = true;
        let dir = self.shared.config(cx).eve_settings_dir.clone();
        let task = cx.background_spawn(async move {
            let Ok(layout) = Layout::discover(dir.as_deref()) else {
                return false;
            };
            let characters = Scan::new(layout).characters;
            let stopped = AtomicBool::new(false);
            Births::shared().learn(&characters, &Asker::new(&stopped))
        });
        cx.spawn(async move |this, cx| {
            let news = task.await;
            let _ = this.update(cx, |f, cx| {
                f.asking = false;
                if news && !f.pointed {
                    f.arrange(cx);
                }
            });
        })
        .detach();
    }

    /// The menus have the characters in the same order.
    fn order_menus(&self, cx: &mut Context<Self>) {
        (self.shared.waypoints).update(cx, |w, cx| w.look_at_order(cx));
    }

    /// Put them in order by what's known now.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.order_menus(cx);
        self.births = Births::shared().known();
        if let Some(loaded) = &mut self.loaded {
            loaded.arrange(&self.births);
        }
        cx.notify();
    }

    /// The pointer came over a list of them, or left it: no row moves under
    /// it.
    pub fn pointed(&mut self, over: bool, cx: &mut Context<Self>) {
        self.pointed = over;
        if !over && !self.asking && self.births != Births::shared().known() {
            self.arrange(cx);
        }
    }

    /// What's being read or written, if it takes long enough to show it.
    pub fn busy(&self) -> Option<&'static str> {
        let reading =
            (!self.loaded() && self.problem.is_none()).then_some("Reading EVE's settings…");
        self.writing.or(reading).filter(|_| self.busy_shown)
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.jobs += 1;
        self.busy_shown = false;
        let job = self.jobs;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |f, cx| {
                if f.jobs == job {
                    f.busy_shown = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Write what `make` stages (see `eve_settings::edit::stage`), after a
    /// backup of every profile. `reason` is what the backup is called by, as
    /// "drone groups", and `done` what's said once it's written.
    pub fn write(
        &mut self,
        reason: &str,
        done: impl Into<String>,
        make: impl FnOnce() -> Result<Staged, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.write_each(reason, done, vec![Box::new(make)], cx);
    }

    /// The same, one after the other, as each may read what the one before it
    /// wrote. There's one backup, and Undo takes all of it back.
    pub fn write_each(
        &mut self,
        reason: &str,
        done: impl Into<String>,
        makes: Vec<Make>,
        cx: &mut Context<Self>,
    ) {
        self.write_all(reason, done.into(), makes, false, cx);
    }

    /// Write what `make` stages, which puts files back to what they were: one
    /// that couldn't be saved after the clients is to be written all again.
    pub fn restore(
        &mut self,
        reason: &str,
        done: String,
        make: impl FnOnce() -> Result<Staged, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.write_all(reason, done, vec![Box::new(make)], true, cx);
    }

    fn write_all(
        &mut self,
        reason: &str,
        done: String,
        makes: Vec<Make>,
        puts_back: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(loaded) = self.loaded.as_ref().filter(|_| self.can_write()) else {
            return;
        };
        let (root, reason) = (loaded.root.clone(), reason.to_string());
        let store = self.shared.config(cx).sync.backups();
        self.run("Saving…", puts_back, cx, move || {
            let (applied, result) = sync::apply_all(makes, &root, &reason, &store);
            let said = match &applied {
                Some(_) => done,
                None => "Nothing to change.".into(),
            };
            let result = result.map(|()| said).map_err(|(_, e)| match &applied {
                // Of the one it went wrong with.
                Some(_) => {
                    let e = e.trim_end_matches(" Nothing changed.");
                    format!("Only a part was saved, then: {e}")
                }
                None => e,
            });
            (applied, result)
        })
        .detach();
    }

    /// Write what several pages have, one after the other, as they may be in
    /// the same file, after one backup. Whether all of it was.
    pub fn save_all(&mut self, saves: Vec<Save>, cx: &mut Context<Self>) -> Task<bool> {
        let Some(loaded) = self.loaded.as_ref().filter(|_| self.can_write()) else {
            return Task::ready(false);
        };
        let root = loaded.root.clone();
        let store = self.shared.config(cx).sync.backups();
        self.run("Saving…", false, cx, move || {
            // They're only counted now and then.
            if !running_client_pids().is_empty() {
                let e = "Nothing was saved: an EVE client is running.";
                return (None, Err(e.into()));
            }
            let all = saves.len();
            let mut reasons: Vec<&str> = saves.iter().map(|s| s.reason).collect();
            reasons.dedup();
            let makes = saves.into_iter().map(|s| s.make).collect();
            let (applied, result) = sync::apply_all(makes, &root, &reasons.join(", "), &store);
            let result = result.map(|()| "Saved.".into());
            let result = result.map_err(|(i, e)| format!("Saved {i} of {all}, then: {e}"));
            (applied, result)
        })
    }

    /// What Undo would take back besides, if that's asked.
    pub fn undo_asks(&self) -> Option<String> {
        let files = self.asks.as_ref()?;
        let loaded = self.loaded.as_ref()?;
        Some(undo_asks(files, loaded.scan.as_ref(), &loaded.known))
    }

    pub fn dont_undo(&mut self, cx: &mut Context<Self>) {
        self.asks = None;
        cx.notify();
    }

    /// Take back the last write. It's asked first if the game saved one of
    /// the files since.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(applied) = self.applied.clone().filter(|_| self.can_write()) else {
            return;
        };
        let store = self.shared.config(cx).sync.backups();
        let agreed = self.asks.take().unwrap_or_default();
        self.start("Undoing…", cx);
        let said = self.result.take();
        let task = cx.background_spawn(async move { undo_if(&applied, &store, &agreed) });
        cx.spawn(async move |this, cx| {
            let undone = task.await;
            let _ = this.update(cx, |f, cx| match undone {
                Ok(Undone::Asks(files)) => {
                    f.writing = None;
                    (f.asks, f.result) = (Some(files), said);
                    if let Some(sync) = &f.sync {
                        sync.update(cx, |s, _| s.hold(false));
                    }
                    f.load(cx);
                    cx.notify();
                }
                Ok(Undone::Done(undone)) => {
                    if let Some(sync) = &f.sync {
                        sync.update(cx, |s, cx| s.put_back(&undone, cx));
                    }
                    f.ran(None, Ok("Undone.".into()), cx);
                }
                Err(e) => f.ran(None, Err(e), cx),
            });
        })
        .detach();
    }

    fn run(
        &mut self,
        label: &'static str,
        puts_back: bool,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> (Option<Applied>, Result<String, String>) + Send + 'static,
    ) -> Task<bool> {
        self.start(label, cx);
        self.result = None;
        let task = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let (applied, result) = task.await;
            let went_well = result.is_ok();
            let _ = this.update(cx, |f, cx| {
                let back = applied.as_ref().filter(|_| puts_back);
                if let Some((sync, back)) = f.sync.as_ref().zip(back) {
                    sync.update(cx, |s, cx| s.put_back(back, cx));
                }
                f.ran(applied, result, cx)
            });
            went_well
        })
    }

    /// It's written from here on.
    fn start(&mut self, label: &'static str, cx: &mut Context<Self>) {
        self.writing = Some(label);
        self.writes += 1;
        // What waits for the clients isn't to be written at the same time.
        if let Some(sync) = &self.sync {
            sync.update(cx, |s, _| s.hold(true));
        }
        self.asks = None;
        self.begin(cx);
        cx.notify();
    }

    /// It's done.
    fn ran(
        &mut self,
        applied: Option<Applied>,
        result: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        self.writing = None;
        if let Some(sync) = &self.sync {
            sync.update(cx, |s, cx| {
                s.hold(false);
                s.changed_elsewhere(cx)
            });
        }
        // One that wrote nothing leaves the last one to undo.
        if applied.is_some() || result.is_ok() {
            self.applied = applied;
        }
        self.result = Some(result);
        self.load(cx);
        cx.notify();
    }

    /// Count the clients while the window is open: off the UI thread, as it
    /// looks at every process.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            let count = cx.background_spawn(async { running_client_pids().len() });
            let clients = count.await;
            let go_on = this.update(cx, |f, cx| {
                if clients != f.clients {
                    // One that closed has saved its settings.
                    if clients < f.clients {
                        f.load(cx);
                    }
                    f.clients = clients;
                    cx.notify();
                }
                f.polling = f.visible || f.asked;
                f.polling
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
            cx.background_executor().timer(POLL).await;
        })
        .detach();
    }
}

/// When something was created. What isn't known goes last.
fn age(born: Option<i64>) -> (bool, Option<i64>) {
    (born.is_none(), born)
}

/// An ID for a character whose own isn't known: none of EVE's is as high.
fn made_up_id(name: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    name.to_lowercase().hash(&mut hasher);
    hasher.finish() | 1 << 63
}

impl Loaded {
    /// Add the characters of `others` that have no settings here.
    fn add(&mut self, others: &[(Option<u64>, String)], accounts: &Accounts) {
        for (id, name) in others {
            let account = accounts.of(name);
            let (note, of) = match account {
                Some(a) => (named(a.id, accounts), Some(a.id)),
                None => (String::new(), None),
            };
            let same = |o: &&mut Owner| Some(o.id) == *id || o.name.eq_ignore_ascii_case(name);
            if let Some(there) = self.characters.iter_mut().find(same) {
                // No log names it, but its login does.
                if !there.is_named() {
                    (there.name, there.note, there.account) = (name.clone(), note, of);
                }
                continue;
            }
            self.characters.push(Owner {
                id: id.unwrap_or_else(|| made_up_id(name)),
                name: name.clone(),
                note,
                names: Vec::new(),
                account: of,
                face: *id,
                file: PathBuf::new(),
            });
        }
    }

    /// Put all in order: the accounts by when their oldest character was
    /// created, then by name, and an account's characters alike. The
    /// characters whose account isn't known go last.
    fn arrange(&mut self, births: &HashMap<u64, i64>) {
        let born = |o: &Owner| births.get(&o.id).copied();
        let mut oldest: HashMap<u64, i64> = HashMap::new();
        for o in &self.characters {
            if let (Some(account), Some(born)) = (o.account, born(o)) {
                let first = oldest.entry(account).or_insert(born);
                *first = born.min(*first);
            }
        }
        let first = |account: Option<u64>| age(account.and_then(|a| oldest.get(&a)).copied());
        self.characters.sort_by_cached_key(|o| {
            let account = (o.account.is_none(), first(o.account));
            let name = (o.note.to_lowercase(), o.account);
            (account, name, age(born(o)), o.name.to_lowercase())
        });
        for account in &mut self.accounts {
            // As its characters are: those without settings here go last.
            let its = self
                .characters
                .iter()
                .filter(|c| c.account == account.account);
            let place = |name: &str| {
                let at = its.clone().position(|c| c.name.eq_ignore_ascii_case(name));
                at.unwrap_or(usize::MAX)
            };
            account
                .names
                .sort_by_cached_key(|n| (place(n), n.to_lowercase()));
            account.note = account.names.join(", ");
            account.face = its.clone().next().map(|c| c.id);
        }
        self.accounts.sort_by_cached_key(|o| {
            let nobodys = o.names.is_empty();
            (nobodys, first(o.account), o.name.to_lowercase(), o.id)
        });
    }
}

/// What an account is called: by its number if it has no name.
fn named(id: u64, accounts: &Accounts) -> String {
    let name = accounts.get(id).map(|a| a.name.clone());
    let name = name.filter(|n| !n.is_empty());
    name.unwrap_or_else(|| format!("Account {id}"))
}

/// A character that may have no settings here, with its ID if it's known.
pub type Other = (Option<u64>, String);

/// Those logged in and those in the cycle order.
pub fn others(logins: &[Login], cycled: &[String]) -> Vec<Other> {
    let logins = logins.iter().map(|l| (Some(l.id), l.name.clone()));
    logins
        .chain(cycled.iter().map(|n| (None, n.clone())))
        .collect()
}

/// Every character Dopamisk knows: those `scan` found and the `others`.
fn everyone(
    scan: Option<Scan>,
    others: &[Other],
    accounts: &Accounts,
    births: &HashMap<u64, i64>,
) -> Loaded {
    let mut loaded = match scan {
        Some(scan) => found(&scan, accounts, births),
        None => Loaded::default(),
    };
    loaded.add(others, accounts);
    loaded.arrange(births);
    loaded
}

/// The names of all of them, in the order the Characters page lists them in.
/// It reads files: call it from a worker thread.
pub fn names_in_order(
    dir: Option<&Path>,
    others: &[Other],
    accounts: &Accounts,
    births: &HashMap<u64, i64>,
) -> Vec<String> {
    let scan = Layout::discover(dir).map(Scan::new).ok();
    let loaded = everyone(scan, others, accounts, births);
    loaded.characters.into_iter().map(|o| o.name).collect()
}

/// Whose settings `scan` found. `births` has when characters were created.
fn found(scan: &Scan, accounts: &Accounts, births: &HashMap<u64, i64>) -> Loaded {
    // Of an account that's known, the file in the profile it plays with: none
    // of the others does anything. Else the one saved last.
    let file_of = |kind: &str, id: u64, profile: Option<&str>| match profile {
        Some(profile) => {
            let dir = scan.layout.profile_dir(profile);
            Some(dir.join(format!("{kind}{id}.dat"))).filter(|f| f.exists())
        }
        None => {
            let all = scan.layout.files(kind).into_iter();
            let its = all.filter(|(of, _)| *of == id).map(|(_, file)| file);
            its.max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
        }
    };

    let characters: Vec<Owner> = (scan.characters.iter())
        .filter_map(|&id| {
            let account = scan.names.get(&id).and_then(|n| accounts.of(n));
            Some(Owner {
                id,
                name: scan.name(id),
                note: account.map(|a| named(a.id, accounts)).unwrap_or_default(),
                account: account.map(|a| a.id),
                names: Vec::new(),
                face: Some(id),
                file: file_of("core_char_", id, account.map(|a| a.profile_name()))?,
            })
        })
        .collect();

    let mut all: Vec<Owner> = Vec::new();
    for (id, _) in &scan.user_files {
        if all.iter().any(|o| o.id == *id) {
            continue;
        }
        let account = accounts.get(*id);
        let Some(file) = file_of("core_user_", *id, account.map(|a| a.profile_name())) else {
            continue;
        };
        all.push(Owner {
            id: *id,
            name: named(*id, accounts),
            note: String::new(),
            account: Some(*id),
            names: account.map(|a| a.characters.clone()).unwrap_or_default(),
            face: None,
            file,
        });
    }
    let mut loaded = Loaded {
        root: scan.layout.root.clone(),
        accounts: all,
        characters,
        scan: Some(scan.clone()),
        known: accounts.clone(),
    };
    loaded.arrange(births);
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(id: u64, name: &str, account: Option<(u64, &str)>) -> Owner {
        Owner {
            id,
            name: name.into(),
            note: account.map(|(_, name)| name.into()).unwrap_or_default(),
            account: account.map(|(id, _)| id),
            names: Vec::new(),
            face: Some(id),
            file: PathBuf::new(),
        }
    }

    fn account(id: u64, name: &str, names: &[&str]) -> Owner {
        Owner {
            names: names.iter().map(|n| n.to_string()).collect(),
            face: None,
            ..owner(id, name, Some((id, "")))
        }
    }

    fn ids(all: &[Owner]) -> Vec<u64> {
        all.iter().map(|o| o.id).collect()
    }

    #[test]
    fn characters_without_settings_are_there_too() {
        let mut accounts = Accounts::default();
        accounts.add(10);
        accounts.assign(10, "Bram Testpilot");
        let mut loaded = Loaded {
            characters: vec![owner(1, "Ana Prime", None), owner(2, "2", None)],
            ..Loaded::default()
        };
        for o in &mut loaded.characters {
            o.file = "core_char.dat".into();
        }
        let others = [
            (Some(2), "Cleo Prime".to_string()),
            (None, "ana prime".into()),
            (None, "Bram Testpilot".into()),
            (None, "Cleo Prime".into()),
        ];
        loaded.add(&others, &accounts);
        let names: Vec<_> = loaded.characters.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Ana Prime", "Cleo Prime", "Bram Testpilot"]);
        let bram = &loaded.characters[2];
        assert_eq!((bram.account, bram.has_settings()), (Some(10), false));
        assert!(loaded.characters[1].has_settings());
    }

    #[test]
    fn menus_have_them_in_the_same_order() {
        let mut accounts = Accounts::default();
        for (id, name) in [
            (10, "Ana Prime"),
            (10, "Bram Testpilot"),
            (20, "Cleo Prime"),
        ] {
            accounts.add(id);
            accounts.assign(id, name);
        }
        let all = [(1, "Ana Prime"), (2, "Bram Testpilot"), (3, "Cleo Prime")];
        let mut others: Vec<Other> = all.map(|(id, n)| (Some(id), n.to_string())).into();
        others.push((None, "Aaa Sample".into()));
        let births = HashMap::from([(1, 300), (2, 200), (3, 100)]);
        let nowhere = Path::new("/nonexistent");
        let names = names_in_order(Some(nowhere), &others, &accounts, &births);
        let want = ["Cleo Prime", "Bram Testpilot", "Ana Prime", "Aaa Sample"];
        assert_eq!(names, want, "also without EVE's settings");
    }

    #[test]
    fn oldest_first_by_account() {
        let (main, miners) = (Some((10, "main")), Some((20, "Miners")));
        let mut loaded = Loaded {
            root: PathBuf::new(),
            accounts: vec![
                account(30, "Account 30", &[]),
                account(20, "Miners", &["Dov Sample", "Cleo Prime"]),
                account(10, "main", &["Not Here", "Bram Testpilot", "Ana Prime"]),
            ],
            characters: vec![
                owner(5, "Edda Sample", None),
                owner(4, "Dov Sample", miners),
                owner(3, "Cleo Prime", miners),
                owner(2, "Bram Testpilot", main),
                owner(1, "Ana Prime", main),
            ],
            ..Loaded::default()
        };

        // By name while nothing is known.
        loaded.arrange(&HashMap::new());
        assert_eq!(ids(&loaded.accounts), [10, 20, 30]);
        assert_eq!(ids(&loaded.characters), [1, 2, 3, 4, 5]);
        assert_eq!(
            loaded.accounts[0].note,
            "Ana Prime, Bram Testpilot, Not Here"
        );
        assert_eq!(loaded.accounts[0].face, Some(1));

        // One without an account stays last, however old.
        loaded.arrange(&HashMap::from([(5, 1), (4, 100), (2, 200), (1, 300)]));
        assert_eq!(ids(&loaded.accounts), [20, 10, 30]);
        assert_eq!(ids(&loaded.characters), [4, 3, 2, 1, 5]);
        assert_eq!(
            loaded.accounts[1].note,
            "Bram Testpilot, Ana Prime, Not Here"
        );
    }
}
