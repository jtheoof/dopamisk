//! The Notifications window (docs/design.md, Notifications): all that EVE has
//! told of the characters who are logged in, the newest first, with the attacks
//! that go on over it.
//!
//! - `model`: what's listed, worked out from the window's own filters.
//! - `view`: the window, and `rows` how each line of it is drawn.
//!
//! What the window shows is `config.notifications`. What EVE told is in
//! `shared.eve`, which also knows what the player has seen.

mod model;
mod rows;
mod view;

use gpui::{App, Context, Entity, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::NotificationSettings;
use crate::feed::News;
use crate::panel::eve_notifications::Shown;
use crate::panel::kit::{icons, Groups, MenuItem};
use crate::panel_bridge::UiRequest;
pub use view::NotificationsView;
pub(super) use view::{about, middle, on_map};

pub struct Notifications {
    shared: Shared,
}

fn edit(shared: &Shared, cx: &mut App, set: impl Fn(&mut NotificationSettings) + Send + 'static) {
    shared.edit(cx, move |c| set(&mut c.notifications));
}

impl Screen for Notifications {
    const TITLE: &'static str = "Notifications";
    const ICON: IconName = icons::NOTIFICATIONS;
    const DEFAULT_SIZE: (u32, u32) = (760, 640);
    type View = NotificationsView;

    fn new(shared: &Shared, _: &mut Context<Self>) -> Self {
        Notifications {
            shared: shared.clone(),
        }
    }

    fn view(
        _: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<NotificationsView>,
    ) -> NotificationsView {
        let show = |shared: &Shared, on, cx: &mut App| {
            (shared.eve).update(cx, |eve, cx| eve.show(Shown::Window, on, cx));
        };
        show(shared, true, cx);
        let closed = shared.clone();
        cx.on_release(move |_, cx| show(&closed, false, cx))
            .detach();
        NotificationsView::new(shared, window, cx)
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowNotifications)
    }

    fn news(&self, cx: &App) -> News {
        let eve = self.shared.eve.read(cx);
        let own = &self.shared.config(cx).notifications;
        News {
            new: model::count_new(eve.all(), own, |m| eve.is_new(m)),
            ..News::default()
        }
    }

    fn menu(&self, cx: &App) -> Groups {
        let own = &self.shared.config(cx).notifications;
        let switch = |set: fn(&mut NotificationSettings, bool)| {
            let shared = self.shared.clone();
            move |on, _: &mut Window, cx: &mut App| edit(&shared, cx, move |n| set(n, on))
        };
        let order = |label, last: bool| {
            let set = switch(|n, on| n.newest_last = on);
            let pick = move |window: &mut Window, cx: &mut App| set(last, window, cx);
            MenuItem::radio("Order", label, own.newest_last == last, pick)
        };
        let compact = MenuItem::compact_mode(own.compact, switch(|n, on| n.compact = on));
        let orders = vec![order("Newest First", false), order("Newest Last", true)];
        let grouped = MenuItem::check(
            "Group Similar Notifications",
            own.grouped,
            switch(|n, on| n.grouped = on),
        );
        let pictures = switch(|n, on| n.pictures = on);
        let pictures = MenuItem::check("Pictures", own.pictures, pictures);
        vec![vec![compact], orders, vec![grouped, pictures]]
    }
}
