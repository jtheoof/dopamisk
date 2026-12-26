//! The page follows the game, which saves an account's settings about once a
//! minute while it runs: what's shown is read again then. What was changed
//! here stays, on top of what the game saved, and so does an import from an
//! account that the game saves.

use std::path::PathBuf;
use std::time::Duration;

use super::import::Origin;
use super::*;
use crate::clock::LocalTime;
use crate::eve_settings::overview_setup::import::Whole;
use crate::eve_settings::sync::{stamp, Stamp};

/// How often the files are looked at while the page is seen: only when they
/// were written, unless that's another time.
const LOOK: Duration = Duration::from_secs(1);
/// A file that can't be read is still being written until it's this old.
const WRITING: Duration = Duration::from_secs(10);
/// How long it's said that the game changed what's shown.
const SAID: Duration = Duration::from_secs(6);
/// How often the files are listed again for an account that isn't there.
const TRIES: usize = 30;

/// The accounts with changes whose files are gone: each is looked for a while,
/// and again when something else changed.
#[derive(Default)]
struct Missing {
    /// Them, and what else there was.
    of: (Vec<u64>, [usize; 3]),
    tries: usize,
}

impl Missing {
    fn looks(&mut self, mut accounts: Vec<u64>, there: [usize; 3]) -> bool {
        accounts.sort_unstable();
        let of = (accounts, there);
        if self.of != of {
            *self = Missing { of, tries: 0 };
        }
        let looks = !self.of.0.is_empty() && self.tries < TRIES;
        self.tries += usize::from(looks);
        looks
    }
}

/// A file, as it was read.
#[derive(Clone)]
struct Seen {
    file: PathBuf,
    stamp: Stamp,
    /// None without an overview, or if it can't be read.
    whole: Option<Arc<Whole>>,
}

#[derive(Default)]
pub(super) struct Follow {
    /// By account.
    seen: HashMap<u64, Seen>,
    /// How often the game saved another overview.
    pub news: usize,
    /// The [`Files::writes`] when they were read.
    writes: usize,
    watches: bool,
    missing: Missing,
    /// The account that was changed in the game just now, and when.
    said: Option<(u64, String)>,
    _saying: Option<Task<()>>,
}

impl Follow {
    pub fn whole(&self, account: u64) -> Option<Arc<Whole>> {
        self.seen.get(&account)?.whole.clone()
    }

    /// When an account's file was written.
    pub fn when(&self, account: u64) -> Option<LocalTime> {
        Some(LocalTime::at(self.seen.get(&account)?.stamp.0))
    }
}

/// What a file has.
enum Its {
    Overview(Option<Arc<Whole>>),
    /// It's being written.
    NotYet,
    Bad(String),
}

struct Look {
    account: u64,
    file: PathBuf,
    stamp: Option<Stamp>,
    its: Its,
    /// Not only when it was used last.
    changed: bool,
}

/// Read a file, `seen` before.
fn look(account: u64, file: PathBuf, seen: Option<&Seen>) -> Look {
    let before = stamp(&file);
    let whole = Whole::read(&file).map(|w| w.map(|w| Arc::new(w.only())));
    let writes = before.is_some_and(|(t, _)| t.elapsed().is_ok_and(|age| age < WRITING));
    // One that's replaced isn't there for a moment.
    let gone = before.is_none() && seen.is_some();
    let its = match whole {
        _ if gone || stamp(&file) != before => Its::NotYet,
        Err(_) if writes => Its::NotYet,
        Err(e) => Its::Bad(e),
        Ok(whole) => Its::Overview(whole),
    };
    let changed = match (&its, seen.map(|s| &s.whole)) {
        (Its::Overview(Some(now)), Some(Some(was))) => !now.is_in(was),
        (Its::Overview(None), Some(None)) => false,
        _ => true,
    };
    Look {
        account,
        file,
        stamp: before,
        its,
        changed,
    }
}

/// The same if it was written since, and whole.
fn look_again(account: u64, file: PathBuf, seen: Option<&Seen>) -> Option<Look> {
    let now = stamp(&file)?;
    if seen.is_some_and(|s| s.file == file && s.stamp == now) {
        return None;
    }
    let look = look(account, file, seen);
    (!matches!(look.its, Its::NotYet)).then_some(look)
}

impl Draft {
    pub(super) fn of(file: Setup) -> Draft {
        Draft {
            now: file.clone(),
            file,
            import: None,
        }
    }

    /// The same once its file has another overview, and what of the changes
    /// couldn't be put on top of that. `saved`: they were just saved.
    fn renewed(self, mut file: Setup, saved: bool) -> (Draft, Vec<String>) {
        let nothing = Vec::new();
        // Also saved with the changes of other pages, or made in the game too.
        if saved || self.now.is_saved(&file) {
            keep_ids(&self.now, &self.file, &mut file);
            return (Draft::of(file), nothing);
        }
        keep_ids(&self.file, &self.now, &mut file);
        // What's imported doesn't mind what was there.
        if self.import.is_some() {
            return (Draft { file, ..self }, nothing);
        }
        let (now, lost) = rebase(&self.file, &self.now, &file);
        let import = None;
        (Draft { file, now, import }, lost)
    }

    /// The same once the account it's imported from has another overview.
    fn import_renewed(&mut self, whole: &Whole) -> Vec<String> {
        let Some(import) = &mut self.import else {
            return Vec::new();
        };
        let mut setup = whole.setup.clone();
        keep_ids(&import.whole.setup, &self.now, &mut setup);
        let (now, lost) = rebase(&import.whole.setup, &self.now, &setup);
        self.now = now;
        import.whole = Arc::new(whole.known_as(setup));
        lost
    }
}

/// Whether a draft is still of use, once the files were listed again and its
/// own is `there`. Changes stay until it is: a file that's replaced is missing
/// for a moment.
fn stays(draft: &Result<Option<Draft>, String>, there: bool) -> bool {
    there || matches!(draft, Ok(Some(draft)) if draft.is_touched())
}

fn dropped_says(lost: &[String]) -> Option<String> {
    let what = lost.join("; ");
    match lost.len() {
        0 => None,
        1 => Some(format!("Your change is dropped: {what}.")),
        _ => Some(format!("Your changes are dropped: {what}.")),
    }
}

/// Of the files.
impl Overview {
    /// Read the accounts' overviews, if the files may have changed since.
    pub(super) fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let files = self.files.read(cx);
        let (revision, writes) = (files.revision, files.writes);
        if self.read_at == Some(revision) || !files.loaded() {
            return;
        }
        self.read_at = Some(revision);
        let owners = self.to_look_at(cx);
        let task = cx.background_spawn(async move {
            let read = |(id, file, seen): (_, _, Option<Seen>)| look(id, file, seen.as_ref());
            owners.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let there = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.read_at == Some(revision) {
                    let by_game = this.follow.writes == writes;
                    this.follow.writes = writes;
                    let there_now = |id: u64| there.iter().any(|l| l.account == id);
                    this.drafts.retain(|id, draft| stays(draft, there_now(*id)));
                    this.take(there, by_game, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn to_look_at(&self, cx: &App) -> Vec<(u64, PathBuf, Option<Seen>)> {
        let owners = self.files.read(cx).owners(Who::Account).iter();
        let of = |o: &Owner| (o.id, o.file.clone(), self.follow.seen.get(&o.id).cloned());
        owners.map(of).collect()
    }

    /// Look at the files now and then, as long as the page is seen.
    pub(super) fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.follow.watches || !self.files.read(cx).sees(Self::TITLE) {
            return;
        }
        self.follow.watches = true;
        self.follow.missing = Missing::default();
        cx.spawn_in(window, async move |this, cx| loop {
            let to_look = this.update_in(cx, |this, window, cx| {
                this.follow.watches = this.files.read(cx).sees(Self::TITLE);
                let looks = this.follow.watches && this.may_follow(window, cx);
                if looks && this.is_missing_one(cx) {
                    this.files.update(cx, |f, cx| f.load(cx));
                }
                let at = (this.read_at, this.was_saved.clone());
                let files = looks.then(|| (at, this.to_look_at(cx)));
                (this.follow.watches, files)
            });
            let Ok((true, files)) = to_look else { break };
            if let Some((at, files)) = files {
                let task = cx.background_spawn(async move {
                    let files = files.into_iter();
                    files
                        .filter_map(|(id, file, seen)| look_again(id, file, seen.as_ref()))
                        .collect::<Vec<_>>()
                });
                let there = task.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    // Else they're looked at again.
                    let still = at == (this.read_at, this.was_saved.clone());
                    if !there.is_empty() && still && this.may_follow(window, cx) {
                        this.take(there, true, cx);
                    }
                });
            }
            cx.background_executor().timer(LOOK).await;
        })
        .detach();
    }

    /// Whether to list the files again, as an account with changes had none.
    fn is_missing_one(&mut self, cx: &App) -> bool {
        let files = self.files.read(cx);
        let owners = files.owners(Who::Account);
        let kept = self.drafts.iter().filter(|(_, d)| stays(d, false));
        let gone = kept.filter(|(id, _)| !owners.iter().any(|o| o.id == **id));
        let gone = gone.map(|(id, _)| *id).collect();
        let there = [owners.len(), files.writes, files.clients];
        let there = [there[0], there[1] + self.follow.news, there[2]];
        self.follow.missing.looks(gone, there)
    }

    /// Not while Dopamisk writes, nor while something is typed or dragged.
    fn may_follow(&self, window: &Window, cx: &App) -> bool {
        let typing = || self.fields.values().any(|f| f.typing(window, cx));
        self.saving.is_none()
            && !self.is_writing(cx)
            && self.files.read(cx).settled()
            && !cx.has_active_drag()
            && !typing()
            && !self.filters.typing(window, cx)
    }

    /// What was read. `by_game`: nobody else wrote it.
    fn take(&mut self, there: Vec<Look>, by_game: bool, cx: &mut Context<Self>) {
        let went_well = matches!(self.files.read(cx).result, Some(Ok(_)));
        let mut saved = std::mem::take(&mut self.was_saved);
        saved.extend(self.saving.take().filter(|_| went_well));
        let shown = self.account(cx);
        // Those whose page shows something else.
        let mut other: Vec<u64> = Vec::new();
        let (mut all, mut changed) = (Vec::new(), Vec::new());
        for look in there {
            let id = look.account;
            let was_saved = saved.contains(&id);
            let whole = match look.its {
                Its::Overview(whole) => whole,
                Its::NotYet => {
                    self.follow.seen.remove(&id);
                    self.was_saved.extend(was_saved.then_some(id));
                    continue;
                }
                Its::Bad(e) => {
                    self.see(id, look.file, look.stamp, None);
                    changed.push(id);
                    match self.draft(id).is_some_and(Draft::is_touched) {
                        true => self.problem = Some(e),
                        false => drop(self.drafts.insert(id, Err(e))),
                    }
                    continue;
                }
            };
            all.push(id);
            if look.changed {
                changed.push(id);
            }
            let has = matches!(self.drafts.get(&id), Some(Ok(_)));
            let known = !look.changed && !was_saved && has;
            let setup = whole.as_ref().map(|w| w.setup.clone());
            self.see(id, look.file, look.stamp, whole);
            if known {
                continue;
            }
            let before = self.drafts.remove(&id).and_then(|d| d.ok().flatten());
            let draft = match (before, setup) {
                (_, None) => None,
                (None, Some(file)) => {
                    let (draft, lost) = self.kept(id, file, cx);
                    self.say_lost(id, &lost);
                    Some(draft)
                }
                (Some(before), Some(file)) => {
                    let shows = before.now.clone();
                    let (draft, lost) = before.renewed(file, was_saved);
                    self.say_lost(id, &lost);
                    self.keep_place(id, &shows, &draft.now);
                    if draft.now != shows {
                        other.push(id);
                    }
                    Some(draft)
                }
            };
            self.drafts.insert(id, Ok(draft));
        }
        other.extend(self.take_imports(&all, &changed));
        if !changed.is_empty() {
            self.follow.news += 1;
            self.renew_backups(&changed, cx);
            cx.notify();
        }
        self.see_sync_again(cx);
        self.renew_sources(&all, &changed, cx);
        if let Some(account) = shown.filter(|a| by_game && other.contains(a)) {
            self.say_updated(account, cx);
        }
    }

    fn see(&mut self, id: u64, file: PathBuf, stamp: Option<Stamp>, whole: Option<Arc<Whole>>) {
        let seen = stamp.map(|stamp| Seen { file, stamp, whole });
        match seen {
            Some(seen) => drop(self.follow.seen.insert(id, seen)),
            None => drop(self.follow.seen.remove(&id)),
        }
    }

    /// What's imported and not saved follows the account it's from. Those
    /// that show something else now.
    fn take_imports(&mut self, all: &[u64], changed: &[u64]) -> Vec<u64> {
        let now = LocalTime::now();
        let mut lost_of = Vec::new();
        let mut other = Vec::new();
        for (id, draft) in &mut self.drafts {
            let Ok(Some(draft)) = draft else { continue };
            let Some(import) = &mut draft.import else {
                continue;
            };
            let of = match import.from {
                Origin::Account(of) => Some(of),
                Origin::Backup(_) => None,
            };
            let when = of.filter(|of| all.contains(of));
            if let Some(when) = when.and_then(|of| self.follow.when(of)) {
                import.when = when.said(&now);
            }
            let news = of.filter(|of| changed.contains(of));
            if let Some(whole) = news.and_then(|of| self.follow.whole(of)) {
                let before = draft.now.clone();
                lost_of.push((*id, draft.import_renewed(&whole)));
                if draft.now != before {
                    other.push((*id, before));
                }
            }
            if news.is_some() || changed.contains(id) {
                let own = self.follow.whole(*id);
                if let Some(import) = &mut draft.import {
                    import.same = own.is_some_and(|own| import.whole.is_in(&own));
                }
            }
        }
        for (id, lost) in lost_of {
            self.say_lost(id, &lost);
        }
        for (id, before) in &other {
            if let Some(now) = self.draft(*id).map(|d| d.now.clone()) {
                self.keep_place(*id, before, &now);
            }
        }
        other.into_iter().map(|(id, _)| id).collect()
    }

    /// Which changes couldn't be put on top of what the game saved.
    fn say_lost(&mut self, account: u64, lost: &[String]) {
        let all = self.dropped.entry(account).or_default();
        for one in lost {
            if !all.contains(one) {
                all.push(one.clone());
            }
        }
    }

    /// Those, beside how many are left.
    pub(super) fn dropped_line(&self, account: u64) -> Option<AnyElement> {
        let says = dropped_says(self.dropped.get(&account)?)?;
        let line = div().flex_1().min_w_0();
        let line = line.child(Note::new(says, Tone::Negative));
        Some(line.into_any_element())
    }

    /// Say for a moment that the game changed what's shown.
    fn say_updated(&mut self, account: u64, cx: &mut Context<Self>) {
        let import = self.draft(account).and_then(|d| d.import.as_ref());
        let of = match import.map(|i| &i.from) {
            Some(Origin::Account(of)) => *of,
            _ => account,
        };
        let Some(at) = self.follow.when(of) else {
            return;
        };
        let says = format!("Updated from the game at {:02}:{:02}.", at.hour, at.minute);
        self.follow.said = Some((account, says));
        self.follow._saying = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = this.update(cx, |this, cx| {
                this.follow.said = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// That, beside what the changes are.
    pub(super) fn updated_line(&self, account: u64) -> Option<AnyElement> {
        let (of, says) = self.follow.said.as_ref()?;
        let says = (*of == account).then(|| Note::new(says.clone(), Tone::Secondary));
        Some(says?.into_any_element())
    }

    /// The tab that's picked may be gone: pick the one in its place then.
    fn keep_place(&mut self, account: u64, before: &Setup, now: &Setup) {
        let picked = self.picked.get(&account).copied();
        if let Some(id) = picked.filter(|id| now.tab(*id).is_none()) {
            self.picked.remove(&account);
            let there = before.window_of(id).and_then(|window| {
                let at = before.windows[window].iter().position(|t| t.id == id)?;
                Some(now.windows.get(window)?.get(at)?.id)
            });
            self.picked.extend(there.map(|id| (account, id)));
        }
        let filter = self.filters.picked.as_deref();
        if self.fields_of == Some(account) && filter.is_some_and(|f| now.filter(f).is_none()) {
            self.filters.forget();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::marshal::{self, test_util::*, Node};
    use crate::eve_settings::overview_setup::label;
    use crate::test_dir::TestDir;

    /// An account's file with these tabs, last used at `used`.
    fn file(tabs: &[&str], used: i32) -> Vec<u8> {
        let tab = |(n, name): (usize, &&str)| (i(n as i32), dict(vec![(s("name"), s(name))]));
        let tabs = dict(tabs.iter().enumerate().map(tab).collect());
        let mut tabs = setting(tabs);
        if let Node::Seq { items, .. } = &mut tabs {
            let mut bytes = vec![0x03];
            bytes.extend((133_000_000_000_000_000 + i64::from(used)).to_le_bytes());
            items[0] = Node::Raw { bytes, key: None };
        }
        marshal::dump(&dict(vec![(
            s("overview"),
            dict(vec![(s("tabsettings_new"), tabs)]),
        )]))
    }

    fn whole(tabs: &[&str]) -> Whole {
        Whole::of(marshal::load(&file(tabs, 1)).unwrap()).unwrap()
    }

    fn names(setup: &Setup) -> Vec<String> {
        setup.tabs().map(|t| label(&t.name)).collect()
    }

    /// As it was written a minute ago.
    fn put(path: &std::path::Path, data: &[u8], ago: u64) {
        std::fs::write(path, data).unwrap();
        let at = std::time::SystemTime::now() - Duration::from_secs(ago);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    fn seen(look: Look) -> Seen {
        let Its::Overview(whole) = look.its else {
            panic!("it can be read");
        };
        Seen {
            file: look.file,
            stamp: look.stamp.unwrap(),
            whole,
        }
    }

    #[test]
    fn an_account_that_is_gone_isnt_looked_for_forever() {
        let mut missing = Missing::default();
        assert!(!missing.looks(vec![], [2, 0, 0]));
        let looked = (0..TRIES * 3).filter(|_| missing.looks(vec![7], [2, 0, 0]));
        assert_eq!(looked.count(), TRIES);
        // Something was written.
        assert!(missing.looks(vec![7], [2, 1, 0]));
    }

    #[test]
    fn only_another_overview_is_news() {
        let dir = TestDir::new();
        let path = dir.join("core_user_1.dat");
        put(&path, &file(&["Combat"], 1), 90);
        let first = seen(look(1, path.clone(), None));
        assert!(look_again(1, path.clone(), Some(&first)).is_none());
        // Only used again.
        put(&path, &file(&["Combat"], 2), 60);
        let again = look_again(1, path.clone(), Some(&first)).unwrap();
        assert!(!again.changed);
        let again = seen(again);
        put(&path, &file(&["Combat", "Mining"], 3), 30);
        assert!(look_again(1, path, Some(&again)).unwrap().changed);
    }

    #[test]
    fn a_file_being_written_is_looked_at_again() {
        let dir = TestDir::new();
        let path = dir.join("core_user_1.dat");
        put(&path, &file(&["Combat"], 1), 90);
        let first = seen(look(1, path.clone(), None));
        let whole = file(&["Combat", "Mining"], 2);
        put(&path, &whole[..whole.len() / 2], 0);
        assert!(look_again(1, path.clone(), Some(&first)).is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(look_again(1, path.clone(), Some(&first)).is_none());
        assert!(matches!(
            look(1, path.clone(), Some(&first)).its,
            Its::NotYet
        ));
        put(&path, &whole, 0);
        assert!(look_again(1, path.clone(), Some(&first)).unwrap().changed);
        // Cut short for good.
        put(&path, &whole[..whole.len() / 2], 60);
        let bad = look_again(1, path, Some(&first)).unwrap();
        assert!(matches!(bad.its, Its::Bad(_)));
    }

    #[test]
    fn changes_stay_on_top_of_what_the_game_saved() {
        let mut draft = Draft::of(whole(&["Combat", "Mining"]).setup);
        let mining = draft.now.windows[0][1].id;
        draft.now.tab_mut(mining).unwrap().name = "Ore".into();
        let (draft, lost) = draft.renewed(whole(&["Combat", "Mining", "New"]).setup, false);
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(names(&draft.now), ["Combat", "Ore", "New"]);
        assert_eq!((draft.changes(), draft.now.windows[0][1].id), (1, mining));
        // Its tab is gone.
        let (gone, lost) = draft.clone().renewed(whole(&["Combat"]).setup, false);
        assert_eq!(gone.changes(), 0);
        assert_eq!(lost.len(), 1);
        // It was saved, or made in the game too.
        let (saved, _) = draft.renewed(whole(&["Combat", "Ore", "New"]).setup, false);
        assert_eq!(saved.changes(), 0);
        assert_eq!(saved.now.windows[0][1].id, mining);
    }

    #[test]
    fn changes_stay_while_the_file_is_missing() {
        let mut draft = Draft::of(whole(&["Combat"]).setup);
        assert!(!stays(&Ok(Some(draft.clone())), false));
        assert!(!stays(&Err("damaged".into()), false) && !stays(&Ok(None), false));
        draft.now.windows[0][0].name = "Fight".into();
        assert!(stays(&Ok(Some(draft)), false));
        assert!(stays(&Ok(None), true));
    }

    #[test]
    fn an_import_follows_its_account() {
        let from = whole(&["Combat", "Mining"]);
        let mut draft = Draft::of(whole(&["Mine"]).setup);
        draft.now = from.setup.clone();
        draft.import = Some(super::super::import::Import {
            whole: Arc::new(from),
            from: Origin::Account(2),
            when: String::new(),
            same: false,
        });
        draft.now.windows[0][0].name = "Fight".into();
        // The account itself is saved by the game: the import stays.
        let (mut draft, _) = draft.renewed(whole(&["Mine", "Two"]).setup, false);
        assert_eq!(names(&draft.now), ["Fight", "Mining"]);
        let lost = draft.import_renewed(&whole(&["Combat", "Mining", "Scan"]));
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(names(&draft.now), ["Fight", "Mining", "Scan"]);
        // The import, and one change on top.
        assert_eq!(draft.changes(), 2);
    }
}
