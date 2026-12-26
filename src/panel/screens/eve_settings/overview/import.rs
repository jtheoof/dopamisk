//! Importing an overview: that of another account is shown as this one's, as
//! a change that isn't saved, and can be changed on before it is.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{canvas, AsyncWindowContext, Bounds, ClickEvent};

use super::*;
use crate::clock::LocalTime;
use crate::eve_settings::overview_setup::import::Whole;
use crate::panel::screens::eve_settings::picker::{face_of, face_side};

type Show = Box<dyn FnOnce(&mut Window, &mut App)>;

/// What takes longer to read says so.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// What's in the place of an account's own until it's saved.
#[derive(Clone)]
pub(super) struct Import {
    pub whole: Arc<Whole>,
    from: Origin,
    /// When the game saved it, as [`LocalTime::said`].
    when: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Account(u64),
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

/// What there is to import, for the menu.
#[derive(Default)]
pub(super) struct Sources {
    /// None while they're read.
    found: Option<Vec<Source>>,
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
            .disabled(self.saving.is_some())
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
        let others = owners.iter().filter(|o| o.id != account);
        let others = others.map(|o| (o.id, o.file.clone())).collect();
        let asked = self.sources.update(cx, |s, _| {
            (s.found, s.asked) = (None, s.asked + 1);
            s.asked
        });
        let task = cx.background_spawn(async move { look(its, others) });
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
        if self.saving.is_some() {
            return;
        }
        if let Some(Ok(Some(draft))) = self.drafts.get_mut(&account) {
            draft.now = import.whole.setup.clone();
            draft.import = Some(import);
        }
        self.picked.remove(&account);
        self.forget_fields();
    }

    /// Where the one shown is from, on top of the page.
    pub(super) fn imported_from(&self, account: u64, cx: &App) -> Option<String> {
        let import = self.draft(account)?.import.as_ref()?;
        let Origin::Account(of) = import.from;
        Some(format!("imported from {}", self.name_of(of, cx)))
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
        let Origin::Account(of) = import.from;
        let mut says = format!(
            "The overview of {}{with} replaces that of {its}.",
            self.name_of(of, cx)
        );
        if let Some(sync) = self.syncing().filter(|s| s.account == account) {
            let to = synced::some_of(&self.names_of(&sync.to, cx));
            says = format!("{says} Save also copies it to {to}.");
        }
        let when = format!("The game saved it: {}.", import.when);
        let says = div()
            .id("import-line")
            .min_w_0()
            .flex_1()
            .child(Note::new(says, Tone::Normal).dense())
            .tip(when);
        Some(div().flex().items_center().gap(size::S8).child(says))
    }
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
    let side = face_side(window);
    let page = page.downgrade();
    let make = move |cx: &App| {
        let Some(found) = &sources.read(cx).found else {
            return vec![vec![MenuItem::note("Reading EVE's settings…")]];
        };
        let mut accounts = vec![MenuItem::heading("Other Accounts")];
        for source in found {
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
        vec![accounts, lost.map(MenuItem::note).into_iter().collect()]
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
