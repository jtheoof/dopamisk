//! The names of all ships in space: a section under a page, one switch
//! for every account. It's written once it's clicked.

use super::*;
use crate::eve_settings::brackets;
use crate::panel::kit::{Checkbox, Section};

pub struct ShipNames {
    files: Entity<Files>,
    /// Whether each launcher profile has it on, or why it can't be read.
    on: Option<Result<Vec<bool>, String>>,
    /// The one of the files it was read at.
    revision: Option<u64>,
    _sub: Subscription,
}

impl ShipNames {
    pub fn new(files: &Entity<Files>, cx: &mut Context<Self>) -> Self {
        let mut this = ShipNames {
            files: files.clone(),
            on: None,
            revision: None,
            _sub: cx.observe(files, |this: &mut Self, _, cx| this.read(cx)),
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let files = self.files.read(cx);
        let revision = files.revision;
        let Some(root) = files.root().filter(|_| self.revision != Some(revision)) else {
            return;
        };
        self.revision = Some(revision);
        let root = root.clone();
        let task = cx.background_spawn(async move { brackets::read(&root) });
        cx.spawn(async move |this, cx| {
            let on = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.revision == Some(revision) {
                    this.on = Some(on);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set(&self, on: bool, cx: &mut Context<Self>) {
        self.files.update(cx, |files, cx| {
            let Some(root) = files.root().cloned() else {
                return;
            };
            let done = match on {
                true => "Ship names always shown.",
                false => "Ship names no longer always shown.",
            };
            let make = move || brackets::stage(&root, on);
            files.write("ship names on brackets", done, make, cx);
        });
    }
}

impl Render for ShipNames {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can = self.files.read(cx).can_write();
        let known = self.on.as_ref().and_then(|on| on.as_ref().ok());
        let all = known.is_some_and(|on| on.iter().all(|on| *on));
        let some = known.is_some_and(|on| on.contains(&true));
        let view = cx.entity();
        let problem = self.on.as_ref().and_then(|on| on.as_ref().err());
        Section::new("Brackets")
            .subtitle("Saved at once, for all accounts.")
            .help(
                "On every ship in space, not only the one you point at or select. It may slow \
                 EVE down with 200 pilots or more on grid. All accounts and launcher profiles on \
                 this computer get it, once EVE starts again.",
            )
            .child(
                Checkbox::new("ship-names")
                    .label("Always Show Ship Names")
                    .checked(all)
                    .some(some)
                    .disabled(!can || known.is_none())
                    .on_change(move |_, _, cx| view.update(cx, |this, cx| this.set(!all, cx))),
            )
            .children(problem.map(|e| Note::new(e.clone(), Tone::Negative)))
    }
}
