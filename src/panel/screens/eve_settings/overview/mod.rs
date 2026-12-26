//! An account's overview: a made-up one with its tabs and colours on top,
//! then its tabs, those of each overview window in a card. What's read and
//! written is `eve_settings::overview_setup`'s.

mod blink;
mod colours;
mod filters;
mod import;
mod later;
mod pictures;
mod preview;
mod signs;
mod slanted;
mod synced;
mod tabs;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use gpui::WeakEntity;

use super::files::Owner;
use super::*;
use crate::eve_settings::edit;
use crate::eve_settings::overview_setup::{
    self as setup, color_in, filter_label,
    groups::{Groups, Known},
    label,
    rebase::rebase,
    Setup, Style, Surface, Tab,
};
use crate::panel::kit::{commit_typing, ContextMenu, MenuItem, Truncated};
use crate::panel::motion;
use crate::panel::tokens::Rgb;

/// An account's overview in the file, and as it was changed here.
struct Draft {
    file: Setup,
    now: Setup,
    /// What takes the place of the file's, with the changes since.
    import: Option<import::Import>,
}

impl Draft {
    /// How many changes there are to save.
    fn changes(&self) -> usize {
        match &self.import {
            Some(import) => usize::from(!import.same) + self.now.changes(&import.whole.setup),
            None => self.now.changes(&self.file),
        }
    }

    /// Whether there's anything to discard.
    fn is_touched(&self) -> bool {
        self.import.is_some() || self.changes() > 0
    }
}

/// What's under the preview.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Tabs,
    Filters,
    Colours,
}

const PARTS: [(&str, Part); 3] = [
    ("Tabs", Part::Tabs),
    ("Filters", Part::Filters),
    ("Colours", Part::Colours),
];

pub struct Overview {
    files: Entity<Files>,
    shared: Shared,
    synced: synced::Synced,
    /// The accounts whose overview waits for the clients to close.
    waited: Vec<u64>,
    /// Those whose overview was saved when they did, until it's read again.
    was_saved: Vec<u64>,
    /// By account: nothing without an overview, or why it can't be read.
    drafts: BTreeMap<u64, Result<Option<Draft>, String>>,
    /// The [`Files::revision`] they were read at.
    read_at: Option<u64>,
    /// An account whose changes are being saved.
    saving: Option<u64>,
    part: Part,
    filters: filters::Filters,
    /// Whether it's the tags or the backgrounds that are listed, the state
    /// that was changed last there, and the one whose colours are open.
    surface: Surface,
    lit: Option<i128>,
    coloring_look: Option<i128>,
    /// Of the states.
    grips: HashMap<i128, gpui::FocusHandle>,
    /// Of the tabs of the account shown, by [`Tab::id`].
    fields: HashMap<usize, tabs::Fields>,
    fields_of: Option<u64>,
    typing: Option<tabs::Typing>,
    /// The tab whose colours are open.
    coloring: Option<usize>,
    /// A tab that was just added, for its name to be typed.
    to_name: Option<usize>,
    /// The filters' names have no room in lists as wide as their fields.
    wide_lists: bool,
    /// Why the last thing done here wasn't.
    problem: Option<String>,
    /// The tab picked in each account.
    picked: HashMap<u64, usize>,
    /// What EVE's groups are.
    known: Arc<BTreeMap<i128, Known>>,
    pulse: Entity<blink::Pulse>,
    preview: Entity<preview::Preview>,
    lists: Entity<Lists>,
    places: blink::Places,
    swatches: Entity<blink::Swatches>,
    /// Of a tab.
    menu: Entity<ContextMenu>,
    import_menu: Entity<ContextMenu>,
    sources: Entity<import::Sources>,
    _subs: Vec<Subscription>,
    _watching: Task<()>,
}

impl Page for Overview {
    const TITLE: &'static str = "Overview";
    const ORDER: u8 = 25;
    const WHO: Option<Who> = Some(Who::Account);
    const WAITS: bool = true;

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = cx.weak_entity();
        let pulse = cx.new(|_| blink::Pulse::new());
        let preview = cx.new(|cx| preview::Preview::new(page.clone(), pulse.clone(), cx));
        let places = blink::Places::default();
        let swatches = cx.new(|cx| blink::Swatches::new(places.clone(), pulse.clone(), cx));
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let import_menu = cx.new(|cx| ContextMenu::new(window, cx));
        let lists = cx.new(|_| Lists(page));
        let me = cx.entity();
        let sync = files.read(cx).sync().clone();
        let _subs = vec![
            cx.observe(&sync, |this, _, cx| this.see_later(cx)),
            cx.observe(files, |this, _, cx| {
                this.read(cx);
                this.see_sync(cx);
            }),
            // Its button is lit while it's open.
            cx.observe(&import_menu, |_, _, cx| cx.notify()),
            // The portraits in it.
            cx.observe(&shared.pilots, |this, _, cx| {
                this.import_menu.update(cx, |m, cx| m.renew(cx));
            }),
            // What's ticked in Sync.
            cx.observe(&shared.store, |this, _, cx| this.see_sync(cx)),
            cx.observe(&me, |this, _, cx| {
                this.preview.update(cx, |_, cx| cx.notify());
                this.lists.update(cx, |_, cx| cx.notify());
            }),
        ];
        let _watching = cx.spawn(async move |this, cx| {
            motion::watch(|less| {
                let _ = this.update(cx, |this, cx| {
                    this.pulse.update(cx, |p, cx| p.ask_less(less, cx));
                });
            })
            .await
        });
        let mut page = Overview {
            files: files.clone(),
            shared: shared.clone(),
            synced: synced::Synced::default(),
            waited: Vec::new(),
            was_saved: Vec::new(),
            drafts: BTreeMap::new(),
            saving: None,
            part: Part::Tabs,
            filters: filters::Filters::new(window, cx),
            surface: Surface::Tag,
            lit: None,
            coloring_look: None,
            grips: HashMap::new(),
            fields: HashMap::new(),
            fields_of: None,
            typing: None,
            coloring: None,
            to_name: None,
            wide_lists: false,
            problem: None,
            read_at: None,
            picked: HashMap::new(),
            known: Arc::new(Groups::shared().known()),
            pulse,
            preview,
            lists,
            places,
            swatches,
            menu,
            import_menu,
            sources: cx.new(|_| import::Sources::default()),
            _subs,
            _watching,
        };
        page.see_later(cx);
        page.read(cx);
        page.see_sync(cx);
        page.learn(cx);
        page
    }

    fn choice(&self, cx: &App) -> Option<Choice> {
        self.syncing()?;
        let owners = self.files.read(cx).owners(Who::Account).iter();
        Some(Choice {
            listed: owners.map(|o| o.id).filter(|id| self.lists(*id)).collect(),
            picked: self.account(cx)?,
        })
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let changed = self.to_ask(cx);
        let names: Vec<&str> = changed.iter().map(|(o, _)| &*o.name).collect();
        changes_on(changed.iter().map(|(_, n)| n).sum(), &names, "accounts")
    }

    fn saves(&self, cx: &App) -> Vec<Save> {
        let changed = self.to_ask(cx).into_iter();
        let (mut saves, mut copy) = (Vec::new(), None);
        for (owner, _) in changed {
            saves.extend(self.to_save(owner));
            // The others have it too, unless they'd lose changes of their own.
            let sync = self.syncing().filter(|s| s.account == owner.id);
            let sync = sync.filter(|s| self.unsaved_there(s, cx).is_none());
            copy = copy.or_else(|| self.to_copy(sync?, cx));
        }
        saves.extend(copy);
        saves
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        let all = self.files.read(cx).sync().read(cx).later();
        for account in later::asked_about(all, |id| self.draft(id).is_some()) {
            self.forget_later(account, cx);
        }
    }
}

/// What it knows.
impl Overview {
    /// Read the accounts' overviews, if the files may have changed since.
    fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let files = self.files.read(cx);
        let revision = files.revision;
        if self.read_at == Some(revision) || !files.loaded() {
            return;
        }
        self.read_at = Some(revision);
        let owners = files.owners(Who::Account).iter();
        let owners: Vec<_> = owners.map(|o| (o.id, o.file.clone())).collect();
        let task = cx.background_spawn(async move {
            let read = |(id, file): (u64, std::path::PathBuf)| {
                (id, edit::read(&file).map(|root| setup::read(&root)))
            };
            owners.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let there = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.read_at == Some(revision) {
                    this.take(there, cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, there: Vec<(u64, Result<Option<Setup>, String>)>, cx: &mut Context<Self>) {
        let saved = matches!(self.files.read(cx).result, Some(Ok(_)));
        let saved = self.saving.take().filter(|_| saved);
        let mut saved_now = std::mem::take(&mut self.was_saved);
        saved_now.extend(saved);
        let mut old = std::mem::take(&mut self.drafts);
        for (id, file) in there {
            let file = match file {
                Ok(Some(file)) => file,
                Ok(None) => {
                    self.drafts.insert(id, Ok(None));
                    continue;
                }
                Err(e) => {
                    self.drafts.insert(id, Err(e));
                    continue;
                }
            };
            let before = old.remove(&id).and_then(|d| d.ok().flatten());
            let saved = saved_now.contains(&id);
            let draft = match before {
                // Nothing of it changed in the game: the changes stand.
                Some(draft) if !saved && draft.file == file => draft,
                // What's imported doesn't mind what was there, unless it was
                // saved with the changes of other pages.
                Some(draft) if !saved && draft.import.is_some() && !draft.now.is_saved(&file) => {
                    Draft { file, ..draft }
                }
                before => {
                    if let Some(before) = before {
                        let changed = !saved && before.changes() > 0;
                        // Else they were saved, with those of other pages.
                        if changed && !before.now.is_saved(&file) {
                            let (now, lost) = rebase(&before.file, &before.now, &file);
                            if !lost.is_empty() {
                                let say = "EVE saved another overview meanwhile";
                                self.problem = Some(format!("{say}: {}.", lost.join("; ")));
                            }
                            self.keep_place(id, &before.now, &now);
                            let import = None;
                            self.drafts
                                .insert(id, Ok(Some(Draft { file, now, import })));
                            continue;
                        }
                        self.keep_place(id, &before.now, &file);
                        Draft {
                            now: file.clone(),
                            file,
                            import: None,
                        }
                    } else {
                        let (draft, lost) = self.kept(id, file, cx);
                        if !lost.is_empty() {
                            let say = "EVE saved another overview meanwhile";
                            self.problem = Some(format!("{say}: {}.", lost.join("; ")));
                        }
                        draft
                    }
                }
            };
            self.drafts.insert(id, Ok(Some(draft)));
        }
        cx.notify();
    }

    /// The tabs have other IDs once they're read again: pick the one that's
    /// in the place of the one that was.
    fn keep_place(&mut self, account: u64, before: &Setup, now: &Setup) {
        let picked = self.picked.remove(&account).and_then(|id| {
            let window = before.window_of(id)?;
            let at = before.windows[window].iter().position(|t| t.id == id)?;
            Some(now.windows.get(window)?.get(at)?.id)
        });
        self.picked.extend(picked.map(|id| (account, id)));
        if self.fields_of == Some(account) {
            self.forget_fields();
        }
    }

    fn forget_fields(&mut self) {
        self.fields.clear();
        self.fields_of = None;
        self.typing = None;
        self.coloring = None;
        self.to_name = None;
        self.filters.forget();
    }

    fn draft(&self, account: u64) -> Option<&Draft> {
        self.drafts.get(&account)?.as_ref().ok()?.as_ref()
    }

    /// The accounts with changes to save, and how many.
    fn changed<'a>(&self, cx: &'a App) -> Vec<(&'a Owner, usize)> {
        let owners = self.files.read(cx).owners(Who::Account).iter();
        let changes = |o: &Owner| self.draft(o.id).map_or(0, Draft::changes);
        let all = owners.map(|o| (o, changes(o)));
        all.filter(|(_, n)| *n > 0).collect()
    }

    fn to_save(&self, account: &Owner) -> Option<Save> {
        let draft = self.draft(account.id)?;
        let (path, before, now) = (account.file.clone(), draft.file.clone(), draft.now.clone());
        if let Some(import) = &draft.import {
            let whole = import.whole.clone();
            return Some(Save {
                reason: "import overview",
                make: Box::new(move || edit::stage(&[path], |_, root| whole.save(root, &now))),
            });
        }
        Some(Save {
            reason: "overview",
            make: Box::new(move || {
                edit::stage(&[path], |_, root| setup::save(root, &before, &now))
            }),
        })
    }

    /// See whether EVE has groups that are newer than Dopamisk.
    fn learn(&self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { Groups::shared().learn() });
        cx.spawn(async move |this, cx| {
            if task.await {
                let _ = this.update(cx, |this, cx| {
                    this.known = Arc::new(Groups::shared().known());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn account(&self, cx: &App) -> Option<u64> {
        let picked = self.files.read(cx).picked(Who::Account)?.id;
        // One that isn't listed may be picked on another page.
        match self.syncing().filter(|_| !self.lists(picked)) {
            Some(sync) => Some(sync.account),
            None => Some(picked),
        }
    }

    /// The tab shown: the first until one is picked.
    fn shown<'a>(&self, account: u64, setup: &'a Setup) -> Option<&'a Tab> {
        let picked = self.picked.get(&account);
        let its = picked.and_then(|id| setup.tab(*id));
        its.or_else(|| setup.tabs().next())
    }

    fn pick(&mut self, account: u64, tab: usize, cx: &mut Context<Self>) {
        self.filters.forget();
        self.picked.insert(account, tab);
        cx.notify();
    }

    /// Change the overview of an account, and say why if it can't be.
    fn change<T>(
        &mut self,
        account: u64,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Setup) -> Result<T, String>,
    ) -> Option<T> {
        cx.notify();
        // They'd be lost once what's being saved is read again.
        if self.is_saving(cx) {
            return None;
        }
        let Some(Ok(Some(draft))) = self.drafts.get_mut(&account) else {
            return None;
        };
        let done = f(&mut draft.now);
        self.problem = done.as_ref().err().cloned().filter(|e| !e.is_empty());
        self.wait_for_this(account, cx);
        done.ok()
    }

    fn discard(&mut self, account: u64, cx: &mut Context<Self>) {
        self.forget_later(account, cx);
        self.change(account, cx, |_| Ok(()));
        if let Some(Ok(Some(draft))) = self.drafts.get_mut(&account) {
            draft.now = draft.file.clone();
            draft.import = None;
        }
        self.forget_fields();
    }

    /// Save an account's, and copy it to the others if Sync does.
    fn save(&mut self, account: u64, cx: &mut Context<Self>) {
        if self.syncing().is_some_and(|s| s.account == account) {
            return self.sync_now(cx);
        }
        let files = self.files.read(cx);
        let owner = files.owners(Who::Account).iter().find(|o| o.id == account);
        let save = owner.and_then(|o| self.to_save(o));
        let Some(save) = save.filter(|_| files.can_write()) else {
            return;
        };
        self.forget_later(account, cx);
        self.saving = Some(account);
        self.problem = None;
        self.files.update(cx, |f, cx| {
            f.write(save.reason, "Overview saved.", save.make, cx)
        });
    }

    /// Whether what's changed is being saved: nothing can be changed then.
    fn is_saving(&self, cx: &App) -> bool {
        self.saving.is_some() || !self.was_saved.is_empty() || self.is_writing(cx)
    }
}

/// One of the overview's colours in the panel's.
fn ink(c: setup::Color) -> Rgb {
    let [r, g, b] = c.map(|part| (part * 255.0).round() as u8);
    Rgb::from((r, g, b))
}

/// "Overview 2".
fn window_name(window: usize) -> String {
    match window {
        0 => "Overview".into(),
        n => format!("Overview {}", n + 1),
    }
}

/// How a tab's name is written, in its colour or else in `plain`.
fn tab_name(tab: &Tab, plain: Rgb) -> gpui::Div {
    let said = label(&tab.name);
    let said = match said.is_empty() {
        true => "(No Name)".to_string(),
        false => said,
    };
    let underlined = Style::Underlined.is_in(&tab.name);
    let name = div()
        .text_color(color(tab.color.map_or(plain, ink)))
        .when(Style::Bold.is_in(&tab.name), |d| {
            d.font_weight(gpui::FontWeight::BOLD)
        });
    if Style::Italic.is_in(&tab.name) {
        let text = said.into();
        return name.child(slanted::Slanted { text, underlined });
    }
    name.when(underlined, |d| d.underline()).child(said)
}

/// What a filter's name is written in.
fn filter_ink(name: &str, t: &Tokens) -> gpui::Hsla {
    color(color_in(name).map_or(t.text, ink))
}

/// Drawing.
impl Overview {
    /// Over the cards: what the columns are.
    fn columns(&self) -> gpui::Div {
        let cell = |says: &'static str| Note::new(says, Tone::Secondary).dense();
        let grow = |says| div().flex_1().min_w_0().child(cell(says));
        let styles = div().flex_none().w(size::TAB_STYLES);
        // The card's edge and the row's.
        div()
            .flex()
            .gap(size::S8)
            .px(size::S8 + size::LINE * 2.0)
            .child(div().flex_none().w(size::GRIP))
            .child(div().flex_none().w(size::CHECK_ROW))
            .child(grow("Name"))
            .child(styles)
            .child(grow("Filter"))
            .child(grow("Brackets in Space"))
            .child(div().flex_none().w(size::TABLE_ROW))
    }

    fn foot(&self, account: u64, draft: &Draft, t: &Tokens, cx: &Context<Self>) -> gpui::Div {
        let owners = self.files.read(cx).owners(Who::Account);
        let owner = owners.iter().find(|o| o.id == account);
        let count = draft.changes();
        let changed = owner.filter(|_| count > 0);
        let waiting = self.waiting_says(account, cx);
        let changes = changed.and_then(|o| changes_on(count, &[&o.name], "accounts"));
        let problem = self.problem.clone();
        let row = SaveRow {
            changes: waiting.or(changes),
            problem: problem.or_else(|| self.why_not_later(account, cx)),
            unchanged: self.is_same(account, cx),
            ..SaveRow::default()
        };
        let row = row.with(self.buttons(account, draft, cx));
        div()
            .flex_none()
            .px(size::S16)
            .py(size::S8)
            .border_t(size::LINE)
            .border_color(color(t.divider))
            .children(match self.later_line(account, draft, cx) {
                Some(later) => Some(later),
                None => self.import_line(account, draft, cx),
            })
            .child(row)
    }

    /// What can be done with an account's overview: one button writes it, now
    /// or when the clients close.
    fn buttons(&self, account: u64, draft: &Draft, cx: &Context<Self>) -> Vec<Button> {
        if let Some(cancel) = self.cancel_button(account, cx) {
            return vec![cancel];
        }
        let syncs = self.syncing().is_some_and(|s| s.account == account);
        if syncs && !draft.is_touched() {
            return self.sync_button(account, cx).into_iter().collect();
        }
        let page = cx.entity();
        let discard = Button::new("discard", "Discard")
            .disabled(!draft.is_touched() || self.is_saving(cx))
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.discard(account, cx)));
        vec![discard, self.save_button(account, draft, cx)]
    }

    /// Do something with the account shown and what's changed of it, which is
    /// too much to copy each time.
    fn with_draft<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, u64, &Draft, &mut Context<Self>) -> T,
    ) -> Option<T> {
        let account = self.account(cx);
        let drafts = std::mem::take(&mut self.drafts);
        let its = account.and_then(|a| Some((a, drafts.get(&a)?.as_ref().ok()?.as_ref()?)));
        let done = its.map(|(account, draft)| f(self, account, draft, cx));
        self.drafts = drafts;
        done
    }

    /// Those under the preview.
    fn parts(&self, t: &Tokens, cx: &Context<Self>) -> gpui::Div {
        let page = cx.entity();
        let parts = Tabs::new("overview-parts", PARTS.map(|(name, _)| name))
            .selected(PARTS.iter().position(|p| p.1 == self.part).unwrap_or(0))
            .on_select(move |i, window, cx| {
                commit_typing(window, cx);
                page.update(cx, |this, cx| {
                    this.part = PARTS[i].1;
                    this.filters.came_from = None;
                    cx.notify();
                })
            });
        div()
            .flex_none()
            .mx(size::S16)
            .border_b(size::LINE)
            .border_color(color(t.divider))
            .child(parts)
    }

    fn part(
        &mut self,
        account: u64,
        draft: &Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = tokens(window, cx);
        let wide = window.viewport_size().width >= size::SAMPLE_WIDE;
        // With a third of what the page has, each field is as wide by then.
        self.wide_lists = window.viewport_size().width < size::FILTER_MENU * 5.0;
        let setup = &draft.now;
        if self.fields_of != Some(account) {
            self.forget_fields();
            self.fields_of = Some(account);
        }
        self.fill_fields(setup, window, cx);
        self.places.clear();
        let shown = self.shown(account, setup);
        let id = shown.map(|t| t.id);
        match self.part {
            Part::Tabs => {
                let cards = setup.windows.iter().enumerate();
                let cards = cards.map(|(i, _)| self.card(account, setup, i, id, wide, &t, cx));
                column(size::S8)
                    .children(wide.then(|| self.columns()))
                    .children(cards)
            }
            Part::Filters => match shown {
                Some(tab) => {
                    self.fill_filter_ink(tab, setup, window, cx);
                    self.filters(account, setup, tab, wide, &t, cx)
                }
                None => div(),
            },
            Part::Colours => self.colours(account, setup, &t, cx),
        }
    }
}

/// What's under the preview: a view of its own, which stays as it was drawn
/// while that blinks.
struct Lists(WeakEntity<Overview>);

impl Render for Lists {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.0.update(cx, |page, cx| {
            page.with_draft(cx, |page, account, draft, cx| {
                page.part(account, draft, window, cx)
            })
        });
        let part = part.ok().flatten();
        let body = column(size::S16).p(size::S16).children(part);
        div().size_full().child(body.overflow_y_scrollbar())
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let page = div().flex().flex_col().size_full();
        let account = self.account(cx);
        let note = |says: String, tone| div().p(size::S16).child(Note::new(says, tone));
        match account.and_then(|a| Some((a, self.drafts.get(&a)?))) {
            Some((account, Ok(Some(draft)))) => page
                .child(self.top_line(account, window, cx))
                .child(
                    div()
                        .flex_none()
                        .px(size::S16)
                        .pt(size::S16)
                        .pb(size::S8)
                        .child(self.preview.clone()),
                )
                .child(self.parts(&t, cx))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(self.lists.clone().cached(whole()))
                        .child(div().absolute().inset_0().child(self.swatches.clone())),
                )
                .child(self.foot(account, draft, &t, cx))
                .child(self.menu.clone())
                .child(self.import_menu.clone()),
            Some((_, Ok(None))) => {
                let say = "There's no overview in this account's settings yet.";
                page.child(note(say.into(), Tone::Secondary))
            }
            Some((_, Err(e))) => page.child(note(e.clone(), Tone::Negative)),
            None => page,
        }
    }
}

/// As big as what it's in.
fn whole() -> gpui::StyleRefinement {
    gpui::StyleRefinement::default().size_full()
}
