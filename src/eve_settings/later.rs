//! An overview that's saved once every EVE client has closed: what was changed
//! in Dopamisk goes on top of what the game saves then. If Sync copies it to
//! other accounts, they get it as well. Several accounts' may wait.
//!
//! It's kept in a file until it's done or cancelled, so it also survives a
//! restart. What's about to be written is put in there first: cut short, only
//! what's missing is done the next time.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::accounts::Accounts;
use super::backup::Store;
use super::overview_setup::{import::Whole, rebase::rebase, Setup};
use super::sync::{self, Applied, Scan, Staged};
use super::{edit, layout::Layout};
use crate::config::Config;
use crate::sync_model::{overview_sync, OverviewSync};

/// How long the files have to be left alone, once no client runs.
pub const SETTLE: Duration = Duration::from_secs(2);
/// How often it's tried when a file changes under it.
const TRIES: usize = 3;

/// Whose overview it is that the changes go on top of.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// The account's own, as the game saves it.
    Own,
    /// Another account's, as the game saves it.
    Account(u64),
    /// A backup's, which is in here: backups are only kept for a while.
    Backup,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Later {
    pub account: u64,
    /// Whether it was to be copied to others too.
    pub copied: bool,
    pub source: Source,
    /// When the source was saved, in words.
    pub when: String,
    /// What was changed, and to what.
    pub base: Setup,
    pub now: Setup,
    /// What was imported, as [`Whole::kept`]. Empty for the account's own.
    pub whole: Vec<u8>,
    /// What its source had before the others that waited with it were written,
    /// as they may have changed it. Empty while nothing was.
    #[serde(default)]
    then: Vec<u8>,
    /// Why it no longer waits.
    #[serde(default)]
    pub problem: Option<String>,
    /// What was about to be written to the account's file, and what couldn't be
    /// put in it.
    #[serde(default)]
    wrote: Option<(Vec<u8>, Vec<String>)>,
    /// The account's own file is written: only the copies aren't.
    #[serde(default)]
    is_written: bool,
    /// What `base` was before a part was written, for when that's undone.
    #[serde(default)]
    first_base: Option<Setup>,
    /// What was written of it already, before a client started or Dopamisk
    /// stopped: one Undo takes all of it back.
    #[serde(default)]
    pub applied: Option<Applied>,
}

/// Whether there's something to take back.
fn can_undo(applied: &Applied) -> bool {
    let plan = applied.plan_undo();
    plan.is_ok_and(|staged| !staged.writes.is_empty() || !staged.removes.is_empty())
}

/// How it went.
pub enum Outcome {
    Done(String, Option<Applied>),
    /// A client runs, or the files aren't settled: later again.
    Wait,
    /// With what was written of it, if anything.
    Stopped(String, Option<Applied>),
}

/// Where it's kept.
pub fn file() -> PathBuf {
    crate::paths::log_dir().join("overviews-to-save.json")
}

/// Move what can't be read out of the way: nothing is lost, and nothing
/// takes its place.
fn set_aside(file: &Path, all_of_it: bool) -> Result<PathBuf, String> {
    let name = |n: usize| match n {
        1 => file.with_extension("json.bad"),
        n => file.with_extension(format!("json.bad{n}")),
    };
    let free = (1..).map(name).find(|to| !to.exists());
    let to = free.ok_or("there's no name for it")?;
    let done = match all_of_it {
        true => std::fs::rename(file, &to),
        false => std::fs::copy(file, &to).map(drop),
    };
    done.map_err(|e| e.to_string())?;
    Ok(to)
}

/// All that were kept, and what's wrong if some can't be read: the file is
/// set aside then, and goes on with the others.
pub fn load(file: &Path) -> (Vec<Later>, Option<String>) {
    let all = match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        read => read.map_err(|e| e.to_string()),
    };
    let parsed = all.and_then(|text| {
        let all = serde_json::from_slice::<Vec<serde_json::Value>>(&text);
        all.map_err(|e| e.to_string())
    });
    let (good, why) = match parsed {
        Err(e) => (None, Some(e)),
        Ok(all) => {
            let read: Vec<_> = (all.into_iter())
                .map(serde_json::from_value::<Later>)
                .collect();
            let why = read
                .iter()
                .find_map(|one| Some(one.as_ref().err()?.to_string()));
            (Some(read.into_iter().flatten().collect::<Vec<_>>()), why)
        }
    };
    let whole = good.is_none();
    let good = good.unwrap_or_default();
    let Some(why) = why else { return (good, None) };
    let aside = set_aside(file, whole).and_then(|to| match whole {
        true => Ok(to),
        false => write(&good, file).map(|()| to),
    });
    let says = match aside {
        Ok(to) => format!("{why}. It's in {}", to.display()),
        Err(e) => format!("{why}. It can't be moved either: {e}"),
    };
    (good, Some(says))
}

/// Keep all of these, and no others.
fn write(all: &[Later], file: &Path) -> Result<(), String> {
    if all.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string(all).map_err(|e| e.to_string())?;
    crate::panel::store::write_atomic(file, &text)
}

/// The backups that those in a file can be undone with.
pub fn backups(file: &Path) -> Vec<PathBuf> {
    let all = std::fs::read(file).ok();
    let all = all.and_then(|text| serde_json::from_slice::<Vec<serde_json::Value>>(&text).ok());
    let applied = all.unwrap_or_default().into_iter().filter_map(|mut one| {
        serde_json::from_value::<Option<Applied>>(one.get_mut("applied")?.take()).ok()?
    });
    applied
        .flat_map(|a| a.backups().map(Path::to_path_buf).collect::<Vec<_>>())
        .collect()
}

/// Where they're kept, written from more than one thread: what's older than
/// what's there already isn't written any more.
#[derive(Clone)]
pub struct Shelf {
    pub file: PathBuf,
    last: Arc<Mutex<u64>>,
}

impl Shelf {
    pub fn at(file: PathBuf) -> Shelf {
        Shelf {
            file,
            last: Arc::default(),
        }
    }

    /// Keep all of these, as they are after so many changes.
    pub fn keep(&self, all: &[Later], changes: u64) -> Result<(), String> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if changes <= *last {
            return Ok(());
        }
        write(all, &self.file)?;
        *last = changes;
        Ok(())
    }
}

/// What several that are written together share.
#[derive(Default)]
struct Run {
    /// What was written in it so far.
    so_far: Option<Applied>,
    /// The accounts with changes that wait, or couldn't be saved.
    own: Vec<u64>,
}

/// `next` after what was done before.
fn and_then(all: &mut Option<Applied>, next: Applied) {
    match all {
        Some(all) => all.add(next),
        none => *none = Some(next),
    }
}

impl Later {
    pub fn new(account: u64, source: Source, when: String, base: Setup, now: Setup) -> Later {
        Later {
            account,
            copied: false,
            source,
            when,
            base,
            now,
            whole: Vec::new(),
            then: Vec::new(),
            problem: None,
            wrote: None,
            is_written: false,
            first_base: None,
            applied: None,
        }
    }

    /// Keep it, in the place of the one of the same account.
    fn keep(&self, file: &Path) -> Result<(), String> {
        let (mut all, _) = load(file);
        match all.iter_mut().find(|l| l.account == self.account) {
            Some(there) => there.clone_from(self),
            None => all.push(self.clone()),
        }
        write(&all, file)
    }

    /// Don't keep an account's any more.
    fn forget(account: u64, file: &Path) {
        let (mut all, _) = load(file);
        all.retain(|l| l.account != account);
        if let Err(e) = write(&all, file) {
            eprintln!("Can't change {}: {e}", file.display());
        }
    }

    pub fn waits(&self) -> bool {
        self.problem.is_none()
    }

    /// It takes the place of another of the same account, which may have been
    /// written in part.
    pub fn instead_of(&mut self, before: Later) {
        self.applied = before.applied;
        // What's in the file already isn't put on top again.
        let first = before.first_base.as_ref();
        if before.is_written && (self.base == before.base || first == Some(&self.base)) {
            self.is_written = self.now == before.now;
            if self.source == Source::Own {
                self.first_base = before.first_base.or(Some(before.base));
                self.base = before.now;
            }
        } else if first == Some(&self.base) && self.source == Source::Own {
            self.base = before.base;
            self.first_base = before.first_base;
        }
        // One that's tried again reads its source again: it's what's shown.
        if self.source == before.source && before.problem.is_none() {
            self.then = before.then;
        }
    }

    /// These files were put back to what they had before: if its own is one,
    /// all of it is to be written again.
    pub fn put_back(&mut self, files: &[PathBuf]) -> bool {
        let its = format!("core_user_{}.dat", self.account);
        let is_its = |f: &PathBuf| f.file_name().is_some_and(|name| name == &*its);
        if !files.iter().any(is_its) {
            return false;
        }
        (self.is_written, self.wrote) = (false, None);
        if let Some(first) = self.first_base.take() {
            self.base = first;
        }
        true
    }

    /// Save it, and copy it if it's to be, if no client runs. `file`: where
    /// it's kept, `store`: where backups go.
    fn run(
        &mut self,
        file: &Path,
        config: &Config,
        accounts: &Accounts,
        store: &Store,
        clients: &dyn Fn() -> usize,
        run: &mut Run,
    ) -> Outcome {
        let mut tries = 0;
        loop {
            // What the game saved since isn't taken back.
            self.applied = self.applied.take().and_then(|a| a.still_left());
            if clients() > 0 {
                return Outcome::Wait;
            }
            tries += 1;
            let scan = match Layout::discover(config.eve_settings_dir.as_deref()) {
                Ok(layout) => Scan::new(layout),
                Err(e) => return self.stopped(e),
            };
            let ours: Vec<PathBuf> = run
                .so_far
                .iter()
                .flat_map(Applied::files)
                .cloned()
                .collect();
            if !settled(&scan, &ours) {
                return Outcome::Wait;
            }
            let sync = match self.sync_of(config, &scan, accounts, &run.own) {
                Ok(sync) => sync,
                Err(e) => return self.stopped(e),
            };
            let root = scan.layout.root.clone();
            let before = self.applied.clone();
            let me = RefCell::new(&mut *self);
            let mut made: Vec<Box<dyn FnOnce() -> Result<Staged, String> + '_>> =
                vec![Box::new(|| {
                    me.borrow_mut().stage(file, &scan, accounts, sync.as_ref())
                })];
            if let Some(sync) = &sync {
                made.push(Box::new(|| {
                    // Its own file is done: what's played from here on stays.
                    let mut me = me.borrow_mut();
                    if !me.is_written {
                        me.is_written = true;
                        me.keep_in(file)?;
                    }
                    if clients() > 0 {
                        return Err("An EVE client started.".into());
                    }
                    let (main, to) = (sync.main, &sync.targets);
                    sync::plan_overview(&scan, accounts, main, to, sync.fix_tags)
                }));
            }
            // Before it's written: it may be cut short.
            let noted = RefCell::new(Vec::new());
            let note = |next: Applied| {
                noted.borrow_mut().push(next.clone());
                let mut me = me.borrow_mut();
                and_then(&mut me.applied, next);
                me.keep_in(file)
            };
            let so_far = run.so_far.as_ref();
            let (_, result) = sync::apply_all_noted(made, &root, REASON, store, so_far, note);
            // Without what was noted and then not written.
            self.applied = before;
            for next in noted.into_inner().iter().filter_map(Applied::still_left) {
                and_then(&mut self.applied, next.clone());
                and_then(&mut run.so_far, next);
            }
            let Err((_, e)) = result else {
                Later::forget(self.account, file);
                let lost = self.wrote.take().map(|(_, lost)| lost).unwrap_or_default();
                let says = self.said(accounts, sync, &lost, clients() > 0);
                return Outcome::Done(says, self.applied.clone());
            };
            if clients() > 0 {
                if let Err(e) = self.keep_in(file) {
                    eprintln!("{e}");
                }
                return Outcome::Wait;
            }
            if tries == TRIES {
                return self.stopped(e);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn stopped(&self, e: String) -> Outcome {
        let e = match &self.applied {
            Some(_) => {
                let e = e.trim_end_matches(" Nothing changed.");
                format!("Only a part was saved, then: {e}")
            }
            None => e,
        };
        Outcome::Stopped(e, self.applied.clone())
    }

    fn keep_in(&self, file: &Path) -> Result<(), String> {
        self.keep(file)
            .map_err(|e| format!("can't write {}: {e}. Nothing changed.", file.display()))
    }

    /// What was written of it, if that can be taken back: not what the game
    /// saved since.
    pub fn written(&self) -> Option<Applied> {
        self.applied.as_ref()?.still_left().filter(can_undo)
    }

    /// Who gets a copy, as Sync has it now: nobody if it's for the account
    /// alone, whatever Sync does by now. `own`: the accounts with changes of
    /// their own, which a copy would be written over.
    fn sync_of(
        &self,
        config: &Config,
        scan: &Scan,
        accounts: &Accounts,
        own: &[u64],
    ) -> Result<Option<OverviewSync>, String> {
        if !self.copied {
            return Ok(None);
        }
        let Some(sync) = overview_sync(config, scan, accounts) else {
            let e = "Sync doesn't copy the main's overview to anyone any more. Nothing changed.";
            return Err(e.into());
        };
        if sync.account != self.account {
            return Err("The main is on another account now. Nothing changed.".into());
        }
        if let Some(id) = sync.to.iter().find(|id| own.contains(id)) {
            let its = accounts.get(*id).map(|a| a.label());
            let its = its.unwrap_or_else(|| format!("account {id}"));
            return Err(format!(
                "Sync would copy it over the changes on {its}, which aren't saved. Save or \
                 discard those first. Nothing changed."
            ));
        }
        Ok(Some(sync))
    }

    /// What's said once it's done.
    fn said(
        &self,
        accounts: &Accounts,
        sync: Option<OverviewSync>,
        lost: &[String],
        runs: bool,
    ) -> String {
        let of = self.name(accounts);
        let copied = match sync.map(|s| s.to.len()) {
            None => String::new(),
            Some(1) => " and copied to 1 account".into(),
            Some(n) => format!(" and copied to {n} accounts"),
        };
        let mut says = format!("Overview of {of} saved{copied}.");
        if !lost.is_empty() {
            let what = match lost.len() {
                1 => "One change isn't in it".to_string(),
                n => format!("{n} changes aren't in it"),
            };
            says = format!("{says} {what}: {}.", lost.join("; "));
        }
        if runs {
            says = format!(
                "{says} An EVE client started meanwhile: it may save the overview from before \
                 when it closes."
            );
        }
        says
    }

    /// What the account is called.
    pub fn name(&self, accounts: &Accounts) -> String {
        let its = accounts.get(self.account).map(|a| a.label());
        its.unwrap_or_else(|| format!("account {}", self.account))
    }

    /// The account's file with it. What couldn't be put in it is in `wrote`.
    fn stage(
        &mut self,
        file: &Path,
        scan: &Scan,
        accounts: &Accounts,
        sync: Option<&OverviewSync>,
    ) -> Result<Staged, String> {
        let main = match sync {
            // Where the copies are made from.
            Some(sync) => {
                let its = scan.user_file(accounts, sync.main);
                its.and_then(|f| scan.layout.existing(&f))
            }
            None => account_file(scan, accounts, self.account),
        };
        let main = main.ok_or("The account has no settings any more.")?;
        // Of the source too: it may change before this is written.
        let mut watched = Staged::default();
        watched.watch(&main);
        if self.is_written {
            return Ok(watched);
        }
        let there = Whole::read(&main)?;
        if let Some((wrote, _)) = &self.wrote {
            let wrote = Whole::kept(wrote)?;
            if there.as_ref().is_some_and(|there| wrote.is_in(there)) {
                return Ok(watched);
            }
        }
        let gone = "There's no overview in the settings it was to be taken from.";
        let whole = match self.source {
            Source::Own => there.ok_or(gone)?,
            Source::Backup => Whole::kept(&self.whole)?,
            Source::Account(_) if !self.then.is_empty() => Whole::kept(&self.then)?,
            Source::Account(id) => {
                let from = account_file(scan, accounts, id).ok_or(gone)?;
                watched.watch(&from);
                Whole::read(&from)?.ok_or(gone)?
            }
        };
        let (to, lost) = rebase(&self.base, &self.now, &whole.setup);
        let made = RefCell::new(None);
        let staged = edit::stage(&[main], |_, root| {
            whole.save(root, &to)?;
            made.replace(Whole::of(root.clone()));
            Ok(())
        })?;
        let made = made.into_inner().ok_or(gone)?;
        self.wrote = Some((made.keep(), lost));
        self.keep_in(file)?;
        for (path, data) in staged.writes {
            watched.write(path, data);
        }
        Ok(watched)
    }
}

/// Save all that wait, one after the other, and say how each went. What's
/// copied to other accounts goes first: what one of those has of its own then
/// goes on top.
pub fn run_all(
    all: &mut [Later],
    file: &Path,
    config: &Config,
    accounts: &Accounts,
    store: &Store,
    clients: &dyn Fn() -> usize,
) -> Vec<Outcome> {
    all.sort_by_key(|l| !l.copied);
    // Also those that couldn't be saved: they're not in `all`.
    let mut run = Run {
        so_far: None,
        own: load(file).0.iter().map(|l| l.account).collect(),
    };
    run.own.extend(all.iter().map(|l| l.account));
    let mut store = store.clone();
    let written = all.iter().filter_map(|l| l.applied.as_ref());
    (store.spare).extend(written.flat_map(|a| a.backups().map(Path::to_path_buf)));
    if all.len() > 1 {
        let scan = Layout::discover(config.eve_settings_dir.as_deref()).map(Scan::new);
        let ready = scan.as_ref().is_ok_and(|scan| settled(scan, &[]));
        if clients() > 0 || !ready {
            return all.iter().map(|_| Outcome::Wait).collect();
        }
        for later in all.iter_mut().filter(|l| l.then.is_empty()) {
            let (Source::Account(id), Ok(scan)) = (later.source, &scan) else {
                continue;
            };
            let its = account_file(scan, accounts, id).map(|f| Whole::read(&f));
            // It says itself what's wrong with it.
            if let Some(Ok(Some(whole))) = its {
                later.then = whole.keep();
                if let Err(e) = later.keep_in(file) {
                    return all
                        .iter()
                        .map(|_| Outcome::Stopped(e.clone(), None))
                        .collect();
                }
            }
        }
    }
    let mut went = Vec::new();
    for later in all.iter_mut() {
        went.push(later.run(file, config, accounts, &store, clients, &mut run));
        let so_far = run.so_far.iter().flat_map(|a| a.backups());
        let so_far: Vec<PathBuf> = so_far.map(Path::to_path_buf).collect();
        store.spare.extend(so_far);
    }
    // Nothing was written: the game may save it again.
    let begun = |l: &Later| l.applied.is_some();
    let none_begun = run.so_far.is_none() && !all.iter().any(begun);
    for (later, went) in all.iter_mut().zip(&went) {
        // One that stopped is tried again with what its source has then.
        let again = match went {
            Outcome::Done(..) => false,
            Outcome::Stopped(..) => none_begun || !begun(later),
            Outcome::Wait => none_begun,
        };
        if again && !later.then.is_empty() {
            later.then = Vec::new();
            if let Err(e) = later.keep_in(file) {
                eprintln!("{e}");
            }
        }
    }
    went
}

/// What its backup is called by.
const REASON: &str = "save when clients close";

/// An account's file: in the profile it plays with, or else the one that was
/// saved last.
fn account_file(scan: &Scan, accounts: &Accounts, id: u64) -> Option<PathBuf> {
    if let Some(account) = accounts.get(id) {
        let dir = scan.layout.profile_dir(account.profile_name());
        return Some(dir.join(format!("core_user_{id}.dat"))).filter(|f| f.exists());
    }
    let all = scan.layout.files("core_user_").into_iter();
    let its = all.filter(|(of, _)| *of == id).map(|(_, file)| file);
    its.max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
}

/// Whether nothing was saved just now, but `ours`.
fn settled(scan: &Scan, ours: &[PathBuf]) -> bool {
    let now = SystemTime::now();
    scan.layout.files("core_user_").iter().all(|(_, file)| {
        if ours.iter().any(|rel| *file == scan.layout.root.join(rel)) {
            return true;
        }
        let saved = file.metadata().and_then(|m| m.modified()).ok();
        let since = saved.and_then(|saved| now.duration_since(saved).ok());
        // One from the future says nothing.
        since.is_none_or(|since| since >= SETTLE)
    })
}

#[cfg(test)]
mod tests {
    use super::super::backup;
    use super::super::marshal::{self, test_util::*, Node};
    use super::super::overview_setup::{read, tests::account};
    use super::*;
    use crate::eve_match::running_client_pids;
    use crate::test_dir::TestDir;

    /// Main's overview is on account 10, Alt's on 20 and Third's on 30.
    struct Desk {
        dir: TestDir,
        config: Config,
        accounts: Accounts,
        store: Store,
    }

    fn overview(tabs: &[&str]) -> Node {
        let tab = |(n, name): (usize, &&str)| {
            let its = dict(vec![(s("name"), s(name)), (s("overview"), s("Everything"))]);
            (i(n as i32), its)
        };
        let tabs = tabs.iter().enumerate().map(tab).collect();
        dict(vec![(
            s("overview"),
            dict(vec![(s("tabsettings_new"), setting(dict(tabs)))]),
        )])
    }

    impl Desk {
        fn new() -> Desk {
            let dir = TestDir::new();
            let user = dir.join("steamuser");
            let root = user.join("AppData/Local/CCP/EVE/c_ccp_eve_tq_tranquility");
            let logs = user.join("Documents/EVE/logs/Gamelogs");
            std::fs::create_dir_all(root.join("settings_Default")).unwrap();
            std::fs::create_dir_all(&logs).unwrap();
            let mut accounts = Accounts::default();
            let mut config = Config::build_default(1920, 1080);
            config.eve_settings_dir = Some(root.clone());
            // It would change a filter's name.
            config.sync.fix_tags = false;
            config.main_character = Some("Main".into());
            for (id, name) in [(1, "Main"), (2, "Alt"), (3, "Third")] {
                let log = format!("---\r\n  Listener: {name}\r\n");
                std::fs::write(logs.join(format!("20261127_200000_{id}.txt")), log).unwrap();
                let character = root.join(format!("settings_Default/core_char_{id}.dat"));
                std::fs::write(character, marshal::dump(&dict(Vec::new()))).unwrap();
                let its = [name.to_string()];
                accounts.record(id * 10, name, "Default", &its).unwrap();
                config.characters.push(name.into());
            }
            let store = Store::at(dir.join("backups"), 10);
            let desk = Desk {
                dir,
                config,
                accounts,
                store,
            };
            desk.plays(10, &account());
            desk.plays(20, &overview(&["Alt One", "Alt Two"]));
            desk.plays(30, &overview(&["Third"]));
            desk
        }

        fn path(&self, id: u64) -> PathBuf {
            let root = self.config.eve_settings_dir.as_ref().unwrap();
            root.join(format!("settings_Default/core_user_{id}.dat"))
        }

        /// The game saves this, a while ago.
        fn plays(&self, id: u64, root: &Node) {
            std::fs::write(self.path(id), marshal::dump(root)).unwrap();
            self.age(id, 60);
        }

        fn age(&self, id: u64, secs: u64) {
            let file = std::fs::File::options().write(true).open(self.path(id));
            let then = SystemTime::now() - Duration::from_secs(secs);
            file.unwrap().set_modified(then).unwrap();
        }

        /// The game saves another overview.
        fn changes(&self, id: u64, change: impl FnOnce(&mut Setup)) {
            let mut root = edit::read(&self.path(id)).unwrap();
            let before = read(&root).unwrap();
            let mut after = before.clone();
            change(&mut after);
            super::super::overview_setup::save(&mut root, &before, &after).unwrap();
            self.plays(id, &root);
        }

        fn setup(&self, id: u64) -> Setup {
            read(&edit::read(&self.path(id)).unwrap()).unwrap()
        }

        fn tabs(&self, id: u64) -> Vec<String> {
            self.setup(id).tabs().map(|t| t.name.clone()).collect()
        }

        fn all(&self) -> Vec<Vec<u8>> {
            [10, 20, 30]
                .map(|id| std::fs::read(self.path(id)).unwrap())
                .into()
        }

        fn kept(&self) -> PathBuf {
            self.dir.join("state/later.json")
        }

        fn later(&self, source: Source, change: impl FnOnce(&mut Setup)) -> Later {
            let of = match source {
                Source::Account(id) => id,
                _ => 10,
            };
            let whole = Whole::read(&self.path(of)).unwrap().unwrap();
            let mut now = whole.setup.clone();
            change(&mut now);
            let mut later = Later::new(10, source, String::new(), whole.setup.clone(), now);
            later.copied = true;
            later.whole = whole.keep();
            later.keep(&self.kept()).unwrap();
            later
        }

        fn run(&self, later: &mut Later, clients: &dyn Fn() -> usize) -> Outcome {
            let (file, config) = (self.kept(), &self.config);
            let mut run = Run::default();
            later.run(
                &file,
                config,
                &self.accounts,
                &self.store,
                clients,
                &mut run,
            )
        }

        fn done(&self, later: &mut Later) -> (String, Option<Applied>) {
            match self.run(later, &|| 0) {
                Outcome::Done(says, applied) => (says, applied),
                Outcome::Wait => panic!("it waits"),
                Outcome::Stopped(e, _) => panic!("{e}"),
            }
        }

        fn backups(&self) -> usize {
            backup::list(&self.store.dir).len()
        }
    }

    /// `sync::apply` refuses while a real client runs.
    fn plays_for_real() -> bool {
        !running_client_pids().is_empty()
    }

    #[test]
    fn changes_go_on_top_of_what_the_game_saves() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let mut later = desk.later(Source::Own, |s| {
            s.tab_mut(2).unwrap().name = "Mine".into();
            s.tab_mut(1).unwrap().color = Some([0.1, 0.2, 0.3]);
        });
        desk.changes(10, |s| {
            s.add_tab(0, "Played", "DefaultPreset_1").unwrap();
            assert!(s.remove_tab(2));
        });
        let before = desk.all();
        let (says, applied) = desk.done(&mut later);
        assert_eq!(
            says,
            "Overview of Main saved and copied to 2 accounts. One change isn't in it: the tab \
             \"All\" was removed in the game."
        );
        let tabs = desk.tabs(10);
        assert_eq!(tabs, ["<b>  Tëst  </b>", "Played", "<b>  Sample  </"]);
        assert_eq!((desk.tabs(20), desk.tabs(30)), (tabs.clone(), tabs));
        assert!(!desk.kept().exists());
        // One backup, one Undo.
        assert_eq!(desk.backups(), 1);
        sync::undo(&applied.unwrap(), &desk.store).unwrap();
        assert_eq!(desk.all(), before);
    }

    #[test]
    fn an_import_is_read_when_it_is_written() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let mut later = desk.later(Source::Account(20), |s| {
            s.tab_mut(0).unwrap().name = "Changed".into();
        });
        desk.changes(20, |s| s.tab_mut(1).unwrap().name = "Played".into());
        desk.done(&mut later);
        for id in [10, 20, 30] {
            assert_eq!(desk.tabs(id), ["Changed", "Played"]);
        }
        // A backup's is as it was then, whatever was played since.
        let desk = Desk::new();
        let mut later = desk.later(Source::Backup, |_| ());
        desk.changes(10, |s| assert!(s.remove_tab(2)));
        desk.done(&mut later);
        assert_eq!(desk.tabs(30).len(), 3);
    }

    #[test]
    fn nothing_is_written_while_a_client_runs() {
        let desk = Desk::new();
        let before = desk.all();
        let mut later = desk.later(Source::Own, |s| s.options[2] = true);
        assert!(matches!(desk.run(&mut later, &|| 1), Outcome::Wait));
        // One that saved just now may not be done.
        desk.age(30, 0);
        assert!(matches!(desk.run(&mut later, &|| 0), Outcome::Wait));
        assert_eq!((desk.all(), desk.backups()), (before, 0));
        assert_eq!(load(&desk.kept()), (vec![later], None));
    }

    /// The first part of it, up to where it's written.
    fn staged(desk: &Desk, later: &mut Later) -> Staged {
        let layout = Layout::discover(desk.config.eve_settings_dir.as_deref()).unwrap();
        let scan = Scan::new(layout);
        let sync = later
            .sync_of(&desk.config, &scan, &desk.accounts, &[])
            .unwrap();
        let made = later.stage(&desk.kept(), &scan, &desk.accounts, sync.as_ref());
        made.unwrap()
    }

    #[test]
    fn a_file_that_changes_meanwhile_isnt_written_over() {
        let desk = Desk::new();
        let mut later = desk.later(Source::Account(20), |_| ());
        // Whichever it was made from.
        for id in [10, 20] {
            let staged = staged(&desk, &mut later);
            assert_eq!((staged.changed(), staged.writes.len()), (None, 1));
            desk.changes(id, |s| s.options[2] = true);
            assert_eq!(staged.changed(), Some(&*desk.path(id)));
        }
    }

    #[test]
    fn it_goes_on_where_it_was_cut_short() {
        if plays_for_real() {
            return;
        }
        // Two names swapped: done twice, they'd be as before.
        let swap = |s: &mut Setup| {
            s.tab_mut(2).unwrap().name = "Mine".into();
            let pack = s.tab_mut(0).unwrap().filter.clone();
            s.rename_filter("Everything", "x").unwrap();
            s.rename_filter(&pack, "Everything").unwrap();
            s.rename_filter("x", &pack).unwrap();
        };
        let desk = Desk::new();
        let mut later = desk.later(Source::Own, swap);
        let wanted = later.now.clone();
        let root = desk.config.eve_settings_dir.clone().unwrap();
        // Before anything was written.
        staged(&desk, &mut later);
        let mut later = load(&desk.kept()).0.remove(0);
        // The main's file was, but not the others'.
        let first = staged(&desk, &mut later);
        sync::apply(&first, &root, REASON, &desk.store).unwrap();
        for id in [10, 20, 30] {
            desk.age(id, 60);
        }
        assert_eq!(desk.tabs(30), ["Third"]);
        let mut later = load(&desk.kept()).0.remove(0);
        assert_eq!(later.written(), None);
        desk.done(&mut later);
        for id in [10, 20, 30] {
            assert!(wanted.is_saved(&desk.setup(id)), "{id}");
        }
        assert!(!desk.kept().exists());
    }

    /// Of an account alone.
    fn alone(desk: &Desk, id: u64, source: Source, name: &str) -> Later {
        let of = match source {
            Source::Account(of) => of,
            _ => id,
        };
        let whole = Whole::read(&desk.path(of)).unwrap().unwrap();
        let mut now = whole.setup.clone();
        now.tab_mut(0).unwrap().name = name.into();
        let mut later = Later::new(id, source, String::new(), whole.setup.clone(), now);
        later.whole = whole.keep();
        later.keep(&desk.kept()).unwrap();
        later
    }

    fn all_at_once(desk: &Desk, clients: &dyn Fn() -> usize) -> (Vec<Later>, Vec<Outcome>) {
        let mut all = load(&desk.kept()).0;
        let (file, config) = (desk.kept(), &desk.config);
        let went = run_all(
            &mut all,
            &file,
            config,
            &desk.accounts,
            &desk.store,
            clients,
        );
        (all, went)
    }

    #[test]
    fn an_account_alone_changes_no_other() {
        if plays_for_real() {
            return;
        }
        let mut desk = Desk::new();
        desk.config.sync.skip = vec!["Alt".into()];
        let before = desk.all();
        let mut later = alone(&desk, 20, Source::Own, "Mine");
        desk.changes(20, |s| s.tab_mut(1).unwrap().name = "Played".into());
        let played = desk.all();
        let (says, applied) = desk.done(&mut later);
        assert_eq!(says, "Overview of Alt saved.");
        assert_eq!(desk.tabs(20), ["Mine", "Played"]);
        let after = desk.all();
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
        sync::undo(&applied.unwrap(), &desk.store).unwrap();
        assert_eq!(desk.all(), played);
        // Also when Sync is off.
        desk.config.sync.skip = vec!["Alt".into(), "Third".into()];
        for id in [10, 20, 30] {
            desk.age(id, 60);
        }
        let mut later = alone(&desk, 10, Source::Own, "Main's");
        desk.done(&mut later);
        assert_eq!(
            (&desk.tabs(10)[0][..], desk.all()[2] == before[2]),
            ("Main's", true)
        );
    }

    #[test]
    fn several_wait_and_are_written_together() {
        if plays_for_real() {
            return;
        }
        // Each takes the other's: neither is to get its own back.
        let mut desk = Desk::new();
        desk.config.sync.skip = vec!["Alt".into()];
        let before = desk.all();
        alone(&desk, 20, Source::Account(10), "From Main");
        let mains = desk.later(Source::Account(20), |_| ());
        assert_eq!(load(&desk.kept()).0.len(), 2);
        // Not while a client runs.
        let (_, went) = all_at_once(&desk, &|| 1);
        assert!(went.iter().all(|w| matches!(w, Outcome::Wait)));
        assert_eq!(desk.all(), before);
        let (all, went) = all_at_once(&desk, &|| 0);
        assert!(went.iter().all(|w| matches!(w, Outcome::Done(..))));
        assert_eq!(all[0].account, mains.account);
        assert_eq!(desk.tabs(10), ["Alt One", "Alt Two"]);
        assert_eq!(desk.tabs(30), ["Alt One", "Alt Two"]);
        assert_eq!(
            (&desk.tabs(20)[0][..], desk.tabs(20).len()),
            ("From Main", 3)
        );
        assert!(!desk.kept().exists());
        // One Undo for all of it.
        let mut applied = all.into_iter().filter_map(|l| l.applied);
        let mut first = applied.next().unwrap();
        applied.for_each(|next| first.add(next));
        sync::undo(&first, &desk.store).unwrap();
        assert_eq!(desk.all(), before);
    }

    #[test]
    fn one_that_waits_is_forgotten_alone() {
        let desk = Desk::new();
        let kept = alone(&desk, 20, Source::Own, "Alt's");
        desk.later(Source::Own, |_| ());
        Later::forget(10, &desk.kept());
        assert_eq!(load(&desk.kept()).0, [kept]);
        Later::forget(20, &desk.kept());
        assert!(!desk.kept().exists());
    }

    #[test]
    fn one_undo_takes_back_both_parts() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let before = desk.all();
        let mine = |s: &mut Setup| s.tab_mut(2).unwrap().name = "Mine".into();
        let mut later = desk.later(Source::Own, mine);
        in_part(&desk, &mut later);
        assert_eq!(
            (&desk.tabs(10)[1][..], desk.tabs(30)),
            ("Mine", vec!["Third".into()])
        );
        // Over a restart. Nothing was played.
        let mut later = load(&desk.kept()).0.remove(0);
        assert_eq!(later.written().unwrap().touched.len(), 1);
        let (_, applied) = desk.done(&mut later);
        assert_eq!(desk.tabs(30), desk.tabs(10));
        let applied = applied.unwrap();
        assert_eq!(applied.files().count(), 3);
        sync::undo(&applied, &desk.store).unwrap();
        assert_eq!(desk.all(), before);
        assert!(!can_undo(&applied));
    }

    /// What was played between the two parts isn't taken back with them.
    #[test]
    fn undo_leaves_what_was_played_since() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let mine = |s: &mut Setup| s.tab_mut(2).unwrap().name = "Mine".into();
        let mut later = desk.later(Source::Own, mine);
        in_part(&desk, &mut later);
        desk.changes(10, |s| s.options[2] = true);
        desk.changes(20, |s| s.tab_mut(0).unwrap().name = "Played".into());
        let played = desk.all();
        let mut later = load(&desk.kept()).0.remove(0);
        // Of the main's there's nothing to take back any more.
        assert_eq!(later.written(), None);
        let (_, applied) = desk.done(&mut later);
        assert!(desk.setup(30).options[2]);
        let applied = applied.unwrap();
        assert_eq!(applied.files().count(), 2);
        sync::undo(&applied, &desk.store).unwrap();
        // The others' as they were just before, not before all of it.
        assert_eq!(desk.all(), played);
    }

    #[test]
    fn a_backup_that_undo_needs_stays() {
        if plays_for_real() {
            return;
        }
        let mut desk = Desk::new();
        (desk.store.keep, desk.store.waiting) = (1, Some(desk.kept()));
        let mut later = desk.later(Source::Own, |s| s.options[2] = true);
        in_part(&desk, &mut later);
        let root = desk.config.eve_settings_dir.clone().unwrap();
        // Other pages save meanwhile.
        for _ in 0..3 {
            desk.store.take(&root, "drone groups", Vec::new()).unwrap();
        }
        let mut later = load(&desk.kept()).0.remove(0);
        assert!(later.written().is_some());
        let before = desk.all()[1].clone();
        let (_, applied) = desk.done(&mut later);
        let applied = applied.unwrap();
        assert!(applied.backups().all(Path::is_dir));
        assert_eq!(applied.files().count(), 3);
        sync::undo(&applied, &desk.store).unwrap();
        assert_eq!(desk.all()[1], before);
        assert!(!desk.setup(10).options[2]);
    }

    /// The page keeps what's typed on another thread.
    #[test]
    fn what_is_older_isnt_kept_over_what_is_newer() {
        let desk = Desk::new();
        let shelf = Shelf::at(desk.kept());
        let old = desk.later(Source::Own, |_| ());
        let new = Later {
            when: "Newer".into(),
            ..old.clone()
        };
        shelf.keep(std::slice::from_ref(&new), 2).unwrap();
        shelf.clone().keep(&[old], 1).unwrap();
        assert_eq!(load(&desk.kept()).0, [new]);
        shelf.keep(&[], 3).unwrap();
        assert!(!desk.kept().exists());
    }

    #[test]
    fn it_stops_if_it_isnt_what_was_asked_for_any_more() {
        let stops = |change: fn(&mut Desk)| {
            let mut desk = Desk::new();
            let mut later = desk.later(Source::Account(20), |_| ());
            change(&mut desk);
            let before = desk.path(10).exists().then(|| desk.setup(10));
            let Outcome::Stopped(why, None) = desk.run(&mut later, &|| 0) else {
                panic!("it didn't stop");
            };
            assert_eq!(desk.path(10).exists().then(|| desk.setup(10)), before);
            assert_eq!(desk.backups(), 0);
            // It's still there to be tried again.
            assert_eq!(load(&desk.kept()).0.len(), 1);
            why
        };
        let main = stops(|d| d.config.main_character = Some("Third".into()));
        assert_eq!(main, "The main is on another account now. Nothing changed.");
        let nobody = stops(|d| d.config.sync.skip = vec!["Alt".into(), "Third".into()]);
        assert!(nobody.starts_with("Sync doesn't copy"), "{nobody}");
        stops(|d| std::fs::remove_file(d.path(20)).unwrap());
        stops(|d| {
            std::fs::write(d.path(20), "damaged").unwrap();
            d.age(20, 60);
        });
        stops(|d| d.plays(20, &dict(Vec::new())));
        stops(|d| std::fs::remove_file(d.path(10)).unwrap());
    }

    #[test]
    fn who_gets_it_is_as_sync_has_it_then() {
        if plays_for_real() {
            return;
        }
        let mut desk = Desk::new();
        let mut later = desk.later(Source::Own, |s| s.options[2] = true);
        desk.config.sync.skip = vec!["Alt".into()];
        let (says, _) = desk.done(&mut later);
        assert!(says.ends_with("copied to 1 account."));
        assert_eq!(desk.tabs(20), ["Alt One", "Alt Two"]);
        assert_eq!(desk.tabs(30), desk.tabs(10));
    }

    #[test]
    fn what_is_kept_is_read_back_the_same() {
        let desk = Desk::new();
        let mut later = desk.later(Source::Own, |s| {
            for (n, look) in s.tags.iter_mut().enumerate() {
                look.color = [1.0 / (n + 3) as f64, 0.1 + 0.2, f64::from(n as u8) / 255.0];
            }
        });
        later.problem = Some("Why".into());
        later.keep(&desk.kept()).unwrap();
        assert_eq!(load(&desk.kept()), (vec![later], None));
        assert_eq!(load(&desk.dir.join("none")), (Vec::new(), None));
    }

    #[test]
    fn what_cant_be_read_is_set_aside() {
        let desk = Desk::new();
        let good = alone(&desk, 20, Source::Own, "Alt's");
        desk.later(Source::Own, |_| ());
        let text = std::fs::read_to_string(desk.kept()).unwrap();
        // One with something of another Dopamisk's, and one that knew fewer
        // options.
        let mut all: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        all[1]["source"] = "Moon".into();
        all[0]["now"]["options"].as_array_mut().unwrap().truncate(1);
        let odd = serde_json::to_string(&all).unwrap();
        std::fs::write(desk.kept(), &odd).unwrap();
        let (read, why) = load(&desk.kept());
        assert_eq!((read.len(), read[0].account), (1, 20));
        assert_eq!(read[0].now.options[0], good.now.options[0]);
        assert_eq!(read[0].now.tabs().count(), good.now.tabs().count());
        let bad = desk.kept().with_extension("json.bad");
        assert!(why.unwrap().contains("json.bad"));
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), odd);
        // It's said once, and the next one doesn't take its place.
        assert_eq!(load(&desk.kept()), (read, None));
        std::fs::write(desk.kept(), "{\"account\":").unwrap();
        let (read, why) = load(&desk.kept());
        assert!(read.is_empty() && why.is_some() && !desk.kept().exists());
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), odd);
        assert!(desk.kept().with_extension("json.bad2").exists());
        // What's kept next can be read.
        alone(&desk, 20, Source::Own, "Again");
        assert_eq!(load(&desk.kept()).0.len(), 1);
    }

    /// The main changes, or Sync does, while it waits.
    #[test]
    fn one_for_an_account_alone_stays_so() {
        if plays_for_real() {
            return;
        }
        let mut desk = Desk::new();
        let mut later = alone(&desk, 20, Source::Own, "Mine");
        desk.config.main_character = Some("Alt".into());
        let before = desk.all();
        let (says, _) = desk.done(&mut later);
        assert_eq!(says, "Overview of Alt saved.");
        assert_eq!(desk.tabs(20)[0], "Mine");
        let after = desk.all();
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
    }

    #[test]
    fn a_copy_isnt_written_over_changes_that_wait() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        alone(&desk, 20, Source::Own, "Mine");
        desk.later(Source::Own, |s| s.options[2] = true);
        let main = desk.all()[0].clone();
        let (all, went) = all_at_once(&desk, &|| 0);
        let of = |id: u64| &went[all.iter().position(|l| l.account == id).unwrap()];
        let Outcome::Stopped(why, None) = of(10) else {
            panic!("it was copied");
        };
        assert!(why.contains("changes on Alt"), "{why}");
        assert!(matches!(of(20), Outcome::Done(..)));
        assert_eq!(desk.tabs(20), ["Mine", "Alt Two"]);
        assert_eq!(
            (&desk.all()[0], &desk.tabs(30)[..]),
            (&main, &["Third".to_string()][..])
        );
    }

    /// A client starts between the main's file and the others'.
    fn in_part(desk: &Desk, later: &mut Later) {
        let asked = std::cell::Cell::new(0);
        let starts = || {
            asked.set(asked.get() + 1);
            usize::from(asked.get() > 1)
        };
        assert!(matches!(desk.run(later, &starts), Outcome::Wait));
        for id in [10, 20, 30] {
            desk.age(id, 60);
        }
    }

    #[test]
    fn a_change_goes_on_top_once() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let mut later = desk.later(Source::Own, |s| {
            s.tab_mut(2).unwrap().name = "Mine".into();
        });
        in_part(&desk, &mut later);
        assert_eq!(desk.tabs(10)[1], "Mine");
        // Played with since: called something else again.
        let mine = |s: &Setup| s.tabs().find(|t| t.name == "Mine").unwrap().id;
        desk.changes(10, |s| {
            let id = mine(s);
            s.tab_mut(id).unwrap().name = "All".into();
        });
        let mut later = load(&desk.kept()).0.remove(0);
        let played = desk.all()[0].clone();
        desk.done(&mut later);
        assert_eq!(desk.all()[0], played);
        assert_eq!(
            (&desk.tabs(10)[1][..], desk.tabs(30)),
            ("All", desk.tabs(10))
        );
    }

    /// All of it is written again after an Undo, also with more changed.
    #[test]
    fn what_was_undone_is_written_again() {
        if plays_for_real() {
            return;
        }
        for more in [false, true] {
            let desk = Desk::new();
            let mut later = desk.later(Source::Own, |s| {
                s.tab_mut(2).unwrap().name = "Mine".into();
            });
            let asked = later.clone();
            in_part(&desk, &mut later);
            let mut next = asked;
            next.now.options[2] |= more;
            if more {
                // Changed before the Undo.
                let part = std::mem::replace(&mut later, next.clone());
                later.instead_of(part);
            }
            let written = later.written().unwrap();
            let undone = sync::undo(&written, &desk.store).unwrap();
            assert_ne!(desk.tabs(10)[1], "Mine");
            assert!(!later.put_back(&[PathBuf::from("settings_Default/core_user_20.dat")]));
            assert!(later.put_back(&undone.files().cloned().collect::<Vec<_>>()));
            next.instead_of(later);
            desk.age(10, 60);
            desk.done(&mut next);
            assert_eq!(desk.tabs(10)[1], "Mine");
            assert_eq!(desk.tabs(30), desk.tabs(10));
            assert_eq!(desk.setup(10).options[2], more);
        }
    }

    /// What its source had when it couldn't be saved isn't what's shown by now.
    #[test]
    fn one_that_is_tried_again_reads_its_source_again() {
        let desk = Desk::new();
        let mut before = desk.later(Source::Account(20), |_| ());
        let next = before.clone();
        before.then = vec![1];
        let mut waits = next.clone();
        waits.instead_of(before.clone());
        assert_eq!(waits.then, [1]);
        before.problem = Some("Why".into());
        let mut again = next;
        again.instead_of(before);
        assert!(again.then.is_empty());
    }

    #[test]
    fn one_that_stops_unwritten_forgets_what_its_source_had() {
        if plays_for_real() {
            return;
        }
        let mut desk = Desk::new();
        desk.config.sync.skip = vec!["Alt".into()];
        let mut fails = alone(&desk, 20, Source::Account(10), "From Main");
        fails.then = b"not an overview".to_vec();
        fails.keep(&desk.kept()).unwrap();
        desk.later(Source::Own, |s| s.options[2] = true);
        let (all, went) = all_at_once(&desk, &|| 0);
        let its = all.iter().position(|l| l.account == 20).unwrap();
        assert!(matches!(went[its], Outcome::Stopped(_, None)));
        assert!(matches!(went[1 - its], Outcome::Done(..)));
        assert!(all[its].then.is_empty());
        assert!(load(&desk.kept()).0[0].then.is_empty());
    }

    #[test]
    fn a_change_after_a_part_is_on_top_of_that() {
        if plays_for_real() {
            return;
        }
        let desk = Desk::new();
        let mut later = desk.later(Source::Own, |s| {
            s.tab_mut(2).unwrap().name = "Mine".into();
        });
        in_part(&desk, &mut later);
        let id = desk.setup(10).tabs().find(|t| t.name == "Mine").unwrap().id;
        desk.changes(10, |s| s.tab_mut(id).unwrap().name = "Played".into());
        // Another change here, before the page knows.
        let mut next = later.clone();
        next.now.options[2] = true;
        next.is_written = false;
        next.instead_of(later);
        desk.done(&mut next);
        assert_eq!(
            (&desk.tabs(10)[1][..], desk.setup(10).options[2]),
            ("Played", true)
        );
    }
}
