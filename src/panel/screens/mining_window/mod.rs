//! The Mining window: what's left of the last survey scan, what my characters
//! mine and how fast, and how full their holds are. The same numbers as the
//! the crew's (`crate::panel::crew`), with room for all of them.
//!
//! The first tab has all the sites, whoever told of them. There's one more for
//! each session (`crate::mining::sessions`). The state only
//! says that the window is open, for the game logs to be followed, and keeps
//! what a paste went wrong with. `view` draws it.

mod view;

use gpui::{App, Context, Entity, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::intel::positions::now;
use crate::mining::copied::{self, Copied};
use crate::panel::crew::Took;
use crate::panel::history::{Arrival, Place};
use crate::panel::kit::{icons, Groups, MenuItem};
use crate::panel::mining::{FULL, SITES};
use crate::panel_bridge::UiRequest;
pub use view::MiningWindowView;

const NEITHER: &str = "There's no mining data on the clipboard. Point at Paste to see what \
                       to copy.";

pub struct MiningWindow {
    shared: Shared,
    /// Why a paste did nothing.
    problem: Option<&'static str>,
}

impl Screen for MiningWindow {
    const TITLE: &'static str = "Mining";
    const ICON: IconName = icons::MINING;
    const DEFAULT_SIZE: (u32, u32) = (620, 640);
    type View = MiningWindowView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        // Whether there's a hold to clear, or a session to close.
        cx.observe(&shared.crew, |_, _, cx| cx.notify()).detach();
        cx.observe(&shared.mining, |_, _, cx| cx.notify()).detach();
        // What's said of a paste that did nothing is over then.
        cx.subscribe(&shared.crew, |w, _, _: &Took, cx| w.took(cx))
            .detach();
        cx.subscribe(&shared.mining, |w, _, _: &Took, cx| w.took(cx))
            .detach();
        MiningWindow {
            shared: shared.clone(),
            problem: None,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<MiningWindowView>,
    ) -> MiningWindowView {
        follow(shared, true, cx);
        let closed = shared.clone();
        cx.on_release(move |_, cx| follow(&closed, false, cx))
            .detach();
        MiningWindowView::new(state, shared, window, cx)
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowMining)
    }

    fn menu(&self, cx: &App) -> Groups {
        let all = self.shared.crew.read(cx).listed(now(), cx);
        let (none, crew) = (all.is_empty(), self.shared.crew.clone());
        let clear = MenuItem::new("Clear All Holds", move |_, cx| {
            crew.update(cx, |c, cx| c.emptied(&all, cx));
        })
        .icon(icons::empty_hold())
        .more("Mining holds were emptied");
        let mining = self.shared.mining.read(cx);
        let shown = mining.shown();
        let ids: Vec<u64> = (mining.tabs(now()).iter()).map(|tab| tab.id).collect();
        let others: Vec<u64> = (ids.iter().copied()).filter(|id| *id != shown).collect();
        let close = |label, ids: Vec<u64>| {
            let (none, mining) = (ids.is_empty(), self.shared.mining.clone());
            let item = MenuItem::new(label, move |_, cx| {
                mining.update(cx, |m, cx| m.close_sessions(&ids, cx));
            });
            item.disabled(none)
        };
        // They'd be all of them, and closing is for good.
        let why = is_none_open(shown).then_some("No session is open");
        vec![
            vec![
                close("Close Other Sessions", others).blocked(why),
                close("Close All Sessions", ids),
            ],
            vec![clear.disabled(none)],
        ]
    }

    fn place(&self, cx: &App) -> Place {
        Place::new(self.shared.mining.read(cx).shown())
    }

    fn go(&mut self, to: &Place, cx: &mut Context<Self>) -> Arrival {
        let there = to.get::<u64>().copied();
        self.shared.mining.update(cx, |m, cx| {
            let tabs = m.tabs(now());
            let is_there = |id: &u64| *id == SITES || tabs.iter().any(|tab| tab.id == *id);
            match there.filter(is_there) {
                Some(id) => m.pick(id, cx),
                None => return Arrival::Gone,
            }
            Arrival::There
        })
    }
}

/// Whether what's `shown` is no session, for the others to be the others.
fn is_none_open(shown: u64) -> bool {
    matches!(shown, SITES | FULL)
}

/// Have the logs followed, and prices and ships looked up, or no more.
fn follow(shared: &Shared, on: bool, cx: &mut App) {
    shared.mining.update(cx, |m, cx| m.watch(on, cx));
    shared.crew.update(cx, |c, cx| c.watch(on, cx));
}

impl MiningWindow {
    fn took(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    fn new_session(&mut self, cx: &mut Context<Self>) {
        self.shared.mining.update(cx, |m, cx| m.new_session(cx));
        self.problem = None;
        cx.notify();
    }

    /// A survey scan, what's in `who`'s hold, if one is picked, or sites for
    /// the map.
    fn paste(&mut self, who: Option<String>, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let copied = text.and_then(|text| copied::read(&text, || None, now()));
        self.problem = match copied {
            Some(Copied::Hold(stacks)) => {
                (self.shared.crew).update(cx, |o, cx| o.hold_copied(stacks, who, cx));
                None
            }
            Some(other) => {
                let mining = self.shared.mining.clone();
                mining.update(cx, |m, cx| m.copied(other, None, cx));
                None
            }
            None => Some(NEITHER),
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_have_no_other_sessions() {
        assert!(is_none_open(SITES) && is_none_open(FULL));
        assert!(!is_none_open(0) && !is_none_open(7));
    }
}
