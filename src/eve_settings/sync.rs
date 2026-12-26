//! Copying one character's settings to others: the plan (what a dry run
//! shows, with every new file already built) and applying it, after a
//! backup of every settings profile (see `backup`). Ported from
//! `eve-copy-settings`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::accounts::Accounts;
use super::backup::{self, Backup, Store};
use super::choose::{self, Channel, Choice, Group, Own};
use super::layout::Layout;
use super::marshal::{self, canon, Canon, Node};
use super::merge;

/// What a scan found: the settings layout, character names, and which
/// characters and accounts have settings files.
#[derive(Debug, Clone)]
pub struct Scan {
    pub layout: Layout,
    /// Character ID -> name, from the game logs.
    pub names: BTreeMap<u64, String>,
    /// Characters with a `core_char_` file in any profile, in order found.
    pub characters: Vec<u64>,
    /// Account files in every profile: (account ID, file).
    pub user_files: Vec<(u64, PathBuf)>,
    pub profiles: Vec<String>,
}

impl Scan {
    pub fn new(layout: Layout) -> Scan {
        let names = layout.names();
        let mut seen = HashSet::new();
        let characters = layout
            .files("core_char_")
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| seen.insert(*id))
            .collect();
        let user_files = layout.files("core_user_");
        let profiles = layout.profiles();
        Scan {
            layout,
            names,
            characters,
            user_files,
            profiles,
        }
    }

    /// The ID of a character with settings, by name (case-insensitive).
    pub fn id_of(&self, name: &str) -> Option<u64> {
        self.characters.iter().copied().find(|id| {
            self.names
                .get(id)
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
    }

    pub fn name(&self, id: u64) -> String {
        self.names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    /// The profile a character's files are read from and written to: its
    /// account's, or Default if its account isn't known.
    pub fn profile_of(&self, accounts: &Accounts, id: u64) -> String {
        self.names
            .get(&id)
            .and_then(|n| accounts.of(n))
            .map(|a| a.profile_name().to_string())
            .unwrap_or_else(|| super::layout::DEFAULT_PROFILE.to_string())
    }

    /// A character's file in its profile (it may not exist yet).
    pub fn char_file(&self, accounts: &Accounts, id: u64) -> PathBuf {
        self.layout
            .profile_dir(&self.profile_of(accounts, id))
            .join(format!("core_char_{id}.dat"))
    }

    /// A character's account file in its profile; `None` if its account
    /// isn't known.
    pub fn user_file(&self, accounts: &Accounts, id: u64) -> Option<PathBuf> {
        let account = accounts.of(self.names.get(&id)?)?;
        Some(
            self.layout
                .profile_dir(account.profile_name())
                .join(format!("core_user_{}.dat", account.id)),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Options {
    /// What each character has of its own that's copied too.
    pub own: Vec<Own>,
    /// First unescape names saved with escaped tags in the source's files.
    pub fix_tags: bool,
    /// What each target keeps its own of. With all of a file's groups, that
    /// file isn't copied.
    pub left_out: Vec<Group>,
    /// Channels of the source that not all targets get.
    pub channels: Vec<ChannelRule>,
}

impl Options {
    fn copies(&self, groups: &[Group]) -> bool {
        groups.iter().any(|g| !self.left_out.contains(g))
    }

    /// Whether anything of the characters' files is copied.
    pub fn copies_characters(&self) -> bool {
        self.copies(Group::CHARACTER) || self.own.iter().any(|o| o.in_character())
    }

    /// Whether anything of the accounts' files is.
    pub fn copies_accounts(&self) -> bool {
        self.copies(Group::ACCOUNT) || self.own.iter().any(|o| o.in_account())
    }
}

/// Who doesn't get a chat channel of the main's.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChannelRule {
    /// EVE's own, which stays when the channel is renamed.
    pub id: String,
    /// As it was called then, for who reads the file.
    #[serde(default)]
    pub name: String,
    /// The characters that don't get it.
    pub skip: Vec<String>,
}

impl ChannelRule {
    pub fn skips(&self, character: &str) -> bool {
        self.skip.iter().any(|s| s.eq_ignore_ascii_case(character))
    }
}

/// Files to write (and remove), built in memory, with the state of every
/// file the plan was made from, so applying can tell whether one changed
/// since.
#[derive(Debug, Clone, Default)]
pub struct Staged {
    pub writes: Vec<(PathBuf, Vec<u8>)>,
    pub removes: Vec<PathBuf>,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
}

type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Staged {
    pub(super) fn watch(&mut self, path: &Path) {
        if !self.stamps.iter().any(|(p, _)| p == path) {
            self.stamps.push((path.to_path_buf(), stamp(path)));
        }
    }

    pub(super) fn write(&mut self, path: PathBuf, data: Vec<u8>) {
        self.watch(&path);
        self.writes.push((path, data));
    }

    pub(super) fn remove(&mut self, path: PathBuf) {
        self.watch(&path);
        self.removes.push(path);
    }

    /// The first file that changed since the plan was made.
    pub fn changed(&self) -> Option<&Path> {
        self.stamps
            .iter()
            .find(|(p, s)| stamp(p) != *s)
            .map(|(p, _)| p.as_path())
    }
}

#[derive(Debug, Clone)]
pub struct FixStep {
    pub file: PathBuf,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CopyStep {
    pub source: PathBuf,
    pub target: PathBuf,
    /// Who the target belongs to: a character, or `account <name>`.
    pub label: String,
    /// Where the target's kept settings come from, when it isn't the
    /// target itself: its Default copy (`Some`), or nowhere with a new
    /// file that's copied whole (`None`).
    pub base: Base,
    /// The source's channels it doesn't get, by name.
    pub without: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base {
    Target,
    /// A new file in the target's profile, keeping its settings from the
    /// Default profile's copy.
    Default,
    /// A new file, copied whole.
    None,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub source: String,
    pub fixes: Vec<FixStep>,
    /// Shown when fixing found nothing.
    pub nothing_to_fix: bool,
    pub copies: Vec<CopyStep>,
    pub skips: Vec<String>,
    /// What's copied of what each character has of its own.
    pub own: Vec<Own>,
    /// What each target keeps its own of, of the files copied.
    pub left_out: Vec<Group>,
    pub staged: Staged,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.staged.writes.is_empty()
    }
}

fn read(layout: &Layout, path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("can't read {}: {e}", layout.show(path)))
}

/// The channels `id` has open that not everybody has to get, as EVE last
/// saved them.
pub fn channels(scan: &Scan, accounts: &Accounts, id: u64) -> Result<Vec<Channel>, String> {
    let layout = &scan.layout;
    let Some(file) = layout.existing(&scan.char_file(accounts, id)) else {
        return Ok(Vec::new());
    };
    choose::channels(&read(layout, &file)?)
        .map_err(|e| format!("can't read {}: {e}", layout.show(&file)))
}

/// Plan copying `source`'s settings to each of `targets` (character IDs).
/// Every new file is built here, so a file that can't be read fails the
/// plan and nothing is written.
pub fn plan(
    scan: &Scan,
    accounts: &Accounts,
    source: u64,
    targets: &[u64],
    opts: Options,
) -> Result<Plan, String> {
    let layout = &scan.layout;
    let src_name = scan.name(source);
    let do_char = opts.copies_characters();
    let do_user = opts.copies_accounts();

    let src_char = layout.existing(&scan.char_file(accounts, source));
    if do_char && src_char.is_none() {
        return Err(format!(
            "no character settings for {src_name} in its profile yet; log in once"
        ));
    }
    let src_user_file = scan.user_file(accounts, source);
    let mut src_user = None;
    if do_user {
        let Some(f) = &src_user_file else {
            return Err(format!(
                "{src_name}'s account isn't known: map it under Accounts (or Detect it), or copy character settings only"
            ));
        };
        src_user = Some(layout.existing(f).ok_or_else(|| {
            format!("no account settings for {src_name} yet; log in once, or copy character settings only")
        })?);
    }

    let mut staged = Staged::default();
    let mut sources: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for s in [do_char.then_some(&src_char), do_user.then_some(&src_user)]
        .into_iter()
        .flatten()
        .flatten()
    {
        staged.watch(s);
        sources.push((s.clone(), read(layout, s)?));
    }

    // Fix the source's own files first; the copies are made from the
    // fixed versions.
    let mut fixes = Vec::new();
    if opts.fix_tags {
        for (path, data) in &mut sources {
            let fixed = merge::fix_tags(data)
                .map_err(|e| format!("can't read {}: {e}; nothing changed", layout.show(path)))?;
            if let Some(new) = fixed.data {
                fixes.push(FixStep {
                    file: path.clone(),
                    changes: fixed.changes,
                });
                *data = new.clone();
                staged.write(path.clone(), new);
            }
        }
    }
    // The channels there are to leave out. A file that can't be read fails
    // when it's merged, unless it's copied whole.
    let open = match &src_char {
        Some(file) if do_char && opts.copies(&[Group::ChatChannels]) => {
            let data = sources.iter().find(|(s, _)| s == file);
            data.and_then(|(_, data)| choose::channels(data).ok())
        }
        _ => None,
    }
    .unwrap_or_default();
    let not_for = |name: &str| -> Vec<&Channel> {
        let skipped = |c: &&Channel| opts.channels.iter().any(|r| r.id == c.id && r.skips(name));
        open.iter().filter(skipped).collect()
    };
    let source_data =
        |p: &Path| -> &Vec<u8> { &sources.iter().find(|(s, _)| s == p).expect("read above").1 };

    let mut copies: Vec<(CopyStep, Option<PathBuf>, Vec<String>)> = Vec::new();
    let mut skips = Vec::new();
    let mut planned: HashSet<PathBuf> = HashSet::new();
    // Whether nothing of a file is left out.
    let whole = |t: &Path| {
        let name = t.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let groups = match name.starts_with("core_char_") {
            true => Group::CHARACTER,
            false => Group::ACCOUNT,
        };
        !groups.iter().any(|g| opts.left_out.contains(g))
            && Own::ALL.iter().all(|o| opts.own.contains(o))
    };
    let mut add = |s: &Path,
                   t: PathBuf,
                   label: String,
                   not: Vec<&Channel>,
                   skips: &mut Vec<String>| {
        let Some(dir) = t.parent() else { return };
        if !dir.is_dir() {
            skips.push(format!(
                "{label}: profile {} has no folder yet (create it in the launcher)",
                layout.profile_of(dir)
            ));
            return;
        }
        let base = layout.existing(&t);
        // Without a file there's nothing to keep.
        if base.is_none() && !whole(&t) {
            skips.push(format!(
                    "{label}: no settings yet in {} (log in once, or tick all under What, Each Character's Own too)",
                    layout.show(&t)
                ));
            return;
        }
        let kind = match &base {
            Some(b) if *b == t => Base::Target,
            Some(_) => Base::Default,
            None => Base::None,
        };
        copies.push((
            CopyStep {
                source: s.to_path_buf(),
                target: t,
                label,
                base: kind,
                without: not.iter().map(|c| c.name.clone()).collect(),
            },
            base,
            not.iter().map(|c| c.id.clone()).collect(),
        ));
    };

    for &id in targets {
        let name = scan.name(id);
        if id == source {
            skips.push(format!("{name}: same as the source"));
            continue;
        }
        if do_char {
            add(
                src_char.as_ref().unwrap(),
                scan.char_file(accounts, id),
                name.clone(),
                not_for(&name),
                &mut skips,
            );
        }
        if do_user {
            let label_of = |u: &Path| {
                let acct = super::layout::settings_id(
                    u.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                    "core_user_",
                );
                let label = acct
                    .and_then(|a| accounts.get(a))
                    .map(|a| a.label())
                    .unwrap_or_default();
                format!("account {label}")
            };
            match scan.user_file(accounts, id) {
                None => skips.push(format!(
                    "{name}'s account settings: account not known (map it under Accounts)"
                )),
                Some(u) if Some(&u) == src_user_file.as_ref() => {
                    if planned.insert(u.clone()) {
                        skips.push(format!(
                            "{name}'s account settings: same account ({}) as {src_name}",
                            label_of(&u).trim_start_matches("account ")
                        ));
                    }
                }
                Some(u) => {
                    if planned.insert(u.clone()) {
                        let label = label_of(&u);
                        add(src_user.as_ref().unwrap(), u, label, Vec::new(), &mut skips);
                    }
                }
            }
        }
    }

    // Build every new file before replacing any.
    let mut steps = Vec::with_capacity(copies.len());
    for (step, base, closed) in copies {
        let src = source_data(&step.source);
        let choice = Choice {
            own: &opts.own,
            left_out: &opts.left_out,
            closed: &closed,
        };
        let data = if choice.is_whole() {
            src.clone()
        } else {
            let own = match &base {
                Some(base) => {
                    staged.watch(base);
                    Some(read(layout, base)?)
                }
                None => None,
            };
            let groups = match Some(&step.source) == src_char.as_ref() {
                true => Group::CHARACTER,
                false => Group::ACCOUNT,
            };
            choose::merge(src, own.as_deref(), groups, &choice).map_err(|e| {
                format!(
                    "can't merge {} into {}: {e}; nothing changed",
                    layout.show(&step.source),
                    layout.show(base.as_deref().unwrap_or(&step.target))
                )
            })?
        };
        staged.write(step.target.clone(), data);
        steps.push(step);
    }

    Ok(Plan {
        source: src_name,
        nothing_to_fix: opts.fix_tags && fixes.is_empty(),
        fixes,
        copies: steps,
        skips,
        own: opts.own.clone(),
        left_out: [(do_char, Group::CHARACTER), (do_user, Group::ACCOUNT)]
            .into_iter()
            .filter(|(copied, _)| *copied)
            .flat_map(|(_, groups)| groups)
            .copied()
            .filter(|g| opts.left_out.contains(g))
            .collect(),
        staged,
    })
}

/// Plan copying the overview of `source`'s account to those of `targets`, and
/// nothing else. A file that has the same already isn't written.
pub fn plan_overview(
    scan: &Scan,
    accounts: &Accounts,
    source: u64,
    targets: &[u64],
    fix_tags: bool,
) -> Result<Staged, String> {
    let all = Group::CHARACTER.iter().chain(Group::ACCOUNT);
    let options = Options {
        fix_tags,
        left_out: all.copied().filter(|g| *g != Group::Overview).collect(),
        ..Options::default()
    };
    let mut staged = plan(scan, accounts, source, targets, options)?.staged;
    staged.writes.retain(|(path, data)| {
        let there = std::fs::read(path).ok();
        !there.is_some_and(|there| same_settings(&there, data))
    });
    Ok(staged)
}

/// Whether two files have the same settings, whenever each was used last.
fn same_settings(a: &[u8], b: &[u8]) -> bool {
    a == b
        || match (marshal::load(a), marshal::load(b)) {
            (Ok(a), Ok(b)) => same(&a, &b),
            _ => false,
        }
}

/// The same of files that were read.
pub fn same(a: &Node, b: &Node) -> bool {
    let settings = |root: &Node| -> Option<BTreeSet<Vec<Canon>>> {
        let Node::Dict(groups) = root else {
            return None;
        };
        let mut all = BTreeSet::new();
        for (group, its) in groups {
            match its {
                Node::Dict(its) => all.extend(
                    (its.iter()).map(|(key, v)| vec![canon(group), canon(key), canon(v.value())]),
                ),
                other => {
                    all.insert(vec![canon(group), canon(other)]);
                }
            }
        }
        Some(all)
    };
    a == b || settings(a).is_some_and(|a| Some(a) == settings(b))
}

/// What an apply did, to undo it.
#[derive(Debug, Clone)]
pub struct Applied {
    /// The backup made just before.
    pub backup: Backup,
    /// Every file written or removed, relative to the settings folder.
    pub touched: Vec<PathBuf>,
    pub replaced: usize,
    pub created: usize,
    pub removed: usize,
}

/// Write `data` to `path` through a temporary file in the same folder,
/// then check it reads back the same.
fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".dopamisk-tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, data).map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("can't replace {}: {e}", path.display())
    })?;
    match std::fs::read(path) {
        Ok(back) if back == data => Ok(()),
        _ => Err(format!("{} doesn't read back as written", path.display())),
    }
}

/// Refuse to write while an EVE client runs: EVE rewrites its settings
/// when it exits, undoing the copy.
fn check_clients() -> Result<(), String> {
    let n = crate::eve_match::running_client_pids().len();
    if n > 0 {
        return Err(format!(
            "{n} EVE client(s) running; close every client first (EVE rewrites its settings on exit). Nothing changed."
        ));
    }
    Ok(())
}

/// `path` relative to `settings`, if it is a file of one of its
/// `settings_<profile>` folders (what a backup holds).
fn profile_file(settings: &Path, path: &Path) -> Option<PathBuf> {
    let rel = path.strip_prefix(settings).ok()?;
    let mut parts = rel.components();
    let profile = parts.next()?.as_os_str().to_str()?;
    (profile.starts_with("settings_") && parts.next().is_some() && parts.next().is_none())
        .then(|| rel.to_path_buf())
}

/// Write and remove the staged files of the settings folder `settings`,
/// after backing up all of its profiles to `store` (`reason` says why,
/// as "copy settings").
pub fn apply(
    staged: &Staged,
    settings: &Path,
    reason: &str,
    store: &Store,
) -> Result<Applied, String> {
    let change = Change::of(staged, settings)?;
    let backup = take(&change, settings, reason, store)?;
    change.write(staged, settings, backup)
}

fn take(change: &Change, settings: &Path, reason: &str, store: &Store) -> Result<Backup, String> {
    store
        .take(settings, reason, change.created.clone())
        .map_err(|e| format!("{e}. Nothing changed."))
}

/// The same with several, one after the other, as each may stage what the one
/// before it wrote, after one backup of how all of it was before. What was
/// done, to undo it at once, and with which one it went wrong, if it did.
pub fn apply_all<F: FnOnce() -> Result<Staged, String>>(
    all: Vec<F>,
    settings: &Path,
    reason: &str,
    store: &Store,
) -> (Option<Applied>, Result<(), (usize, String)>) {
    let mut done: Option<Applied> = None;
    for (i, make) in all.into_iter().enumerate() {
        let one = || {
            let staged = make()?;
            if staged.writes.is_empty() && staged.removes.is_empty() {
                return Ok(());
            }
            let change = Change::of(&staged, settings)?;
            let backup = match &done {
                Some(done) => done.backup.clone(),
                None => take(&change, settings, reason, store)?,
            };
            let applied = change.write(&staged, settings, backup)?;
            match &mut done {
                Some(done) => done.add(applied),
                None => done = Some(applied),
            }
            Ok(())
        };
        if let Err(e) = one() {
            return (done, Err((i, e)));
        }
    }
    (done, Ok(()))
}

/// Which files something staged changes, relative to the settings folder.
struct Change {
    touched: Vec<PathBuf>,
    created: Vec<PathBuf>,
    replaced: usize,
    removed: usize,
}

impl Change {
    fn of(staged: &Staged, settings: &Path) -> Result<Change, String> {
        check_clients()?;
        if let Some(p) = staged.changed() {
            return Err(format!(
                "{} changed since the preview; preview again. Nothing changed.",
                p.display()
            ));
        }
        let rel = |path: &Path| {
            profile_file(settings, path).ok_or_else(|| {
                format!(
                    "{} isn't in a settings profile of {}. Nothing changed.",
                    path.display(),
                    settings.display()
                )
            })
        };
        let mut touched: Vec<PathBuf> = Vec::new();
        let (mut created, mut replaced, mut removed) = (Vec::new(), 0, 0);
        for (path, _) in &staged.writes {
            let r = rel(path)?;
            if touched.contains(&r) {
                continue;
            }
            if path.exists() {
                replaced += 1;
            } else {
                created.push(r.clone());
            }
            touched.push(r);
        }
        for path in &staged.removes {
            let r = rel(path)?;
            if path.exists() && !touched.contains(&r) {
                removed += 1;
                touched.push(r);
            }
        }
        Ok(Change {
            touched,
            created,
            replaced,
            removed,
        })
    }

    fn write(self, staged: &Staged, settings: &Path, backup: Backup) -> Result<Applied, String> {
        // Never change a file the backup doesn't hold.
        if let Some(rel) = self
            .touched
            .iter()
            .find(|r| !backup.created.contains(r) && !backup.files.contains(r))
        {
            return Err(format!(
                "{} wasn't backed up. Nothing changed.",
                settings.join(rel).display()
            ));
        }
        // A client may have started since the preview: last check.
        check_clients()?;
        let fail = |done: usize, e: String| {
            if done == 0 {
                format!("{e}. Nothing changed.")
            } else {
                format!(
                    "{e}. {done} file(s) were already changed; the backup is in {}",
                    backup.dir.display()
                )
            }
        };
        for (i, (path, data)) in staged.writes.iter().enumerate() {
            write_file(path, data).map_err(|e| fail(i, e))?;
        }
        for (i, path) in staged.removes.iter().enumerate() {
            if path.exists() {
                std::fs::remove_file(path).map_err(|e| {
                    fail(
                        staged.writes.len() + i,
                        format!("can't remove {}: {e}", path.display()),
                    )
                })?;
            }
        }
        Ok(Applied {
            backup,
            touched: self.touched,
            replaced: self.replaced,
            created: self.created.len(),
            removed: self.removed,
        })
    }
}

impl Applied {
    /// `next` was done after it, with the same backup.
    fn add(&mut self, next: Applied) {
        for path in next.touched {
            if !self.touched.contains(&path) {
                self.touched.push(path);
            }
        }
        (self.created, self.removed) = (self.created + next.created, self.removed + next.removed);
        self.replaced = (self.touched.len()).saturating_sub(self.created + self.removed);
    }
}

/// Put back what [`apply`] changed, from the backup it made, and remove
/// what it created. Only those files: the others may have changed since.
pub fn undo(applied: &Applied, store: &Store) -> Result<Applied, String> {
    check_clients()?;
    let plan = backup::plan_restore(&applied.backup, Some(&applied.touched))?;
    if plan.is_empty() {
        return Err("Nothing to undo: those files are as they were before.".into());
    }
    apply(
        &plan.staged,
        &applied.backup.settings,
        &format!("undo of: {}", applied.backup.reason),
        store,
    )
}

#[cfg(test)]
mod tests {
    use super::super::marshal::test_util::*;
    use super::*;

    struct Fixture {
        tmp: PathBuf,
        scan: Scan,
        accounts: Accounts,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.tmp);
        }
    }

    fn file(slot: i32, label: &str) -> Vec<u8> {
        marshal::dump(&dict(vec![(
            s("ui"),
            dict(vec![
                (s("slotOrder"), setting(i(slot))),
                (s("label"), s(label)),
            ]),
        )]))
    }

    /// Main (1) on account 10 (Default); Alt One (2) and Alt Two (3) on
    /// account 20 (@Potato); Loner (4) with no account.
    fn fixture(name: &str) -> Fixture {
        let tmp = std::env::temp_dir().join(format!("dopamisk-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let user = tmp.join("steamuser");
        let root = user.join("AppData/Local/CCP/EVE/c_ccp_eve_tq_tranquility");
        let logs = user.join("Documents/EVE/logs/Gamelogs");
        let def = root.join("settings_Default");
        let potato = root.join("settings_Potato");
        for d in [&def, &potato, &logs] {
            std::fs::create_dir_all(d).unwrap();
        }
        for (id, name) in [(1, "Main"), (2, "Alt One"), (3, "Alt Two"), (4, "Loner")] {
            std::fs::write(
                logs.join(format!("20261127_200000_{id}.txt")),
                format!("---\r\n  Listener: {name}\r\n"),
            )
            .unwrap();
        }
        std::fs::write(def.join("core_char_1.dat"), file(1, "&lt;b&gt;x&lt;/b&gt;")).unwrap();
        std::fs::write(def.join("core_user_10.dat"), file(10, "main")).unwrap();
        std::fs::write(potato.join("core_char_2.dat"), file(2, "two")).unwrap();
        std::fs::write(def.join("core_char_3.dat"), file(3, "three")).unwrap();
        std::fs::write(def.join("core_user_20.dat"), file(20, "alts")).unwrap();
        std::fs::write(def.join("core_char_4.dat"), file(4, "loner")).unwrap();
        let layout = Layout::discover(Some(&root)).unwrap();
        assert_eq!(layout.logs, logs);
        let mut accounts = Accounts::default();
        accounts
            .record(10, "Main", "Default", &["Main".into()])
            .unwrap();
        accounts
            .record(20, "Alts", "Potato", &["Alt One".into(), "Alt Two".into()])
            .unwrap();
        Fixture {
            tmp,
            scan: Scan::new(layout),
            accounts,
        }
    }

    fn slot(data: &[u8]) -> Node {
        let root = marshal::load(data).unwrap();
        let Node::Dict(groups) = root else { panic!() };
        let Node::Dict(ui) = &groups[0].1 else {
            panic!()
        };
        ui.iter()
            .find(|(k, _)| k.key_str() == Some("slotOrder"))
            .unwrap()
            .1
            .clone()
    }

    #[test]
    fn plans_by_account_and_profile() {
        let f = fixture("plan");
        let ids: Vec<u64> = vec![2, 3, 4];
        let plan = plan(&f.scan, &f.accounts, 1, &ids, Options::default()).unwrap();
        let potato = f.scan.layout.profile_dir("Potato");
        let targets: Vec<(&str, PathBuf, Base)> = plan
            .copies
            .iter()
            .map(|c| (c.label.as_str(), c.target.clone(), c.base.clone()))
            .collect();
        assert_eq!(
            targets,
            vec![
                ("Alt One", potato.join("core_char_2.dat"), Base::Target),
                (
                    "account Alts",
                    potato.join("core_user_20.dat"),
                    Base::Default
                ),
                // Alt Two plays in Potato, which has no file for it yet:
                // kept settings come from its Default copy.
                ("Alt Two", potato.join("core_char_3.dat"), Base::Default),
                (
                    "Loner",
                    f.scan.layout.default_dir().join("core_char_4.dat"),
                    Base::Target
                ),
            ]
        );
        assert_eq!(
            plan.skips,
            vec!["Loner's account settings: account not known (map it under Accounts)"]
        );
        // The target kept its own slotOrder.
        let (_, data) = &plan.staged.writes[0];
        assert_eq!(slot(data), setting(i(2)));
        assert!(plan.fixes.is_empty());
    }

    /// An account's file: its overview, a shortcut, and when both were used.
    fn account_file(tabs: i32, shortcut: i32, used: f64) -> Vec<u8> {
        let set = |v: i32| Node::Seq {
            op: 0x2C,
            items: vec![marshal::test_util::f(used), i(v)],
        };
        marshal::dump(&dict(vec![
            (s("overview"), dict(vec![(s("tabsettings"), set(tabs))])),
            (
                s("ui"),
                dict(vec![
                    (s("overviewColumns"), set(tabs)),
                    (s("cameraOffset"), set(shortcut)),
                ]),
            ),
            (s("cmd"), dict(vec![(s("customCmds"), set(shortcut))])),
        ]))
    }

    #[test]
    fn the_overview_is_synced_alone() {
        let f = fixture("overview");
        let (def, potato) = (
            f.scan.layout.default_dir(),
            f.scan.layout.profile_dir("Potato"),
        );
        let (main, alts) = (
            def.join("core_user_10.dat"),
            potato.join("core_user_20.dat"),
        );
        std::fs::write(&main, account_file(1, 1, 5.0)).unwrap();
        std::fs::write(&alts, account_file(2, 2, 6.0)).unwrap();
        let before = std::fs::read(&alts).unwrap();
        let plan = || plan_overview(&f.scan, &f.accounts, 1, &[2, 3], true);

        let staged = plan().unwrap();
        // Two characters of one account: written once.
        assert_eq!(staged.writes.len(), 1);
        assert_eq!(staged.writes[0].0, alts);
        // Its shortcut and its camera stay.
        assert!(same_settings(&staged.writes[0].1, &{
            let set = |v: i32| setting(i(v));
            marshal::dump(&dict(vec![
                (s("cmd"), dict(vec![(s("customCmds"), set(2))])),
                (s("overview"), dict(vec![(s("tabsettings"), set(1))])),
                (
                    s("ui"),
                    dict(vec![
                        (s("cameraOffset"), set(2)),
                        (s("overviewColumns"), set(1)),
                    ]),
                ),
            ]))
        }));

        // Used since, but the same: nothing to do.
        std::fs::write(&alts, account_file(1, 2, 7.0)).unwrap();
        assert!(plan().unwrap().writes.is_empty());
        std::fs::write(&alts, &before).unwrap();

        // The main's own changes and the copies made of them, in one go.
        let store = Store::at(f.tmp.join("backups"), 10);
        let was = std::fs::read(&main).unwrap();
        let file = main.clone();
        type Make<'a> = Box<dyn FnOnce() -> Result<Staged, String> + 'a>;
        let save: Make = Box::new(move || {
            let mut staged = Staged::default();
            staged.write(file, account_file(3, 1, 8.0));
            Ok(staged)
        });
        let root = &f.scan.layout.root;
        let (applied, done) = apply_all(vec![save, Box::new(plan)], root, "overview", &store);
        if !crate::eve_match::running_client_pids().is_empty() {
            assert!(applied.is_none() && done.is_err());
            return; // apply refuses while a real client runs
        }
        done.unwrap();
        let now = std::fs::read(&alts).unwrap();
        assert!(same_settings(&now, &account_file(3, 2, 0.0)));
        assert_eq!(backup::list(&store.dir).len(), 1);
        undo(&applied.unwrap(), &store).unwrap();
        assert_eq!(std::fs::read(&main).unwrap(), was);
        assert_eq!(std::fs::read(&alts).unwrap(), before);
    }

    /// On copies of real files, none of which is ever committed:
    ///
    /// ```sh
    /// EVE_PARITY_DIRS=<a copy>:<another> cargo test real_overviews -- --ignored
    /// ```
    #[test]
    #[ignore]
    fn real_overviews_are_synced_alone() {
        let dirs = std::env::var("EVE_PARITY_DIRS").expect("set EVE_PARITY_DIRS");
        let files = std::env::split_paths(&dirs).flat_map(|d| std::fs::read_dir(d).unwrap());
        let files = files.map(|e| e.unwrap().path());
        let ours = |p: &PathBuf| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("core_user_")
        };
        let files: Vec<_> = files
            .filter(ours)
            .map(|p| std::fs::read(p).unwrap())
            .collect();
        assert!(files.len() > 1);
        let others = Group::ACCOUNT.iter().copied();
        let others: Vec<_> = others.filter(|g| *g != Group::Overview).collect();
        let merge = |src: &[u8], tgt: &[u8], left_out: &[Group]| {
            let choice = Choice {
                own: &[],
                left_out,
                closed: &[],
            };
            choose::merge(src, Some(tgt), Group::ACCOUNT, &choice).unwrap()
        };
        for (i, main) in files.iter().enumerate() {
            for (_, alt) in files.iter().enumerate().filter(|(j, _)| *j != i) {
                let synced = merge(main, alt, &others);
                // With its own overview back, it's as it was.
                assert!(same_settings(&merge(alt, &synced, &others), alt));
                // A second time there's nothing to do.
                assert!(same_settings(&merge(main, &synced, &others), &synced));
            }
        }
        eprintln!("{} files", files.len());
    }

    #[test]
    fn who_gets_the_mains_overview() {
        use crate::config::Config;
        use crate::sync_model::overview_sync;

        let mut f = fixture("who-gets");
        let mut config = Config::build_default(1920, 1080);
        config.characters = ["Main", "Alt One", "Alt Two", "Loner"]
            .map(String::from)
            .into();
        config.main_character = Some("Main".into());
        let get = |config: &Config, f: &Fixture| overview_sync(config, &f.scan, &f.accounts);

        let sync = get(&config, &f).unwrap();
        assert_eq!((sync.main, sync.account), (1, 10));
        // Loner's account isn't known.
        assert_eq!((sync.targets, sync.to), (vec![2, 3], vec![20]));
        // One of its characters is enough.
        config.sync.skip = vec!["alt one".into()];
        assert_eq!(get(&config, &f).unwrap().to, [20]);
        config.sync.skip.push("Alt Two".into());
        assert_eq!(get(&config, &f), None);
        config.sync.skip.clear();
        config.sync.leave_out = vec![Group::Overview];
        assert_eq!(get(&config, &f), None);
        config.sync.leave_out = vec![Group::Shortcuts];
        assert!(get(&config, &f).is_some());
        config.main_character = None;
        assert_eq!(get(&config, &f), None);
        // On the main's own account, there's nobody to copy to.
        config.main_character = Some("Main".into());
        f.accounts.assign(10, "Alt One");
        f.accounts.assign(10, "Alt Two");
        assert_eq!(get(&config, &f), None);
    }

    #[test]
    fn same_account_is_skipped_once() {
        let mut f = fixture("same");
        f.accounts.assign(10, "Loner");
        let plan = plan(
            &f.scan,
            &f.accounts,
            1,
            &[4],
            Options {
                left_out: Group::CHARACTER.to_vec(),
                ..Options::default()
            },
        )
        .unwrap();
        assert!(plan.copies.is_empty());
        assert_eq!(
            plan.skips,
            vec!["Loner's account settings: same account (Main) as Main"]
        );
    }

    #[test]
    fn needs_the_source_account_for_account_settings() {
        let mut f = fixture("noacct");
        f.accounts.unassign("Main");
        assert!(plan(&f.scan, &f.accounts, 1, &[2], Options::default()).is_err());
        let p = plan(
            &f.scan,
            &f.accounts,
            1,
            &[2],
            Options {
                left_out: Group::ACCOUNT.to_vec(),
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(p.copies.len(), 1);
    }

    #[test]
    fn full_copies_whole_files_and_fix_rewrites_the_source() {
        let f = fixture("full");
        let opts = Options {
            left_out: Group::ACCOUNT.to_vec(),
            own: Own::ALL.to_vec(),
            fix_tags: true,
            channels: Vec::new(),
        };
        let plan = plan(&f.scan, &f.accounts, 1, &[2], opts).unwrap();
        assert_eq!(plan.fixes.len(), 1);
        assert_eq!(plan.fixes[0].changes, vec!["fixed     ui/label: <b>x</b>"]);
        let (fixed_path, fixed) = &plan.staged.writes[0];
        assert_eq!(
            fixed_path,
            &f.scan.layout.default_dir().join("core_char_1.dat")
        );
        // The target gets the fixed source, whole.
        assert_eq!(&plan.staged.writes[1].1, fixed);
    }

    #[test]
    fn apply_backs_up_and_undo_restores() {
        let f = fixture("apply");
        let plan = plan(
            &f.scan,
            &f.accounts,
            1,
            &[2, 3],
            Options {
                left_out: Group::ACCOUNT.to_vec(),
                ..Options::default()
            },
        )
        .unwrap();
        let potato = f.scan.layout.profile_dir("Potato");
        let before = std::fs::read(potato.join("core_char_2.dat")).unwrap();
        let settings = &f.scan.layout.root;
        let store = Store::at(f.tmp.join("backups"), 10);
        if !crate::eve_match::running_client_pids().is_empty() {
            // A real client is running on this machine: apply must refuse.
            assert!(apply(&plan.staged, settings, "copy", &store).is_err());
            return;
        }
        let applied = apply(&plan.staged, settings, "copy settings", &store).unwrap();
        assert_ne!(
            std::fs::read(potato.join("core_char_2.dat")).unwrap(),
            before
        );
        assert!(potato.join("core_char_3.dat").exists());
        assert_eq!((applied.replaced, applied.created), (1, 1));
        assert_eq!(
            applied.backup.created,
            vec![PathBuf::from("settings_Potato/core_char_3.dat")]
        );
        assert_eq!(
            std::fs::read(applied.backup.dir.join("settings_Potato/core_char_2.dat")).unwrap(),
            before
        );
        // Every profile was backed up, the main and the untouched too.
        for rel in [
            "settings_Default/core_char_1.dat",
            "settings_Default/core_user_10.dat",
            "settings_Default/core_char_4.dat",
        ] {
            assert!(applied.backup.dir.join(rel).is_file(), "{rel}");
        }
        // Applying the same plan again: the files changed since.
        assert!(apply(&plan.staged, settings, "copy", &store).is_err());
        // Undo leaves what changed since in other files alone.
        let main = f.scan.layout.default_dir().join("core_char_1.dat");
        std::fs::write(&main, b"played since").unwrap();
        let undone = undo(&applied, &store).unwrap();
        assert_eq!(
            std::fs::read(potato.join("core_char_2.dat")).unwrap(),
            before
        );
        assert!(!potato.join("core_char_3.dat").exists());
        assert_eq!(std::fs::read(&main).unwrap(), b"played since");
        assert_eq!((undone.replaced, undone.removed), (1, 1));
        // And undoing the undo puts the copy back.
        undo(&undone, &store).unwrap();
        assert!(potato.join("core_char_3.dat").exists());
        assert_eq!(backup::list(&store.dir).len(), 3);
    }

    /// The main's settings go wrong in game and the next sync copies them
    /// to the alts: the backup made before the last good sync still holds
    /// the main's good settings, and syncing again after restoring it
    /// fixes the alts.
    #[test]
    fn recovers_from_a_broken_main() {
        if !crate::eve_match::running_client_pids().is_empty() {
            return; // apply refuses while a real client runs
        }
        let f = fixture("broken-main");
        let settings = &f.scan.layout.root;
        let store = Store::at(f.tmp.join("backups"), 10);
        let opts = Options {
            left_out: Group::ACCOUNT.to_vec(),
            ..Options::default()
        };
        let sync = || {
            let p = plan(&f.scan, &f.accounts, 1, &[2], opts.clone()).unwrap();
            apply(&p.staged, settings, "copy settings", &store).unwrap()
        };
        let main = f.scan.layout.default_dir().join("core_char_1.dat");
        let alt = f.scan.layout.profile_dir("Potato").join("core_char_2.dat");

        let good = sync();
        let good_main = std::fs::read(&main).unwrap();
        let good_alt = std::fs::read(&alt).unwrap();

        std::fs::write(&main, file(1, "broken")).unwrap();
        sync();
        assert_ne!(std::fs::read(&alt).unwrap(), good_alt);

        // Restore the backup made before the good sync, then sync again.
        let restore = backup::plan_restore(&good.backup, None).unwrap();
        apply(&restore.staged, settings, "restore", &store).unwrap();
        assert_eq!(std::fs::read(&main).unwrap(), good_main);
        sync();
        assert_eq!(std::fs::read(&alt).unwrap(), good_alt);
    }

    #[test]
    fn several_saves_have_one_backup_and_one_undo() {
        if !crate::eve_match::running_client_pids().is_empty() {
            return; // apply refuses while a real client runs
        }
        let f = fixture("batch");
        let settings = &f.scan.layout.root;
        let dir = f.scan.layout.default_dir();
        let (one, two) = (dir.join("core_user_10.dat"), dir.join("core_char_1.dat"));
        let before = [&one, &two].map(|p| std::fs::read(p).unwrap());
        // As many as are kept, of which the oldest mustn't go for a batch.
        let store = Store::at(f.tmp.join("backups"), 3);
        for _ in 0..2 {
            store.take(settings, "before", Vec::new()).unwrap();
        }
        let write = |path: &Path, data: &'static [u8]| {
            let path = path.to_path_buf();
            move || {
                let mut staged = Staged::default();
                staged.write(path, data.to_vec());
                Ok(staged)
            }
        };
        // The third is of the first's file.
        let all = vec![write(&one, b"a"), write(&two, b"b"), write(&one, b"c")];
        let (applied, result) = apply_all(all, settings, "several", &store);
        assert_eq!(result, Ok(()));
        let applied = applied.unwrap();
        assert_eq!((applied.touched.len(), applied.replaced), (2, 2));
        assert_eq!(std::fs::read(&one).unwrap(), b"c");
        assert_eq!(backup::list(&store.dir).len(), 3);
        undo(&applied, &store).unwrap();
        let after = [&one, &two].map(|p| std::fs::read(p).unwrap());
        assert_eq!(after, before);

        // What was written before it went wrong can be taken back.
        let all: Vec<Box<dyn FnOnce() -> Result<Staged, String>>> = vec![
            Box::new(write(&two, b"b")),
            Box::new(|| Err("unreadable".into())),
        ];
        let (applied, result) = apply_all(all, settings, "several", &store);
        assert_eq!(result, Err((1, "unreadable".into())));
        undo(&applied.unwrap(), &store).unwrap();
        assert_eq!(std::fs::read(&two).unwrap(), before[1]);
    }

    #[test]
    fn writes_only_into_profiles() {
        let f = fixture("outside");
        let settings = &f.scan.layout.root;
        let mut staged = Staged::default();
        staged.write(settings.join("prefs.ini"), b"x".to_vec());
        let store = Store::at(f.tmp.join("backups"), 10);
        assert!(apply(&staged, settings, "copy", &store).is_err());
        assert!(!settings.join("prefs.ini").exists());
        assert!(backup::list(&store.dir).is_empty());
    }
}
