//! The Sync screen: copy the main character's settings to the others,
//! copy graphics between launcher profiles, back up and restore, and map
//! characters to accounts. The state and logic are `crate::sync_model`'s;
//! this file is the view.
//!
//! [`Sync`] (the state) holds the model and runs its jobs (scans, plans,
//! Apply, Undo, Restore) on gpui's background executor. It outlives the
//! window, so "sync after Stop EVE Clients" from the tray works with the
//! window closed. [`SyncView`] holds the widgets that keep state of their
//! own and draws the screen.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    div, prelude::*, uniform_list, AnyElement, App, ClickEvent, Context, Entity, Focusable,
    IntoElement, Render, SharedString, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::Config;
use crate::eve_match::running_client_pids;
use crate::eve_settings::backup::{self, MAX_KEEP};
use crate::eve_settings::graphics::Line;
use crate::eve_settings::sync::{Base, Plan, Scan, What};
use crate::panel::kit::{
    icons, row, set_text, Button, ButtonRow, Checkbox, Choices, Dropdown, FormRow, GroupHeader,
    HelpIcon, InputEvent, InputState, Note, Radios, Section, SelectItem, Spinner, StepAction,
    TextInput, Tip, Tone,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::UiRequest;
use crate::sync_model::{self as model, AutoSync, BackupChoice, DetectState, Effect, SyncMsg};

/// How often running EVE clients are counted (Apply gate, Detect, sync
/// after stop), while the screen is seen or something waits on them.
const POLL: Duration = Duration::from_secs(1);

/// A job still running after this long is shown, and the buttons that
/// wait for it are greyed out.
const BUSY_AFTER: Duration = Duration::from_millis(150);
const WHATS: [What; 3] = [What::Both, What::CharOnly, What::UserOnly];

pub struct Sync {
    shared: Shared,
    tab: model::SyncTab,
    visible: bool,
    polling: bool,
}

impl Screen for Sync {
    const TITLE: &'static str = "Sync";
    const ICON: IconName = icons::SYNC;
    type View = SyncView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        Sync {
            tab: model::SyncTab::new(shared.config(cx)),
            shared: shared.clone(),
            visible: false,
            polling: false,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<SyncView>,
    ) -> SyncView {
        SyncView::new(state, shared, window, cx)
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        let was = self.visible;
        self.visible = visible;
        if visible && !was {
            // The files may have changed since: EVE saves on exit.
            self.dispatch(SyncMsg::Rescan, cx);
        }
        self.poll(cx);
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::ClientsStopping = request {
            self.dispatch(SyncMsg::ClientsStopping, cx);
        }
    }

    fn busy(&self) -> Option<&'static str> {
        self.tab.writing()
    }
}

impl Sync {
    pub fn dispatch(&mut self, msg: SyncMsg, cx: &mut Context<Self>) {
        // Someone may have saved the accounts since: edit those.
        if !matches!(msg, SyncMsg::Clients(_)) {
            if let Ok(accounts) = self.shared.accounts(cx) {
                self.tab.accounts = accounts;
            }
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
            let task = cx.background_spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    let config = s.shared.config(cx).clone();
                    let effect = model::finish(&config, &mut s.tab, done);
                    s.apply(config, effect, cx);
                });
            })
            .detach();
        }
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

/// An account's row: its name, its profile, a character to add.
struct AccountRow {
    name: Entity<InputState>,
    profile: Choices<String>,
    add: Choices<String>,
    _subs: [Subscription; 3],
}

pub struct SyncView {
    state: Entity<Sync>,
    shared: Shared,
    dir: Entity<InputState>,
    detect_name: Entity<InputState>,
    keep: Entity<InputState>,
    gfx_from: Choices<String>,
    gfx_to: Choices<String>,
    restore: Choices<BackupChoice>,
    accounts: HashMap<u64, AccountRow>,
    _subs: Vec<Subscription>,
}

impl SyncView {
    fn new(
        state: Entity<Sync>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
        let (gfx_from, s1) = Choices::new(window, cx, |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::GfxFrom(p), cx)
        });
        let (gfx_to, s2) = Choices::new(window, cx, |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::GfxTo(p), cx)
        });
        let (restore, s3) = Choices::new(window, cx, |this: &mut Self, dir, _, cx| {
            let pick = this.restore.items().find(|c| c.dir == dir).cloned();
            if let Some(c) = pick {
                this.send(SyncMsg::RestorePick(c), cx)
            }
        });
        subs.extend([s1, s2, s3]);
        let mut view = SyncView {
            state,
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
            .set(profiles.clone(), gfx_from.as_ref(), window, cx);
        self.gfx_to.set(profiles, gfx_to.as_ref(), window, cx);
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
                model::profile_options(&account_profiles, &a),
                Some(&profile),
                window,
                cx,
            );
            row.add.set(free.clone(), None, window, cx);
        }
    }

    fn account_row(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AccountRow {
        let name = cx.new(|cx| InputState::new(window, cx));
        let s1 = cx.subscribe_in(&name, window, move |this, input, ev: &InputEvent, _, cx| {
            this.on_text(input, ev, move |v| SyncMsg::AccountName(id, v), None, cx)
        });
        let (profile, s2) = Choices::new(window, cx, move |this: &mut Self, p, _, cx| {
            this.send(SyncMsg::AccountProfile(id, p), cx)
        });
        let (add, s3) = Choices::new(window, cx, move |this: &mut Self, c, _, cx| {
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
impl SyncView {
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

    /// Apply Settings or Apply Graphics, disabled while a client runs
    /// (with a way to close them), or while there is nothing to apply.
    fn apply_row(
        &self,
        s: &model::SyncTab,
        id: &'static str,
        label: &'static str,
        ready: bool,
        apply: SyncMsg,
    ) -> AnyElement {
        let can = ready && s.clients == 0 && !s.busy_shown;
        let mut r = ButtonRow::new().button(self.button(id, label, can.then_some(apply)));
        if s.clients > 0 {
            r = r
                .button(self.button((id, 1usize), "Stop EVE Clients", Some(SyncMsg::StopClients)))
                .trailing(Note::new(
                    format!("Close every EVE client to apply ({} running).", s.clients),
                    Tone::Negative,
                ));
        }
        r.into_any_element()
    }

    fn result_row(
        &self,
        s: &model::SyncTab,
        id: &'static str,
        result: &Option<Result<String, String>>,
        undo: Option<SyncMsg>,
    ) -> Option<AnyElement> {
        let line = match result.as_ref()? {
            Ok(m) => Note::new(m.clone(), Tone::Positive),
            Err(e) => Note::new(e.clone(), Tone::Negative),
        };
        // Undo, after the line that says what it takes back. It writes
        // too: not while a client runs.
        let can = s.clients == 0 && !s.busy_shown;
        let undo = undo.map(|u| ButtonRow::new().button(self.button(id, "Undo", can.then_some(u))));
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
        cx: &App,
    ) -> Section {
        let t = tokens(window, cx);
        let mut sec = Section::new("Copy Settings")
            .subtitle("Copy the main character's settings to the other characters.")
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

        let from = match model::main_of(config) {
            None => Note::new(
                "No main character: tick Main on one in the Characters screen.",
                Tone::Negative,
            )
            .into_any_element(),
            Some(m) => row()
                .child(div().text_color(color(t.text_strong)).child(m.to_string()))
                .child(Note::new(model::main_details(s, scan, m), Tone::Secondary))
                .into_any_element(),
        };
        sec = sec.child(FormRow::new("From").child(from));
        sec = sec.child(
            FormRow::new("To").child(
                ButtonRow::new()
                    .button(self.button("all", "All", Some(SyncMsg::AllTargets(true))))
                    .button(self.button("none", "None", Some(SyncMsg::AllTargets(false)))),
            ),
        );
        let groups = model::target_groups(config, s, scan);
        if groups.is_empty() {
            sec = sec.child(Note::new(
                "No other character in the cycle list (Characters screen).",
                Tone::Normal,
            ));
        }
        let mut i = 0usize;
        for group in groups {
            sec = sec.child(GroupHeader::new(group.header));
            for target in group.targets {
                let name = target.name.clone();
                let state = self.state.clone();
                sec = sec.child(
                    row()
                        .pl(size::NESTED_INDENT)
                        .child(
                            Checkbox::new(("target", i))
                                .label(target.name)
                                .checked(target.ticked)
                                .disabled(!target.enabled)
                                .on_change(move |on, _, cx| {
                                    let msg = SyncMsg::TargetToggled(name.clone(), on);
                                    state.update(cx, |s, cx| s.dispatch(msg, cx));
                                }),
                        )
                        .child(Note::new(target.status, Tone::Secondary).dense()),
                );
                i += 1;
            }
        }

        let what = WHATS.iter().position(|w| *w == config.sync.what);
        let state = self.state.clone();
        sec = sec.child(
            FormRow::new("What").stacked().child(
                Radios::new("what", ["Both", "Character Only", "Account Only"])
                    .selected(what)
                    .on_select(move |ix, _, cx| {
                        state.update(cx, |s, cx| s.dispatch(SyncMsg::WhatChanged(WHATS[ix]), cx))
                    }),
            ),
        );
        sec = sec
            .child(self.option(
                "full",
                "Copy Everything",
                "Even what belongs to each character, which normally each keeps: its \
                 ships' HUD module positions, weapon and drone groups, module auto-repeat, \
                 default orbit, keep-at-range and warp-to distances, inventory state, \
                 selected chat and intel tabs, autopilot route, read notifications, \
                 industry jobs and tracked opportunities.",
                config.sync.full,
                SyncMsg::FullToggled,
            ))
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
                "Once every client has closed after Stop EVE Clients (tray menu or the \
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
        sec = sec.child(ButtonRow::new().button(self.button(
            "preview",
            "Preview",
            Self::job(s, SyncMsg::Preview),
        )));
        let mut ready = false;
        match &s.plan {
            None => {}
            Some(Err(e)) => sec = sec.child(Note::new(e.clone(), Tone::Negative)),
            Some(Ok(plan)) => {
                ready = !plan.is_empty();
                sec = sec.child(plan_view(scan, plan, window, cx));
            }
        }
        sec = sec.child(self.apply_row(s, "apply", "Apply Settings", ready, SyncMsg::Apply));
        sec.children(self.result_row(
            s,
            "undo",
            &s.result,
            s.applied.is_some().then_some(SyncMsg::Undo),
        ))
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
            .child(FormRow::new("To").child(Dropdown::new(&self.gfx_to)))
            .child(ButtonRow::new().button(self.button(
                "gfx-preview",
                "Preview",
                Self::job(s, SyncMsg::GfxPreview),
            )));
        let mut ready = false;
        match &s.gfx_plan {
            None => {}
            Some(Err(e)) => sec = sec.child(Note::new(e.clone(), Tone::Negative)),
            Some(Ok(plan)) => {
                ready = !plan.is_empty();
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
        sec = sec.child(self.apply_row(s, "gfx-apply", "Apply Graphics", ready, SyncMsg::GfxApply));
        sec.children(self.result_row(
            s,
            "gfx-undo",
            &s.gfx_result,
            s.gfx_applied.is_some().then_some(SyncMsg::GfxUndo),
        ))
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
                r = r
                    .button(self.button(
                        "restore-stop",
                        "Stop EVE Clients",
                        Some(SyncMsg::StopClients),
                    ))
                    .trailing(Note::new(
                        format!("Close every EVE client to restore ({} running).", s.clients),
                        Tone::Negative,
                    ));
            }
            sec = sec.child(r);
        }
        sec.children(self.result_row(
            s,
            "restore-undo",
            &s.restore_result,
            s.restore_applied.is_some().then_some(SyncMsg::RestoreUndo),
        ))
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

        let detect = (!s.detecting())
            .then_some(SyncMsg::DetectStart)
            .and_then(|m| Self::job(s, m));
        sec = sec.child(div().pt(size::S8).child(self.detect_view(s, detect)));
        if let Some(e) = &s.accounts_error {
            sec = sec.child(Note::new(e.clone(), Tone::Negative));
        }
        sec
    }

    /// The Detect Account button, and in its place (it's the last thing on
    /// the screen: below it would be out of view) what Detect does.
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

impl Render for SyncView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let s = &state.read(cx).tab;
        let config = self.shared.config(cx);
        let t = tokens(window, cx);
        // Over the top of the screen, so nothing moves when it shows.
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
        div()
            .relative()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(size::SECTION_GAP)
                    .child(self.copy_section(s, config, window, cx))
                    .child(self.graphics_section(s, window, cx))
                    .child(self.backups_section(s))
                    .child(self.accounts_section(s, config)),
            )
            .children(busy)
    }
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
        if !plan.full {
            lines.push(Note::new(
                "Each target keeps its own ship HUD module positions, weapon groups, drone \
                 groups and module auto-repeat.",
                Tone::Secondary,
            ));
        }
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
