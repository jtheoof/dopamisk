//! The Sync page's state and logic, with no UI toolkit: copy the main
//! character's settings to the other characters, copy graphics between
//! launcher settings profiles, map characters to their EVE accounts, and
//! the backups made before each write. The file work is done by
//! `crate::eve_settings`; the view (`panel::screens::eve_settings::sync`)
//! shows a `SyncTab` and sends it `SyncMsg`s.
//!
//! Characters, accounts and profiles are three different things here: a
//! character's own settings (`core_char_`) are per character, keybinds
//! and general settings (`core_user_`) are per account and shared by the
//! account's characters, and each account runs with a launcher settings
//! profile (a folder with its own copy of both, and its own graphics).
//!
//! Work that reads or writes many files (scans, plans, Apply, Undo,
//! Restore) comes back from `update` as a `Job`. The caller runs it
//! off the UI thread and hands its `Done` to `finish`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::eve_settings::accounts::{Account, Accounts};
use crate::eve_settings::backup::{self, Backup, Store, MAX_KEEP};
use crate::eve_settings::choose::{Channel, Group, Own};
use crate::eve_settings::detect::{self, Detected, Snapshot};
use crate::eve_settings::graphics::{self, GraphicsPlan};
use crate::eve_settings::later::{self, Later, Shelf};
use crate::eve_settings::layout::{Layout, DEFAULT_PROFILE};
use crate::eve_settings::sync::{self, Applied, ChannelRule, Plan, Scan, Undone};

/// How long Detect waits after the last client closed before looking at
/// what was saved, to let the last writes land.
const DETECT_SETTLE: Duration = Duration::from_secs(2);

/// How long sync after stop waits for every client to close. The daemon
/// sends SIGTERM to survivors after 10 s, so this is generous.
const STOP_TIMEOUT: Duration = Duration::from_secs(60);

pub const NOTHING_TO_COPY: &str = "Nothing to copy.";

#[derive(Debug, Clone)]
pub enum SyncMsg {
    Rescan,
    DirChanged(String),
    DirSubmit,
    DirReset,
    TargetToggled(String, bool),
    AllTargets(bool),
    /// Copy these, or leave each one's own.
    GroupsToggled(Vec<Group>, bool),
    /// Whether these characters get a channel of the main's.
    ChannelToggled(Channel, Vec<String>, bool),
    /// Copy these too, though they're each character's own, or don't.
    OwnToggled(Vec<Own>, bool),
    FixTagsToggled(bool),
    Preview,
    Apply,
    Undo,
    /// Don't undo, now that it's said what else that takes back.
    DontUndo,
    /// The number of EVE clients running, counted every second by the
    /// panel, off its UI thread: it scans every process.
    Clients(usize),
    StopClients,
    /// The tray's Stop EVE Clients was used.
    ClientsStopping,
    AfterStopToggled(bool),
    GfxFrom(String),
    GfxTo(String),
    GfxPreview,
    GfxApply,
    GfxUndo,
    DetectStart,
    DetectCancel,
    DetectName(String),
    DetectSave,
    AccountName(u64, String),
    AccountProfile(u64, String),
    AccountRemove(u64),
    BackupsKeep(usize),
    RestorePick(BackupChoice),
    RestoreApply,
    RestoreUndo,
    AccountAddCharacter(u64, String),
    CharacterUnassign(String),
    AddAccount(u64),
    /// Save this overview when every client has closed, instead of the one of
    /// the same account that waits, if one does.
    Later(Box<Later>),
    /// Don't, for this account.
    NotLater(u64),
}

impl SyncMsg {
    /// Whether it changes who's on which account, or what one is called.
    pub fn changes_accounts(&self) -> bool {
        use SyncMsg::*;
        matches!(
            self,
            DetectSave
                | AccountName(..)
                | AccountProfile(..)
                | AccountRemove(_)
                | AccountAddCharacter(..)
                | CharacterUnassign(_)
                | AddAccount(_)
        )
    }
}

pub enum DetectState {
    Idle,
    /// Waiting for a client to start; the files as they were before.
    Waiting(Snapshot),
    Running(Snapshot),
    /// Every client closed at this time; waiting for the files to settle.
    Settling(Snapshot, Instant),
    /// A job is looking at what was saved.
    Reading,
    Found(Detected),
    Failed(String),
}

pub enum AutoSync {
    Idle,
    /// Asked the clients to stop at this time; waiting for them to close.
    Waiting(Instant),
    /// Every client closed at this time; waiting for the files to settle.
    Settling(Instant),
    /// The sync is running.
    Syncing,
}

/// Where an overview is that waits for the clients to close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LaterStep {
    Waiting,
    /// Every client closed at this time; waiting for the files to settle.
    Settling(Instant),
    Writing,
}

/// What an Undo is of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Undoes {
    Settings,
    Graphics,
    Restore,
}

pub struct SyncTab {
    /// The overviews to save when every client has closed, or that couldn't
    /// be, each of another account.
    pub later: Vec<Later>,
    pub later_step: LaterStep,
    /// Where they're kept, and how often they changed: see [`Self::keeping`].
    shelf: Shelf,
    pub later_changes: u64,
    /// One was added or dropped: that's written at once.
    pub keeps_now: bool,
    /// The Undo that was pressed and what else it would take back.
    pub asks: Option<(Undoes, Vec<PathBuf>)>,
    /// Another page writes: what waits for its moment waits on.
    pub held: bool,
    /// What became of them, until that's taken to be shown.
    pub later_done: Option<(Result<String, String>, Option<Applied>)>,
    pub accounts: Accounts,
    /// Why the accounts file couldn't be read or written.
    pub accounts_error: Option<String>,
    /// `None` until the tab is first opened.
    pub scan: Option<Result<Scan, String>>,
    /// The main's channels there is a choice of, as of the scan.
    pub channels: Result<Vec<Channel>, String>,
    /// The parts of what's each character's own are listed.
    pub own_open: bool,
    /// The settings-folder text input.
    pub dir_input: String,
    pub plan: Option<Result<Plan, String>>,
    /// The outcome of the last Apply / Undo.
    pub result: Option<Result<String, String>>,
    pub applied: Option<Applied>,
    pub gfx_from: Option<String>,
    pub gfx_to: Option<String>,
    pub gfx_plan: Option<Result<GraphicsPlan, String>>,
    pub gfx_result: Option<Result<String, String>>,
    pub gfx_applied: Option<Applied>,
    /// Newest first.
    pub backups: Vec<Backup>,
    /// The backup folder picked to restore.
    pub restore_pick: Option<PathBuf>,
    pub restore_result: Option<Result<String, String>>,
    pub restore_applied: Option<Applied>,
    pub detect: DetectState,
    pub detect_name: String,
    pub detect_error: Option<String>,
    /// Running EVE clients, polled while the tab is open.
    pub clients: usize,
    pub auto: AutoSync,
    /// What the job being run does, while one runs.
    pub busy: Option<&'static str>,
    /// Whether that job writes EVE's settings.
    writes: bool,
    /// Whether the job has run long enough to show it (see `show_busy`).
    pub busy_shown: bool,
    /// Counts the jobs started.
    pub job: u64,
    /// Bumped whenever a plan goes stale, so a plan made before isn't
    /// shown when its job ends.
    generation: u64,
    /// The same for the graphics plan, which other edits don't affect.
    gfx_generation: u64,
}

/// What the caller has to do after `update` or `finish`.
#[must_use]
#[derive(Default)]
pub struct Effect {
    /// The config changed: save config.toml.
    pub saved: bool,
    /// Work to run, then hand its result to `finish`.
    pub job: Option<Job>,
}

impl Effect {
    fn saved() -> Self {
        Effect {
            saved: true,
            job: None,
        }
    }

    fn job(job: Job) -> Self {
        Effect {
            saved: false,
            job: Some(job),
        }
    }
}

/// File work to run off the UI thread.
pub struct Job {
    /// What it does, to show while it runs.
    pub label: &'static str,
    /// Whether it writes EVE's settings, and mustn't be cut short.
    writes: bool,
    work: Box<dyn FnOnce() -> Done + Send>,
}

impl Job {
    fn new(label: &'static str, work: impl FnOnce() -> Done + Send + 'static) -> Job {
        Job {
            label,
            writes: false,
            work: Box::new(work),
        }
    }

    fn writing(label: &'static str, work: impl FnOnce() -> Done + Send + 'static) -> Job {
        Job {
            writes: true,
            ..Job::new(label, work)
        }
    }

    pub fn run(self) -> Done {
        (self.work)()
    }
}

/// A job's result, for `finish`.
pub struct Done(DoneKind);

enum DoneKind {
    Scanned {
        scan: Result<Scan, String>,
        channels: Result<Vec<Channel>, String>,
        backups: Vec<Backup>,
        clients: usize,
    },
    Planned(u64, Result<Plan, String>),
    Applied(Result<Applied, String>),
    Undone(Result<Undone, String>),
    GfxPlanned(u64, Result<GraphicsPlan, String>),
    /// With the backups as they are after it.
    GfxApplied(Result<Applied, String>, Vec<Backup>),
    GfxUndone(Result<Undone, String>, Vec<Backup>),
    Restored {
        when: String,
        result: Result<Option<Applied>, String>,
    },
    RestoreUndone(Result<Undone, String>),
    /// The clients running, and the files as they were before Detect.
    DetectReady(usize, Snapshot),
    Detected(Result<Detected, String>),
    AutoSynced(Result<Synced, String>),
    Later(Vec<(Later, later::Outcome)>),
}

/// What sync after stop did.
struct Synced {
    summary: String,
    applied: Option<Applied>,
    /// See [`left_out`].
    left_out: Vec<String>,
}

impl SyncTab {
    pub fn new(config: &Config) -> Self {
        let (accounts, accounts_error) = match Accounts::load() {
            Ok(a) => (a, None),
            Err(e) => (Accounts::default(), Some(e)),
        };
        let mut s = Self::with_accounts(config, accounts, accounts_error);
        let (kept, unreadable) = later::load(&s.shelf.file);
        let unreadable = unreadable.map(|e| {
            let e = format!("Not all overviews that waited to be saved can be read: {e}");
            eprintln!("{e}");
            (Err(e), None)
        });
        // Said again, with the Undo of what was written.
        let why = |l: &Later| {
            let why = not_saved(l, &s.accounts, l.problem.as_ref()?);
            Some((Err(why), l.written()))
        };
        let all = unreadable.into_iter().chain(kept.iter().filter_map(why));
        s.later_done = together(all.collect());
        s.later = kept;
        s
    }

    fn with_accounts(config: &Config, accounts: Accounts, accounts_error: Option<String>) -> Self {
        SyncTab {
            later: Vec::new(),
            later_step: LaterStep::Waiting,
            shelf: Shelf::at(later::file()),
            later_changes: 0,
            held: false,
            later_done: None,
            keeps_now: false,
            asks: None,
            accounts,
            accounts_error,
            scan: None,
            channels: Ok(Vec::new()),
            own_open: false,
            dir_input: config
                .eve_settings_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            plan: None,
            result: None,
            applied: None,
            gfx_from: None,
            gfx_to: None,
            gfx_plan: None,
            gfx_result: None,
            gfx_applied: None,
            backups: Vec::new(),
            restore_pick: None,
            restore_result: None,
            restore_applied: None,
            detect: DetectState::Idle,
            detect_name: String::new(),
            detect_error: None,
            clients: 0,
            auto: AutoSync::Idle,
            busy: None,
            writes: false,
            busy_shown: false,
            job: 0,
            generation: 0,
            gfx_generation: 0,
        }
    }

    /// Whether Detect is watching a session (and needs the client poll
    /// even while another tab is shown).
    pub fn detecting(&self) -> bool {
        matches!(
            self.detect,
            DetectState::Waiting(_)
                | DetectState::Running(_)
                | DetectState::Settling(..)
                | DetectState::Reading
        )
    }

    /// Whether something needs the client poll even while another tab
    /// (or no window) is shown: Detect, or sync after stop.
    pub fn watching(&self) -> bool {
        self.detecting() || !matches!(self.auto, AutoSync::Idle) || self.waits()
    }

    /// Whether an overview waits for the clients to close.
    pub fn waits(&self) -> bool {
        self.later.iter().any(Later::waits)
    }

    /// Write to their file what waits now: not on the UI thread, and not
    /// each time. What's written later on stays, whichever is done first.
    pub fn keeping(&self) -> impl FnOnce() -> Result<(), String> + Send + 'static {
        let (shelf, all, changes) = (self.shelf.clone(), self.later.clone(), self.later_changes);
        move || shelf.keep(&all, changes)
    }

    /// These files have again what they had before: what was saved in them
    /// isn't there any more.
    pub fn put_back(&mut self, undone: &Applied) {
        let files: Vec<PathBuf> = undone.files().cloned().collect();
        let mut any = false;
        for later in &mut self.later {
            any |= later.put_back(&files);
        }
        self.later_changes += u64::from(any);
        self.keeps_now |= any;
    }

    /// What was agreed to be taken back too, by this Undo.
    fn agreed(&mut self, of: Undoes) -> Vec<PathBuf> {
        let asked = self.asks.take().filter(|(its, _)| *its == of);
        asked.map(|(_, files)| files).unwrap_or_default()
    }

    /// That couldn't be done.
    pub fn not_kept(&mut self, why: &str) {
        let e = format!("It only waits while Dopamisk runs: it can't be kept: {why}");
        self.later_done = Some((Err(e), None));
    }

    /// The files were written by something else since: nothing here can be
    /// taken back alone any more.
    pub fn forget_undo(&mut self) {
        self.asks = None;
        (self.applied, self.result) = (None, None);
        (self.gfx_applied, self.gfx_result) = (None, None);
        (self.restore_applied, self.restore_result) = (None, None);
    }

    pub fn scan(&self) -> Option<&Scan> {
        self.scan.as_ref()?.as_ref().ok()
    }

    pub fn layout(&self) -> Option<&Layout> {
        self.scan().map(|s| &s.layout)
    }

    /// Scan the settings folder again (a job).
    fn rescan(&mut self, config: &Config) -> Job {
        self.stale();
        self.gfx_plan = None;
        let dir = config.eve_settings_dir.clone();
        let main = main_of(config).map(String::from);
        let accounts = self.accounts.clone();
        self.start(Job::new("Scanning the EVE settings…", move || {
            let scan = Layout::discover(dir.as_deref()).map(Scan::new);
            let found = (scan.as_ref().ok()).and_then(|s| Some((s, s.id_of(main.as_deref()?)?)));
            Done(DoneKind::Scanned {
                channels: found.map_or(Ok(Vec::new()), |(scan, main)| {
                    sync::channels(scan, &accounts, main)
                }),
                scan,
                backups: backup::list(&backup::root()),
                clients: crate::eve_match::running_client_pids().len(),
            })
        }))
    }

    fn scanned(&mut self, config: &Config, scan: Result<Scan, String>, backups: Vec<Backup>) {
        self.scan = Some(scan);
        self.set_backups(backups);
        let profiles = self.scan().map(|s| s.profiles.clone()).unwrap_or_default();
        let valid = |p: &Option<String>| p.as_ref().is_some_and(|p| profiles.contains(p));
        if !valid(&self.gfx_from) {
            let main_profile = main_of(config)
                .and_then(|m| self.accounts.of(m))
                .map(|a| a.profile_name().to_string());
            self.gfx_from = main_profile
                .filter(|p| profiles.contains(p))
                .or_else(|| profiles.first().cloned());
        }
        if !valid(&self.gfx_to) || self.gfx_to == self.gfx_from {
            self.gfx_to = profiles
                .iter()
                .find(|p| Some(*p) != self.gfx_from.as_ref())
                .cloned();
        }
    }

    fn set_backups(&mut self, backups: Vec<Backup>) {
        self.backups = backups;
        if !self
            .backups
            .iter()
            .any(|b| Some(&b.dir) == self.restore_pick.as_ref())
        {
            self.restore_pick = None;
        }
    }

    /// The plan, if one was made, is out of date.
    fn stale(&mut self) {
        self.plan = None;
        self.generation += 1;
    }

    /// The accounts as saved elsewhere; plans made before are stale.
    pub fn accounts_are(&mut self, accounts: Accounts) {
        self.accounts = accounts;
        self.accounts_error = None;
        self.stale();
    }

    /// Save the accounts after an edit; plans made before are stale.
    fn accounts_changed(&mut self) {
        self.accounts_error = self.accounts.save().err();
        self.stale();
    }

    /// The running job, if it writes EVE's settings: not to be cut short
    /// by closing the window.
    pub fn writing(&self) -> Option<&'static str> {
        self.busy.filter(|_| self.writes)
    }

    fn start(&mut self, job: Job) -> Job {
        self.busy = Some(job.label);
        self.writes = job.writes;
        if job.writes {
            self.asks = None;
        }
        self.busy_shown = false;
        self.job += 1;
        job
    }

    /// Show that job number `job` runs, if it still does. The view calls
    /// it a moment after the job started: most are over by then, and the
    /// buttons shouldn't flicker for those.
    pub fn show_busy(&mut self, job: u64) -> bool {
        self.busy_shown = self.busy.is_some() && self.job == job;
        self.busy_shown
    }
}

/// The main character, if it is in the cycle list.
pub fn main_of(config: &Config) -> Option<&str> {
    let main = config.main_character.as_deref()?;
    config
        .characters
        .iter()
        .find(|c| c.eq_ignore_ascii_case(main))
        .map(String::as_str)
}

/// Where backups go, how many are kept, and the main to note in them.
fn store(config: &Config) -> Store {
    Store {
        main: config.main_character.clone(),
        ..config.sync.backups()
    }
}

/// A backup in the Restore list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupChoice {
    pub dir: PathBuf,
    pub label: String,
}

impl BackupChoice {
    pub fn of(b: &Backup) -> Self {
        let main = b.main.as_deref().unwrap_or("main unknown");
        BackupChoice {
            dir: b.dir.clone(),
            label: format!("{} · {main} · {}", b.when(), b.reason),
        }
    }
}

impl std::fmt::Display for BackupChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// The cycle list without the main: the characters settings go to.
pub fn target_names(config: &Config) -> impl Iterator<Item = &String> {
    let main = main_of(config).map(str::to_lowercase);
    config
        .characters
        .iter()
        .filter(move |c| Some(c.to_lowercase()) != main)
}

/// A character settings can go to.
pub struct Target {
    pub name: String,
    /// Its settings were found, so it can be ticked.
    pub enabled: bool,
    pub ticked: bool,
}

pub fn targets(config: &Config, scan: &Scan) -> Vec<Target> {
    let all = target_names(config).map(|name| {
        let enabled = scan.id_of(name).is_some();
        Target {
            name: name.clone(),
            enabled,
            ticked: enabled && !config.sync.skips(name),
        }
    });
    all.collect()
}

/// Those ticked whose settings can't be found: no file is known to be theirs,
/// as they never logged in here, or nothing tells their ID.
fn left_out(config: &Config, scan: &Scan) -> Vec<String> {
    target_names(config)
        .filter(|n| !config.sync.skips(n) && scan.id_of(n).is_none())
        .cloned()
        .collect()
}

/// After what a sync did. Empty if nobody was left out.
fn left_out_note(names: &[String]) -> String {
    match names {
        [] => String::new(),
        _ => format!(
            " Left out, as no settings were found: {}.",
            names.join(", ")
        ),
    }
}

/// The From line after the main's name: its account and profile.
pub fn main_details(s: &SyncTab, main: &str) -> String {
    match s.accounts.of(main) {
        Some(a) => format!("account {} · profile {}", a.label(), a.profile_name()),
        None => "account unknown (map it under Accounts)".into(),
    }
}

/// The profiles known: the scan's, or just Default before a scan.
pub fn profiles(s: &SyncTab) -> Vec<String> {
    s.scan()
        .map(|sc| sc.profiles.clone())
        .unwrap_or_else(|| vec![DEFAULT_PROFILE.to_string()])
}

/// The profiles an account can pick: every profile, and its own even if
/// it's gone.
pub fn profile_options(profiles: &[String], account: &Account) -> Vec<String> {
    let mut opts = profiles.to_vec();
    if !opts
        .iter()
        .any(|p| p.eq_ignore_ascii_case(account.profile_name()))
    {
        opts.push(account.profile_name().to_string());
    }
    opts
}

/// Characters not on any account yet: the cycle list and every
/// character with settings, sorted.
pub fn free_characters(config: &Config, s: &SyncTab) -> Vec<String> {
    let mut free: Vec<String> = Vec::new();
    let known = config.characters.iter().cloned().chain(
        s.scan()
            .map(|sc| {
                sc.characters
                    .iter()
                    .filter_map(|id| sc.names.get(id).cloned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    for c in known {
        if s.accounts.of(&c).is_none() && !free.iter().any(|f| f.eq_ignore_ascii_case(&c)) {
            free.push(c);
        }
    }
    free.sort_by_key(|c| c.to_lowercase());
    free
}

/// Account files no account is listed for: (account ID, file shown).
pub fn unlisted_accounts(s: &SyncTab) -> Vec<(u64, String)> {
    let Some(scan) = s.scan() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    scan.user_files
        .iter()
        .filter(|(id, _)| s.accounts.get(*id).is_none() && seen.insert(*id))
        .map(|(id, file)| (*id, scan.layout.show(file)))
        .collect()
}

fn build_plan(
    config: &Config,
    scan: &Option<Result<Scan, String>>,
    accounts: &Accounts,
) -> Result<Plan, String> {
    let scan = match scan {
        Some(Ok(scan)) => scan,
        Some(Err(e)) => return Err(e.clone()),
        None => return Err("not scanned yet".into()),
    };
    let main = main_of(config).ok_or("Tick Main on a character in Settings > Characters first.")?;
    let source = scan
        .id_of(main)
        .ok_or_else(|| format!("No settings found for {main}: log in with it once."))?;
    let targets: Vec<u64> = target_names(config)
        .filter(|n| !config.sync.skips(n))
        .filter_map(|n| scan.id_of(n))
        .collect();
    let left_out = left_out(config, scan);
    if targets.is_empty() {
        let note = left_out_note(&left_out);
        return Err(format!("No character with settings is ticked.{note}"));
    }
    let options = config.sync.options();
    if !options.copies_characters() && !options.copies_accounts() {
        return Err("Nothing is ticked under What.".into());
    }
    let mut plan = sync::plan(scan, accounts, source, &targets, options)?;
    let skips = left_out.iter();
    (plan.skips).extend(skips.map(|n| format!("{n}: no settings found (log in once)")));
    Ok(plan)
}

/// Whose overview Sync copies, and to whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewSync {
    /// The main and its account.
    pub main: u64,
    pub account: u64,
    /// The characters ticked, and the other accounts they're on.
    pub targets: Vec<u64>,
    pub to: Vec<u64>,
    pub fix_tags: bool,
}

/// None if it doesn't: the overview isn't ticked, there's no main, or no
/// other account gets it.
pub fn overview_sync(config: &Config, scan: &Scan, accounts: &Accounts) -> Option<OverviewSync> {
    if config.sync.leave_out.contains(&Group::Overview) {
        return None;
    }
    // Its account, if that has settings.
    let account_of = |id: u64| {
        let file = scan.user_file(accounts, id)?;
        scan.layout.existing(&file)?;
        Some(accounts.of(scan.names.get(&id)?)?.id)
    };
    let main = scan.id_of(main_of(config)?)?;
    let account = account_of(main)?;
    let (mut targets, mut to) = (Vec::new(), Vec::new());
    for name in target_names(config).filter(|n| !config.sync.skips(n)) {
        let its = scan.id_of(name).and_then(|id| Some((id, account_of(id)?)));
        let Some((id, of)) = its.filter(|(_, of)| *of != account) else {
            continue;
        };
        targets.push(id);
        if !to.contains(&of) {
            to.push(of);
        }
    }
    (!to.is_empty()).then_some(OverviewSync {
        main,
        account,
        targets,
        to,
        fix_tags: config.sync.fix_tags,
    })
}

fn applied_summary(applied: &Applied) -> String {
    format!(
        "Done: {} file(s) replaced, {} created. Every profile was backed up first to {}",
        applied.replaced,
        applied.created,
        applied.backup.dir.display()
    )
}

/// What an Undo that was pressed takes back besides what Dopamisk wrote:
/// everything that was set in the game since, in `files`.
pub fn undo_asks(files: &[PathBuf], scan: Option<&Scan>, accounts: &Accounts) -> String {
    let mut names: Vec<String> = Vec::new();
    let mut overviews = false;
    for file in files {
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let id = |of: &str| stem.strip_prefix(of)?.parse::<u64>().ok();
        let name = if let Some(id) = id("core_user_") {
            overviews = true;
            let its = accounts.get(id).map(|a| a.label());
            its.unwrap_or_else(|| format!("account {id}"))
        } else if let Some(id) = id("core_char_") {
            scan.map_or_else(|| format!("character {id}"), |s| s.name(id))
        } else {
            "the graphics settings".into()
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let names = match names.split_last() {
        Some((last, all)) if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        _ => names.concat(),
    };
    let mut says = format!(
        "The game saved {names} since. Undo Anyway also takes back everything set in the game \
         there since then."
    );
    if overviews {
        says.push_str(" For an overview alone, use Overview > Import From > Before a Change.");
    }
    says
}

fn undone_summary(undone: &Applied) -> String {
    format!(
        "Undone: {} file(s) put back, {} removed.",
        undone.replaced + undone.created,
        undone.removed
    )
}

fn toggle_channel(rules: &mut Vec<ChannelRule>, of: Channel, characters: Vec<String>, on: bool) {
    let at = rules.iter().position(|r| r.id == of.id).unwrap_or_else(|| {
        rules.push(ChannelRule {
            id: of.id,
            name: String::new(),
            skip: Vec::new(),
        });
        rules.len() - 1
    });
    let rule = &mut rules[at];
    rule.name = of.name;
    let named = |c: &String| characters.iter().any(|n| n.eq_ignore_ascii_case(c));
    rule.skip.retain(|c| !named(c));
    if !on {
        rule.skip.extend(characters);
    }
    if rules[at].skip.is_empty() {
        rules.remove(at);
    }
}

/// Handle a message. A choice saved to config.toml makes the plan stale.
pub fn update(config: &mut Config, s: &mut SyncTab, msg: SyncMsg) -> Effect {
    let saved = |s: &mut SyncTab| {
        s.stale();
        Effect::saved()
    };
    // Messages that start a job do nothing while one runs.
    let starts_job = matches!(
        msg,
        SyncMsg::Rescan
            | SyncMsg::DirSubmit
            | SyncMsg::DirReset
            | SyncMsg::Preview
            | SyncMsg::Apply
            | SyncMsg::Undo
            | SyncMsg::GfxPreview
            | SyncMsg::GfxApply
            | SyncMsg::GfxUndo
            | SyncMsg::RestoreApply
            | SyncMsg::RestoreUndo
            // Not a job, but its snapshot would catch a job's writes.
            | SyncMsg::DetectStart
    );
    if starts_job && s.busy.is_some() {
        return Effect::default();
    }
    match msg {
        SyncMsg::Rescan => Effect::job(s.rescan(config)),
        SyncMsg::DirChanged(v) => {
            s.dir_input = v;
            Effect::default()
        }
        SyncMsg::DirSubmit => {
            let v = s.dir_input.trim();
            config.eve_settings_dir = (!v.is_empty()).then(|| PathBuf::from(v));
            Effect {
                saved: true,
                job: Some(s.rescan(config)),
            }
        }
        SyncMsg::DirReset => {
            s.dir_input.clear();
            config.eve_settings_dir = None;
            Effect {
                saved: true,
                job: Some(s.rescan(config)),
            }
        }
        SyncMsg::TargetToggled(name, on) => {
            config.sync.skip.retain(|n| !n.eq_ignore_ascii_case(&name));
            if !on {
                config.sync.skip.push(name);
            }
            saved(s)
        }
        SyncMsg::AllTargets(on) => {
            config.sync.skip = if on {
                Vec::new()
            } else {
                target_names(config).cloned().collect()
            };
            saved(s)
        }
        SyncMsg::GroupsToggled(groups, on) => {
            config.sync.leave_out.retain(|g| !groups.contains(g));
            if !on {
                config.sync.leave_out.extend(groups);
            }
            saved(s)
        }
        SyncMsg::ChannelToggled(channel, characters, on) => {
            toggle_channel(&mut config.sync.channels, channel, characters, on);
            saved(s)
        }
        SyncMsg::OwnToggled(parts, on) => {
            config.sync.own.retain(|o| !parts.contains(o));
            if on {
                config.sync.own.extend(parts);
            }
            saved(s)
        }
        SyncMsg::FixTagsToggled(v) => {
            config.sync.fix_tags = v;
            saved(s)
        }
        SyncMsg::AfterStopToggled(v) => {
            config.sync.after_stop = v;
            if !v && !matches!(s.auto, AutoSync::Syncing) {
                s.auto = AutoSync::Idle;
            }
            saved(s)
        }
        SyncMsg::ClientsStopping => {
            arm_after_stop(config, s);
            Effect::default()
        }
        SyncMsg::Preview => {
            s.result = None;
            // The plan shown stays until this one comes; Apply does
            // nothing while a job runs.
            s.generation += 1;
            let (generation, config, scan, accounts) = (
                s.generation,
                config.clone(),
                s.scan.clone(),
                s.accounts.clone(),
            );
            Effect::job(s.start(Job::new("Making the plan…", move || {
                Done(DoneKind::Planned(
                    generation,
                    build_plan(&config, &scan, &accounts),
                ))
            })))
        }
        SyncMsg::Apply => {
            let (Some(Ok(plan)), Some(layout)) = (&s.plan, s.layout()) else {
                return Effect::default();
            };
            let (staged, root, store) = (plan.staged.clone(), layout.root.clone(), store(config));
            Effect::job(s.start(Job::writing("Copying the settings…", move || {
                Done(DoneKind::Applied(sync::apply(
                    &staged,
                    &root,
                    "copy settings",
                    &store,
                )))
            })))
        }
        SyncMsg::Undo => {
            let Some(applied) = s.applied.clone() else {
                return Effect::default();
            };
            let (store, agreed) = (store(config), s.agreed(Undoes::Settings));
            Effect::job(s.start(Job::writing("Undoing…", move || {
                let undone = sync::undo_if(&applied, &store, &agreed);
                Done(DoneKind::Undone(undone))
            })))
        }
        SyncMsg::DontUndo => {
            s.asks = None;
            Effect::default()
        }
        SyncMsg::Clients(clients) => {
            s.clients = clients;
            if let Some(job) = step_detect(s) {
                return Effect::job(job);
            }
            // Before the other sync, which could copy over what this one reads.
            if let Some(job) = step_later(config, s) {
                return Effect::job(job);
            }
            step_after_stop(config, s)
        }
        // While it's written it's too late.
        SyncMsg::Later(_) | SyncMsg::NotLater(_) if s.later_step == LaterStep::Writing => {
            Effect::default()
        }
        SyncMsg::Later(mut later) => {
            let before = s.later.iter().position(|l| l.account == later.account);
            // One that waits already changes with each letter that's typed.
            s.keeps_now |= !before.is_some_and(|at| s.later[at].waits());
            if let Some(before) = before {
                later.instead_of(s.later.remove(before));
            }
            s.later.push(*later);
            s.later_changes += 1;
            Effect::default()
        }
        SyncMsg::NotLater(account) => {
            let its = s.later.iter().find(|l| l.account == account);
            if let Some(written) = its.filter(|l| l.waits()).and_then(Later::written) {
                let says = "Cancelled. A part of it was written already.";
                s.later_done = Some((Ok(says.into()), Some(written)));
            }
            s.later.retain(|l| l.account != account);
            s.later_changes += 1;
            s.keeps_now = true;
            Effect::default()
        }
        SyncMsg::StopClients => {
            match crate::daemon::send_command("stop-clients") {
                Ok(()) => arm_after_stop(config, s),
                Err(e) => {
                    s.result = Some(Err(format!(
                        "Couldn't ask the daemon to stop the clients: {e:#}"
                    )))
                }
            }
            Effect::default()
        }
        SyncMsg::GfxFrom(p) => {
            s.gfx_from = Some(p);
            s.gfx_plan = None;
            s.gfx_generation += 1;
            Effect::default()
        }
        SyncMsg::GfxTo(p) => {
            s.gfx_to = Some(p);
            s.gfx_plan = None;
            s.gfx_generation += 1;
            Effect::default()
        }
        SyncMsg::GfxPreview => {
            s.gfx_result = None;
            let (Some(layout), Some(from), Some(to)) =
                (s.layout().cloned(), s.gfx_from.clone(), s.gfx_to.clone())
            else {
                s.gfx_plan = Some(Err(if s.layout().is_none() {
                    "EVE settings not found.".into()
                } else {
                    "Pick two profiles.".into()
                }));
                return Effect::default();
            };
            let generation = s.gfx_generation;
            Effect::job(s.start(Job::new("Comparing the graphics…", move || {
                Done(DoneKind::GfxPlanned(
                    generation,
                    graphics::plan(&layout, &from, &to),
                ))
            })))
        }
        SyncMsg::GfxApply => {
            let (Some(Ok(plan)), Some(layout)) = (&s.gfx_plan, s.layout()) else {
                return Effect::default();
            };
            let reason = format!("copy graphics from {} to {}", plan.from, plan.to);
            let (staged, root, store) = (plan.staged.clone(), layout.root.clone(), store(config));
            Effect::job(s.start(Job::writing("Copying the graphics…", move || {
                let result = sync::apply(&staged, &root, &reason, &store);
                Done(DoneKind::GfxApplied(result, backup::list(&backup::root())))
            })))
        }
        SyncMsg::GfxUndo => {
            let Some(applied) = s.gfx_applied.clone() else {
                return Effect::default();
            };
            let (store, agreed) = (store(config), s.agreed(Undoes::Graphics));
            Effect::job(s.start(Job::writing("Undoing…", move || {
                let result = sync::undo_if(&applied, &store, &agreed);
                Done(DoneKind::GfxUndone(result, backup::list(&backup::root())))
            })))
        }
        SyncMsg::DetectStart => {
            s.detect_error = None;
            let Some(layout) = s.layout().cloned() else {
                s.detect = DetectState::Failed("EVE settings not found.".into());
                return Effect::default();
            };
            // The last answer stays until this one comes.
            Effect::job(s.start(Job::new("Looking at the settings files…", move || {
                let clients = crate::eve_match::running_client_pids().len();
                Done(DoneKind::DetectReady(clients, detect::snapshot(&layout)))
            })))
        }
        SyncMsg::DetectCancel => {
            s.detect = DetectState::Idle;
            Effect::default()
        }
        SyncMsg::DetectName(v) => {
            s.detect_name = v;
            Effect::default()
        }
        SyncMsg::DetectSave => {
            let DetectState::Found(d) = &s.detect else {
                return Effect::default();
            };
            let names: Vec<String> = d.characters.iter().filter_map(|(_, n)| n.clone()).collect();
            match s
                .accounts
                .record(d.account, &s.detect_name, &d.profile, &names)
            {
                Ok(()) => {
                    s.detect = DetectState::Idle;
                    s.detect_name.clear();
                    s.accounts_changed();
                }
                Err(e) => s.detect_error = Some(e),
            }
            Effect::default()
        }
        SyncMsg::AccountName(id, name) => {
            if let Some(a) = s.accounts.list.iter_mut().find(|a| a.id == id) {
                a.name = name.trim_start().to_string();
            }
            let dup = s.accounts.list.iter().any(|a| {
                a.id != id
                    && !a.name.is_empty()
                    && s.accounts
                        .get(id)
                        .is_some_and(|me| me.name.eq_ignore_ascii_case(&a.name))
            });
            if dup {
                s.accounts_error = Some("Two accounts have the same name.".into());
                s.stale();
            } else {
                s.accounts_changed();
            }
            Effect::default()
        }
        SyncMsg::AccountProfile(id, p) => {
            s.accounts.set_profile(id, &p);
            s.accounts_changed();
            Effect::default()
        }
        SyncMsg::BackupsKeep(n) => {
            config.sync.backups = n.clamp(1, MAX_KEEP);
            Effect::saved()
        }
        SyncMsg::RestorePick(c) => {
            s.restore_pick = Some(c.dir);
            s.restore_result = None;
            Effect::default()
        }
        SyncMsg::RestoreApply => {
            let Some(b) = s
                .backups
                .iter()
                .find(|b| Some(&b.dir) == s.restore_pick.as_ref())
                .cloned()
            else {
                return Effect::default();
            };
            let store = store(config);
            Effect::job(s.start(Job::writing("Restoring…", move || {
                let when = b.when();
                let result = backup::plan_restore(&b, None).and_then(|plan| {
                    if plan.is_empty() {
                        return Ok(None);
                    }
                    let reason = format!("restore of {when}");
                    sync::apply(&plan.staged, &b.settings, &reason, &store).map(Some)
                });
                Done(DoneKind::Restored { when, result })
            })))
        }
        SyncMsg::RestoreUndo => {
            let Some(applied) = s.restore_applied.clone() else {
                return Effect::default();
            };
            let (store, agreed) = (store(config), s.agreed(Undoes::Restore));
            Effect::job(s.start(Job::writing("Undoing…", move || {
                let undone = sync::undo_if(&applied, &store, &agreed);
                Done(DoneKind::RestoreUndone(undone))
            })))
        }
        SyncMsg::AccountRemove(id) => {
            s.accounts.remove(id);
            s.accounts_changed();
            Effect::default()
        }
        SyncMsg::AccountAddCharacter(id, c) => {
            s.accounts.assign(id, &c);
            s.accounts_changed();
            Effect::default()
        }
        SyncMsg::CharacterUnassign(c) => {
            s.accounts.unassign(&c);
            s.accounts_changed();
            Effect::default()
        }
        SyncMsg::AddAccount(id) => {
            s.accounts.add(id);
            // Its profile: where its file is.
            if let Some(scan) = s.scan() {
                if let Some((_, f)) = scan.user_files.iter().find(|(a, _)| *a == id) {
                    let profile = scan
                        .layout
                        .profile_of(f.parent().unwrap_or(&scan.layout.root));
                    s.accounts.set_profile(id, &profile);
                }
            }
            s.accounts_changed();
            Effect::default()
        }
    }
}

/// Take a job's result. May start another job (a scan after a write).
pub fn finish(config: &Config, s: &mut SyncTab, done: Done) -> Effect {
    s.busy = None;
    s.writes = false;
    let shown = std::mem::take(&mut s.busy_shown);
    let mut rescan = false;
    match done.0 {
        DoneKind::Scanned {
            scan,
            channels,
            backups,
            clients,
        } => {
            s.clients = clients;
            s.channels = channels;
            s.scanned(config, scan, backups);
        }
        DoneKind::Planned(generation, plan) => {
            if generation == s.generation {
                s.plan = Some(plan);
            }
        }
        DoneKind::Applied(result) => match result {
            Ok(applied) => {
                let left_out = s.scan().map(|scan| left_out(config, scan));
                let note = left_out_note(&left_out.unwrap_or_default());
                s.result = Some(Ok(applied_summary(&applied) + &note));
                s.applied = Some(applied);
                rescan = true;
            }
            Err(e) => s.result = Some(Err(e)),
        },
        DoneKind::Undone(result) => match result {
            Ok(Undone::Asks(files)) => s.asks = Some((Undoes::Settings, files)),
            Ok(Undone::Done(undone)) => {
                s.put_back(&undone);
                s.result = Some(Ok(undone_summary(&undone)));
                s.applied = None;
                rescan = true;
            }
            Err(e) => s.result = Some(Err(e)),
        },
        DoneKind::GfxPlanned(generation, plan) => {
            if generation == s.gfx_generation {
                s.gfx_plan = Some(plan);
            }
        }
        DoneKind::GfxApplied(result, backups) => match result {
            Ok(applied) => {
                s.gfx_result = Some(Ok(applied_summary(&applied)));
                s.gfx_applied = Some(applied);
                s.gfx_plan = None;
                s.set_backups(backups);
            }
            Err(e) => s.gfx_result = Some(Err(e)),
        },
        DoneKind::GfxUndone(result, backups) => match result {
            Ok(Undone::Asks(files)) => s.asks = Some((Undoes::Graphics, files)),
            Ok(Undone::Done(_)) => {
                s.gfx_result = Some(Ok("Undone.".into()));
                s.gfx_applied = None;
                s.gfx_plan = None;
                s.set_backups(backups);
            }
            Err(e) => s.gfx_result = Some(Err(e)),
        },
        DoneKind::Restored { when, result } => match result {
            Ok(None) => {
                s.restore_result = Some(Ok(format!(
                    "Nothing to restore: the settings are as they were on {when}."
                )))
            }
            Ok(Some(applied)) => {
                s.put_back(&applied);
                s.restore_result = Some(Ok(format!(
                    "Restored the backup of {when}: {} file(s) put back, {} removed. \
                     The settings before were backed up first.",
                    applied.replaced + applied.created,
                    applied.removed
                )));
                s.restore_applied = Some(applied);
                rescan = true;
            }
            Err(e) => s.restore_result = Some(Err(e)),
        },
        DoneKind::RestoreUndone(result) => match result {
            Ok(Undone::Asks(files)) => s.asks = Some((Undoes::Restore, files)),
            Ok(Undone::Done(undone)) => {
                s.put_back(&undone);
                s.restore_result = Some(Ok(undone_summary(&undone)));
                s.restore_applied = None;
                rescan = true;
            }
            Err(e) => s.restore_result = Some(Err(e)),
        },
        DoneKind::DetectReady(clients, before) => {
            s.clients = clients;
            s.detect = if clients > 0 {
                DetectState::Failed(
                    "Close every EVE client first, then press Detect Account again.".into(),
                )
            } else {
                DetectState::Waiting(before)
            };
        }
        DoneKind::Detected(result) => {
            // Unless it was cancelled meanwhile.
            if matches!(s.detect, DetectState::Reading) {
                s.detect = match result {
                    Ok(d) => {
                        s.detect_name = s
                            .accounts
                            .get(d.account)
                            .map(|a| a.name.clone())
                            .unwrap_or_default();
                        DetectState::Found(d)
                    }
                    Err(e) => DetectState::Failed(e),
                };
            }
        }
        DoneKind::AutoSynced(result) => {
            s.auto = AutoSync::Idle;
            // Rescan even when it failed, as the tab did before.
            rescan = true;
            finish_after_stop(s, result);
        }
        DoneKind::Later(went) => {
            s.later_step = LaterStep::Waiting;
            rescan = true;
            finish_later(s, went);
        }
    }
    if rescan {
        let job = s.rescan(config);
        // Straight on: what shows that a job runs stays as it is.
        s.busy_shown = shown;
        Effect::job(job)
    } else {
        Effect::default()
    }
}

/// Move the overviews that wait on with the client count.
fn step_later(config: &Config, s: &mut SyncTab) -> Option<Job> {
    // Detect looks at what a session saves: that's not to be mixed with this.
    if !s.waits() || s.detecting() {
        return None;
    }
    s.later_step = match s.later_step {
        LaterStep::Writing => LaterStep::Writing,
        _ if s.clients > 0 => LaterStep::Waiting,
        LaterStep::Waiting => LaterStep::Settling(Instant::now()),
        // Another job runs: try again at the next poll.
        LaterStep::Settling(at) if at.elapsed() < later::SETTLE || s.busy.is_some() || s.held => {
            LaterStep::Settling(at)
        }
        LaterStep::Settling(_) => {
            let waits = s.later.iter().filter(|l| l.waits());
            let mut all: Vec<Later> = waits.cloned().collect();
            s.later_step = LaterStep::Writing;
            s.stale();
            let (config, accounts) = (config.clone(), s.accounts.clone());
            let file = s.shelf.file.clone();
            // As they are now: they go on from the file.
            let keep = s.keeping();
            return Some(s.start(Job::writing("Saving the overview…", move || {
                let clients = || crate::eve_match::running_client_pids().len();
                let store = store(&config);
                if let Err(e) = keep() {
                    // It says so itself if it can't go on without.
                    eprintln!("Can't keep the overviews to save: {e}");
                }
                let went = later::run_all(&mut all, &file, &config, &accounts, &store, &clients);
                Done(DoneKind::Later(all.into_iter().zip(went).collect()))
            })));
        }
    };
    None
}

/// One line, and one Undo, for several.
type Said = (Result<String, String>, Option<Applied>);

fn not_saved(later: &Later, accounts: &Accounts, why: &str) -> String {
    format!(
        "The overview of {} wasn't saved: {why}",
        later.name(accounts)
    )
}

fn together(all: Vec<Said>) -> Option<Said> {
    let well = all.iter().all(|(said, _)| said.is_ok());
    let (said, applied): (Vec<_>, Vec<_>) = all.into_iter().unzip();
    let said: Vec<String> = said.into_iter().map(|s| s.unwrap_or_else(|e| e)).collect();
    let said = Some(said.join(" ")).filter(|s| !s.is_empty())?;
    // The first backup is from before all of it.
    let mut applied: Vec<Applied> = applied.into_iter().flatten().collect();
    applied.sort_by_key(|a| a.backup.order());
    let applied = applied.into_iter().reduce(|mut all, next| {
        all.add(next);
        all
    });
    Some((if well { Ok(said) } else { Err(said) }, applied))
}

/// What the log and the desktop get to know.
fn said_outside(well: bool) -> &'static str {
    match well {
        true => "The overview was saved.",
        false => "The overview wasn't saved: see Settings > EVE.",
    }
}

fn finish_later(s: &mut SyncTab, went: Vec<(Later, later::Outcome)>) {
    let mut done = Vec::new();
    for (mut later, outcome) in went {
        s.later.retain(|l| l.account != later.account);
        match outcome {
            later::Outcome::Wait => s.later.push(later),
            later::Outcome::Done(says, applied) => done.push((Ok(says), applied)),
            later::Outcome::Stopped(e, applied) => {
                done.push((Err(not_saved(&later, &s.accounts, &e)), applied));
                // It can be tried again, or discarded.
                later.problem = Some(e);
                s.later.push(later);
            }
        }
    }
    s.later_changes += 1;
    s.keeps_now = true;
    let Some(done) = together(done) else {
        return;
    };
    // The names of accounts, tabs and filters stay in the window: an account
    // may be called what its owner logs in with.
    let says = said_outside(done.0.is_ok());
    println!("{says}");
    crate::notify::send("Dopamisk", says, crate::notify::Urgency::Normal);
    s.later_done = Some(done);
}

/// Start watching for every client to close, if sync after stop is on.
/// Not during Detect, which needs that session for itself.
fn arm_after_stop(config: &Config, s: &mut SyncTab) {
    if config.sync.after_stop && !s.detecting() {
        s.auto = AutoSync::Waiting(Instant::now());
    }
}

fn step_after_stop(config: &Config, s: &mut SyncTab) -> Effect {
    let clients = s.clients;
    s.auto = match s.auto {
        AutoSync::Idle => AutoSync::Idle,
        AutoSync::Syncing => AutoSync::Syncing,
        AutoSync::Waiting(_) if clients == 0 => AutoSync::Settling(Instant::now()),
        AutoSync::Waiting(at) if at.elapsed() >= STOP_TIMEOUT => {
            finish_after_stop(
                s,
                Err(format!(
                    "{clients} EVE client(s) still running a minute after Stop EVE Clients."
                )),
            );
            AutoSync::Idle
        }
        AutoSync::Waiting(at) => AutoSync::Waiting(at),
        AutoSync::Settling(_) if clients > 0 => {
            finish_after_stop(s, Err("An EVE client started again.".into()));
            AutoSync::Idle
        }
        // Another job runs: try again at the next poll.
        AutoSync::Settling(at)
            if at.elapsed() >= DETECT_SETTLE && s.busy.is_none() && !s.held && !s.waits() =>
        {
            s.auto = AutoSync::Syncing;
            s.stale();
            let (config, accounts) = (config.clone(), s.accounts.clone());
            return Effect::job(s.start(Job::writing("Syncing after stop…", move || {
                Done(DoneKind::AutoSynced(sync_after_stop(&config, &accounts)))
            })));
        }
        AutoSync::Settling(at) => AutoSync::Settling(at),
    };
    Effect::default()
}

/// Scan, plan and apply with the saved choices: the job of sync after
/// stop.
fn sync_after_stop(config: &Config, accounts: &Accounts) -> Result<Synced, String> {
    let scan = Some(Layout::discover(config.eve_settings_dir.as_deref()).map(Scan::new));
    let plan = build_plan(config, &scan, accounts)?;
    let Some(Ok(scan)) = scan else {
        return Err("EVE settings not found.".into());
    };
    let left_out = left_out(config, &scan);
    if plan.is_empty() {
        return Ok(Synced {
            summary: NOTHING_TO_COPY.to_string(),
            applied: None,
            left_out,
        });
    }
    let applied = sync::apply(
        &plan.staged,
        &scan.layout.root,
        "sync after Stop EVE Clients",
        &store(config),
    )?;
    Ok(Synced {
        summary: applied_summary(&applied),
        applied: Some(applied),
        left_out,
    })
}

/// Show what sync after stop did here, in the log, and as a desktop
/// notification (Linux, best effort: the panel may be closed to the tray).
fn finish_after_stop(s: &mut SyncTab, result: Result<Synced, String>) {
    // The notification stays short; the details (backup folder) are in
    // the Sync tab and the log.
    let (body, result) = match result {
        Ok(synced) => {
            let did = match synced.applied {
                Some(_) => "EVE settings have been synced.",
                None => "Nothing to sync.",
            };
            let note = left_out_note(&synced.left_out);
            // One that wrote nothing leaves the last one to undo.
            s.applied = synced.applied.or(s.applied.take());
            (format!("{did}{note}"), Ok(synced.summary + &note))
        }
        Err(e) => (format!("EVE settings were not synced: {e}"), Err(e)),
    };
    match &result {
        Ok(m) => println!("Sync after stop: {m}"),
        Err(e) => eprintln!("Sync after stop failed: {e}"),
    }
    crate::notify::send("Dopamisk", &body, crate::notify::Urgency::Normal);
    s.result = Some(
        result
            .map(|m| format!("Sync after stop: {m}"))
            .map_err(|e| format!("Sync after stop: {e}")),
    );
}

/// Move Detect on with the client count. The job is the last step:
/// looking at what the session saved.
fn step_detect(s: &mut SyncTab) -> Option<Job> {
    let clients = s.clients;
    let state = std::mem::replace(&mut s.detect, DetectState::Idle);
    s.detect = match state {
        DetectState::Waiting(snap) if clients > 0 => DetectState::Running(snap),
        DetectState::Running(snap) if clients == 0 => DetectState::Settling(snap, Instant::now()),
        DetectState::Settling(snap, _) if clients > 0 => DetectState::Running(snap),
        // Another job runs: try again at the next poll.
        DetectState::Settling(snap, at) if at.elapsed() >= DETECT_SETTLE && s.busy.is_none() => {
            let Some(layout) = s.layout().cloned() else {
                s.detect = DetectState::Failed("EVE settings not found.".into());
                return None;
            };
            s.detect = DetectState::Reading;
            return Some(s.start(Job::new("Looking at what was saved…", move || {
                Done(DoneKind::Detected(detect::changed(&layout, &snap)))
            })));
        }
        other => other,
    };
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> (Config, SyncTab) {
        let config = Config::build_default(1920, 1080);
        let s = SyncTab::with_accounts(&config, Accounts::default(), None);
        (config, s)
    }

    #[test]
    fn a_plan_made_before_a_change_is_dropped() {
        let (mut config, mut s) = tab();
        let job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        assert!(s.busy.is_some());
        let saved = update(
            &mut config,
            &mut s,
            SyncMsg::OwnToggled(Own::ALL.to_vec(), true),
        )
        .saved;
        assert!(saved);
        let next = finish(&config, &mut s, job.run());
        assert!(next.job.is_none());
        assert!(s.busy.is_none());
        assert!(s.plan.is_none());
    }

    #[test]
    fn a_channel_is_taken_away_and_given_back() {
        let (mut config, mut s) = tab();
        let ops = Channel {
            id: "player_0a".into(),
            name: "Ana's Ops".into(),
        };
        let all = || vec!["Bo Second".to_string(), "Cy Third".to_string()];
        let mut toggle = |who: Vec<String>, on: bool| {
            let msg = SyncMsg::ChannelToggled(ops.clone(), who, on);
            assert!(update(&mut config, &mut s, msg).saved);
            config.sync.channels.clone()
        };
        assert_eq!(toggle(all(), false)[0].skip, all());
        let rules = toggle(vec!["bo second".into()], true);
        assert!(rules[0].skips("Cy Third") && !rules[0].skips("Bo Second"));
        assert!(toggle(all(), true).is_empty());
    }

    #[test]
    fn a_cancelled_sync_offers_to_undo_what_was_written() {
        use crate::eve_settings::{later::Source, overview_setup::Setup};
        let dir = crate::test_dir::TestDir::new();
        let root = dir.join("eve");
        let its = PathBuf::from("settings_Default/core_user_1.dat");
        std::fs::create_dir_all(root.join("settings_Default")).unwrap();
        std::fs::write(root.join(&its), "before").unwrap();
        let store = Store::at(dir.join("backups"), 5);
        let backup = store.take(&root, "sync", Vec::new()).unwrap();
        let (mut config, mut s) = tab();
        s.shelf = Shelf::at(dir.join("later.json"));
        let new = || {
            Later::new(
                1,
                Source::Own,
                String::new(),
                Setup::default(),
                Setup::default(),
            )
        };
        let send = |config: &mut Config, s: &mut SyncTab, msg| drop(update(config, s, msg));
        // Nothing was written yet: there's nothing to say.
        send(&mut config, &mut s, SyncMsg::Later(Box::new(new())));
        send(&mut config, &mut s, SyncMsg::NotLater(1));
        assert!(s.later.is_empty() && s.later_done.is_none());

        send(&mut config, &mut s, SyncMsg::Later(Box::new(new())));
        std::fs::write(root.join(&its), "after").unwrap();
        s.later[0].applied = Some(Applied::of(backup, vec![its]));
        // Changed on while it waits: what was written is still known.
        send(&mut config, &mut s, SyncMsg::Later(Box::new(new())));
        s.keeping()().unwrap();
        let kept = later::load(&s.shelf.file).0.remove(0);
        assert!(kept.applied.is_some());
        send(&mut config, &mut s, SyncMsg::NotLater(1));
        let (says, applied) = s.later_done.take().unwrap();
        assert!(says.unwrap().starts_with("Cancelled.") && applied.is_some());
        s.keeping()().unwrap();
        assert!(!s.shelf.file.exists());
    }

    /// `dopamisk stop` doesn't wait: only what's typed may be behind.
    #[test]
    fn a_new_one_and_a_cancel_are_kept_at_once() {
        use crate::eve_settings::{later::Source, overview_setup::Setup};
        let (mut config, mut s) = tab();
        let setup = Setup::default;
        let one = || Later::new(1, Source::Own, String::new(), setup(), setup());
        let mut send = |s: &mut SyncTab, msg| {
            drop(update(&mut config, s, msg));
            std::mem::take(&mut s.keeps_now)
        };
        assert!(send(&mut s, SyncMsg::Later(Box::new(one()))));
        assert!(!send(&mut s, SyncMsg::Later(Box::new(one()))));
        assert!(send(&mut s, SyncMsg::NotLater(1)));
        // One that couldn't be saved waits again.
        let mut failed = one();
        failed.problem = Some("Why".into());
        s.later.push(failed);
        assert!(send(&mut s, SyncMsg::Later(Box::new(one()))));
    }

    #[test]
    fn undo_says_whose_play_it_takes_back() {
        let mut accounts = Accounts::default();
        accounts.record(1, "Miners", "Default", &[]).unwrap();
        let files = ["core_user_1.dat", "core_user_2.dat"];
        let files = files.map(|f| PathBuf::from("settings_Default").join(f));
        let says = undo_asks(&files, None, &accounts);
        assert!(says.starts_with("The game saved Miners and account 2 since."));
        assert!(says.contains("Before a Change"));
        // Another Undo doesn't take the answer.
        let (_, mut s) = tab();
        s.asks = Some((Undoes::Settings, files.to_vec()));
        assert!(s.agreed(Undoes::Restore).is_empty() && s.asks.is_none());
        s.asks = Some((Undoes::Settings, files.to_vec()));
        assert_eq!(s.agreed(Undoes::Settings), files);
    }

    #[test]
    fn what_waits_isnt_written_while_another_page_writes() {
        use crate::eve_settings::{later::Source, overview_setup::Setup};
        let dir = crate::test_dir::TestDir::new();
        let (config, mut s) = tab();
        s.shelf = Shelf::at(dir.join("later.json"));
        let setup = Setup::default;
        (s.later).push(Later::new(1, Source::Own, String::new(), setup(), setup()));
        let long_ago = Instant::now().checked_sub(later::SETTLE).unwrap();
        s.later_step = LaterStep::Settling(long_ago);
        s.held = true;
        assert!(step_later(&config, &mut s).is_none());
        s.held = false;
        assert!(step_later(&config, &mut s).is_some());
    }

    /// The names of accounts, tabs and filters stay in the window.
    #[test]
    fn names_arent_told_outside() {
        assert_eq!(said_outside(true), "The overview was saved.");
        let not = said_outside(false);
        assert_eq!(not, "The overview wasn't saved: see Settings > EVE.");
    }

    #[test]
    fn no_second_job_while_one_runs() {
        let (mut config, mut s) = tab();
        let job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        assert!(update(&mut config, &mut s, SyncMsg::Rescan).job.is_none());
        let _ = finish(&config, &mut s, job.run());
        assert!(matches!(&s.plan, Some(Err(e)) if e == "not scanned yet"));
    }

    #[test]
    fn only_the_job_still_running_is_shown() {
        let (mut config, mut s) = tab();
        let job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        let first = s.job;
        assert!(!s.busy_shown);
        assert!(s.show_busy(first));
        let _ = finish(&config, &mut s, job.run());
        assert!(!s.busy_shown && !s.show_busy(first));
        let _job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        assert!(!s.show_busy(first));
    }

    /// A write's rescan doesn't blink what shows that a job runs.
    #[test]
    fn a_job_led_to_by_another_stays_shown() {
        let (mut config, mut s) = tab();
        let done = || Done(DoneKind::AutoSynced(Err("x".into())));
        assert!(finish(&config, &mut s, done()).job.is_some());
        assert!(!s.busy_shown);
        let number = s.job;
        assert!(s.show_busy(number));
        assert!(finish(&config, &mut s, done()).job.is_some());
        assert!(s.busy.is_some() && s.busy_shown);
        // A job of its own starts unseen.
        let _ = finish(&config, &mut s, Done(DoneKind::Planned(0, Err("x".into()))));
        let _job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        assert!(!s.busy_shown);
    }

    #[test]
    fn a_plan_stays_until_the_next_one() {
        let (mut config, mut s) = tab();
        s.plan = Some(Err("old".into()));
        let job = update(&mut config, &mut s, SyncMsg::Preview).job.unwrap();
        assert!(matches!(&s.plan, Some(Err(e)) if e == "old"));
        let _ = finish(&config, &mut s, job.run());
        assert!(matches!(&s.plan, Some(Err(e)) if e != "old"));
    }

    #[test]
    fn only_a_graphics_change_drops_the_graphics_plan() {
        let (mut config, mut s) = tab();
        let planned = |s: &SyncTab| Done(DoneKind::GfxPlanned(s.gfx_generation, Err("x".into())));
        let done = planned(&s);
        let _ = update(
            &mut config,
            &mut s,
            SyncMsg::OwnToggled(Own::ALL.to_vec(), true),
        );
        let _ = finish(&config, &mut s, done);
        assert!(s.gfx_plan.is_some());
        let done = planned(&s);
        let _ = update(&mut config, &mut s, SyncMsg::GfxTo("p".into()));
        let _ = finish(&config, &mut s, done);
        assert!(s.gfx_plan.is_none());
    }

    /// The last step of Detect is one job, and a cancel during it holds.
    #[test]
    fn detect_reads_what_was_saved_once() {
        let tmp = crate::test_dir::TestDir::new();
        let def = tmp.join("srv/settings_Default");
        std::fs::create_dir_all(&def).unwrap();
        std::fs::write(def.join("core_user_1.dat"), b"a").unwrap();
        let layout = Layout::discover(Some(&tmp.join("srv"))).unwrap();
        let before = detect::snapshot(&layout);
        std::fs::write(def.join("core_user_2.dat"), b"a").unwrap();

        let (mut config, mut s) = tab();
        s.scan = Some(Ok(Scan::new(layout)));
        for cancel in [false, true] {
            let closed = Instant::now().checked_sub(DETECT_SETTLE).unwrap();
            s.detect = DetectState::Settling(before.clone(), closed);
            let poll = |c: &mut Config, s: &mut SyncTab| update(c, s, SyncMsg::Clients(0)).job;
            let job = poll(&mut config, &mut s).unwrap();
            assert!(matches!(s.detect, DetectState::Reading));
            assert!(poll(&mut config, &mut s).is_none());
            if cancel {
                let _ = update(&mut config, &mut s, SyncMsg::DetectCancel);
            }
            let _ = finish(&config, &mut s, job.run());
            match &s.detect {
                DetectState::Found(d) => assert!(!cancel && d.account == 2),
                DetectState::Idle => assert!(cancel),
                _ => panic!("neither found nor cancelled"),
            }
        }
    }

    #[test]
    fn a_sync_says_who_it_left_out() {
        use crate::eve_settings::marshal;
        let tmp = crate::test_dir::TestDir::new();
        let root = tmp.join("steamuser/AppData/Local/CCP/EVE/c_ccp_eve_tq_tranquility");
        let logs = tmp.join("steamuser/Documents/EVE/logs/Gamelogs");
        std::fs::create_dir_all(root.join("settings_Default")).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        for (id, name) in [(1, "Ana Prime"), (2, "Bo Second")] {
            let file = root.join(format!("settings_Default/core_char_{id}.dat"));
            std::fs::write(file, marshal::dump(&marshal::Node::Dict(Vec::new()))).unwrap();
            let log = logs.join(format!("20261127_200000_{id}.txt"));
            std::fs::write(log, format!("  Listener: {name}\r\n")).unwrap();
        }
        let (mut config, mut s) = tab();
        config.characters = ["Ana Prime", "Bo Second", "Cy Third", "Di Fourth"]
            .map(String::from)
            .to_vec();
        config.main_character = Some("Ana Prime".into());
        // Not ticked: nobody misses it.
        config.sync.skip = vec!["di fourth".into()];
        config.sync.leave_out = Group::ACCOUNT.to_vec();
        let scan = Scan::new(Layout::discover(Some(&root)).unwrap());
        let all = targets(&config, &scan);
        assert_eq!(all.iter().filter(|t| t.enabled).count(), 1);
        assert_eq!(left_out(&config, &scan), ["Cy Third"]);

        let scan = Some(Ok(scan));
        let plan = build_plan(&config, &scan, &Accounts::default()).unwrap();
        assert_eq!(plan.skips, ["Cy Third: no settings found (log in once)"]);
        config.sync.skip.push("Bo Second".into());
        let none = build_plan(&config, &scan, &Accounts::default()).unwrap_err();
        assert!(
            none.ends_with("no settings were found: Cy Third."),
            "{none}"
        );

        let synced = Synced {
            summary: "Done.".into(),
            applied: None,
            left_out: vec!["Cy Third".into()],
        };
        let _ = finish(&config, &mut s, Done(DoneKind::AutoSynced(Ok(synced))));
        let says = s.result.unwrap().unwrap();
        let want = "Sync after stop: Done. Left out, as no settings were found: Cy Third.";
        assert_eq!(says, want);
    }

    #[test]
    fn a_failed_sync_after_stop_still_rescans() {
        let (config, mut s) = tab();
        let done = Done(DoneKind::AutoSynced(Err("x".into())));
        assert!(finish(&config, &mut s, done).job.is_some());
    }
}
