//! Save When Clients Close: while EVE runs, what's changed here can wait for
//! the last client to close. `eve_settings::later` does it then, on top of
//! what the game saves, also when this window is closed.

use super::import::{on, Import, Kept, Origin};
use super::*;
use crate::eve_settings::later::{Later, Source};
use crate::eve_settings::overview_setup::import::Whole;

/// What's kept, as the page shows it over an account's `file`.
fn draft_of(later: &Later, file: Setup) -> (Draft, Vec<String>) {
    let from = match later.source {
        Source::Own => None,
        Source::Account(id) => Some(Origin::Account(id)),
        // Which accounts it was of isn't kept: Restore for All needs it to
        // be picked again.
        Source::Backup => Some(Origin::Backup(Kept::default())),
    };
    let import = from.zip(Whole::kept(&later.whole).ok());
    let import = import.map(|(from, whole)| Import {
        whole: Arc::new(whole),
        from,
        when: later.when.clone(),
        same: false,
    });
    let (now, lost) = match &import {
        // Its tabs are those of the copy that's kept.
        Some(import) => rebase(&later.base, &later.now, &import.whole.setup),
        None => rebase(&later.base, &later.now, &file),
    };
    (Draft { file, now, import }, lost)
}

/// Those that the changes shown are of, but don't wait: once these are saved
/// or discarded, they'd come back over what's played since.
pub(super) fn asked_about(all: &[Later], is_shown: impl Fn(u64) -> bool) -> Vec<u64> {
    let all = all.iter().filter(|l| !l.waits() && is_shown(l.account));
    all.map(|l| l.account).collect()
}

/// Whether one that couldn't be saved has nothing more to save: the page shows
/// no change of it. `copies`: Sync still has it to copy.
fn is_over(later: &Later, draft: &Draft, copies: bool) -> bool {
    !later.waits() && !draft.is_touched() && !(later.copied && copies)
}

impl Overview {
    /// Drop those that couldn't be saved and have nothing more to save: they'd
    /// keep Sync from copying to their account, and there's nothing on the page
    /// to discard.
    pub(super) fn drop_those_over(&mut self, cx: &mut Context<Self>) {
        if self.is_writing(cx) {
            return;
        }
        let all = self.files.read(cx).sync().read(cx).later().iter();
        let over = all.filter(|l| {
            let copies = self.may_copy(l.account);
            (self.draft(l.account)).is_some_and(|draft| is_over(l, draft, copies))
        });
        for account in over.map(|l| l.account).collect::<Vec<_>>() {
            self.forget_later(account, cx);
        }
    }

    /// What waits of an account, or couldn't be saved.
    fn later<'a>(&self, account: u64, cx: &'a App) -> Option<&'a Later> {
        let all = self.files.read(cx).sync().read(cx).later().iter();
        all.into_iter().find(|l| l.account == account)
    }

    /// Whether the overview of an account waits.
    pub(super) fn waits(&self, account: u64, cx: &App) -> bool {
        self.later(account, cx).is_some_and(Later::waits)
    }

    /// Whether what waits is written now.
    pub(super) fn is_writing(&self, cx: &App) -> bool {
        self.files.read(cx).sync().read(cx).writes_later()
    }

    /// Something of it changed.
    pub(super) fn see_later(&mut self, cx: &mut Context<Self>) {
        let all = self.files.read(cx).sync().read(cx).later();
        let all: Vec<u64> = all.iter().map(|l| l.account).collect();
        // The files are read again: what was changed is in them.
        let done = self.waited.iter().filter(|a| !all.contains(a));
        self.was_saved.extend(done);
        self.waited = all;
        cx.notify();
    }

    /// The changes to ask about when the window closes: not those that wait,
    /// as they're kept.
    pub(super) fn to_ask<'a>(&self, cx: &'a App) -> Vec<(&'a Owner, usize)> {
        let mut changed = self.changed(cx);
        changed.retain(|(o, _)| !self.waits(o.id, cx));
        changed
    }

    /// An account's overview that's read for the first time, with what waits
    /// or couldn't be synced: Dopamisk or its window was closed since. Also
    /// which changes couldn't stay.
    pub(super) fn kept(&self, account: u64, file: Setup, cx: &App) -> (Draft, Vec<String>) {
        match self.later(account, cx) {
            Some(later) => draft_of(later, file),
            None => (Draft::of(file), Vec::new()),
        }
    }
    /// What's to wait, as it's shown now.
    fn to_wait(&self, account: u64) -> Option<Later> {
        let draft = self.draft(account)?;
        let copied = self.syncing().is_some_and(|s| s.account == account);
        let Some(import) = &draft.import else {
            let (base, now) = (draft.file.clone(), draft.now.clone());
            let mut later = Later::new(account, Source::Own, String::new(), base, now);
            later.copied = copied;
            return Some(later);
        };
        let source = match &import.from {
            Origin::Account(id) => Source::Account(*id),
            Origin::Backup(_) => Source::Backup,
        };
        let (base, now) = (import.whole.setup.clone(), draft.now.clone());
        let mut later = Later::new(account, source, import.when.clone(), base, now);
        later.whole = import.whole.keep();
        later.copied = copied;
        Some(later)
    }

    fn send(&self, msg: SyncMsg, cx: &mut Context<Self>) {
        let sync = self.files.read(cx).sync().clone();
        sync.update(cx, |s, cx| s.dispatch(msg, cx));
    }

    /// An account's overview changed: if it waits, it's this that does.
    pub(super) fn wait_for_this(&mut self, account: u64, cx: &mut Context<Self>) {
        if !self.waits(account, cx) {
            return;
        }
        let Some(later) = self.to_wait(account) else {
            return;
        };
        let same =
            |l: &Later| (&l.now, l.source, &l.whole) == (&later.now, later.source, &later.whole);
        if !self.later(account, cx).is_some_and(same) {
            self.send(SyncMsg::Later(Box::new(later)), cx);
        }
    }

    /// One that waits, or couldn't be saved, is saved now, or discarded.
    pub(super) fn forget_later(&mut self, account: u64, cx: &mut Context<Self>) {
        if self.later(account, cx).is_some() && !self.is_writing(cx) {
            self.waited.retain(|a| *a != account);
            self.send(SyncMsg::NotLater(account), cx);
        }
    }

    /// "Waiting for the last of 3 EVE clients to close".
    pub(super) fn waiting_says(&self, account: u64, cx: &App) -> Option<String> {
        if !self.waits(account, cx) {
            return None;
        }
        Some(match self.files.read(cx).clients {
            _ if self.is_writing(cx) => "Every EVE client is closed: saving".into(),
            0 => "Every EVE client is closed: saving in a moment".into(),
            1 => "Waiting for the EVE client to close".into(),
            n => format!("Waiting for the last of {n} EVE clients to close"),
        })
    }

    /// Why it wasn't saved, once the line under the page no longer says so.
    pub(super) fn why_not_later(&self, account: u64, cx: &App) -> Option<String> {
        if self.files.read(cx).result.is_some() {
            return None;
        }
        let why = self.later(account, cx)?.problem.as_ref()?;
        Some(format!("Not saved: {why}"))
    }

    /// While it waits, in the place of what made it wait.
    pub(super) fn cancel_button(&self, account: u64, cx: &Context<Self>) -> Option<Button> {
        let page = cx.entity();
        self.waits(account, cx).then(|| {
            Button::new("cancel-later", "Cancel")
                .disabled(self.is_writing(cx))
                .tip("Nothing is written, and your changes stay here.")
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.forget_later(account, cx))
                })
        })
    }

    /// Save it when the clients close, as it's shown now.
    pub(super) fn save_later(&mut self, account: u64, cx: &mut Context<Self>) {
        self.problem = None;
        if let Some(later) = self.to_wait(account) {
            self.send(SyncMsg::Later(Box::new(later)), cx);
        }
    }

    /// Over the buttons: what happens once the clients are closed.
    pub(super) fn later_line(
        &self,
        account: u64,
        draft: &Draft,
        cx: &Context<Self>,
    ) -> Option<gpui::Div> {
        let clients = self.files.read(cx).clients;
        let waits = self.waits(account, cx);
        let sync = self.syncing().filter(|s| s.account == account);
        if !waits && (clients == 0 || draft.changes() == 0) {
            return None;
        }
        let blocked = sync.filter(|_| !waits);
        if let Some(why) = blocked.and_then(|sync| self.unsaved_there(sync, cx)) {
            let why = Note::new(why, Tone::Normal).dense();
            return Some(div().pb(size::S4).child(why));
        }
        let its = self.name_of(account, cx);
        let base = draft
            .import
            .as_ref()
            .map_or(&draft.file, |i| &i.whole.setup);
        let changes = draft.now.changes(base);
        let gets = match changes {
            0 => ",".to_string(),
            1 => ", with your change on top,".into(),
            n => format!(", with your {n} changes on top,"),
        };
        let to = sync.map(|sync| synced::some_of(&self.names_of(&sync.to, cx)));
        let copied = to.as_ref().map(|to| format!(" and is copied to {to}"));
        let copied = copied.unwrap_or_default();
        let does = match draft.import.as_ref().map(|i| (&i.from, &i.when)) {
            None => {
                let does = match to {
                    None => "is saved".into(),
                    Some(to) if changes == 0 => format!("is copied to {to}"),
                    Some(to) => format!("is saved and copied to {to}"),
                };
                format!("the overview of {its}, as the game saves it then{gets} {does}")
            }
            Some((Origin::Account(of), _)) => {
                let of = self.name_of(*of, cx);
                format!(
                    "the overview of {of}, as the game saves it then{gets} replaces that of \
                     {its}{copied}"
                )
            }
            Some((Origin::Backup(_), when)) => format!(
                "the overview {its} had {}{} replaces the one it has then{copied}",
                on(when),
                if gets == "," { "" } else { &gets }
            ),
        };
        let when = match clients {
            0 => "Now that every EVE client is closed".to_string(),
            1 => "When the EVE client closes".into(),
            n => format!("When the last of {n} EVE clients closes"),
        };
        let mut says = format!("{when}, {does}.");
        let mut restore = None;
        if let Some(import) = &draft.import {
            if let Origin::Backup(kept) = &import.from {
                says = self.with_notes(says, kept, cx);
                restore = self.restore_button(account, draft, import, cx);
            }
        }
        let says = Note::new(says, Tone::Normal).dense();
        let line = div().flex().items_center().gap(size::S8).pb(size::S4);
        Some(
            line.child(div().flex_1().min_w_0().child(says))
                .children(restore),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::marshal::test_util::*;
    use crate::eve_settings::overview_setup::read;

    fn setup(tabs: &[&str]) -> Setup {
        let tab = |(n, name): (usize, &&str)| (i(n as i32), dict(vec![(s("name"), s(name))]));
        let tabs = setting(dict(tabs.iter().enumerate().map(tab).collect()));
        let overview = dict(vec![(s("tabsettings_new"), tabs)]);
        read(&dict(vec![(s("overview"), overview)])).unwrap()
    }

    fn renamed(account: u64) -> Later {
        let base = setup(&["Combat", "Mining"]);
        let mut now = base.clone();
        now.windows[0][1].name = "Ore".into();
        Later::new(account, Source::Own, String::new(), base, now)
    }

    #[test]
    fn what_couldnt_stay_is_told() {
        let later = renamed(1);
        let (draft, lost) = draft_of(&later, setup(&["Combat", "Mining", "New"]));
        assert_eq!((draft.changes(), lost.len()), (1, 0));
        let (draft, lost) = draft_of(&later, setup(&["Combat"]));
        assert_eq!(draft.changes(), 0);
        assert_eq!(lost, ["the tab \"Mining\" was removed in the game"]);
    }

    #[test]
    fn a_failed_one_without_changes_is_over() {
        let mut later = renamed(1);
        let (changed, _) = draft_of(&later, setup(&["Combat", "Mining"]));
        let same = Draft::of(setup(&["Combat", "Ore"]));
        assert!(!is_over(&later, &same, false));
        later.problem = Some("Why".into());
        assert!(is_over(&later, &same, false) && !is_over(&later, &changed, false));
        later.copied = true;
        assert!(!is_over(&later, &same, true) && is_over(&later, &same, false));
    }

    /// Those that wait aren't asked about when the window closes.
    #[test]
    fn what_was_asked_about_doesnt_come_back() {
        let (mut failed, mut hidden) = (renamed(1), renamed(3));
        failed.problem = Some("Why".into());
        hidden.problem = failed.problem.clone();
        let all = [failed, renamed(2), hidden];
        assert_eq!(asked_about(&all, |id| id != 3), [1]);
    }
}
