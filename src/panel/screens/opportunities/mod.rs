//! The Opportunities window (docs/design.md, Opportunities): the projects of
//! the corporations of the player's characters, looking and moving like the
//! game's window of that name.
//!
//! - `model`: what's listed, worked out from the shelf, the search and the
//!   filters.
//! - `view`: the window, with `rail`, `card` and `page` for its parts.
//! - `moves`: how what moves in it does.
//!
//! What EVE told is in `shared.projects`, in memory only. The window's title
//! never says anything of a project: other programs can read it.

mod card;
mod model;
mod moves;
mod page;
mod rail;
mod view;

use gpui::{App, Context, Entity, Window};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::{OpportunitySettings, OpportunitySort};
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{icons, opportunity_art as art, MenuItem};
use crate::panel::projects::Forgotten;
use crate::projects::words::Career;
pub use view::OpportunitiesView;

/// What the rail picks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    All,
    Projects,
    Career(Career),
    Tag(&'static str),
}

/// Where one is.
#[derive(Clone, PartialEq)]
pub enum At {
    Browse(Shelf),
    /// A project's page: by the corporation's ID and its own.
    Project(u64, String),
}

#[derive(Clone, PartialEq)]
struct Spot {
    active: bool,
    at: At,
}

pub struct Opportunities {
    shared: Shared,
    /// Only those that a character contributed to and still can.
    active: bool,
    at: At,
}

impl Opportunities {
    fn move_to(&mut self, active: bool, at: At, cx: &mut Context<Self>) {
        if (self.active, &self.at) != (active, &at) {
            if self.active != active {
                edit(&self.shared, cx, move |o| o.active = active);
            }
            (self.active, self.at) = (active, at);
            cx.notify();
        }
    }

    fn show(&mut self, at: At, cx: &mut Context<Self>) {
        self.move_to(self.active, at, cx);
    }
}

fn edit(shared: &Shared, cx: &mut App, set: impl Fn(&mut OpportunitySettings) + Send + 'static) {
    shared.edit(cx, move |c| set(&mut c.opportunities));
}

const SORTS: [(OpportunitySort, &str); 6] = [
    (OpportunitySort::Name, "Name"),
    (OpportunitySort::Progress, "Progress"),
    (OpportunitySort::Reward, "Reward"),
    (OpportunitySort::Distance, "Distance"),
    (OpportunitySort::Expires, "Expires First"),
    (OpportunitySort::Newest, "Newest"),
];

fn sorts(shared: &Shared, cx: &App) -> Vec<MenuItem> {
    let now = shared.config(cx).opportunities.sort;
    let item = |(sort, label): (OpportunitySort, &'static str)| {
        let shared = shared.clone();
        MenuItem::radio("Sort By", label, now == sort, move |_, cx| {
            edit(&shared, cx, move |o| o.sort = sort)
        })
    };
    SORTS.map(item).into()
}

impl Screen for Opportunities {
    const TITLE: &'static str = "Opportunities";
    const ICON: IconName = icons::HOME;
    const DEFAULT_SIZE: (u32, u32) = (763, 953);
    type View = OpportunitiesView;

    fn icon() -> Icon {
        art::icon(art::WINDOW)
    }

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        // This outlives the window: the ID of a project may not.
        cx.subscribe(&shared.projects, |s, _, _: &Forgotten, cx| {
            if let At::Project(..) = s.at {
                s.show(At::Browse(Shelf::Projects), cx);
            }
        })
        .detach();
        Opportunities {
            shared: shared.clone(),
            active: shared.config(cx).opportunities.active,
            at: At::Browse(Shelf::Projects),
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<OpportunitiesView>,
    ) -> OpportunitiesView {
        // Nothing old, not even for a frame: `shown` comes after the first.
        shared.projects.update(cx, |p, cx| p.leave(cx));
        OpportunitiesView::new(state, shared, window, cx)
    }

    /// Not when the view goes: something may hold it.
    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        (self.shared.projects).update(cx, |p, cx| p.show(visible, cx));
    }

    fn tabs(&self) -> Option<(Vec<&'static str>, usize)> {
        Some((vec![Self::TITLE, "Active"], self.active.into()))
    }

    fn pick_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        let shelf = match self.at {
            At::Browse(shelf) => shelf,
            At::Project(..) => Shelf::Projects,
        };
        self.move_to(tab == 1, At::Browse(shelf), cx);
    }

    fn place(&self, _: &App) -> Place {
        Place::new(Spot {
            active: self.active,
            at: self.at.clone(),
        })
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let Some(Spot { active, at }) = to.get::<Spot>().cloned() else {
            return Arrival::Gone;
        };
        if let At::Project(corporation, id) = &at {
            let all = self.shared.projects.read(cx).all();
            if model::find(all, *corporation, id).is_none() {
                return Arrival::Gone;
            }
        }
        self.move_to(active, at, cx);
        Arrival::There
    }
}
