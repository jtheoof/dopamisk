//! The Assets window: what the characters have, and where.
//!
//! [`Assets`] (the state) asks for it while the window is open, and keeps
//! what the user pinned and hid. `rows` puts it in the order it's shown in,
//! `view` draws it, `strip` the filters over it, and `form` the one being
//! made (a `draft`). The rest, with all that waits, is in `crate::assets`.

mod draft;
mod form;
mod rows;
mod strip;
mod view;

use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, Task, Window};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::assets::filter::{AssetSettings, Filter};
use crate::assets::load::{self, Choices, Disk, Esi, Kept};
use crate::assets::tree::Tree;
use crate::eve_data;
use crate::eve_login::{Known, Problem};
use crate::intel::positions::now;
use crate::panel::kit::icons;
use crate::panel::pilots::Viewer;
use crate::panel_bridge::UiRequest;
use draft::Draft;
pub use view::AssetsView;

/// How often it's looked whether EVE has something new, and how old the
/// list is.
const TICK: Duration = Duration::from_secs(30);
/// Seconds before someone EVE didn't answer for is asked about again.
const AGAIN: i64 = 300;
/// Loading over before that isn't shown: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);

pub struct Assets {
    shared: Shared,
    pub kept: Kept,
    /// `kept` as places and things.
    pub tree: Arc<Tree>,
    pub choices: Choices,
    /// What's on disk was read.
    read: bool,
    visible: bool,
    /// Something is being asked.
    loading: bool,
    /// For long enough to show it.
    pub busy_shown: bool,
    /// The logins changed meanwhile.
    changed: bool,
    /// Whose logins there were when last looked.
    logins: Known,
    /// Nothing can be new before then, in Unix time.
    next: i64,
    ticking: Option<Task<()>>,
    /// The filter in the form. It's kept when the window is closed.
    draft: Option<Draft>,
    /// The last filter removed, to put it back.
    removed: Option<Filter>,
    /// Where the keyboard goes next, as what had it is gone: to this filter,
    /// or to New Filter.
    left: Option<Option<String>>,
    /// Only what's in this system, by its index, and how often that was
    /// asked for: each time the search makes way for it.
    pub(super) only: Option<usize>,
    pub(super) asked: u32,
}

impl Screen for Assets {
    const TITLE: &'static str = "Assets";
    const ICON: IconName = icons::ASSETS;
    const DEFAULT_SIZE: (u32, u32) = (1200, 680);
    type View = AssetsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        cx.observe(&shared.logins, |this, _, cx| this.logins_changed(cx))
            .detach();
        Assets {
            shared: shared.clone(),
            kept: Kept::default(),
            tree: Arc::default(),
            choices: Choices::default(),
            read: false,
            visible: false,
            loading: false,
            busy_shown: false,
            changed: false,
            logins: Known::Unread,
            next: 0,
            ticking: None,
            draft: None,
            removed: None,
            left: None,
            only: None,
            asked: 0,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<AssetsView>,
    ) -> AssetsView {
        AssetsView::new(state, shared, window, cx)
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::ShowAssets(id) = *request {
            let systems = &eve_data::universe().systems;
            self.show_only(systems.iter().position(|s| s.id == id), cx);
        }
    }

    fn opens_for(request: &UiRequest) -> bool {
        matches!(request, UiRequest::ShowAssets(_))
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.shared.pilots.update(cx, |known, cx| match visible {
            true => known.open(Viewer::Assets, cx),
            false => known.close(Viewer::Assets),
        });
        if !visible {
            self.ticking = None;
            self.removed = None;
            self.only = None;
            return;
        }
        self.shared.logins.update(cx, |l, cx| l.look(cx));
        self.ticking = Some(cx.spawn(async move |this, cx| loop {
            let on = this.update(cx, |s, cx| {
                s.check(cx);
                // How long ago it was.
                cx.notify();
            });
            if on.is_err() {
                break;
            }
            cx.background_executor().timer(TICK).await;
        }));
    }
}

impl Assets {
    /// Show only what's in a system, or everything again.
    pub(super) fn show_only(&mut self, system: Option<usize>, cx: &mut Context<Self>) {
        self.only = system;
        self.asked += 1;
        cx.notify();
    }

    /// Ask EVE if it may have something new.
    fn check(&mut self, cx: &mut Context<Self>) {
        if !self.visible || self.loading {
            return;
        }
        if !self.read {
            self.read_disk(cx);
        } else if matches!(self.logins, Known::Read(_)) && now() >= self.next {
            self.refresh(cx);
        }
    }

    /// Show at once what was known the last time.
    fn read_disk(&mut self, cx: &mut Context<Self>) {
        self.begin(cx);
        let read = cx.background_spawn(async {
            let disk = Disk::shared();
            let kept = disk.kept();
            let tree = Arc::new(Tree::of(&kept));
            (kept, tree, disk.choices())
        });
        cx.spawn(async move |this, cx| {
            let (kept, tree, choices) = read.await;
            let _ = this.update(cx, |s, cx| {
                s.read = true;
                s.choices = choices;
                s.learn(kept, tree);
                s.end(cx);
            });
        })
        .detach();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.begin(cx);
        let logins = self.logins.logins().iter();
        let characters: Vec<(u64, String)> = logins.map(|l| (l.id, l.name.clone())).collect();
        let kept = self.kept.clone();
        let (send, mut news) = mpsc::unbounded();
        cx.background_spawn(async move {
            let tell = |kept: Kept| {
                let tree = Arc::new(Tree::of(&kept));
                let _ = send.unbounded_send((kept, tree));
            };
            tell(load::refresh(
                &Esi,
                &Disk::shared(),
                kept,
                &characters,
                tell,
            ));
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Some((kept, tree)) = news.next().await {
                let taken = this.update(cx, |s, cx| {
                    s.learn(kept, tree);
                    cx.notify();
                });
                if taken.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |s, cx| {
                s.next = next(&s.kept, now());
                s.end(cx);
            });
        })
        .detach();
    }

    fn learn(&mut self, kept: Kept, tree: Arc<Tree>) {
        self.kept = kept;
        // The same one is the same to look through.
        if *self.tree != *tree {
            self.tree = tree;
        }
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |s, cx| {
                if s.loading {
                    s.busy_shown = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn end(&mut self, cx: &mut Context<Self>) {
        self.loading = false;
        self.busy_shown = false;
        if std::mem::take(&mut self.changed) {
            self.follow_logins(cx);
        } else {
            self.check(cx);
        }
        cx.notify();
    }

    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let known = self.shared.logins.read(cx).known.clone();
        if known.same_as(&self.logins) {
            // Maybe in another order.
            self.logins = known;
            return;
        }
        self.logins = known;
        if let Known::Read(logins) = &self.logins {
            // At once, whatever is being asked: it may take a while.
            let ids: Vec<u64> = logins.iter().map(|l| l.id).collect();
            if ids.is_empty() {
                self.choices = Choices::default();
            }
            let there = |name: &mut String| logins.iter().any(|l| l.name == *name);
            self.choices.owner.take_if(|owner| !there(owner));
            cx.background_spawn(async move { Disk::shared().keep_only(&ids) })
                .detach();
        }
        if self.loading {
            self.changed = true;
        } else {
            self.follow_logins(cx);
        }
        cx.notify();
    }

    /// Someone logged in, or out: what's kept of them goes, with the window
    /// closed as well.
    fn follow_logins(&mut self, cx: &mut Context<Self>) {
        let Known::Read(logins) = &self.logins else {
            return;
        };
        self.next = 0;
        if self.visible {
            return self.check(cx);
        }
        let there = |id: u64| logins.iter().any(|l| l.id == id);
        if self.kept.holdings.iter().any(|h| !there(h.id)) {
            // It's read again, without them.
            self.kept = Kept::default();
            self.tree = Arc::default();
            self.read = false;
        }
    }

    /// Whether the reload button has anything to ask for now: someone EVE
    /// didn't answer for.
    pub fn can_reload(&self) -> bool {
        !self.loading && self.read && (now() >= self.next || unanswered(&self.kept))
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.next = 0;
        self.check(cx);
    }

    /// Change what the user chose, on disk as well.
    pub fn choose(&mut self, change: impl FnOnce(&mut Choices), cx: &mut Context<Self>) {
        change(&mut self.choices);
        cx.notify();
        let choices = self.choices.clone();
        cx.background_spawn(async move { Disk::shared().keep_choices(&choices) })
            .detach();
    }
}

/// The player's filters.
impl Assets {
    fn settings<'a>(&self, cx: &'a App) -> &'a AssetSettings {
        &self.shared.config(cx).assets
    }

    /// The names of those that are on, as they're shown.
    fn names_on(&self, cx: &App) -> Vec<String> {
        let filters = self.settings(cx).in_order().into_iter();
        filters.filter(|f| f.on).map(|f| f.name.clone()).collect()
    }

    /// Those the list goes by: the one in the form alone, while it's open.
    fn active(&self, cx: &App) -> Vec<Filter> {
        if let Some(draft) = &self.draft {
            return vec![draft.filter()];
        }
        let filters = self.settings(cx).filters.iter();
        filters.filter(|f| f.on).cloned().collect()
    }

    fn switch(&mut self, name: String, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.assets.switch(&name, on));
        cx.notify();
    }

    fn switch_all_off(&mut self, cx: &mut Context<Self>) {
        self.shared.edit(cx, |c| c.assets.switch_all_off());
        cx.notify();
    }

    /// Show the strip, or hide it. A form with changes stays.
    fn toggle_filters(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            if draft.is_changed() {
                draft.in_the_way = true;
                return cx.notify();
            }
            self.cancel(cx);
            // The funnel has the keyboard, and what's in the strip is hidden.
            self.left = None;
        }
        let show = !self.settings(cx).show_filters;
        self.shared.edit(cx, move |c| c.assets.show_filters = show);
        cx.notify();
    }

    fn new_filter(&mut self, cx: &mut Context<Self>) {
        self.draft = Some(Draft::default());
        self.removed = None;
        cx.notify();
    }

    fn edit_filter(&mut self, name: &str, cx: &mut Context<Self>) {
        self.draft = self.settings(cx).named(name).map(Draft::change);
        self.removed = None;
        cx.notify();
    }

    /// Change what's in the form.
    fn change(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            let before = draft.clone();
            change(draft);
            if *draft != before {
                draft.in_the_way = false;
                cx.notify();
            }
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = self.draft.take() {
            self.left = Some(draft.original.map(|o| o.name));
            cx.notify();
        }
    }

    /// Keep what's in the form, if it's complete. A new one is on.
    fn save(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings(cx);
        let done = |d: &mut Draft| d.problem(settings).is_none();
        let Some(draft) = self.draft.take_if(done) else {
            return;
        };
        let filter = draft.filter();
        let before = draft.original.map(|o| o.name);
        self.left = Some(Some(filter.name.clone()));
        self.shared.edit(cx, move |c| {
            c.assets.keep(before.as_deref(), &filter);
        });
        cx.notify();
    }

    fn remove_filter(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(filter) = self.settings(cx).named(name).cloned() else {
            return;
        };
        let name = filter.name.clone();
        self.removed = Some(filter);
        self.left = Some(None);
        self.shared.edit(cx, move |c| c.assets.remove(&name));
        cx.notify();
    }

    fn undo_remove(&mut self, cx: &mut Context<Self>) {
        if let Some(filter) = self.removed.take() {
            self.left = Some(Some(filter.name.clone()));
            self.shared.edit(cx, move |c| c.assets.keep(None, &filter));
            cx.notify();
        }
    }
}

fn unanswered(kept: &Kept) -> bool {
    kept.troubles.iter().any(|(_, p)| *p == Problem::NoAnswer)
}

/// When EVE may have something new.
fn next(kept: &Kept, now: i64) -> i64 {
    if unanswered(kept) {
        return now + AGAIN;
    }
    let new = kept.holdings.iter().map(|h| h.until).min();
    // Without any, only a login brings something.
    new.map_or(i64::MAX, |at| at.max(now + TICK.as_secs() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::load::Holding;

    #[test]
    fn asks_when_there_can_be_something_new() {
        let holding = |until| {
            Arc::new(Holding {
                until,
                ..Holding::default()
            })
        };
        let mut kept = Kept {
            holdings: vec![holding(5000), holding(4000)],
            ..Kept::default()
        };
        assert_eq!(next(&kept, 1000), 4000);
        assert_eq!(next(&kept, 4500), 4530, "not at every tick");
        kept.troubles = vec![("Ana".into(), Problem::NoAnswer)];
        assert_eq!(next(&kept, 1000), 1300);
        assert_eq!(next(&Kept::default(), 1000), i64::MAX);
    }
}
