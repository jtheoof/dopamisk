//! The Feed, in its own window (docs/design.md, Feed): what's known of each
//! system now, and what happened lately, in a tab each.
//!
//! - `now`: the first tab, with its rows in `model`.
//! - `list`: the second, also beside the dock and over the map, with what
//!   its rows look like in `entry`.

mod entry;
pub mod list;
mod model;
mod now;

use gpui::{
    div, prelude::*, AnyView, App, Context, Entity, IntoElement, Render, Subscription, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use self::list::{FeedList, Place};
use self::now::{near_choices, NowView};
use super::{Screen, Shared};
use crate::config::FeedTab as Tab;
use crate::feed::News;
use crate::panel::history::{self, Arrival};
use crate::panel::kit::{icons, Groups, InputState, Tabs};
use crate::panel::theme::size;
use crate::panel_bridge::UiRequest;

const TABS: [Tab; 2] = [Tab::Now, Tab::History];

pub struct Feed {
    shared: Shared,
    /// The one that's open, or was last.
    tab: Tab,
}

impl Feed {
    fn open(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if tab != self.tab {
            self.tab = tab;
            cx.notify();
        }
    }

    /// The same, by hand: it's there again the next time.
    fn pick(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.open(tab, cx);
        if self.shared.config(cx).feed.tab != tab {
            self.shared.edit(cx, move |c| c.feed.tab = tab);
        }
    }
}

impl Screen for Feed {
    const TITLE: &'static str = "Feed";
    const ICON: IconName = IconName::Rss;
    const DEFAULT_SIZE: (u32, u32) = (640, 480);
    type View = FeedView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        Feed {
            shared: shared.clone(),
            tab: shared.config(cx).feed.tab,
        }
    }

    fn menu(&self, cx: &App) -> Groups {
        match self.tab {
            Tab::Now => now::menu(&self.shared, cx),
            Tab::History => Groups::new(),
        }
    }

    fn place(&self, _: &App) -> history::Place {
        history::Place::new(self.tab)
    }

    fn go(&mut self, to: &history::Place, cx: &mut Context<Self>) -> Arrival {
        if let Some(&tab) = to.get() {
            self.pick(tab, cx);
        }
        Arrival::There
    }

    fn icon() -> Icon {
        icons::history()
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if *request == UiRequest::ShowHistory {
            self.open(Tab::History, cx);
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        *request == UiRequest::ShowHistory
    }

    fn news(&self, cx: &gpui::App) -> News {
        self.shared.happened.read(cx).news()
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<FeedView>,
    ) -> FeedView {
        // What's counted on its icon is in the history.
        let tab = match shared.happened.read(cx).news().asked {
            0 => state.read(cx).tab,
            _ => Tab::History,
        };
        state.update(cx, |feed, cx| feed.open(tab, cx));
        let search = cx.new(|cx| InputState::new(window, cx));
        let subs = [
            cx.observe(&shared.happened, |_, _, cx| cx.notify()),
            cx.observe_in(&state, window, |view, state, window, cx| {
                view.show(state.read(cx).tab, window, cx)
            }),
        ];
        FeedView {
            body: body(tab, shared, &search, window, cx),
            tab,
            state,
            shared: shared.clone(),
            search,
            _subs: subs,
        }
    }
}

pub struct FeedView {
    state: Entity<Feed>,
    shared: Shared,
    tab: Tab,
    /// The tab open: only one is there, and works.
    body: AnyView,
    /// What's searched for in Now, also while the other tab is open.
    search: Entity<InputState>,
    _subs: [Subscription; 2],
}

fn body(
    tab: Tab,
    shared: &Shared,
    search: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<FeedView>,
) -> AnyView {
    match tab {
        Tab::Now => cx.new(|cx| NowView::new(shared, search, window, cx)).into(),
        Tab::History => {
            let list = cx.new(|cx| FeedList::new(shared, Place::Window, window, cx));
            list.into()
        }
    }
}

impl FeedView {
    fn show(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.body = body(tab, &self.shared, &self.search, window, cx);
        cx.notify();
    }
}

impl Render for FeedView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // What's in the other tab, for who only sees this one.
        let asked = self.shared.happened.read(cx).news().asked;
        let history = match (self.tab, asked) {
            (Tab::Now, 1..) => format!("History ({asked})"),
            _ => "History".to_string(),
        };
        let state = self.state.clone();
        let tabs = Tabs::new("feed", ["Now".to_string(), history])
            .selected(TABS.iter().position(|t| *t == self.tab).unwrap_or(0))
            .on_select(move |i, _, cx| {
                state.update(cx, |feed, cx| feed.pick(TABS[i], cx));
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_none().px(size::S12).pt(size::S4).child(tabs))
            .child(div().flex_1().min_h_0().child(self.body.clone()))
    }
}
