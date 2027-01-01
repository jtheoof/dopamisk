//! The Sync page: copy the main character's settings to those ticked beside
//! it, copy graphics between launcher profiles, back up and restore, and map
//! characters to accounts. The state and logic are `crate::sync_model`'s;
//! this file is the view.
//!
//! [`Sync`] (the state) holds the model and runs its jobs (scans, plans,
//! Apply, Undo, Restore) on gpui's background executor. It outlives the
//! window, so "sync after Stop EVE Clients" from the tray works with the
//! window closed. [`SyncPage`] holds the widgets that keep state of their
//! own and draws the page.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{uniform_list, AnyElement, ClickEvent, Focusable, ScrollHandle};

use super::*;
use crate::config::Config;
use crate::eve_match::running_client_pids;
use crate::eve_settings::backup::{self, MAX_KEEP};
use crate::eve_settings::choose::{Channel, Group, Own};
use crate::eve_settings::graphics::Line;
use crate::eve_settings::later::Later;
use crate::eve_settings::sync::Applied;
use crate::eve_settings::sync::{Base, Plan, Scan};
use crate::panel::kit::{
    self, picture, set_text, ButtonRow, Checkbox, Choices, Dropdown, FormRow, GroupHeader,
    HelpIcon, InputEvent, InputState, Section, SelectItem, StepAction, TextInput, Tip,
};
use crate::panel::pilots::{Drawn, Viewer};
use crate::pilots::pictures::Picture;
use crate::sync_model::{
    self as model, AutoSync, BackupChoice, DetectState, Effect, LaterStep, SyncMsg, Undoes,
};

/// How often running EVE clients are counted (Apply gate, Detect, sync
/// after stop), while the screen is seen or something waits on them.
const POLL: Duration = Duration::from_secs(1);

/// A job still running after this long is shown, and the buttons that
/// wait for it are greyed out.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// What waits to be saved is written to its file once it stays the same for
/// this long: a name that's typed changes with each letter.
const KEEP_AFTER: Duration = Duration::from_millis(400);

pub struct Sync {
    shared: Shared,
    tab: model::SyncTab,
    visible: bool,
    polling: bool,
    /// Counts what makes the other pages' files or accounts out of date.
    changes: u64,
    /// The [`model::SyncTab::later_changes`] whose writing is on its way.
    kept: u64,
    _keeping: Option<Task<()>>,
    _quits: Subscription,
}

impl Sync {
    pub fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let mut sync = Sync {
            tab: model::SyncTab::new(shared.config(cx)),
            shared: shared.clone(),
            visible: false,
            polling: false,
            changes: 0,
            kept: 0,
            _keeping: None,
            _quits: cx.on_app_quit(|this, _| {
                this.keep_now();
                async {}
            }),
        };
        // An overview may wait since Dopamisk ran last.
        sync.poll(cx);
        sync
    }

    /// The overviews that are saved once every client has closed, or that
    /// couldn't be.
    pub fn later(&self) -> &[Later] {
        &self.tab.later
    }

    /// Whether they're written now.
    pub fn writes_later(&self) -> bool {
        self.tab.later_step == LaterStep::Writing
    }

    /// Write what waits to its file now, as Dopamisk ends.
    pub fn keep_now(&self) {
        if self.writes_later() {
            return;
        }
        if let Err(e) = self.tab.keeping()() {
            eprintln!("Can't keep the overviews to save: {e}");
        }
    }

    /// Another page writes, or is done.
    pub fn hold(&mut self, held: bool) {
        self.tab.held = held;
    }

    /// Write what waits to its file, in a moment.
    fn keep_later(&mut self, cx: &mut Context<Self>) {
        if self.kept == self.tab.later_changes {
            return;
        }
        self.kept = self.tab.later_changes;
        if std::mem::take(&mut self.tab.keeps_now) {
            // Dopamisk may be stopped any moment. Not one to drop, either.
            let keep = self.tab.keeping();
            let kept = cx.background_spawn(async move { keep() });
            self._keeping = None;
            cx.spawn(async move |this, cx| {
                let kept = kept.await;
                let _ = this.update(cx, |s, cx| s.was_kept(kept, cx));
            })
            .detach();
            return;
        }
        self._keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEEP_AFTER).await;
            let Ok(keep) = this.update(cx, |s, _| s.tab.keeping()) else {
                return;
            };
            let kept = cx.background_spawn(async move { keep() }).await;
            let _ = this.update(cx, |s, cx| s.was_kept(kept, cx));
        }));
    }

    fn was_kept(&mut self, kept: Result<(), String>, cx: &mut Context<Self>) {
        if let Err(e) = kept {
            self.tab.not_kept(&e);
            cx.notify();
        }
    }

    /// Another page put files back: its Undo, or from a backup.
    pub fn put_back(&mut self, undone: &Applied, cx: &mut Context<Self>) {
        self.tab.put_back(undone);
        self.keep_later(cx);
        cx.notify();
    }

    /// Whether what became of them is to be shown.
    pub fn has_later_done(&self) -> bool {
        self.tab.later_done.is_some()
    }

    pub fn take_later_done(&mut self) -> Option<(Result<String, String>, Option<Applied>)> {
        self.tab.later_done.take()
    }

    /// The page was shown or hidden.
    pub fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        let was = self.visible;
        self.visible = visible;
        if !visible && was {
            self.shared.pilots.update(cx, |p, _| p.close(Viewer::Sync));
        }
        if visible && !was {
            // The files may have changed since: EVE saves while it runs,
            // and the other pages write too.
            self.dispatch(SyncMsg::Rescan, cx);
        }
        self.poll(cx);
    }

    /// What it's writing, while it is.
    pub fn busy(&self) -> Option<&'static str> {
        self.tab.writing()
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Another page wrote: an Undo from before would take that back too.
    pub fn changed_elsewhere(&mut self, cx: &mut Context<Self>) {
        self.tab.forget_undo();
        if self.visible {
            self.dispatch(SyncMsg::Rescan, cx);
        }
        cx.notify();
    }

    /// A character was moved to another account in a list of them. Nothing
    /// of EVE's was written, so Undo stays.
    pub fn accounts_changed_elsewhere(&mut self, cx: &mut Context<Self>) {
        if let Ok(accounts) = self.shared.accounts(cx) {
            self.tab.accounts_are(accounts);
        }
        if self.visible {
            self.dispatch(SyncMsg::Rescan, cx);
        }
        cx.notify();
    }

    pub fn dispatch(&mut self, msg: SyncMsg, cx: &mut Context<Self>) {
        // Someone may have saved the accounts since: edit those.
        if !matches!(msg, SyncMsg::Clients(_)) {
            if let Ok(accounts) = self.shared.accounts(cx) {
                self.tab.accounts = accounts;
            }
        }
        if msg.changes_accounts() || matches!(msg, SyncMsg::DirSubmit | SyncMsg::DirReset) {
            self.changes += 1;
        }
        let mut config = self.shared.config(cx).clone();
        let effect = model::update(&mut config, &mut self.tab, msg);
        self.apply(config, effect, cx);
    }

    /// Save what the model changed in the config, and start its job off
    /// the UI thread.
    fn apply(&mut self, config: Config, effect: Effect, cx: &mut Context<Self>) {
        if effect.saved {
            // Only what this screen owns, onto the config as it is then.
            let dir = config.eve_settings_dir.clone();
            let sync = config.sync.clone();
            self.shared.edit(cx, move |c| {
                c.eve_settings_dir = dir.clone();
                c.sync = sync.clone();
            });
        }
        if let Some(job) = effect.job {
            let number = self.tab.job;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(BUSY_AFTER).await;
                let _ = this.update(cx, |s, cx| {
                    if s.tab.show_busy(number) {
                        cx.notify();
                    }
                });
            })
            .detach();
            let writes = self.tab.writing().is_some();
            let task = cx.background_spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    s.changes += writes as u64;
                    let config = s.shared.config(cx).clone();
                    let effect = model::finish(&config, &mut s.tab, done);
                    s.apply(config, effect, cx);
                });
            })
            .detach();
        }
        self.keep_later(cx);
        self.poll(cx);
        cx.notify();
    }

    /// Count the clients every second while the screen is seen or Detect
    /// or sync after stop waits on them. Off the UI thread: counting
    /// scans every process.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling || !(self.visible || self.tab.watching()) {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let count = cx.background_spawn(async { running_client_pids().len() });
            let clients = count.await;
            let go_on = this.update(cx, |s, cx| {
                if !(s.visible || s.tab.watching()) {
                    s.polling = false;
                    return false;
                }
                // Nothing to do, or to redraw, while the count stays the
                // same, unless something waits for a moment to pass.
                if clients != s.tab.clients || s.tab.watching() {
                    s.dispatch(SyncMsg::Clients(clients), cx);
                }
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        })
        .detach();
    }
}

impl SelectItem for BackupChoice {
    type Value = PathBuf;

    fn title(&self) -> SharedString {
        self.label.clone().into()
    }

    fn value(&self) -> &PathBuf {
        &self.dir
    }
}

/// Names to pick from, as they are.
fn named(names: &[String]) -> Vec<kit::Choice<String>> {
    let choice = |name: &String| kit::Choice::new(name.clone(), name.clone());
    names.iter().map(choice).collect()
}

/// An account's row: its name, its profile, a character to add.
struct AccountRow {
    name: Entity<InputState>,
    profile: Choices<kit::Choice<String>>,
    add: Choices<kit::Choice<String>>,
    _subs: [Subscription; 3],
}

pub struct SyncPage {
    files: Entity<Files>,
    state: Entity<Sync>,
    scroll: ScrollHandle,
    shared: Shared,
    dir: Entity<InputState>,
    detect_name: Entity<InputState>,
    keep: Entity<InputState>,
    gfx_from: Choices<kit::Choice<String>>,
    gfx_to: Choices<kit::Choice<String>>,
    restore: Choices<BackupChoice>,
    accounts: HashMap<u64, AccountRow>,
    _subs: Vec<Subscription>,
}

impl Page for SyncPage {
    const TITLE: &'static str = "Sync";
    const ORDER: u8 = 10;
    const WHO: Option<Who> = None;
    // The settings folder is chosen here.
    const ALWAYS: bool = true;

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = files.read(cx).sync().clone();
        let dir = cx.new(|cx| InputState::new(window, cx));
        let detect_name = cx.new(|cx| InputState::new(window, cx));
        let keep = cx.new(|cx| InputState::new(window, cx));
        let mut subs = vec![
            cx.subscribe_in(&dir, window, |this, input, ev: &InputEvent, _, cx| {
                this.on_text(input, ev, SyncMsg::DirChanged, Some(SyncMsg::DirSubmit), cx)
            }),
            cx.subscribe_in(
                &detect_name,
                window,
                |this, input, ev: &InputEvent, _, cx| {
                    this.on_text(
                        input,
                        ev,
                        SyncMsg::DetectName,
                        Some(SyncMsg::DetectSave),
                        cx,
                    )
                },
            ),
            cx.subscribe_in(&keep, window, |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    if let Ok(n) = input.read(cx).value().trim().parse::<usize>() {
                        this.send(SyncMsg::BackupsKeep(n), cx);
                    }
                    // Show the kept (clamped) value, or the old one.
                    this.show_keep(window, cx);
                }
            }),
            // Bring the widgets in line with the model when it changes
            // (a rescan, an Undo, a Detect), and with the config.
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.sync_widgets(window, cx);
            }),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync_widgets(window, cx);
            }),
        ];
        // The portraits, and who there is.
        subs.push(cx.observe(&shared.pilots, |_, _, cx| cx.notify()));
        subs.push(cx.observe(files, |_, _, cx| cx.notify()));
        let (gfx_from, s1) = Choices::searched(window, cx, |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::GfxFrom(p), cx)
        });
        let (gfx_to, s2) = Choices::searched(window, cx, |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::GfxTo(p), cx)
        });
        let (restore, s3) = Choices::new(window, cx, |this: &mut Self, dir, _, cx| {
            let pick = this.restore.items().find(|c| c.dir == dir).cloned();
            if let Some(c) = pick {
                this.send(SyncMsg::RestorePick(c), cx)
            }
        });
        subs.extend([s1, s2, s3]);
        let mut view = SyncPage {
            files: files.clone(),
            state,
            scroll: ScrollHandle::new(),
            shared: shared.clone(),
            dir,
            detect_name,
            keep,
            gfx_from,
            gfx_to,
            restore,
            accounts: HashMap::new(),
            _subs: subs,
        };
        view.sync_widgets(window, cx);
        view
    }
}

impl SyncPage {
    fn send(&self, msg: SyncMsg, cx: &mut App) {
        self.state.update(cx, |s, cx| s.dispatch(msg, cx));
    }

    /// A click handler sending `msg`.
    fn on(&self, msg: SyncMsg) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |_, _, cx| state.update(cx, |s, cx| s.dispatch(msg.clone(), cx))
    }

    /// Mirror a text input's edits into a message.
    fn on_text(
        &mut self,
        input: &Entity<InputState>,
        ev: &InputEvent,
        change: impl Fn(String) -> SyncMsg,
        enter: Option<SyncMsg>,
        cx: &mut Context<Self>,
    ) {
        match ev {
            InputEvent::Change => {
                let v = input.read(cx).value().to_string();
                self.send(change(v), cx);
            }
            InputEvent::PressEnter { .. } => {
                if let Some(m) = enter {
                    self.send(m, cx);
                }
            }
            _ => {}
        }
    }

    fn keep_value(&self, cx: &App) -> usize {
        self.shared.config(cx).sync.backups.clamp(1, MAX_KEEP)
    }

    fn show_keep(&self, window: &mut Window, cx: &mut App) {
        let keep = self.keep_value(cx).to_string();
        set_text(&self.keep, &keep, window, cx);
    }

    /// Bring the widgets that hold state of their own in line with the
    /// model. Each write is skipped when the widget already shows it, so
    /// typing and open lists aren't disturbed.
    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let s = &state.read(cx).tab;
        let dir_input = s.dir_input.clone();
        let detect_name = s.detect_name.clone();
        let profiles = s.scan().map(|s| s.profiles.clone()).unwrap_or_default();
        let (gfx_from, gfx_to) = (s.gfx_from.clone(), s.gfx_to.clone());
        let backups: Vec<BackupChoice> = s.backups.iter().map(BackupChoice::of).collect();
        let restore_pick = s.restore_pick.clone();
        let accounts = s.accounts.list.clone();
        let account_profiles = model::profiles(s);
        let free = model::free_characters(self.shared.config(cx), s);

        set_text(&self.dir, &dir_input, window, cx);
        set_text(&self.detect_name, &detect_name, window, cx);
        // Not while it's being typed in: it's read on Enter or blur.
        if !self.keep.read(cx).focus_handle(cx).is_focused(window) {
            self.show_keep(window, cx);
        }
        self.gfx_from
            .set(named(&profiles), gfx_from.as_ref(), window, cx);
        self.gfx_to
            .set(named(&profiles), gfx_to.as_ref(), window, cx);
        self.restore.set(backups, restore_pick.as_ref(), window, cx);

        // One row of widgets per account.
        let ids: Vec<u64> = accounts.iter().map(|a| a.id).collect();
        self.accounts.retain(|id, _| ids.contains(id));
        for a in accounts {
            let id = a.id;
            if !self.accounts.contains_key(&id) {
                let row = self.account_row(id, window, cx);
                self.accounts.insert(id, row);
            }
            let row = self.accounts.get_mut(&id).unwrap();
            set_text(&row.name, &a.name, window, cx);
            let profile = a.profile_name().to_string();
            row.profile.set(
                named(&model::profile_options(&account_profiles, &a)),
                Some(&profile),
                window,
                cx,
            );
            row.add.set(named(&free), None, window, cx);
        }
    }

    fn account_row(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AccountRow {
        let name = cx.new(|cx| InputState::new(window, cx));
        let s1 = cx.subscribe_in(&name, window, move |this, input, ev: &InputEvent, _, cx| {
            this.on_text(input, ev, move |v| SyncMsg::AccountName(id, v), None, cx)
        });
        let (profile, s2) = Choices::searched(window, cx, move |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::AccountProfile(id, p), cx)
        });
        let (add, s3) = Choices::searched(window, cx, move |this: &mut Self, c, _, cx| {
            this.send(SyncMsg::AccountAddCharacter(id, c), cx)
        });
        AccountRow {
            name,
            profile,
            add,
            _subs: [s1, s2, s3],
        }
    }
}

/// A line, then the buttons that act on what it says: wrapped under it
/// when the window is narrow.
fn after(line: Note, buttons: Option<ButtonRow>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(size::S8)
        .min_h(size::FORM_ROW)
        .child(line)
        .children(buttons)
        .into_any_element()
}

/// Drawing: reads the state, builds kit widgets. Nothing here changes
/// state; clicks send messages to `Sync`.
impl SyncPage {
    /// A button sending `msg`, disabled without one.
    fn button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        msg: Option<SyncMsg>,
    ) -> Button {
        let b = Button::new(id, label).disabled(msg.is_none());
        match msg {
            Some(m) => b.on_click(self.on(m)),
            None => b,
        }
    }

    /// Preview, and Apply Settings or Apply Graphics, disabled while a client
    /// runs (with a way to close them), or while there is nothing to apply.
    fn apply_row(
        &self,
        s: &model::SyncTab,
        id: &'static str,
        label: &'static str,
        ready: bool,
        preview: SyncMsg,
        apply: SyncMsg,
    ) -> AnyElement {
        let can = ready && s.clients == 0 && !s.busy_shown;
        let mut r = ButtonRow::new()
            .button(self.button((id, 2usize), "Preview", Self::job(s, preview)))
            .button(self.button(id, label, can.then_some(apply)));
        if s.clients > 0 {
            r = r.button(self.button((id, 1usize), "Stop EVE Clients", Some(SyncMsg::StopClients)));
        }
        r.into_any_element()
    }

    fn result_row(
        &self,
        s: &model::SyncTab,
        id: &'static str,
        result: &Option<Result<String, String>>,
        undo: Option<(Undoes, SyncMsg)>,
    ) -> Option<AnyElement> {
        let can = s.clients == 0 && !s.busy_shown;
        let asked = s.asks.as_ref().zip(undo.as_ref());
        if let Some(((_, files), (_, msg))) = asked.filter(|((its, _), (of, _))| its == of) {
            let says = model::undo_asks(files, s.scan(), &s.accounts);
            let buttons = ButtonRow::new()
                .button(self.button(id, "Undo Anyway", can.then(|| msg.clone())))
                .button(self.button((id, 1usize), "Cancel", Some(SyncMsg::DontUndo)));
            return Some(after(Note::new(says, Tone::Negative), Some(buttons)));
        }
        let line = match result.as_ref()? {
            Ok(m) => Note::new(m.clone(), Tone::Positive),
            Err(e) => Note::new(e.clone(), Tone::Negative),
        };
        // Undo, after the line that says what it takes back. It writes
        // too: not while a client runs.
        let undo =
            undo.map(|(_, u)| ButtonRow::new().button(self.button(id, "Undo", can.then_some(u))));
        Some(after(line, undo))
    }

    fn job(s: &model::SyncTab, msg: SyncMsg) -> Option<SyncMsg> {
        (!s.busy_shown).then_some(msg)
    }

    fn copy_section(
        &self,
        s: &model::SyncTab,
        config: &Config,
        window: &Window,
        cx: &mut App,
    ) -> Section {
        let mut sec = Section::new("Copy Settings")
            .subtitle("Copy the main character's settings to the characters ticked on the left.")
            .help(
                "Character settings (windows, overview, UI layout) go to each character; \
                 account settings (keybinds, general settings, overview presets) go to each \
                 account. Each account's files live in its launcher settings profile.",
            );
        let auto = config
            .eve_settings_dir
            .is_some()
            .then_some(SyncMsg::DirReset)
            .and_then(|m| Self::job(s, m));
        sec = sec.child(
            FormRow::new("Settings Folder")
                .stacked()
                .child(
                    div()
                        .flex_1()
                        .min_w(size::FIELD_MIN)
                        .child(TextInput::new(&self.dir).placeholder("Found automatically")),
                )
                .child(
                    ButtonRow::new()
                        .button(self.button("dir-auto", "Find Automatically", auto))
                        .button(
                            self.button("rescan", "Reload", Self::job(s, SyncMsg::Rescan))
                                .icon(icons::RELOAD)
                                .tip("Look in the settings folder again"),
                        ),
                ),
        );
        sec = sec.child(match &s.scan {
            // One line: the folder; both paths in full on hover.
            Some(Ok(scan)) => div()
                .id("found")
                .truncate()
                .child(Note::new(
                    format!("Found {}", home_relative(&scan.layout.root)),
                    Tone::Secondary,
                ))
                .tip(format!(
                    "Settings: {}\nLogs: {}",
                    scan.layout.root.display(),
                    scan.layout.logs.display()
                ))
                .into_any_element(),
            Some(Err(e)) => Note::new(e.clone(), Tone::Negative).into_any_element(),
            None => Note::new("Not scanned yet.", Tone::Secondary).into_any_element(),
        });
        let Some(scan) = s.scan() else {
            return sec;
        };

        let targets = model::targets(config, scan);
        if targets.is_empty() {
            sec = sec.child(Note::new(
                "No other character in the cycle list (Settings > Characters).",
                Tone::Normal,
            ));
        }
        // In the picker's order.
        let ticked: Vec<&str> = targets
            .iter()
            .filter(|t| t.ticked)
            .map(|t| &*t.name)
            .collect();
        let owners = self.files.read(cx).owners(Who::Character);
        let to: Vec<String> = (owners.iter())
            .filter_map(|o| ticked.iter().find(|t| t.eq_ignore_ascii_case(&o.name)))
            .map(|t| t.to_string())
            .collect();

        sec = sec
            .children(self.channels(s, config, scan, &to, window, cx))
            .child(self.groups(config, s.own_open));
        sec = sec
            .child(self.option(
                "fix-tags",
                "Fix Overview Tags First",
                "First fix overview filter names saved with escaped tags (\"<color=…>\" \
                 shown as text) in the main's own files.",
                config.sync.fix_tags,
                SyncMsg::FixTagsToggled,
            ))
            .child(self.option(
                "after-stop",
                "Sync After Stop EVE Clients",
                "Once every client has closed after Stop EVE Clients (tray or dock menu, or the \
                 button here), copy with these choices, without a preview.",
                config.sync.after_stop,
                SyncMsg::AfterStopToggled,
            ));
        match s.auto {
            AutoSync::Idle => {}
            AutoSync::Waiting(_) => {
                sec = sec.child(Note::new(
                    "Waiting for every EVE client to close, then syncing…",
                    Tone::Normal,
                ))
            }
            AutoSync::Settling(_) | AutoSync::Syncing => {
                sec = sec.child(Note::new("Clients closed. Syncing…", Tone::Normal))
            }
        }
        let ready = matches!(&s.plan, Some(Ok(plan)) if !plan.is_empty());
        sec = sec.child(self.apply_row(
            s,
            "apply",
            "Apply Settings",
            ready,
            SyncMsg::Preview,
            SyncMsg::Apply,
        ));
        match &s.plan {
            None => {}
            Some(Err(e)) => sec = sec.child(Note::new(e.clone(), Tone::Negative)),
            Some(Ok(plan)) => sec = sec.child(plan_view(scan, plan, window, cx)),
        }
        sec.children(
            self.result_row(
                s,
                "undo",
                &s.result,
                s.applied
                    .is_some()
                    .then_some((Undoes::Settings, SyncMsg::Undo)),
            ),
        )
    }

    /// Beside the page: whose settings are copied, and to whom.
    fn who(&self, window: &mut Window, cx: &mut App) -> gpui::Div {
        let t = tokens(window, cx);
        let config = self.shared.config(cx).clone();
        let tab = &self.state.read(cx).tab;
        let main = model::main_of(&config);
        let is_main = |o: &files::Owner| main.is_some_and(|m| m.eq_ignore_ascii_case(&o.name));
        let owners = self.files.read(cx).owners(Who::Character).iter();
        let source = (owners.clone().find(|o| is_main(o)).map(|o| o.id))
            .zip(main.map(|main| model::main_details(tab, main).into()));
        // Why nobody in the list is the main.
        let missing = match main {
            None => {
                Some("No main character: tick Main on one in Settings > Characters.".to_string())
            }
            Some(main) => (source.is_none() && self.files.read(cx).loaded())
                .then(|| format!("No settings found for {main}, the main: log in with it once.")),
        };
        // Those there's a choice of, and whether they're ticked.
        let (found, unfound): (Vec<_>, Vec<_>) = (tab.scan().into_iter())
            .flat_map(|scan| model::targets(&config, scan))
            .partition(|t| t.enabled);
        let targets: Vec<(String, bool)> = found.into_iter().map(|t| (t.name, t.ticked)).collect();
        let unfound: Vec<String> = unfound.into_iter().map(|t| t.name).collect();
        let targets = std::rc::Rc::new(targets);
        let target = |o: &files::Owner| {
            let mut all = targets.iter();
            all.find(|(name, _)| name.eq_ignore_ascii_case(&o.name))
        };
        let ticked: Vec<u64> = (self.files.read(cx).owners(Who::Character).iter())
            .filter(|o| target(o).is_some_and(|(_, ticked)| *ticked))
            .map(|o| o.id)
            .collect();
        let (all, none) = (SyncMsg::AllTargets(true), SyncMsg::AllTargets(false));
        let (files, state, those) = (self.files.clone(), self.state.clone(), targets.clone());
        let list = picker::picker_of(
            "to",
            Who::Character,
            |o| is_main(o) || target(o).is_some(),
            source,
            &unfound,
            &self.files,
            &ticked,
            true,
            move |id, _, cx| {
                let owners = files.read(cx).owners(Who::Character);
                let name = owners.iter().find(|o| o.id == id).map(|o| o.name.clone());
                let one = those.iter().find(|(n, _)| {
                    name.as_ref()
                        .is_some_and(|name| n.eq_ignore_ascii_case(name))
                });
                if let Some((name, ticked)) = one {
                    let msg = SyncMsg::TargetToggled(name.clone(), !ticked);
                    state.update(cx, |s, cx| s.dispatch(msg, cx));
                }
            },
            &self.shared,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(size::PICKER)
            .h_full()
            .border_r(size::LINE)
            .border_color(color(t.divider))
            .child(
                div()
                    .flex_none()
                    .px(size::S16)
                    .pt(size::S8)
                    .children(missing.map(|m| Note::new(m, Tone::Negative)))
                    .child(
                        ButtonRow::new()
                            .button(self.button("all", "All", Some(all)))
                            .button(self.button("none", "None", Some(none))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(list))
    }

    /// Which of the main's channels each of `to` gets.
    fn channels(
        &self,
        s: &model::SyncTab,
        config: &Config,
        scan: &Scan,
        to: &[String],
        window: &Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let main = model::main_of(config)?;
        if to.is_empty() {
            return None;
        }
        let header =
            row()
                .child(GroupHeader::new("Chat Channels"))
                .child(div().pt(size::S8).child(HelpIcon::new(
                    "channels-help",
                    "Which of the main's channels each character gets. One that isn't ticked is \
                 closed on that character by the next sync. These are the channels the main \
                 had open when its client last closed. Local, Corp, Alliance and Fleet aren't \
                 here: EVE opens them by itself.",
                )));
        let col = div().flex().flex_col().child(header);
        if config.sync.leave_out.contains(&Group::ChatChannels) {
            let say = "Each character keeps its own: Chat Channels isn't ticked under What.";
            return Some(
                col.child(Note::new(say, Tone::Secondary))
                    .into_any_element(),
            );
        }
        let channels = match &s.channels {
            Ok(channels) => channels,
            Err(e) => {
                let note = Note::new(e.clone(), Tone::Negative);
                return Some(col.child(note).into_any_element());
            }
        };
        if channels.is_empty() {
            let say = format!("{main} has no channels of its own open.");
            return Some(
                col.child(Note::new(say, Tone::Secondary))
                    .into_any_element(),
            );
        }
        let room = room(window);
        let named = size::CHANNEL_MIN + size::CHANNEL_NAMED * to.len() as f32 <= room;
        let wide = match named {
            true => size::CHANNEL_NAMED,
            false => size::CHANNEL_FACE,
        };
        let least = size::CHANNEL_MIN + wide * to.len() as f32;
        let everyone: Vec<String> = model::target_names(config).cloned().collect();
        let heads = self.heads(scan, to, named, wide, window, cx);
        let t = tokens(window, cx);
        let rows = channels.iter().enumerate().map(|(i, channel)| {
            let rule = config.sync.channels.iter().find(|r| r.id == channel.id);
            let gets = |c: &str| !rule.is_some_and(|r| r.skips(c));
            let some = to.iter().any(|c| gets(c));
            let all = to.iter().all(|c| gets(c));
            let cells = to.iter().enumerate().map(|(j, c)| {
                let cell = Checkbox::new(SharedString::from(format!("channel-{i}-{j}")))
                    .accessibility_label(format!("{} for {c}", channel.name))
                    .checked(gets(c))
                    .on_change(self.on_channel(channel, vec![c.clone()]));
                div()
                    .flex_none()
                    .w(wide)
                    .flex()
                    .justify_center()
                    .pl(size::S4)
                    .child(cell)
            });
            div()
                .id(("channel-row", i))
                .flex()
                .items_center()
                .hover(|s| s.bg(color(t.hover)))
                .child(
                    div()
                        .id(("channel", i))
                        .flex_1()
                        .min_w(size::CHANNEL_MIN)
                        .max_w(size::CHANNEL_MAX)
                        .child(
                            Checkbox::new(("channel-all", i))
                                .label(channel.name.clone())
                                .truncate()
                                .checked(all)
                                .some(some)
                                .on_change(self.on_channel(channel, everyone.clone())),
                        )
                        .tip(channel.name.clone()),
                )
                .children(cells)
        });
        let grid = div().min_w(least).pl(size::S4).child(heads).children(rows);
        let grid = div()
            .id("channels")
            .ml(-size::S4)
            .overflow_x_scroll()
            .child(grid);
        Some(col.child(grid).into_any_element())
    }

    fn on_channel(
        &self,
        channel: &Channel,
        who: Vec<String>,
    ) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let (state, channel) = (self.state.clone(), channel.clone());
        move |on, _, cx| {
            let msg = SyncMsg::ChannelToggled(channel.clone(), who.clone(), on);
            state.update(cx, |s, cx| s.dispatch(msg, cx))
        }
    }

    /// The characters over the grid of channels, by portrait and, if there's
    /// room, by name.
    fn heads(
        &self,
        scan: &Scan,
        to: &[String],
        named: bool,
        wide: gpui::Pixels,
        window: &Window,
        cx: &mut App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let side = (f32::from(size::ASSET_PICTURE) * window.scale_factor()).round() as u32;
        let faces: Vec<_> = (to.iter().filter_map(|c| scan.id_of(c)))
            .map(|id| (Picture::Pilot(id), side))
            .collect();
        let pilots = self.shared.pilots.read(cx);
        let heads: Vec<_> = (to.iter().enumerate())
            .map(|(i, name)| {
                let face =
                    scan.id_of(name)
                        .and_then(|id| match pilots.drawn(Picture::Pilot(id), side) {
                            Drawn::There(face) => Some(face),
                            _ => None,
                        });
                let words = named.then(|| {
                    let (first, last) = name.split_once(' ').unwrap_or((name, ""));
                    let word = |w: &str| div().w_full().truncate().child(w.to_string());
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .px(size::S2)
                        .text_center()
                        .text_size(text::DETAIL)
                        .line_height(size::LIST_ROW)
                        .child(word(first))
                        .child(word(last))
                });
                column(size::S2)
                    .id(("channel-head", i))
                    .flex_none()
                    .w(wide)
                    .py(size::S4)
                    .items_center()
                    .child(picture(
                        face,
                        size::ASSET_PICTURE,
                        icons::portrait(),
                        color(t.text_secondary),
                    ))
                    .children(words)
                    .tip(name.clone())
            })
            .collect();
        if let Some(missing) = pilots.missing_pictures(Viewer::Sync, faces) {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::Sync, cx);
                    p.want(Viewer::Sync, missing, cx);
                })
            });
        }
        div()
            .flex()
            .child(
                div()
                    .flex_1()
                    .min_w(size::CHANNEL_MIN)
                    .max_w(size::CHANNEL_MAX),
            )
            .children(heads)
            .into_any_element()
    }

    /// What's copied: the groups of a character's settings, and those of an
    /// account's.
    fn groups(&self, config: &Config, own_open: bool) -> AnyElement {
        let left_out = &config.sync.leave_out;
        let list =
            |id: &'static str, label: &'static str, groups: &'static [Group]| {
                let copied = |g: &Group| !left_out.contains(g);
                let toggle = |groups: Vec<Group>| {
                    let state = self.state.clone();
                    move |on: bool, _: &mut Window, cx: &mut App| {
                        let msg = SyncMsg::GroupsToggled(groups.clone(), on);
                        state.update(cx, |s, cx| s.dispatch(msg, cx))
                    }
                };
                div()
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .child(
                        Checkbox::new(id)
                            .label(label)
                            .checked(groups.iter().all(copied))
                            .some(groups.iter().any(copied))
                            .on_change(toggle(groups.to_vec())),
                    )
                    .child(div().pl(size::S24).children(groups.iter().enumerate().map(
                        |(i, group)| {
                            Checkbox::new((id, i))
                                .label(group.label())
                                .checked(copied(group))
                                .on_change(toggle(vec![*group]))
                        },
                    )))
            };
        let help = "Character settings go to each character, account settings to each account, \
                    for all of its characters. Of what isn't ticked, each keeps its own. Custom \
                    colour themes are added to those an account has.";
        let header = row()
            .child(GroupHeader::new("What"))
            .child(div().pt(size::S8).child(HelpIcon::new("what-help", help)));
        let lists = div()
            .flex()
            .gap(size::S16)
            .items_start()
            .child(list("character", "Character Settings", Group::CHARACTER))
            .child(list("account", "Account Settings", Group::ACCOUNT));
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(lists)
            .child(self.own(config, own_open))
            .pb(size::S8)
            .into_any_element()
    }

    /// What each character has of its own, which is only copied if it's
    /// ticked: under a caret, as it's seldom wanted.
    fn own(&self, config: &Config, open: bool) -> AnyElement {
        let copied = |o: &Own| config.sync.own.contains(o);
        let toggle = |parts: Vec<Own>| {
            let state = self.state.clone();
            move |on: bool, _: &mut Window, cx: &mut App| {
                let msg = SyncMsg::OwnToggled(parts.clone(), on);
                state.update(cx, |s, cx| s.dispatch(msg, cx))
            }
        };
        let (caret, says) = match open {
            true => (icons::caret_down(), "Hide What's in It"),
            false => (icons::caret_right(), "Show What's in It"),
        };
        let state = self.state.clone();
        let caret = Button::icon_only("own-open", caret, says)
            .bare()
            .small()
            .on_click(move |_, _, cx| {
                state.update(cx, |s, cx| {
                    s.tab.own_open = !s.tab.own_open;
                    cx.notify();
                })
            });
        let help = "What belongs to a character and its ships rather than to its layout. Each \
                    keeps its own, unless it's ticked: then it gets the main's.";
        let line = row()
            .child(
                Checkbox::new("own")
                    .label("Each Character's Own")
                    .checked(Own::ALL.iter().all(copied))
                    .some(Own::ALL.iter().any(copied))
                    .on_change(toggle(Own::ALL.to_vec())),
            )
            .child(HelpIcon::new("own-help", help));
        // In the margin, so the ticks are in line with those above.
        let line = line.relative().child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(-size::S24)
                .flex()
                .items_center()
                .child(caret),
        );
        let half = Own::ALL.len().div_ceil(2);
        let parts = open.then(|| {
            let columns = Own::ALL.chunks(half).enumerate().map(|(c, parts)| {
                let parts = parts.iter().enumerate().map(|(i, part)| {
                    Checkbox::new(("own-part", c * half + i))
                        .label(part.label())
                        .checked(copied(part))
                        .on_change(toggle(vec![*part]))
                });
                div()
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .pl(size::S24)
                    .children(parts)
            });
            div().flex().gap(size::S16).items_start().children(columns)
        });
        div()
            .flex()
            .flex_col()
            .pt(size::S8)
            .child(line)
            .children(parts)
            .into_any_element()
    }

    /// A checkbox for one of the copy options, with its `?`.
    fn option(
        &self,
        id: &'static str,
        label: &'static str,
        help: &'static str,
        on: bool,
        msg: fn(bool) -> SyncMsg,
    ) -> AnyElement {
        let state = self.state.clone();
        row()
            .child(
                Checkbox::new(id)
                    .label(label)
                    .checked(on)
                    .on_change(move |v, _, cx| state.update(cx, |s, cx| s.dispatch(msg(v), cx))),
            )
            .child(HelpIcon::new((id, 1usize), help))
            .into_any_element()
    }

    fn graphics_section(&self, s: &model::SyncTab, window: &Window, cx: &App) -> Section {
        let t = tokens(window, cx);
        let mut sec = Section::new("Graphics Profiles")
            .subtitle("Copy the graphics settings from one launcher profile to another.")
            .help(
                "Quality, resolution, window mode and UI scale (the device section of \
                 core_public__.yaml), e.g. full graphics for the main and a low-graphics \
                 profile for alts.",
            );
        let Some(scan) = s.scan() else {
            return sec;
        };
        if scan.profiles.len() < 2 {
            return sec.child(Note::new(
                "Only the Default profile exists. Create another in the launcher to use this.",
                Tone::Normal,
            ));
        }
        sec = sec
            .child(FormRow::new("From").child(Dropdown::new(&self.gfx_from)))
            .child(FormRow::new("To").child(Dropdown::new(&self.gfx_to)));
        let ready = matches!(&s.gfx_plan, Some(Ok(plan)) if !plan.is_empty());
        sec = sec.child(self.apply_row(
            s,
            "gfx-apply",
            "Apply Graphics",
            ready,
            SyncMsg::GfxPreview,
            SyncMsg::GfxApply,
        ));
        match &s.gfx_plan {
            None => {}
            Some(Err(e)) => sec = sec.child(Note::new(e.clone(), Tone::Negative)),
            Some(Ok(plan)) => {
                if plan.is_empty() {
                    sec = sec.child(Note::new(
                        "Already the same, nothing to copy.",
                        Tone::Normal,
                    ));
                } else {
                    if plan.new_file {
                        sec = sec.child(Note::new(
                            format!(
                                "{} has no settings file yet: it gets a copy of {}'s.",
                                plan.to, plan.from
                            ),
                            Tone::Normal,
                        ));
                    }
                    // A long diff: only the lines in view are laid out.
                    let rows = plan.diff.len();
                    let state = self.state.clone();
                    sec = sec.child(
                        div().py(size::S4).child(
                            uniform_list("gfx-diff", rows, move |range, window, cx| {
                                diff_rows(&state, range, window, cx)
                            })
                            .h(size::LIST_ROW * rows.min(size::LIST_ROWS) as f32 + size::LINE * 2.)
                            .border_1()
                            .border_color(color(t.border_field))
                            .bg(color(t.surface_sunken)),
                        ),
                    );
                }
            }
        }
        sec.children(
            self.result_row(
                s,
                "gfx-undo",
                &s.gfx_result,
                s.gfx_applied
                    .is_some()
                    .then_some((Undoes::Graphics, SyncMsg::GfxUndo)),
            ),
        )
    }

    fn backups_section(&self, s: &model::SyncTab) -> Section {
        let keep_view = self.keep_stepper();
        let mut sec = Section::new("Backups")
            .subtitle("Made before every write here.")
            .help(format!(
                "Before every Apply Settings, Apply Graphics, Restore or Undo here, and \
                 every sync after Stop EVE Clients, the settings of every character and \
                 account in every profile (the main's too) are backed up, graphics \
                 included, in {}. Restore puts \
                 every file back as it was then; Undo after it goes back to before the \
                 restore. Older backups are removed when a new one is made.",
                home_relative(&backup::root())
            ))
            .child(
                FormRow::new("Backups to Keep").child(div().w(size::NUMBER_FIELD).child(keep_view)),
            );
        if s.backups.is_empty() {
            sec = sec.child(
                FormRow::new("Backup").disabled(true).child(
                    Dropdown::new(&self.restore)
                        .placeholder("No backup yet")
                        .disabled(true),
                ),
            );
        } else {
            let can = s.restore_pick.is_some() && s.clients == 0 && !s.busy_shown;
            sec = sec.child(
                FormRow::new("Backup")
                    .child(Dropdown::new(&self.restore).placeholder("Pick a backup")),
            );
            let mut r = ButtonRow::new().button(self.button(
                "restore",
                "Restore",
                can.then_some(SyncMsg::RestoreApply),
            ));
            if s.clients > 0 {
                r = r.button(self.button(
                    "restore-stop",
                    "Stop EVE Clients",
                    Some(SyncMsg::StopClients),
                ));
            }
            sec = sec.child(r);
        }
        sec.children(
            self.result_row(
                s,
                "restore-undo",
                &s.restore_result,
                s.restore_applied
                    .is_some()
                    .then_some((Undoes::Restore, SyncMsg::RestoreUndo)),
            ),
        )
    }

    /// The Keep number input, its spinner stepping through `Sync`.
    fn keep_stepper(&self) -> TextInput {
        let state = self.state.clone();
        let keep = self.keep.clone();
        TextInput::new(&self.keep).number(move |action, window, cx| {
            let current = state
                .read(cx)
                .shared
                .config(cx)
                .sync
                .backups
                .clamp(1, MAX_KEEP);
            let n = match action {
                StepAction::Increment => current + 1,
                StepAction::Decrement => current.saturating_sub(1),
            };
            state.update(cx, |s, cx| s.dispatch(SyncMsg::BackupsKeep(n), cx));
            let shown = state
                .read(cx)
                .shared
                .config(cx)
                .sync
                .backups
                .clamp(1, MAX_KEEP)
                .to_string();
            set_text(&keep, &shown, window, cx);
        })
    }

    fn accounts_section(&self, s: &model::SyncTab, config: &Config) -> Section {
        let mut sec = Section::new("Accounts")
            .subtitle("Which account each character is on, and its launcher settings profile.")
            .help(
                "EVE's files can't tell which account a character is on. Detect Account \
                 finds out from one client session, or add characters by hand.",
            );
        let detect = (!s.detecting())
            .then_some(SyncMsg::DetectStart)
            .and_then(|m| Self::job(s, m));
        // First, to be in view also when it's started from another page.
        sec = sec.child(self.detect_view(s, detect));
        let has_free = !model::free_characters(config, s).is_empty();
        for a in &s.accounts.list {
            let id = a.id;
            let Some(account) = self.accounts.get(&id) else {
                continue;
            };
            sec = sec.child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(GroupHeader::new(format!("Account {id}")))
                    .child(
                        Button::icon_only(
                            ("account-remove", id as usize),
                            icons::REMOVE,
                            format!("Remove Account {id}"),
                        )
                        .on_click(self.on(SyncMsg::AccountRemove(id))),
                    ),
            );
            sec = sec.child(FormRow::new("Name").child(
                TextInput::new(&account.name).placeholder("Your launcher login, for example"),
            ));
            sec = sec.child(FormRow::new("Profile").child(Dropdown::new(&account.profile)));
            let mut chars = FormRow::new("Characters");
            if a.characters.is_empty() {
                chars = chars.child(Note::new("No characters.", Tone::Secondary));
            }
            for c in &a.characters {
                chars = chars.child(
                    Button::new(SharedString::from(format!("unassign-{c}")), c.clone())
                        .icon(icons::REMOVE)
                        .accessibility_label(format!("Remove {c}"))
                        .on_click(self.on(SyncMsg::CharacterUnassign(c.clone()))),
                );
            }
            sec = sec.child(chars);
            if has_free {
                sec = sec.child(
                    FormRow::new("Character")
                        .child(Dropdown::new(&account.add).placeholder("Pick a character")),
                );
            }
        }

        // Account files no account is listed for.
        for (id, file) in model::unlisted_accounts(s) {
            sec = sec.child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .min_h(size::FORM_ROW)
                    .child(div().flex_1().min_w_0().child(Note::new(
                        format!("Account {id} ({file}) isn't listed."),
                        Tone::Secondary,
                    )))
                    .child(
                        self.button(
                            ("add-account", id as usize),
                            "Add Account",
                            Some(SyncMsg::AddAccount(id)),
                        )
                        .accessibility_label(format!("Add Account {id}")),
                    ),
            );
        }

        if let Some(e) = &s.accounts_error {
            sec = sec.child(Note::new(e.clone(), Tone::Negative));
        }
        sec
    }

    /// The Detect Account button, and in its place what Detect does.
    fn detect_view(&self, s: &model::SyncTab, detect: Option<SyncMsg>) -> AnyElement {
        let start = || self.button("detect", "Detect Account", detect);
        let cancel = || self.button("detect-cancel", "Cancel", Some(SyncMsg::DetectCancel));
        let waiting = |text: &'static str| {
            ButtonRow::new()
                .button(cancel())
                .trailing(Note::new(text, Tone::Normal))
                .into_any_element()
        };
        match &s.detect {
            DetectState::Idle => ButtonRow::new().button(start()).into_any_element(),
            DetectState::Waiting(_) => waiting(
                "Start one client, log in the characters of one account, then quit the \
                 game. Waiting for a client to start…",
            ),
            DetectState::Running(_) => waiting(
                "Client running. Quit the game when done; waiting for every client to \
                 close…",
            ),
            DetectState::Settling(..) | DetectState::Reading => {
                Note::new("Client closed. Reading what it saved…", Tone::Normal).into_any_element()
            }
            // Dismiss, after the message it puts away.
            DetectState::Failed(e) => after(
                Note::new(e.clone(), Tone::Negative),
                Some(ButtonRow::new().button(start()).button(self.button(
                    "detect-ok",
                    "Dismiss",
                    Some(SyncMsg::DetectCancel),
                ))),
            ),
            DetectState::Found(d) => {
                let show = |p: &std::path::Path| s.layout().map(|l| l.show(p)).unwrap_or_default();
                let save = match s.accounts.get(d.account) {
                    Some(_) => "Save",
                    None => "Add Account",
                };
                let mut col = div().flex().flex_col().child(Note::new(
                    format!(
                        "Account {} ({}), profile {}",
                        d.account,
                        show(&d.user_file),
                        d.profile
                    ),
                    Tone::Normal,
                ));
                if d.characters.is_empty() {
                    col = col.child(Note::new(
                        "No character file was saved (no character logged in?).",
                        Tone::Secondary,
                    ));
                }
                for (id, name) in &d.characters {
                    col = col.child(match name {
                        Some(n) => Note::new(n.clone(), Tone::Normal).indented(),
                        None => Note::new(
                            format!("Unknown character {id} (no game log names it): left out"),
                            Tone::Secondary,
                        )
                        .indented(),
                    });
                }
                col = col
                    .child(
                        FormRow::new("Name").child(
                            div().flex_1().min_w(size::FIELD_MIN).child(
                                TextInput::new(&self.detect_name)
                                    .placeholder("Your launcher login, for example"),
                            ),
                        ),
                    )
                    .child(
                        ButtonRow::new().button(cancel()).button(
                            self.button("detect-save", save, Some(SyncMsg::DetectSave))
                                .primary(),
                        ),
                    );
                if let Some(e) = &s.detect_error {
                    col = col.child(Note::new(e.clone(), Tone::Negative));
                }
                col.into_any_element()
            }
        }
    }
}

impl Render for SyncPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let who = self.who(window, cx);
        let state = self.state.clone();
        let config = self.shared.config(cx).clone();
        let config = &config;
        let copied = state.update(cx, |state, cx| {
            self.copy_section(&state.tab, config, window, cx)
        });
        let s = &state.read(cx).tab;
        let t = tokens(window, cx);
        // Over the top of the page, so nothing moves when it shows.
        let busy = s.busy.filter(|_| s.busy_shown).map(|label| {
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
                .child(Note::new(label, Tone::Secondary))
        });
        let sections = div()
            .id("sections")
            .flex()
            .flex_col()
            .gap(size::SECTION_GAP)
            .size_full()
            .p(size::S16)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(div().flex_none().child(copied))
            .child(
                div()
                    .flex_none()
                    .child(self.graphics_section(s, window, cx)),
            )
            .child(div().flex_none().child(self.backups_section(s)))
            .child(div().flex_none().child(self.accounts_section(s, config)));
        let body = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(sections)
            .vertical_scrollbar(&self.scroll)
            .children(busy);
        div().flex().size_full().child(who).child(body)
    }
}

/// How wide what's in a section is, beside the characters.
fn room(window: &Window) -> Pixels {
    let around = gpui_component::window_paddings(window);
    let window = window.viewport_size().width - around.left - around.right;
    window - size::PICKER - size::LINE * 3. - size::S16 * 2. - size::S8 * 2.
}

/// `path` with the home folder as `~`.
fn home_relative(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn plan_view(scan: &Scan, plan: &Plan, window: &Window, cx: &App) -> AnyElement {
    let t = tokens(window, cx);
    let layout = &scan.layout;
    let mut lines: Vec<Note> = Vec::new();
    for fix in &plan.fixes {
        lines.push(Note::new(
            format!("Fix {} ({}):", layout.show(&fix.file), plan.source),
            Tone::Normal,
        ));
        for c in &fix.changes {
            lines.push(Note::new(c.clone(), Tone::Secondary).indented());
        }
    }
    if plan.nothing_to_fix {
        lines.push(Note::new(
            format!("Nothing to fix in {}'s settings.", plan.source),
            Tone::Secondary,
        ));
    }
    if !plan.copies.is_empty() {
        let fixed = if plan.fixes.is_empty() {
            ""
        } else {
            " (fixed)"
        };
        lines.push(Note::new(
            format!("From {}{fixed}:", plan.source),
            Tone::Normal,
        ));
        for c in &plan.copies {
            let extra = match c.base {
                Base::Target => "",
                Base::Default => ", new file, keeps its own from Default",
                Base::None => ", new file",
            };
            lines.push(
                Note::new(
                    format!(
                        "{} → {} ({}{extra})",
                        layout.show(&c.source),
                        layout.show(&c.target),
                        c.label
                    ),
                    Tone::Normal,
                )
                .indented(),
            );
        }
        for c in plan.copies.iter().filter(|c| !c.without.is_empty()) {
            let without = c.without.join(", ");
            lines.push(Note::new(
                format!("{} doesn't get {without}.", c.label),
                Tone::Normal,
            ));
        }
        for (of, groups) in [("character", Group::CHARACTER), ("account", Group::ACCOUNT)] {
            let out = plan.left_out.iter().filter(|g| groups.contains(g));
            let out: Vec<_> = out.map(|g| g.label()).collect();
            if !out.is_empty() {
                let say = format!("Each {of} keeps its own: {}.", out.join(", "));
                lines.push(Note::new(say, Tone::Secondary));
            }
        }
        let kept: Vec<_> = (Own::ALL.iter())
            .filter(|o| !plan.own.contains(o))
            .map(|o| o.label())
            .collect();
        let say = match kept.len() {
            0 => None,
            n if n == Own::ALL.len() => Some("What's each character's own stays as it is.".into()),
            _ => Some(format!(
                "Each character keeps its own: {}.",
                kept.join(", ")
            )),
        };
        lines.extend(say.map(|say: String| Note::new(say, Tone::Secondary)));
    }
    for skip in &plan.skips {
        lines.push(Note::new(format!("Skip {skip}"), Tone::Secondary));
    }
    if plan.is_empty() {
        lines.push(Note::new(model::NOTHING_TO_COPY, Tone::Normal));
    }
    // The preview box: sunken, the field border. Many targets make a
    // long plan: it scrolls on its own.
    div()
        .py(size::S4)
        .child(
            div()
                .id("plan")
                .max_h(size::PREVIEW_MAX)
                .border_1()
                .border_color(color(t.border_field))
                .bg(color(t.surface_sunken))
                .px(size::S8)
                .py(size::S4)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .children(lines.into_iter().map(Note::dense)),
                )
                .overflow_y_scrollbar(),
        )
        .into_any_element()
}

fn diff_rows(
    state: &Entity<Sync>,
    range: Range<usize>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let t = tokens(window, cx);
    let Some(Ok(plan)) = &state.read(cx).tab.gfx_plan else {
        return Vec::new();
    };
    let end = range.end.min(plan.diff.len());
    plan.diff[range.start.min(end)..end]
        .iter()
        .map(|line| {
            let (sign, text, c) = match line {
                Line::Same(l) => ("", l, t.text_secondary),
                Line::Removed(l) => ("−", l, t.negative),
                Line::Added(l) => ("+", l, t.positive),
            };
            div()
                .flex()
                .h(size::LIST_ROW)
                .px(size::S4)
                .text_size(text::DETAIL)
                .text_color(color(c))
                .whitespace_nowrap()
                .overflow_hidden()
                // The sign in a column of its own, the line after it.
                .child(div().flex_none().w(size::S12).child(sign))
                .child(text.clone())
                .into_any_element()
        })
        .collect()
}
