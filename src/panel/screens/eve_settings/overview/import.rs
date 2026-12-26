//! Importing an overview: that of another account, or the one it had before a
//! change, is shown as this one's, as a change that isn't saved, and can be
//! changed on before it is. Of a backup, each account can have its own again.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{canvas, AsyncWindowContext, Bounds, ClickEvent};

use super::*;
use crate::clock::LocalTime;
use crate::eve_settings::backup;
use crate::eve_settings::overview_setup::{self, import, import::Whole};
use crate::eve_settings::sync::Staged;
use crate::panel::screens::eve_settings::picker::{face_of, face_side, want_faces};

type Show = Box<dyn FnOnce(&mut Window, &mut App)>;

/// What takes longer to read says so.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// What's in the place of an account's own until it's saved.
#[derive(Clone)]
pub(super) struct Import {
    pub whole: Arc<Whole>,
    pub from: Origin,
    /// When it was saved or backed up, as [`LocalTime::said`].
    pub when: String,
    /// The account has it already: a backup may have others for others.
    pub same: bool,
}

#[derive(Clone)]
pub(super) enum Origin {
    Account(u64),
    Backup(Kept),
}

/// What a backup has of an account's overview.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Same,
    Another,
    /// It had none, and has one now.
    HadNone,
    NotInIt,
    Damaged,
}

/// A backup, and what it has of each account.
#[derive(Clone, Default)]
pub(super) struct Kept {
    /// "Sync Overview".
    before: String,
    when: String,
    accounts: Vec<(u64, Then)>,
    /// Their files now, and in the backup.
    files: Vec<(PathBuf, PathBuf)>,
}

impl Then {
    fn is_other(self) -> bool {
        matches!(self, Then::Another | Then::HadNone)
    }
}

impl Kept {
    fn of(&self, account: u64) -> Then {
        let its = self.accounts.iter().find(|(id, _)| *id == account);
        its.map_or(Then::NotInIt, |(_, then)| *then)
    }

    fn those(&self, is: impl Fn(Then) -> bool) -> Vec<u64> {
        let its = self.accounts.iter().filter(|(_, then)| is(*then));
        its.map(|(id, _)| *id).collect()
    }

    /// Those that would get another one back, or none.
    fn to_restore(&self) -> Vec<u64> {
        self.those(Then::is_other)
    }
}

/// An account whose overview can be imported.
struct Source {
    id: u64,
    when: Option<String>,
    /// None if it never had one.
    whole: Result<Option<Arc<Whole>>, String>,
    /// The one that's shown has it already.
    same: bool,
}

struct Found {
    accounts: Vec<Source>,
    /// The newest first.
    backups: Vec<Kept>,
}

/// What there is to import, for the menu.
#[derive(Default)]
pub(super) struct Sources {
    /// None while they're read.
    found: Option<Found>,
    /// For which account.
    of: u64,
    /// Another number each time they're read.
    asked: usize,
}

/// Read them, off the UI thread. `its`: the file of the one that's shown.
fn look(its: PathBuf, others: Vec<(u64, PathBuf)>) -> Vec<Source> {
    let now = LocalTime::now();
    let its = Whole::read(&its).ok().flatten();
    let of = |(id, file): (u64, PathBuf)| {
        let saved = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let whole = Whole::read(&file).map(|w| w.map(Arc::new));
        let same = match (&whole, &its) {
            (Ok(Some(whole)), Some(its)) => whole.is_in(its),
            _ => false,
        };
        let when = saved.map(LocalTime::at);
        let source = Source {
            id,
            when: when.map(|w| w.said(&now)),
            whole,
            same,
        };
        (when.map(|w| w.compact()), source)
    };
    let mut all: Vec<_> = others.into_iter().map(of).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all.into_iter().map(|(_, source)| source).collect()
}

/// The backups made of the settings in `root`, of which each account has its
/// file.
fn look_back(root: &Path, dir: &Path, accounts: &[(u64, PathBuf)]) -> Vec<Kept> {
    let now = LocalTime::now();
    let there: Vec<_> = (accounts.iter())
        .map(|(_, file)| edit::read(file).ok())
        .collect();
    // Most have the same file as the one before them.
    let mut last: Vec<Option<(Vec<u8>, Then)>> = accounts.iter().map(|_| None).collect();
    let mut all = Vec::new();
    for backup in backup::list(dir) {
        let Some(time) = backup.time().filter(|_| backup.settings == root) else {
            continue;
        };
        let mut kept = Kept {
            before: backup.before(),
            when: time.said(&now),
            accounts: Vec::new(),
            files: Vec::new(),
        };
        for (i, (id, file)) in accounts.iter().enumerate() {
            let Ok(rel) = file.strip_prefix(root) else {
                continue;
            };
            let copy = backup.dir.join(rel);
            let then = match std::fs::read(&copy) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Then::NotInIt,
                Err(_) => Then::Damaged,
                Ok(data) => match &last[i] {
                    Some((before, then)) if *before == data => *then,
                    _ => {
                        let then = match (edit::read(&copy), &there[i]) {
                            (Err(_), _) => Then::Damaged,
                            (Ok(then), Some(now)) if import::is_in(&then, now) => Then::Same,
                            (Ok(then), _) if overview_setup::read(&then).is_none() => Then::HadNone,
                            _ => Then::Another,
                        };
                        last[i] = Some((data, then));
                        then
                    }
                },
            };
            kept.accounts.push((*id, then));
            kept.files.push((file.clone(), copy));
        }
        all.push(kept);
    }
    all
}

/// "today at 14:05" and "on 24 December at 20:31", in a sentence.
pub(super) fn on(when: &str) -> String {
    match when.strip_prefix("Today") {
        Some(at) => format!("today{at}"),
        None => format!("on {when}"),
    }
}

/// "with 2 changes made here".
fn with_changes(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => ", with 1 change made here,".into(),
        n => format!(", with {n} changes made here,"),
    }
}

impl Overview {
    /// The button that opens the menu of what can be imported.
    pub(super) fn import_button(&self, account: u64, cx: &Context<Self>) -> gpui::Div {
        let place = Rc::new(Cell::new(Bounds::default()));
        let drawn = place.clone();
        let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
        let page = cx.entity();
        let button = Button::new("import-from", "Import From")
            .icon(icons::caret_down())
            .selected(self.import_menu.read(cx).is_open())
            .disabled(self.is_saving(cx))
            .on_click(move |ev, window, cx| {
                let by_key = matches!(ev, ClickEvent::Keyboard(_));
                commit_typing(window, cx);
                open(&page, account, place.get(), by_key, window, cx);
            });
        div()
            .relative()
            .flex_none()
            .child(button)
            .child(measure.absolute().inset_0())
    }

    /// Read again what there is. It's done when the task is.
    fn look_for_sources(&mut self, account: u64, cx: &mut Context<Self>) -> Task<()> {
        let owners = self.files.read(cx).owners(Who::Account);
        let Some(its) = owners.iter().find(|o| o.id == account) else {
            return Task::ready(());
        };
        let its = its.file.clone();
        let all: Vec<_> = owners.iter().map(|o| (o.id, o.file.clone())).collect();
        let root = self.files.read(cx).root().cloned().unwrap_or_default();
        let store = self.shared.config(cx).sync.backups();
        let asked = self.sources.update(cx, |s, _| {
            // What was there the last time is shown meanwhile.
            if s.of != account {
                s.found = None;
            }
            (s.of, s.asked) = (account, s.asked + 1);
            s.asked
        });
        let known: Vec<u64> = all.iter().map(|(id, _)| *id).collect();
        self.renew_found(&known, &known, cx);
        let task = cx.background_spawn(async move {
            let backups = look_back(&root, &store.dir, &all);
            let others = all.into_iter().filter(|(id, _)| *id != account);
            Found {
                accounts: look(its, others.collect()),
                backups,
            }
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                let news = this.sources.update(cx, |s, _| {
                    let news = s.asked == asked;
                    if news {
                        s.found = Some(found);
                    }
                    news
                });
                if news {
                    this.import_menu.update(cx, |m, cx| m.renew(cx));
                }
            });
        })
    }

    fn import(&mut self, account: u64, import: Import, cx: &mut Context<Self>) {
        self.change(account, cx, |_| Ok(()));
        if self.is_saving(cx) {
            return;
        }
        if let Some(Ok(Some(draft))) = self.drafts.get_mut(&account) {
            draft.now = import.whole.setup.clone();
            draft.import = Some(import);
        }
        self.wait_for_this(account, cx);
        self.picked.remove(&account);
        self.forget_fields();
    }

    /// The game saved these again, `changed` those with another overview: the
    /// menu says so if it's open. Each stays in its place.
    pub(super) fn renew_sources(&mut self, saved: &[u64], changed: &[u64], cx: &mut Context<Self>) {
        if self.import_menu.read(cx).is_open() {
            self.renew_found(saved, changed, cx);
            self.import_menu.update(cx, |m, cx| m.renew(cx));
        }
    }

    /// What was read of the accounts, as the page has them by now.
    fn renew_found(&mut self, saved: &[u64], changed: &[u64], cx: &mut Context<Self>) {
        let now = LocalTime::now();
        let follow = &self.follow;
        self.sources.update(cx, |sources, _| {
            let own = follow.whole(sources.of);
            let own_changed = changed.contains(&sources.of);
            let found = sources.found.iter_mut().flat_map(|f| &mut f.accounts);
            for source in found {
                if saved.contains(&source.id) {
                    source.when = follow.when(source.id).map(|w| w.said(&now));
                }
                if changed.contains(&source.id) && follow.when(source.id).is_some() {
                    source.whole = Ok(follow.whole(source.id));
                }
                if own_changed || changed.contains(&source.id) {
                    let whole = source.whole.as_ref().ok().and_then(|w| w.as_ref());
                    let both = whole.zip(own.as_ref());
                    source.same = both.is_some_and(|(whole, own)| whole.is_in(own));
                }
            }
        });
    }

    /// The accounts in `changed` have another overview now: so a backup that's
    /// shown may have another of them, or the same.
    pub(super) fn renew_backups(&mut self, changed: &[u64], cx: &mut Context<Self>) {
        for (account, draft) in &self.drafts {
            let Ok(Some(draft)) = draft else { continue };
            let Some(Origin::Backup(kept)) = draft.import.as_ref().map(|i| &i.from) else {
                continue;
            };
            let its = kept.accounts.iter().zip(&kept.files);
            let its = its.filter(|((id, _), _)| changed.contains(id));
            let its: Vec<_> = its
                .map(|((id, _), (_, copy))| (*id, copy.clone(), self.follow.whole(*id)))
                .collect();
            let (account, when) = (*account, kept.when.clone());
            let task = cx.background_spawn(async move {
                let then = |(id, copy, now): (u64, PathBuf, Option<Arc<Whole>>)| {
                    let then = match (Whole::read(&copy), now) {
                        (Err(_), _) => Then::Damaged,
                        (Ok(None), None) => Then::Same,
                        (Ok(None), Some(_)) => Then::HadNone,
                        (Ok(Some(then)), Some(now)) if then.is_in(&now) => Then::Same,
                        _ => Then::Another,
                    };
                    (id, then)
                };
                its.into_iter().map(then).collect::<Vec<_>>()
            });
            cx.spawn(async move |this, cx| {
                let now = task.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(Ok(Some(draft))) = this.drafts.get_mut(&account) else {
                        return;
                    };
                    let from = draft.import.as_mut().map(|i| &mut i.from);
                    let Some(Origin::Backup(kept)) = from else {
                        return;
                    };
                    if kept.when == when {
                        for (id, then) in &mut kept.accounts {
                            let its = now.iter().find(|(of, _)| of == id);
                            *then = its.map_or(*then, |(_, then)| *then);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Where the one shown is from, on top of the page.
    pub(super) fn imported_from(&self, account: u64, cx: &App) -> Option<String> {
        let import = self.draft(account)?.import.as_ref()?;
        Some(match &import.from {
            Origin::Account(of) => format!("imported from {}", self.name_of(*of, cx)),
            Origin::Backup(_) => format!("as it was {}", on(&import.when)),
        })
    }

    /// Over the buttons, once something is imported: what they do with it.
    pub(super) fn import_line(
        &self,
        account: u64,
        draft: &Draft,
        cx: &Context<Self>,
    ) -> Option<gpui::Div> {
        let import = draft.import.as_ref()?;
        let its = self.name_of(account, cx);
        let with = with_changes(draft.now.changes(&import.whole.setup));
        let (when, then) = (on(&import.when), import.same && with.is_empty());
        let mut says = match &import.from {
            Origin::Account(of) if then => {
                format!("{its} has the same overview as {}.", self.name_of(*of, cx))
            }
            Origin::Account(of) => {
                let of = self.name_of(*of, cx);
                format!("The overview of {of}{with} replaces that of {its}.")
            }
            Origin::Backup(_) if then => format!("{its} had the same overview {when} as now."),
            Origin::Backup(_) => {
                format!("The overview {its} had {when}{with} replaces the one it has now.")
            }
        };
        if let Origin::Backup(kept) = &import.from {
            says = self.with_notes(says, kept, cx);
        }
        if let Some(sync) = self.syncing().filter(|s| s.account == account && !then) {
            let to = synced::some_of(&self.names_of(&sync.to, cx));
            says = format!("{says} Save also copies it to {to}.");
        }
        let when = match &import.from {
            Origin::Account(_) => format!("Saved {when}."),
            Origin::Backup(kept) => format!("Backed up {when}, before: {}.", kept.before),
        };
        let says = div()
            .id("import-line")
            .min_w_0()
            .flex_1()
            .child(Note::new(says, Tone::Normal).dense())
            .tip(when);
        let all = self.restore_button(account, draft, import, cx);
        let line = div().flex().items_center().gap(size::S8);
        Some(line.pb(size::S4).child(says).children(all))
    }

    /// And of whom the backup has none.
    pub(super) fn with_notes(&self, mut says: String, kept: &Kept, cx: &App) -> String {
        let of = |is: Then| {
            let names = self.names_of(&kept.those(|then| then == is), cx);
            (!names.is_empty()).then(|| (synced::some_of(&names), names.len() == 1))
        };
        if let Some((names, _)) = of(Then::HadNone) {
            says = format!("{says} {names} had none.");
        }
        if let Some((names, one)) = of(Then::NotInIt) {
            let verb = if one { "isn't" } else { "aren't" };
            says = format!("{says} {names} {verb} in that backup.");
        }
        if let Some((names, _)) = of(Then::Damaged) {
            says = format!("{says} That backup is damaged for {names}.");
        }
        says
    }

    /// Beside that, while a backup is shown.
    pub(super) fn restore_button(
        &self,
        account: u64,
        draft: &Draft,
        import: &Import,
        cx: &Context<Self>,
    ) -> Option<gpui::Div> {
        let Origin::Backup(kept) = &import.from else {
            return None;
        };
        let ids = kept.to_restore();
        let changed = |id: &u64| self.draft(*id).is_some_and(Draft::is_touched);
        let others = ids.iter().copied().filter(|id| *id != account);
        let unsaved: Vec<u64> = others.filter(changed).collect();
        let files = self.files.read(cx);
        let blocked = if files.clients > 0 {
            Some("Close every EVE client first.".to_string())
        } else if draft.now.changes(&import.whole.setup) > 0 {
            Some("It would drop the changes made here. Save them, or import it again.".into())
        } else if !unsaved.is_empty() {
            let on = synced::some_of(&self.names_of(&unsaved, cx));
            Some(format!("Save or discard the changes on {on} first."))
        } else {
            None
        };
        if ids.is_empty() {
            return None;
        }
        let names = self.names_of(&ids, cx).join(", ");
        let disabled = blocked.is_some() || !files.can_write() || self.is_saving(cx);
        let tip = blocked.unwrap_or_else(|| {
            format!(
                "Gives each account its own overview back, as it was {}, and nothing else of \
                 its settings: {names}. Every settings profile is backed up first.",
                on(&import.when)
            )
        });
        let button = Button::new("restore-for-all", "Restore for All")
            .disabled(disabled)
            .tip(tip)
            .on_click(cx.listener(move |this, _, _, cx| this.restore_all(account, cx)));
        Some(div().flex_none().child(button))
    }

    /// Give each account the overview it had: one write, with one Undo.
    fn restore_all(&mut self, account: u64, cx: &mut Context<Self>) {
        let import = self.draft(account).and_then(|d| d.import.as_ref());
        let Some(Origin::Backup(kept)) = import.map(|i| &i.from) else {
            return;
        };
        if !self.files.read(cx).can_write() {
            return;
        }
        let its = kept.accounts.iter().zip(&kept.files);
        let its = its.filter(|((_, then), _)| then.is_other());
        let files: Vec<_> = its.map(|(_, files)| files.clone()).collect();
        let to = synced::accounts(files.len());
        let done = format!("Overview of {to} as it was {}.", on(&kept.when));
        self.saving = Some(account);
        self.problem = None;
        let make = move || restore(&files);
        self.files
            .update(cx, |f, cx| f.restore("restore overviews", done, make, cx));
    }

    /// Show the overview that an account had in a backup.
    fn import_kept(&mut self, account: u64, kept: Kept, cx: &mut Context<Self>) {
        let at = kept.accounts.iter().position(|(id, _)| *id == account);
        let Some((_, copy)) = at.map(|at| kept.files[at].clone()) else {
            return;
        };
        let task = cx.background_spawn(async move { Whole::read(&copy) });
        cx.spawn(async move |this, cx| {
            let whole = task.await;
            let _ = this.update(cx, |this, cx| match whole {
                Ok(Some(whole)) => {
                    let own = this.follow.whole(account);
                    let all: Vec<u64> = kept.accounts.iter().map(|(id, _)| *id).collect();
                    let import = Import {
                        // The menu may be from before the game saved it.
                        same: own.is_some_and(|own| whole.is_in(&own)),
                        whole: Arc::new(whole),
                        when: kept.when.clone(),
                        from: Origin::Backup(kept),
                    };
                    this.import(account, import, cx);
                    this.renew_backups(&all, cx);
                }
                Ok(None) => {}
                Err(e) => {
                    this.problem = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Stage what each of these files had in its copy.
fn restore(files: &[(PathBuf, PathBuf)]) -> Result<Staged, String> {
    let now: Vec<PathBuf> = files.iter().map(|(file, _)| file.clone()).collect();
    edit::stage(&now, |file, root| {
        let its = files.iter().find(|(f, _)| f == file);
        let copy = its.map(|(_, copy)| copy).ok_or("it isn't in the backup")?;
        import::restore(&edit::read(copy)?, root);
        Ok(())
    })
}

/// How many backups are in the menu itself.
const NEWEST: usize = 8;

/// Those in the menu.
fn backup_items(
    page: &WeakEntity<Overview>,
    account: u64,
    name: &str,
    backups: &[Kept],
) -> Vec<MenuItem> {
    let item = |kept: &Kept| {
        let why = match kept.of(account) {
            Then::Damaged => Some("Damaged".to_string()),
            Then::NotInIt => Some(format!("{name} Isn't in It")),
            Then::HadNone => Some("No Overview".into()),
            _ if !kept.to_restore().is_empty() => None,
            // Of those that can be read.
            _ if !kept.those(|then| then == Then::Damaged).is_empty() => {
                Some("Partly Damaged".into())
            }
            _ => Some("The Same".into()),
        };
        let (page, its) = (page.clone(), kept.clone());
        let before = format!("Before {}", kept.before);
        let item = MenuItem::new(kept.when.clone(), move |_, cx| {
            let _ = page.update(cx, |this, cx| this.import_kept(account, its.clone(), cx));
        });
        let item = item.right(before.clone());
        match why {
            Some(why) => item.blocked(Some(why)).more(before),
            None => item,
        }
    };
    let (newest, older) = backups.split_at(backups.len().min(NEWEST));
    let mut items: Vec<MenuItem> = newest.iter().map(item).collect();
    if !items.is_empty() {
        items.insert(0, MenuItem::heading("Before a Change"));
    }
    if !older.is_empty() {
        items.push(MenuItem::submenu("Older", older.iter().map(item).collect()));
    }
    items
}

/// Open the menu under its button.
fn open(
    page: &Entity<Overview>,
    account: u64,
    under: Bounds<Pixels>,
    by_key: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let reading = page.update(cx, |this, cx| this.look_for_sources(account, cx));
    let read = page.read(cx);
    let (menu, sources) = (read.import_menu.clone(), read.sources.clone());
    let is_there = sources.read(cx).found.is_some();
    let (files, shared) = (read.files.clone(), read.shared.clone());
    let changes = read.draft(account).map_or(0, Draft::changes);
    let (side, name) = (face_side(window), read.name_of(account, cx));
    // The list of accounts, which has them too, may not be shown.
    want_faces(&files, side, &shared, cx);
    let page = page.downgrade();
    let make = move |cx: &App| {
        let Some(found) = &sources.read(cx).found else {
            return vec![vec![MenuItem::note("Reading EVE's settings…")]];
        };
        let mut accounts = vec![MenuItem::heading("Other Accounts")];
        for source in &found.accounts {
            let owners = files.read(cx).owners(Who::Account).iter();
            let Some(owner) = owners.clone().find(|o| o.id == source.id) else {
                continue;
            };
            let when = source.when.clone().unwrap_or_default();
            let import = source.whole.as_ref().ok().cloned().flatten();
            let import = import.map(|whole| Import {
                whole,
                from: Origin::Account(source.id),
                when: when.clone(),
                same: source.same,
            });
            let why = match &source.whole {
                Err(_) => Some("Can't Be Read"),
                Ok(None) => Some("No Overview"),
                Ok(_) => source.same.then_some("The Same"),
            };
            let page = page.clone();
            let item = MenuItem::new(owner.name.clone(), move |_, cx| {
                if let Some(import) = import.clone() {
                    let _ = page.update(cx, |this, cx| this.import(account, import, cx));
                }
            });
            let face = face_of(owner, side, shared.pilots.read(cx));
            accounts.push(
                item.portrait(face)
                    .right(when)
                    .beside(&owner.note)
                    .more(&owner.note)
                    .blocked(why),
            );
        }
        if accounts.len() == 1 {
            accounts.push(MenuItem::note("There's no other account."));
        }
        let lost = match changes {
            0 => None,
            1 => Some("Your change here is dropped then.".to_string()),
            n => Some(format!("Your {n} changes here are dropped then.")),
        };
        let backups = backup_items(&page, account, &name, &found.backups);
        let lost = lost.map(MenuItem::note).into_iter().collect();
        vec![accounts, backups, lost]
    };
    let show: Show = Box::new(move |window, cx| {
        menu.update(cx, |m, cx| m.open_under(make, under, by_key, window, cx));
    });
    if is_there {
        reading.detach();
        return show(window, cx);
    }
    // It opens with what there is, or says that it's read if that takes long.
    let show = Rc::new(Cell::new(Some(show)));
    let late = show.clone();
    let open = |show: Rc<Cell<Option<Show>>>, cx: &mut AsyncWindowContext| {
        let _ = cx.update(|window, cx| {
            if let Some(show) = show.take() {
                show(window, cx);
            }
        });
    };
    window
        .spawn(cx, async move |cx| {
            reading.await;
            open(show, cx);
        })
        .detach();
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            open(late, cx);
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::marshal::{self, test_util::*};
    use crate::eve_settings::sync;

    /// An account's file: an overview with one tab, none if it's 0, and a
    /// setting of something else.
    fn file(tab: i32, camera: i32) -> Vec<u8> {
        let mut root = vec![(s("ui"), dict(vec![(s("cameraOffset"), setting(i(camera)))]))];
        if tab > 0 {
            let tab = dict(vec![(s("name"), s(&format!("Tab {tab}")))]);
            let tabs = setting(dict(vec![(i(0), tab)]));
            root.push((s("overview"), dict(vec![(s("tabsettings_new"), tabs)])));
        }
        marshal::dump(&dict(root))
    }

    #[test]
    fn a_backup_gives_each_account_its_own_again() {
        let dir = crate::test_dir::TestDir::new();
        let root = dir.join("eve");
        let folder = root.join("settings_Default");
        std::fs::create_dir_all(&folder).unwrap();
        let of = |id: u64| folder.join(format!("core_user_{id}.dat"));
        let put = |id, tab, camera| std::fs::write(of(id), file(tab, camera)).unwrap();
        put(1, 1, 1);
        put(2, 2, 2);
        put(3, 0, 3);
        let store = backup::Store::at(dir.join("backups"), 5);
        let staged = |id| {
            edit::stage(&[of(id)], |_, root| {
                *root = marshal::load(&file(1, 5)).unwrap();
                Ok(())
            })
            .unwrap()
        };
        let write = |id| sync::apply(&staged(id), &root, "sync overview", &store);
        if write(2).is_err() {
            return; // apply refuses while a real client runs
        }
        // Since then: another camera, and an account that's new.
        put(2, 1, 6);
        put(4, 4, 4);
        put(3, 1, 7);
        let accounts: Vec<_> = (1..=4).map(|id| (id, of(id))).collect();
        let backups = look_back(&root, &store.dir, &accounts);
        assert_eq!(backups.len(), 1);
        let kept = &backups[0];
        assert_eq!(kept.before, "Sync Overview");
        assert!(kept.when.starts_with("Today at "), "{}", kept.when);
        let then = [1, 2, 3, 4].map(|id| kept.of(id));
        use Then::*;
        assert_eq!(then, [Same, Another, HadNone, NotInIt]);

        let staged = restore(&[kept.files[1].clone()]).unwrap();
        assert_eq!(staged.writes.len(), 1);
        // Only the overview: the camera is as it is now.
        assert_eq!(staged.writes[0].1, file(2, 6));
        // It had none: none again.
        let staged = restore(&[kept.files[2].clone()]).unwrap();
        assert_eq!(staged.writes[0].1, file(0, 7));
        // Those that have the same aren't written.
        assert!(restore(&[kept.files[0].clone()]).unwrap().writes.is_empty());

        // Damaged since: it says so, and nothing is staged.
        std::fs::write(&kept.files[1].1, b"no settings").unwrap();
        let again = look_back(&root, &store.dir, &accounts);
        assert_eq!(again[0].of(2), Damaged);
        assert!(restore(&kept.files[..2]).is_err());
        // Of another folder's settings: not listed.
        assert!(look_back(&dir.join("other"), &store.dir, &accounts).is_empty());
    }

    #[test]
    fn a_time_fits_in_a_sentence() {
        assert_eq!(on("Today at 14:05"), "today at 14:05");
        assert_eq!(on("24 December at 20:31"), "on 24 December at 20:31");
    }
}
