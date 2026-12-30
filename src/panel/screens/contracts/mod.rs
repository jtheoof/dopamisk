//! The Contracts window (docs/design.md, Contracts): the contracts of all the
//! player's characters in one list, and a page for each.
//!
//! - `model`: what's listed, worked out from the search and the filter.
//! - `view`: the window, `rows` how each line of it is drawn, and `page` a
//!   contract's page.
//!
//! What EVE told is in `shared.contracts`, in memory only. The window's title
//! never says anything of a contract: other programs can read it.

mod model;
mod page;
mod rows;
mod view;

use gpui::{App, Context, Entity, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::ContractSettings;
use crate::panel::contracts::Forgotten;
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{icons, Groups, MenuItem};
use crate::panel_bridge::UiRequest;
pub use view::ContractsView;

/// Where one is.
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    List,
    /// A contract's page, by its ID.
    Page(u64),
}

pub struct Contracts {
    shared: Shared,
    at: At,
}

impl Contracts {
    fn show(&mut self, at: At, cx: &mut Context<Self>) {
        if self.at != at {
            self.at = at;
            cx.notify();
        }
    }

    fn has(&self, id: u64, cx: &App) -> bool {
        let all = self.shared.contracts.read(cx).all();
        all.iter().any(|deal| deal.contract.id == id)
    }
}

fn edit(shared: &Shared, cx: &mut App, set: impl Fn(&mut ContractSettings) + Send + 'static) {
    shared.edit(cx, move |c| set(&mut c.contracts));
}

impl Screen for Contracts {
    const TITLE: &'static str = "Contracts";
    const ICON: IconName = icons::CONTRACT;
    const DEFAULT_SIZE: (u32, u32) = (760, 640);
    type View = ContractsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        // This outlives the window: the ID of a contract may not.
        cx.subscribe(&shared.contracts, |s, _, _: &Forgotten, cx| {
            if matches!(s.at, At::Page(id) if !s.has(id, cx)) {
                s.show(At::List, cx);
            }
        })
        .detach();
        Contracts {
            shared: shared.clone(),
            at: At::List,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ContractsView>,
    ) -> ContractsView {
        // Nothing old, not even for a frame: `shown` comes after the first.
        shared.contracts.update(cx, |c, cx| c.leave(cx));
        ContractsView::new(state, shared, window, cx)
    }

    /// Not when the view goes: something may hold it.
    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        (self.shared.contracts).update(cx, |c, cx| c.show(visible, cx));
        if !visible {
            // It opens with the list the next time.
            self.show(At::List, cx);
        }
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        let UiRequest::ShowContract(id) = *request else {
            return;
        };
        (self.shared.contracts).update(cx, |c, cx| c.leave(cx));
        // Once it's heard of what was forgotten.
        let this = cx.entity();
        cx.defer(move |cx| this.update(cx, |s, cx| s.show(At::Page(id), cx)));
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowContract(_))
    }

    fn menu(&self, cx: &App) -> Groups {
        let shared = self.shared.clone();
        let compact = self.shared.config(cx).contracts.compact;
        let set =
            move |on, _: &mut Window, cx: &mut App| edit(&shared, cx, move |c| c.compact = on);
        vec![vec![MenuItem::compact_mode(compact, set)]]
    }

    fn place(&self, _: &App) -> Place {
        Place::new(self.at)
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(at) = to.get::<At>().copied() else {
            return Arrival::Gone;
        };
        if matches!(at, At::Page(id) if !self.has(id, cx)) {
            return Arrival::Gone;
        }
        self.show(at, cx);
        Arrival::There
    }
}
