//! What the pages of Settings' EVE tab share: the accounts and
//! characters with settings on this computer, which one is picked, and
//! writing to their files, off the UI thread.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, Task};

use super::sync::Sync;
use super::Shared;
use crate::eve_match::running_client_pids;
use crate::eve_settings::accounts::Accounts;
use crate::eve_settings::layout::{Layout, DEFAULT_PROFILE};
use crate::eve_settings::sync::{self, Applied, Scan, Staged};
use crate::panel::pilots::Viewer;
use crate::pilots::{ask::Asker, births::Births};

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
}

/// Changes of a page that aren't saved, to an account or a character.
pub struct Save {
    /// What the backup is called by, as in [`Files::write`].
    pub reason: &'static str,
    /// Stages them. It runs when those before it are written, so it has to
    /// read the file then.
    pub make: Box<dyn FnOnce() -> Result<Staged, String> + Send>,
}

/// What was found on the disk.
struct Loaded {
    /// The folder of the profiles, which backups are of.
    root: PathBuf,
    accounts: Vec<Owner>,
    characters: Vec<Owner>,
}

pub struct Files {
    shared: Shared,
    /// What the Sync page shows. It outlives the window: the tray's Stop EVE
    /// Clients may sync too.
    pub sync: Entity<Sync>,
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
        cx.observe(&sync, move |f, sync, cx| {
            let sync = sync.read(cx);
            f.syncing = sync.busy().is_some();
            if sync.changes() != changes {
                changes = sync.changes();
                (f.applied, f.result) = (None, None);
                if f.visible {
                    f.load(cx);
                }
            }
        })
        .detach();
        Files {
            shared: shared.clone(),
            sync,
            syncing: false,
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
            visible: false,
            asked: false,
            polling: false,
            asking: false,
            births: HashMap::new(),
            pointed: false,
            dragged: None,
        }
    }

    /// The folder of the launcher's settings profiles.
    #[allow(dead_code)] // Until a page needs it.
    pub fn root(&self) -> Option<&PathBuf> {
        self.loaded.as_ref().map(|l| &l.root)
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

    pub fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.pointed = false;
        if visible {
            self.births = Births::shared().known();
            // EVE saves on exit: they may have changed since.
            self.load(cx);
            self.ask_births(cx);
            self.poll(cx);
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
                (self.sync).update(cx, |s, cx| s.accounts_changed_elsewhere(cx));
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
        if !self.loaded() {
            self.begin(cx);
        }
        let task = cx.background_spawn(async move {
            let scan = Scan::new(Layout::discover(dir.as_deref())?);
            Ok(found(&scan, &accounts?, &births))
        });
        cx.spawn(async move |this, cx| {
            let loaded: Result<Loaded, String> = task.await;
            let _ = this.update(cx, |f, cx| {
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
                cx.notify();
            });
        })
        .detach();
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

    /// Put them in order by what's known now.
    fn arrange(&mut self, cx: &mut Context<Self>) {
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
        let Some(loaded) = self.loaded.as_ref().filter(|_| self.can_write()) else {
            return;
        };
        let (root, reason, done) = (loaded.root.clone(), reason.to_string(), done.into());
        let store = self.shared.config(cx).sync.backups();
        self.run("Saving…", cx, move || {
            let (applied, result) = sync::apply_all(vec![make], &root, &reason, &store);
            let said = match &applied {
                Some(_) => done,
                None => "Nothing to change.".into(),
            };
            (applied, result.map(|()| said).map_err(|(_, e)| e))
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
        self.run("Saving…", cx, move || {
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

    /// Take back the last write.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(applied) = self.applied.clone().filter(|_| self.can_write()) else {
            return;
        };
        let store = self.shared.config(cx).sync.backups();
        self.run("Undoing…", cx, move || {
            let undone = sync::undo(&applied, &store);
            let left = undone.is_err().then_some(applied);
            (left, undone.map(|_| "Undone.".into()))
        })
        .detach();
    }

    fn run(
        &mut self,
        label: &'static str,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> (Option<Applied>, Result<String, String>) + Send + 'static,
    ) -> Task<bool> {
        self.writing = Some(label);
        self.result = None;
        self.begin(cx);
        cx.notify();
        let task = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let (applied, result) = task.await;
            let went_well = result.is_ok();
            let _ = this.update(cx, |f, cx| {
                f.writing = None;
                f.sync.update(cx, |s, cx| s.changed_elsewhere(cx));
                // One that wrote nothing leaves the last one to undo.
                if applied.is_some() || went_well {
                    f.applied = applied;
                }
                f.result = Some(result);
                f.load(cx);
                cx.notify();
            });
            went_well
        })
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

impl Loaded {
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
