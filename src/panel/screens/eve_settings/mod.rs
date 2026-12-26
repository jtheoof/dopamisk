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
mod files;
mod picker;

use std::sync::LazyLock;

use gpui::{
    div, prelude::*, AnyView, App, Context, ElementId, Entity, IntoElement, Pixels, Render,
    SharedString, Subscription, Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;
use gpui_kit_assets::IconName;

pub use files::{Files, Who};

use super::{Screen, Shared};
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{
    column, frame, frame::KeyPress, icons, row, Button, Note, Spinner, Tabs, Tone,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// The pages, in any order.
const PAGES: &[Entry] = &[entry::<confirmations::Confirmations>()];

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

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self;
}

struct Entry {
    title: &'static str,
    order: u8,
    who: Option<Who>,
    open: fn(&Entity<Files>, &Shared, &mut Window, &mut App) -> AnyView,
}

const fn entry<P: Page>() -> Entry {
    Entry {
        title: P::TITLE,
        order: P::ORDER,
        who: P::WHO,
        open: |files, shared, window, cx| cx.new(|cx| P::new(files, shared, window, cx)).into(),
    }
}

pub struct EveSettings {
    shared: Shared,
    files: Entity<Files>,
    /// The one shown, an index in [`SORTED`].
    page: usize,
    writing: Option<&'static str>,
    _sub: Subscription,
}

impl Screen for EveSettings {
    const TITLE: &'static str = "EVE";
    const ICON: IconName = icons::GEAR;
    const FILLS: bool = true;
    type View = EveSettingsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let files = cx.new(|_| Files::new(shared));
        let _sub = cx.observe(&files, |this, files, cx| {
            this.writing = files.read(cx).writing;
            cx.notify();
        });
        let last = shared.config(cx).eve_settings_page.as_deref();
        let page = SORTED.iter().position(|p| Some(p.title) == last);
        EveSettings {
            shared: shared.clone(),
            files,
            page: page.unwrap_or(0),
            writing: None,
            _sub,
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
        self.files.update(cx, |f, cx| f.shown(visible, cx));
    }

    fn has_page(title: &str) -> bool {
        SORTED.iter().any(|p| p.title == title)
    }

    fn show_page(&mut self, title: &str, cx: &mut Context<Self>) {
        if let Some(page) = SORTED.iter().position(|p| p.title == title) {
            self.page = page;
            cx.notify();
        }
    }

    fn place(&self, _: &App) -> Place {
        Place::new(self.page)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(&page) = to.get::<usize>() else {
            return Arrival::Gone;
        };
        self.page = page;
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
    pages: Vec<Option<AnyView>>,
    _subs: Vec<Subscription>,
}

impl EveSettingsView {
    /// What there is to say of the files, under the page: that EVE runs, or
    /// what the last write did.
    fn status(&self, cx: &App) -> Option<gpui::Div> {
        let entity = self.state.read(cx).files.clone();
        let files = entity.read(cx);
        let line = row().px(size::S16).min_h(size::FORM_ROW);
        let running = (files.clients > 0).then(|| {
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
        let shown = self.pages[page]
            .get_or_insert_with(|| (SORTED[page].open)(&files, &self.shared, window, cx))
            .clone();

        let read = files.read(cx);
        let trouble = read.problem.clone();
        let loaded = read.loaded();
        let who = SORTED[page].who.filter(|_| trouble.is_none()).map(|who| {
            let picked = files.read(cx).picked(who);
            let picked: Vec<u64> = picked.map(|o| o.id).into_iter().collect();
            let list = files.clone();
            let picker = picker::picker(
                "who",
                who,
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
            Some(e) => div()
                .p(size::S16)
                .child(Note::new(e, Tone::Negative))
                .into_any_element(),
            // It's said over the page if it takes a while.
            None if !loaded => div().into_any_element(),
            None => shown.into_any_element(),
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
            .cursor_pointer()
            .text_color(color(match filled {
                true => t.text_strong,
                false => t.text,
            }))
            .when(window.is_window_hovered(), |b| {
                b.hover(|s| s.bg(color(t.hover)))
            })
            .active(|s| s.bg(color(t.pressed)))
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
