//! What the page has to do with Sync: while that copies the main's overview to
//! other accounts, theirs aren't to be changed here, and it can be copied from
//! here.

use super::*;
use crate::eve_settings::sync;
use crate::panel::kit::Link;
use crate::panel_bridge;
use crate::sync_model::{overview_sync, OverviewSync};

/// How many accounts are named.
const NAMED: usize = 3;

#[derive(Default)]
pub struct Synced {
    /// As it's ticked in Sync.
    sync: Option<OverviewSync>,
    /// Whether there's something to copy, or why that can't be told. None
    /// until it's known.
    differs: Option<Result<bool, String>>,
    /// The [`Files::revision`] that was looked at for it, and how often the
    /// game had saved another overview by then.
    looked_at: Option<(u64, usize)>,
    /// The one `differs` was worked out for: until it's done again, the page
    /// goes on showing what was found the last time.
    told_at: Option<(u64, usize)>,
}

/// "Miners, Scout and 3 more".
pub(super) fn some_of(names: &[String]) -> String {
    let (first, more) = names.split_at(names.len().min(NAMED));
    match (first, more.len()) {
        ([], _) => String::new(),
        ([one], 0) => one.clone(),
        ([all @ .., last], 0) => format!("{} and {last}", all.join(", ")),
        (all, more) => format!("{} and {more} more", all.join(", ")),
    }
}

/// "2 accounts".
pub(super) fn accounts(count: usize) -> String {
    match count {
        1 => "1 account".into(),
        n => format!("{n} accounts"),
    }
}

/// What a button does that waits for the clients.
fn later_tip(saves: &str, to: Option<String>) -> String {
    let does = match (saves, to) {
        ("", Some(to)) => format!("copies the overview, and nothing else, to {to}"),
        (saves, Some(to)) => format!("{saves}, and copies the overview to {to}"),
        (saves, None) => saves.to_string(),
    };
    format!(
        "Waits for the last EVE client to close, also with this window closed, then {does}. \
         Every settings profile is backed up first."
    )
}

impl Overview {
    /// See what's ticked in Sync, and whether the others have the main's
    /// overview already.
    pub(super) fn see_sync(&mut self, cx: &mut Context<Self>) {
        let files = self.files.read(cx);
        let config = self.shared.config(cx);
        let found = files.scan();
        let sync = found.and_then(|(scan, accounts)| overview_sync(config, scan, accounts));
        let revision = Some((files.revision, self.follow.news));
        let changed = sync != self.synced.sync;
        if !changed && revision == self.synced.looked_at {
            return;
        }
        let scan = found.map(|(scan, accounts)| (scan.clone(), accounts.clone()));
        if changed {
            self.synced.differs = None;
        }
        self.synced.sync = sync.clone();
        self.synced.looked_at = revision;
        cx.notify();
        let Some((of, (scan, accounts))) = sync.zip(scan) else {
            return;
        };
        let its = of.clone();
        let task = cx.background_spawn(async move {
            sync::plan_overview(&scan, &accounts, its.main, &its.targets, its.fix_tags)
                .map(|staged| !staged.writes.is_empty())
        });
        cx.spawn(async move |this, cx| {
            let differs = task.await;
            let _ = this.update(cx, |this, cx| {
                let now = (&this.synced.sync, this.synced.looked_at);
                if now == (&Some(of), revision) {
                    this.synced.differs = Some(differs);
                    this.synced.told_at = revision;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A file was written: it's looked at again if it couldn't be read.
    pub(super) fn see_sync_again(&mut self, cx: &mut Context<Self>) {
        if let Some(Err(_)) = self.synced.differs {
            self.synced.looked_at = None;
        }
        self.see_sync(cx);
    }

    /// Whose overview is copied, and to whom. None if it isn't, or if there's
    /// none to copy.
    pub(super) fn syncing(&self) -> Option<&OverviewSync> {
        let sync = self.synced.sync.as_ref()?;
        match self.drafts.get(&sync.account) {
            Some(Ok(None) | Err(_)) => None,
            _ => Some(sync),
        }
    }

    /// Whether an account's overview is, or may be, still to be copied.
    pub(super) fn may_copy(&self, account: u64) -> bool {
        let its = |sync: &OverviewSync| sync.account == account;
        let known = self.synced.looked_at.is_some();
        // Not what was found before the files were written again.
        let is_new = self.synced.told_at == self.synced.looked_at;
        let same = is_new && matches!(self.synced.differs, Some(Ok(false)));
        !known || (self.synced.sync.as_ref().is_some_and(its) && !same)
    }

    fn gets_it(&self, account: u64) -> bool {
        self.syncing().is_some_and(|s| s.to.contains(&account))
    }

    /// Whether an account is beside the page: not one that gets the main's
    /// overview, unless there are changes to save or discard.
    pub(super) fn lists(&self, account: u64) -> bool {
        !self.gets_it(account) || self.draft(account).is_some_and(Draft::is_touched)
    }

    pub(super) fn name_of(&self, account: u64, cx: &App) -> String {
        let owners = self.files.read(cx).owners(Who::Account);
        let its = owners.iter().find(|o| o.id == account);
        its.map_or_else(|| format!("Account {account}"), |o| o.name.clone())
    }

    pub(super) fn names_of(&self, accounts: &[u64], cx: &App) -> Vec<String> {
        accounts.iter().map(|a| self.name_of(*a, cx)).collect()
    }

    /// On top of the page: whose overview this is, who gets it, and where
    /// another can be had from.
    pub(super) fn top_line(
        &self,
        account: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = tokens(window, cx);
        let mut says = format!("Overview of {}", self.name_of(account, cx));
        if let Some(from) = self.imported_from(account, cx) {
            says = format!("{says}, {from}");
        }
        let synced = self.synced_line(account, cx);
        let (says, all) = match &synced {
            Some((sync, all)) => (format!("{says}. {sync}"), all.clone()),
            None => (format!("{says}."), None),
        };
        let words = Truncated::new("synced", says);
        let words = match all {
            Some(all) => words.note(all),
            None => words,
        };
        let link = synced.map(|_| {
            Link::to("change-in-sync", "Change in Sync", |_| {
                panel_bridge::request(UiRequest::ShowSync);
            })
        });
        let words = div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(size::S8)
            .child(div().min_w_0().child(words))
            .children(link.map(|link| div().flex_none().child(link)));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .h(size::FORM_ROW)
            .pt(size::S8)
            .px(size::S16)
            .text_size(text::BODY)
            .text_color(color(t.text_secondary))
            .child(words)
            .child(self.import_button(account, cx))
    }

    /// What Sync does with it, and more about that. None if it does nothing.
    fn synced_line(&self, account: u64, cx: &App) -> Option<(String, Option<String>)> {
        let sync = self.syncing()?;
        if account == sync.account {
            let names = self.names_of(&sync.to, cx);
            let all = (names.len() > NAMED).then(|| names.join(", "));
            return Some((format!("Sync copies it to {}.", some_of(&names)), all));
        }
        if self.gets_it(account) {
            let main = self.name_of(sync.account, cx);
            let note = "It's here until its changes are saved or discarded.";
            return Some((
                format!("Sync replaces it with that of {main}."),
                Some(note.into()),
            ));
        }
        Some(("Sync doesn't change it.".into(), None))
    }

    /// Why the others can't get it: they have changes, which would be lost.
    pub(super) fn unsaved_there(&self, sync: &OverviewSync, cx: &App) -> Option<String> {
        let to = sync.to.iter().copied();
        let unsaved: Vec<u64> = to.filter(|a| self.lists(*a)).collect();
        let on = some_of(&self.names_of(&unsaved, cx));
        let wait = unsaved.iter().all(|a| self.waits(*a, cx));
        (!unsaved.is_empty()).then(|| match wait {
            true => format!(
                "The changes on {on} wait to be saved, and a copy would replace them. First go \
                 there, and Cancel and Discard them."
            ),
            false => format!("Save or discard the changes on {on} first."),
        })
    }

    /// Said when the others that Sync copies this one to have it already.
    pub(super) fn is_same(&self, account: u64, cx: &App) -> Option<String> {
        let sync = self.syncing().filter(|s| s.account == account)?;
        if self.synced.differs != Some(Ok(false)) {
            return None;
        }
        // Sync may leave some out.
        let owners = self.files.read(cx).owners(Who::Account).iter();
        let all = owners.map(|o| o.id).filter(|id| *id != account);
        let on = match all.into_iter().all(|id| sync.to.contains(&id)) {
            true => "every account".into(),
            false => some_of(&self.names_of(&sync.to, cx)),
        };
        Some(format!("Same on {on}."))
    }

    /// Discard's neighbour: saves what's changed, and copies it if Sync does.
    pub(super) fn save_button(&self, account: u64, draft: &Draft, cx: &Context<Self>) -> Button {
        let files = self.files.read(cx);
        let sync = self.syncing().filter(|s| s.account == account);
        let blocked = sync.and_then(|sync| self.unsaved_there(sync, cx));
        let idle = !self.is_saving(cx) && blocked.is_none();
        let to = sync.map(|sync| some_of(&self.names_of(&sync.to, cx)));
        let page = cx.entity();
        if files.clients > 0 {
            return Button::new("save-later", "Save When Clients Close")
                .primary()
                .disabled(!idle || draft.changes() == 0)
                .tip(blocked.unwrap_or_else(|| later_tip("saves the changes", to)))
                .on_click(move |_, window, cx| {
                    commit_typing(window, cx);
                    page.update(cx, |this, cx| this.save_later(account, cx))
                });
        }
        let tip = blocked.unwrap_or_else(|| {
            let copies = to.map(|to| format!(", and copies the overview to {to}"));
            let copies = copies.unwrap_or_default();
            format!("Saves the changes{copies}. Every settings profile is backed up first.")
        });
        Button::new("save", "Save")
            .primary()
            .disabled(!idle || draft.changes() == 0 || !files.can_write())
            .tip(tip)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.save(account, cx)))
    }

    /// Under the main's without changes: copies it to the others. None if
    /// they have it already.
    pub(super) fn sync_button(&self, account: u64, cx: &Context<Self>) -> Option<Button> {
        let sync = self.syncing().filter(|s| s.account == account)?;
        let failed = match self.synced.differs.as_ref()? {
            Ok(false) => return None,
            Ok(true) => None,
            Err(e) => Some(e.clone()),
        };
        let files = self.files.read(cx);
        let blocked = self.unsaved_there(sync, cx).or(failed);
        let idle = !self.is_saving(cx) && blocked.is_none();
        let names = some_of(&self.names_of(&sync.to, cx));
        let page = cx.entity();
        Some(match files.clients {
            0 => Button::new("sync-overview", "Sync Overview")
                .disabled(!idle || !files.can_write())
                .tip(blocked.unwrap_or_else(|| {
                    format!(
                        "Copies the overview, and nothing else, to {names}. Every settings \
                         profile is backed up first."
                    )
                }))
                .on_click(move |_, _, cx| page.update(cx, |this, cx| this.sync_now(cx))),
            _ => Button::new("sync-later", "Sync When Clients Close")
                .disabled(!idle)
                .tip(blocked.unwrap_or_else(|| later_tip("", Some(names))))
                .on_click(move |_, _, cx| page.update(cx, |this, cx| this.save_later(account, cx))),
        })
    }

    /// Copy the main's overview to the others, as its file has it by then.
    pub(super) fn to_copy(&self, sync: &OverviewSync, cx: &App) -> Option<Save> {
        let (scan, known) = self.files.read(cx).scan()?;
        let (sync, scan, known) = (sync.clone(), scan.clone(), known.clone());
        Some(Save {
            reason: "sync overview",
            make: Box::new(move || {
                sync::plan_overview(&scan, &known, sync.main, &sync.targets, sync.fix_tags)
            }),
        })
    }

    /// Save the main's changes, if there are some, and copy its overview to
    /// the others: one write, with one Undo.
    pub(super) fn sync_now(&mut self, cx: &mut Context<Self>) {
        let Some(sync) = self.syncing().cloned() else {
            return;
        };
        if !self.files.read(cx).can_write() || self.unsaved_there(&sync, cx).is_some() {
            return;
        }
        let Some(copy) = self.to_copy(&sync, cx) else {
            return;
        };
        let changed = self.changed(cx).into_iter();
        let mut its = changed.filter(|(o, _)| o.id == sync.account);
        let save = its.next().and_then(|(o, _)| self.to_save(o));
        let to = accounts(sync.to.len());
        let done = match &save {
            Some(_) => format!("Overview saved and copied to {to}."),
            None => format!("Overview copied to {to}."),
        };
        self.forget_later(sync.account, cx);
        self.saving = save.is_some().then_some(sync.account);
        self.problem = None;
        self.dropped.remove(&sync.account);
        let mut makes: Vec<Make> = save.map(|s| s.make).into_iter().collect();
        makes.push(copy.make);
        let reason = match self.saving {
            Some(_) => "save overview",
            None => copy.reason,
        };
        self.files
            .update(cx, |f, cx| f.write_each(reason, done, makes, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_names_are_cut_short() {
        let names = ["Miners", "Scout", "Haulers", "Trade", "Cynos"].map(String::from);
        assert_eq!(some_of(&names[..1]), "Miners");
        assert_eq!(some_of(&names[..3]), "Miners, Scout and Haulers");
        assert_eq!(some_of(&names), "Miners, Scout, Haulers and 2 more");
    }
}
