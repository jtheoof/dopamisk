//! The EVE tab of Settings: pages that change what EVE keeps in its own
//! settings files, an account or a character at a time.
//!
//! A page is a [`Page`] in a file of its own, and one line in [`PAGES`].
//! It gets [`Files`], which knows the accounts and characters, which of
//! them is picked, and writes: always through [`Files::write`], which
//! refuses while an EVE client runs, backs up every profile first, and can
//! undo. A page observes it, and reads its file again when
//! [`Files::revision`] isn't the one it read at.
//!
//! The pages have tabs of their own, in a line under the title bar. The tab
//! draws the accounts or characters beside the page (see [`Page::WHO`]), and
//! what the last write did under the page.

mod confirmations;
mod drone_groups;
pub mod files;
mod layout_draft;
mod overview;
pub mod picker;
mod ship_names;
mod sync;
mod window_layout;

use std::rc::{Rc, Weak};
use std::sync::LazyLock;

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, ElementId, Entity, IntoElement, Pixels,
    Render, SharedString, Subscription, Task, Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;
use gpui_kit_assets::IconName;

pub use files::{Files, Make, Save, Who};

use super::{Screen, Shared};
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{
    column, frame, frame::KeyPress, icons, row, Button, ButtonRow, Note, Spinner, Tabs, Tip as _,
    Tone,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::UiRequest;
use crate::sync_model::SyncMsg;

/// The pages, in any order.
const PAGES: &[Entry] = &[
    entry::<confirmations::Confirmations>(),
    entry::<sync::SyncPage>(),
    entry::<drone_groups::DroneGroups>(),
    entry::<overview::Overview>(),
    entry::<window_layout::WindowLayout>(),
];

/// [`PAGES`] by their [`Page::ORDER`].
static SORTED: LazyLock<Vec<&'static Entry>> = LazyLock::new(|| {
    let mut pages: Vec<_> = PAGES.iter().collect();
    pages.sort_by_key(|p| p.order);
    pages
});

/// A page: a view that's built the first time it's shown in a window, and
/// kept until the window closes.
pub trait Page: Render + Sized {
    const TITLE: &'static str;
    /// Where its tab is: the lowest is first, and what the window opens on.
    const ORDER: u8;
    /// Whether it's about the account or the character picked beside it.
    /// None if it shows all, or has a [`picker::picker`] of its own.
    const WHO: Option<Who>;
    /// Whether it's shown when EVE's settings aren't found: it says so itself.
    const ALWAYS: bool = false;
    /// Whether what's changed there can wait for the clients to close: it says
    /// so itself.
    const WAITS: bool = false;

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self;

    /// Which of the accounts or characters are beside the page, if not all.
    fn choice(&self, _cx: &App) -> Option<Choice> {
        None
    }

    /// What isn't saved, as "3 changes, on Miners": of every account and
    /// character, as changes are kept until Settings closes. It's asked about
    /// then.
    fn unsaved(&self, _cx: &App) -> Option<String> {
        None
    }

    /// Those changes, a [`Save`] for each account or character.
    fn saves(&self, _cx: &App) -> Vec<Save> {
        Vec::new()
    }

    /// Those are saved now, or discarded: nothing else is to come back to them.
    fn let_go(&mut self, _cx: &mut Context<Self>) {}
}

/// What a page has beside it: nothing where there's no choice.
pub struct Choice {
    pub listed: Vec<u64>,
    pub picked: u64,
}

/// A page behind its type.
trait AnyPage {
    fn view(&self) -> AnyView;
    fn choice(&self, cx: &App) -> Option<Choice>;
    fn unsaved(&self, cx: &App) -> Option<String>;
    fn saves(&self, cx: &App) -> Vec<Save>;
    fn let_go(&self, cx: &mut App);
}

impl<P: Page> AnyPage for Entity<P> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn choice(&self, cx: &App) -> Option<Choice> {
        self.read(cx).choice(cx)
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        self.read(cx).unsaved(cx)
    }

    fn saves(&self, cx: &App) -> Vec<Save> {
        self.read(cx).saves(cx)
    }

    fn let_go(&self, cx: &mut App) {
        self.update(cx, |page, cx| page.let_go(cx));
    }
}

/// "3 changes, on Main and Miners", of `count` changes to these. `kind`: what
/// they are, when they're too many to name.
fn changes_on(count: usize, names: &[&str], kind: &str) -> Option<String> {
    let on = match names {
        [] => return None,
        [one] => one.to_string(),
        [one, two] => format!("{one} and {two}"),
        _ => format!("{} {kind}", names.len()),
    };
    Some(match count {
        1 => format!("1 change, on {on}"),
        n => format!("{n} changes, on {on}"),
    })
}

/// The end of a page whose changes wait for Save: what they are, Discard and
/// Save, the same on each.
#[derive(Default)]
struct SaveRow {
    /// As [`changes_on`] says it.
    changes: Option<String>,
    /// Said instead: why something couldn't be done.
    problem: Option<String>,
    can_discard: bool,
    can_save: bool,
    /// After what the changes are.
    beside: Option<AnyElement>,
    /// Before the buttons.
    before: Option<AnyElement>,
    /// The buttons go under the words.
    narrow: bool,
    /// Said when there are no changes, if there's more to say.
    unchanged: Option<String>,
}

impl SaveRow {
    fn draw(
        self,
        discard: impl Fn(&mut App) + 'static,
        save: impl Fn(&mut App) + 'static,
    ) -> gpui::Div {
        let buttons = [
            Button::new("discard", "Discard")
                .disabled(!self.can_discard)
                .on_click(move |_, _, cx| discard(cx)),
            Button::new("save", "Save")
                .primary()
                .disabled(!self.can_save)
                .on_click(move |_, _, cx| save(cx)),
        ];
        self.with(buttons)
    }

    /// The same, with other buttons.
    fn with(self, buttons: impl IntoIterator<Item = Button>) -> gpui::Div {
        let says = div().id("changes").min_w_0();
        let says = match (self.problem, self.changes) {
            (Some(problem), _) => says.child(Note::new(problem, Tone::Negative)),
            (None, Some(changes)) => says
                .child(Note::new(format!("{changes}."), Tone::Secondary))
                .tip("Every settings profile is backed up first."),
            (None, None) => {
                let says_so = self.unchanged.unwrap_or("No changes.".into());
                says.child(Note::new(says_so, Tone::Secondary))
            }
        };
        let line = || {
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .min_h(size::CONTROL)
        };
        let says = line().min_w_0().child(says).children(self.beside);
        let buttons = line()
            .flex_none()
            .justify_end()
            .children(self.before)
            .children(buttons);
        match self.narrow {
            true => column(size::S8).flex_none().child(says).child(buttons),
            false => line().flex_none().child(says.flex_1()).child(buttons),
        }
    }
}

/// What the pages have that isn't saved.
pub struct Unsaved {
    pub files: Entity<Files>,
    /// Each page's title, and what it has.
    pub pages: Vec<(&'static str, String)>,
    of: Vec<Rc<dyn AnyPage>>,
}

impl Unsaved {
    /// Save it. Whether all of it was.
    pub fn save(&self, cx: &mut App) -> Task<bool> {
        if !self.files.read(cx).can_write() {
            return Task::ready(false);
        }
        let saves = self.of.iter().flat_map(|p| p.saves(cx)).collect();
        self.discard(cx);
        self.files.update(cx, |f, cx| f.save_all(saves, cx))
    }

    /// Nothing of it is to be saved later either.
    pub fn discard(&self, cx: &mut App) {
        self.of.iter().for_each(|page| page.let_go(cx));
    }
}

struct Entry {
    title: &'static str,
    order: u8,
    who: Option<Who>,
    always: bool,
    waits: bool,
    open: fn(&Entity<Files>, &Shared, &mut Window, &mut App) -> Rc<dyn AnyPage>,
}

const fn entry<P: Page>() -> Entry {
    Entry {
        title: P::TITLE,
        order: P::ORDER,
        who: P::WHO,
        always: P::ALWAYS,
        waits: P::WAITS,
        open: |files, shared, window, cx| Rc::new(cx.new(|cx| P::new(files, shared, window, cx))),
    }
}

pub struct EveSettings {
    shared: Shared,
    files: Entity<Files>,
    /// The one shown, an index in [`SORTED`].
    page: usize,
    /// Those built in the window, which has them.
    open: Vec<(&'static str, Weak<dyn AnyPage>)>,
    visible: bool,
    writing: Option<&'static str>,
    _subs: Vec<Subscription>,
}

impl EveSettings {
    /// Tell the pages which of them is seen.
    fn tell_seen(&self, cx: &mut Context<Self>) {
        let page = self.visible.then(|| SORTED[self.page].title);
        self.files.update(cx, |f, cx| f.see(page, cx));
        let seen = page == Some(sync::SyncPage::TITLE);
        let sync = self.files.read(cx).sync().clone();
        sync.update(cx, |s, cx| s.shown(seen, cx));
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let files = self.files.read(cx);
        self.writing = files.writing.or(files.sync().read(cx).busy());
        cx.notify();
    }
}

impl Screen for EveSettings {
    const TITLE: &'static str = "EVE";
    const ICON: IconName = icons::GEAR;
    const FILLS: bool = true;
    type View = EveSettingsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let files = cx.new(|cx| Files::new(shared, cx));
        let _sub = cx.observe(&files, |this, _, cx| this.look(cx));
        let sync = files.read(cx).sync().clone();
        let sync = cx.observe(&sync, |this, _, cx| this.look(cx));
        let last = shared.config(cx).eve_settings_page.as_deref();
        let page = SORTED.iter().position(|p| Some(p.title) == last);
        EveSettings {
            shared: shared.clone(),
            files,
            page: page.unwrap_or(0),
            open: Vec::new(),
            visible: false,
            writing: None,
            _subs: vec![_sub, sync],
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        _: &mut Window,
        cx: &mut Context<EveSettingsView>,
    ) -> EveSettingsView {
        let subs = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            // Who the main is.
            cx.observe(&shared.store, |_, _, cx| cx.notify()),
            // The portraits.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        EveSettingsView {
            state,
            shared: shared.clone(),
            pages: SORTED.iter().map(|_| None).collect(),
            _subs: subs,
        }
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.files.update(cx, |f, cx| f.shown(visible, cx));
        self.tell_seen(cx);
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        match request {
            UiRequest::ClientsStopping => {
                let sync = self.files.read(cx).sync().clone();
                sync.update(cx, |s, cx| s.dispatch(SyncMsg::ClientsStopping, cx));
            }
            UiRequest::ShowSync => self.show_page(sync::SyncPage::TITLE, cx),
            UiRequest::HandOver => self.files.read(cx).sync().read(cx).keep_now(),
            _ => {}
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowSync)
    }

    fn has_page(title: &str) -> bool {
        SORTED.iter().any(|p| p.title == title)
    }

    fn show_page(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(page) = SORTED.iter().position(|p| p.title == title) {
            self.page = page;
            self.tell_seen(cx);
            cx.notify();
        }
    }

    fn unsaved_files(&self, cx: &App) -> Option<Unsaved> {
        let (mut pages, mut of) = (Vec::new(), Vec::new());
        for (title, page) in &self.open {
            let Some(page) = page.upgrade() else { continue };
            if let Some(says) = page.unsaved(cx) {
                pages.push((*title, says));
                of.push(page);
            }
        }
        let files = self.files.clone();
        (!of.is_empty()).then_some(Unsaved { files, pages, of })
    }

    fn place(&self, _: &App) -> Place {
        Place::new(self.page)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(&page) = to.get::<usize>() else {
            return Arrival::Gone;
        };
        self.page = page;
        self.tell_seen(cx);
        cx.notify();
        Arrival::There
    }

    fn busy(&self) -> Option<&'static str> {
        self.writing
    }
}

impl EveSettings {
    /// A page's tab was picked by hand: it's there again the next time.
    fn pick_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.page = tab;
        self.tell_seen(cx);
        let title = SORTED[tab].title;
        if self.shared.config(cx).eve_settings_page.as_deref() != Some(title) {
            (self.shared).edit(cx, move |c| c.eve_settings_page = Some(title.into()));
        }
        cx.notify();
    }
}

pub struct EveSettingsView {
    state: Entity<EveSettings>,
    shared: Shared,
    pages: Vec<Option<Rc<dyn AnyPage>>>,
    _subs: Vec<Subscription>,
}

impl EveSettingsView {
    /// What there is to say of the files, under the page: that EVE runs, or
    /// what the last write did.
    fn status(&self, cx: &App) -> Option<gpui::Div> {
        let entity = self.state.read(cx).files.clone();
        let files = entity.read(cx);
        let line = row().px(size::S16).min_h(size::FORM_ROW);
        let waits = SORTED[self.state.read(cx).page].waits;
        let running = (files.clients > 0 && !waits).then(|| {
            let say = format!(
                "Close every EVE client to save them ({} running).",
                files.clients
            );
            Note::new(say, Tone::Negative)
        });
        let result = files.result.as_ref().map(|result| match result {
            Ok(done) => Note::new(done.clone(), Tone::Positive),
            Err(e) => Note::new(e.clone(), Tone::Negative),
        });
        if running.is_none() && result.is_none() {
            return None;
        }
        let can = files.can_write();
        if let Some(says) = files.undo_asks() {
            let (undo, dont) = (entity.clone(), entity.clone());
            let buttons = ButtonRow::new()
                .button(
                    Button::new("undo-anyway", "Undo Anyway")
                        .disabled(!can)
                        .on_click(move |_, _, cx| undo.update(cx, |f, cx| f.undo(cx))),
                )
                .button(
                    Button::new("dont-undo", "Cancel")
                        .on_click(move |_, _, cx| dont.update(cx, |f, cx| f.dont_undo(cx))),
                );
            let says = div()
                .flex_1()
                .min_w_0()
                .child(Note::new(says, Tone::Negative));
            return Some(line.child(says).child(div().flex_none().child(buttons)));
        }
        let undo = files.can_undo().then(|| {
            let files = entity.clone();
            Button::new("undo", "Undo")
                .disabled(!can)
                .on_click(move |_, _, cx| files.update(cx, |f, cx| f.undo(cx)))
        });
        Some(line.children(result).children(undo).children(running))
    }
}

impl Render for EveSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let state = self.state.read(cx);
        let (page, files) = (state.page, state.files.clone());
        let shown = match &self.pages[page] {
            Some(shown) => shown.view(),
            None => {
                let entry = SORTED[page];
                let new = (entry.open)(&files, &self.shared, window, cx);
                let weak = Rc::downgrade(&new);
                self.state.update(cx, |s, _| {
                    s.open.retain(|(_, p)| p.strong_count() > 0);
                    s.open.push((entry.title, weak));
                });
                self.pages[page].insert(new).view()
            }
        };

        let read = files.read(cx);
        let trouble = read.problem.clone();
        let loaded = read.loaded();
        let choice = self.pages[page].as_ref().and_then(|p| p.choice(cx));
        let one = choice.as_ref().is_some_and(|c| c.listed.len() < 2);
        let who = SORTED[page].who.filter(|_| trouble.is_none() && !one);
        let who = who.map(|who| {
            let picked = match &choice {
                Some(choice) => Some(choice.picked),
                None => files.read(cx).picked(who).map(|o| o.id),
            };
            let picked: Vec<u64> = picked.into_iter().collect();
            let list = files.clone();
            let picker = picker::picker_of(
                "who",
                who,
                |o| choice.as_ref().is_none_or(|c| c.listed.contains(&o.id)),
                None,
                &[],
                &files,
                &picked,
                false,
                move |id, _, cx| list.update(cx, |f, cx| f.pick(who, id, cx)),
                &self.shared,
                window,
                cx,
            );
            div()
                .flex_none()
                .w(size::PICKER)
                .h_full()
                .border_r(size::LINE)
                .border_color(color(t.divider))
                .child(picker)
        });
        let body = match trouble {
            Some(e) if !SORTED[page].always => div()
                .p(size::S16)
                .child(Note::new(e, Tone::Negative))
                .into_any_element(),
            // It's said over the page if it takes a while.
            None if !loaded && !SORTED[page].always => div().into_any_element(),
            _ => shown.into_any_element(),
        };
        let status = self.status(cx);
        let picks = self.state.clone();
        let tabs = Tabs::new("eve-pages", SORTED.iter().map(|p| p.title))
            .selected(page)
            .on_select(move |i, _, cx| picks.update(cx, |s, cx| s.pick_tab(i, cx)));
        let tabs = div()
            .flex_none()
            .px(size::S8)
            .border_b(size::LINE)
            .border_color(color(t.divider))
            .child(tabs);
        // Over the end of the tabs, so nothing moves when it shows.
        let busy = files.read(cx).busy().map(|job| {
            div()
                .absolute()
                .top_0()
                .right_0()
                .flex()
                .items_center()
                .gap(size::S8)
                .px(size::S8)
                .bg(color(t.surface_tooltip))
                .child(Spinner::new())
                .child(Note::new(job, Tone::Secondary))
        });
        let page = div().flex().flex_1().min_h_0().children(who).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().flex_1().min_h_0().child(body))
                .children(status.map(|s| s.border_t(size::LINE).border_color(color(t.divider)))),
        );
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(tabs)
            .child(page)
            .children(busy)
    }
}

type OnPick = Box<dyn Fn(&mut Window, &mut App)>;

/// A row that's picked by a click, Enter or Space: of the accounts and
/// characters. The one picked is filled, with a bar on its left
/// edge.
#[derive(IntoElement)]
pub struct Pick {
    id: ElementId,
    says: SharedString,
    picked: bool,
    /// It has a checkbox, which shows `picked` instead of the fill.
    ticks: bool,
    /// Its menu is open.
    lit: bool,
    line: gpui::Div,
    on_pick: Option<OnPick>,
}

impl Pick {
    pub fn new(
        id: impl Into<ElementId>,
        says: impl Into<SharedString>,
        picked: bool,
        line: gpui::Div,
    ) -> Self {
        Pick {
            id: id.into(),
            says: says.into(),
            picked,
            ticks: false,
            lit: false,
            line,
            on_pick: None,
        }
    }

    /// One of several that can be picked, with a checkbox in its line.
    pub fn ticks(mut self, ticks: bool) -> Self {
        self.ticks = ticks;
        self
    }

    /// As under the pointer, while its menu is open.
    pub fn lit(mut self, lit: bool) -> Self {
        self.lit = lit;
        self
    }

    pub fn on_pick(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Pick {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let filled = self.picked && !self.ticks;
        gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(self.says)
            .map(|b| match self.ticks {
                true if self.picked => b.aria_toggled(Toggled::True),
                true => b.aria_toggled(Toggled::False),
                false => b.aria_selected(self.picked),
            })
            .relative()
            .flex_none()
            .w_full()
            .when(self.on_pick.is_some(), |b| {
                b.cursor_pointer().active(|s| s.bg(color(t.pressed)))
            })
            .text_color(color(match filled {
                true => t.text_strong,
                false => t.text,
            }))
            .when(window.is_window_hovered(), |b| {
                b.hover(|s| s.bg(color(t.hover)))
            })
            .map(|b| keys.listen(b))
            .when(self.lit, |b| b.bg(color(t.hover)))
            .when(filled, |b| {
                let bar = div().absolute().left_0().top_0().bottom_0().w(size::LINE);
                b.bg(color(t.selected)).child(bar.bg(color(t.selected_bar)))
            })
            .when(keys.down, |b| b.bg(color(t.pressed)))
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::edge_ring(color(t.border_primary)))
            })
            .child(self.line.w_full().min_w_0())
            .when_some(self.on_pick, |b, f| {
                b.on_click(move |_, window, cx| f(window, cx))
            })
    }
}
