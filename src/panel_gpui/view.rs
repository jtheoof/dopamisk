//! The Sync tab on gpui: GPUI Kit widgets over a `sync_model::SyncTab`.
//! Jobs (scans, plans, writes) run on gpui's background executor.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, rgb, uniform_list, AnyElement, App, Context, Div, ElementId, Entity,
    Focusable, SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{
    Input, InputEvent, InputState, NumberInput, NumberInputEvent, StepAction,
};
use gpui_component::radio::{Radio, RadioGroup};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_component::spinner::Spinner;
use gpui_component::switch::Switch;
use gpui_component::{h_flex, v_flex, Disableable as _, Sizable as _};

use crate::config::Config;
use crate::eve_settings::backup::{self, MAX_KEEP};
use crate::eve_settings::graphics::Line;
use crate::eve_settings::sync::{Base, Plan, Scan, What};
use crate::map::colors::{BACKGROUND, BORDER, DIM, HERE, TEXT};
use crate::sync_model::{self as model, AutoSync, BackupChoice, DetectState, Effect, SyncMsg};

/// How often running EVE clients are counted (Apply gate, Detect, sync
/// after stop), as the iced panel does.
const POLL: Duration = Duration::from_secs(1);
const SUCCESS: u32 = HERE;
const DANGER: u32 = 0xE5534B;
/// Section titles and target headings.
const ACCENT: u32 = 0x6CA0DC;
const WHATS: [What; 3] = [What::Both, What::CharOnly, What::UserOnly];

impl SelectItem for BackupChoice {
    type Value = PathBuf;

    fn title(&self) -> SharedString {
        self.label.clone().into()
    }

    fn value(&self) -> &PathBuf {
        &self.dir
    }
}

/// A select and the items it was last given, so they're only replaced
/// when they change (replacing them closes an open menu).
struct Pick<T: SelectItem + 'static> {
    state: Entity<SelectState<Vec<T>>>,
    items: Vec<T>,
}

impl<T: SelectItem + PartialEq + 'static> Pick<T> {
    fn new<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, T::Value, &mut Window, &mut Context<V>) + 'static,
    ) -> (Self, Subscription) {
        let state = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let sub = cx.subscribe_in(
            &state,
            window,
            move |this, _, ev: &SelectEvent<Vec<T>>, window, cx| {
                let SelectEvent::Confirm(Some(v)) = ev else {
                    return;
                };
                on_pick(this, v.clone(), window, cx);
            },
        );
        (
            Pick {
                state,
                items: Vec::new(),
            },
            sub,
        )
    }

    fn set(
        &mut self,
        items: Vec<T>,
        selected: Option<&T::Value>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.items != items {
            self.items = items.clone();
            self.state
                .update(cx, |s, cx| s.set_items(items, window, cx));
        }
        let current = self.state.read(cx).selected_value().cloned();
        if current.as_ref() != selected {
            self.state.update(cx, |s, cx| match selected {
                Some(v) => s.set_selected_value(v, window, cx),
                None => s.set_selected_index(None, window, cx),
            });
        }
    }
}

/// An account's row: its name, its profile, a character to add.
struct AccountRow {
    name: Entity<InputState>,
    profile: Pick<String>,
    add: Pick<String>,
    _subs: [Subscription; 3],
}

pub struct SyncView {
    config: Config,
    tab: model::SyncTab,
    dir: Entity<InputState>,
    detect_name: Entity<InputState>,
    keep: Entity<InputState>,
    gfx_from: Pick<String>,
    gfx_to: Pick<String>,
    restore: Pick<BackupChoice>,
    accounts: HashMap<u64, AccountRow>,
    _subs: Vec<Subscription>,
}

/// Mirror a text input's edits into a message.
fn on_text(
    view: &mut SyncView,
    state: &Entity<InputState>,
    ev: &InputEvent,
    change: impl Fn(String) -> SyncMsg,
    enter: Option<SyncMsg>,
    window: &mut Window,
    cx: &mut Context<SyncView>,
) {
    match ev {
        InputEvent::Change => {
            let v = state.read(cx).value().to_string();
            view.dispatch(change(v), window, cx);
        }
        InputEvent::PressEnter { .. } => {
            if let Some(m) = enter {
                view.dispatch(m, window, cx);
            }
        }
        _ => {}
    }
}

impl SyncView {
    pub fn new(config: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tab = model::SyncTab::new(&config);
        // Quitting mid-Apply would leave the settings half written.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.upgrade().is_none_or(|v| v.read(cx).tab.busy.is_none())
        });
        let dir = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("found automatically")
                .default_value(tab.dir_input.clone())
        });
        let detect_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder("account name (e.g. your launcher login)")
        });
        let keep = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .default_value(config.sync.backups.clamp(1, MAX_KEEP).to_string())
                .min(1.0)
                .max(MAX_KEEP as f64);
            // Its own step changes the text without a Change event: step
            // here instead (NumberInputEvent::Step), so each one is saved.
            state.set_step(None, window, cx);
            state
        });
        let mut subs = vec![
            cx.subscribe_in(&dir, window, |this, state, ev, window, cx| {
                on_text(
                    this,
                    state,
                    ev,
                    SyncMsg::DirChanged,
                    Some(SyncMsg::DirSubmit),
                    window,
                    cx,
                )
            }),
            cx.subscribe_in(&detect_name, window, |this, state, ev, window, cx| {
                on_text(
                    this,
                    state,
                    ev,
                    SyncMsg::DetectName,
                    Some(SyncMsg::DetectSave),
                    window,
                    cx,
                )
            }),
            cx.subscribe_in(
                &keep,
                window,
                |this, _, ev: &NumberInputEvent, window, cx| {
                    let keep = this.config.sync.backups.clamp(1, MAX_KEEP);
                    let n = match ev {
                        NumberInputEvent::Step(StepAction::Increment) => keep + 1,
                        NumberInputEvent::Step(StepAction::Decrement) => keep.saturating_sub(1),
                    };
                    this.dispatch(SyncMsg::BackupsKeep(n), window, cx);
                    this.show_keep(window, cx);
                },
            ),
            cx.subscribe_in(&keep, window, |this, state, ev: &InputEvent, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    match state.read(cx).value().trim().parse::<usize>() {
                        Ok(n) => this.dispatch(SyncMsg::BackupsKeep(n), window, cx),
                        // Not a number: show the kept value again.
                        Err(_) => this.show_keep(window, cx),
                    }
                }
            }),
        ];
        let (gfx_from, s1) = Pick::new(window, cx, |this: &mut Self, p, window, cx| {
            this.dispatch(SyncMsg::GfxFrom(p), window, cx)
        });
        let (gfx_to, s2) = Pick::new(window, cx, |this: &mut Self, p, window, cx| {
            this.dispatch(SyncMsg::GfxTo(p), window, cx)
        });
        let (restore, s3) = Pick::new(window, cx, |this: &mut Self, dir, window, cx| {
            let Some(c) = this.restore.items.iter().find(|c| c.dir == dir).cloned() else {
                return;
            };
            this.dispatch(SyncMsg::RestorePick(c), window, cx)
        });
        subs.extend([s1, s2, s3]);

        // Count the clients every second, as long as the window is open.
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let polled = this.update_in(cx, |view, window, cx| {
                view.dispatch(SyncMsg::ClientsPoll, window, cx)
            });
            if polled.is_err() {
                break;
            }
        })
        .detach();

        let mut view = SyncView {
            config,
            tab,
            dir,
            detect_name,
            keep,
            gfx_from,
            gfx_to,
            restore,
            accounts: HashMap::new(),
            _subs: subs,
        };
        view.dispatch(SyncMsg::Rescan, window, cx);
        view
    }

    fn dispatch(&mut self, msg: SyncMsg, window: &mut Window, cx: &mut Context<Self>) {
        // The iced panel may have saved the accounts since: edit those.
        if !matches!(msg, SyncMsg::ClientsPoll) {
            if let Ok(accounts) = crate::eve_settings::accounts::Accounts::load() {
                self.tab.accounts = accounts;
            }
        }
        let effect = model::update(&mut self.config, &mut self.tab, msg);
        self.apply(effect, window, cx);
    }

    /// Save the config, start the job off the UI thread, and bring the
    /// widgets that hold state of their own in line with the model.
    fn apply(&mut self, effect: Effect, window: &mut Window, cx: &mut Context<Self>) {
        if effect.saved {
            self.save_config();
        }
        if let Some(job) = effect.job {
            let task = cx.background_spawn(async move { job.run() });
            cx.spawn_in(window, async move |this, cx| {
                let done = task.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    let effect = model::finish(&view.config, &mut view.tab, done);
                    view.apply(effect, window, cx);
                });
            })
            .detach();
        }
        self.sync_widgets(window, cx);
        cx.notify();
    }

    /// Save the Sync tab's settings into the config as it is on disk
    /// now, so edits made elsewhere since (the iced panel) survive.
    fn save_config(&mut self) {
        if let Ok(mut on_disk) = Config::load() {
            on_disk.eve_settings_dir = self.config.eve_settings_dir.clone();
            on_disk.sync = self.config.sync.clone();
            self.config = on_disk;
        }
        if let Err(e) = self.config.save() {
            eprintln!("Panel: couldn't save the config: {e:#}");
        }
    }

    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        set_text(&self.dir, &self.tab.dir_input, window, cx);
        set_text(&self.detect_name, &self.tab.detect_name, window, cx);
        // Not while it's being typed in: it's read on Enter or blur.
        if !self.keep.read(cx).focus_handle(cx).is_focused(window) {
            self.show_keep(window, cx);
        }

        let profiles = self
            .tab
            .scan()
            .map(|s| s.profiles.clone())
            .unwrap_or_default();
        self.gfx_from
            .set(profiles.clone(), self.tab.gfx_from.as_ref(), window, cx);
        self.gfx_to
            .set(profiles, self.tab.gfx_to.as_ref(), window, cx);
        let backups = self.tab.backups.iter().map(BackupChoice::of).collect();
        self.restore
            .set(backups, self.tab.restore_pick.as_ref(), window, cx);

        // One row of widgets per account.
        let ids: Vec<u64> = self.tab.accounts.list.iter().map(|a| a.id).collect();
        self.accounts.retain(|id, _| ids.contains(id));
        let profiles = model::profiles(&self.tab);
        let free = model::free_characters(&self.config, &self.tab);
        for a in self.tab.accounts.list.clone() {
            let id = a.id;
            if !self.accounts.contains_key(&id) {
                let row = self.account_row(id, window, cx);
                self.accounts.insert(id, row);
            }
            let row = self.accounts.get_mut(&id).unwrap();
            set_text(&row.name, &a.name, window, cx);
            let profile = a.profile_name().to_string();
            row.profile.set(
                model::profile_options(&profiles, &a),
                Some(&profile),
                window,
                cx,
            );
            row.add.set(free.clone(), None, window, cx);
        }
    }

    fn show_keep(&self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.config.sync.backups.clamp(1, MAX_KEEP).to_string();
        set_text(&self.keep, &keep, window, cx);
    }

    fn account_row(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AccountRow {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("account name"));
        let s1 = cx.subscribe_in(&name, window, move |this, state, ev, window, cx| {
            on_text(
                this,
                state,
                ev,
                move |v| SyncMsg::AccountName(id, v),
                None,
                window,
                cx,
            )
        });
        let (profile, s2) = Pick::new(window, cx, move |this: &mut Self, p, window, cx| {
            this.dispatch(SyncMsg::AccountProfile(id, p), window, cx)
        });
        let (add, s3) = Pick::new(window, cx, move |this: &mut Self, c, window, cx| {
            this.dispatch(SyncMsg::AccountAddCharacter(id, c), window, cx)
        });
        AccountRow {
            name,
            profile,
            add,
            _subs: [s1, s2, s3],
        }
    }

    /// A button that sends `msg`, disabled without one.
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        msg: Option<SyncMsg>,
        cx: &mut Context<Self>,
    ) -> Button {
        let enabled = msg.is_some();
        Button::new(id)
            .label(label)
            .small()
            .disabled(!enabled)
            .when_some(msg, |b, m| {
                b.on_click(
                    cx.listener(move |this, _, window, cx| this.dispatch(m.clone(), window, cx)),
                )
            })
    }

    /// Messages that start a job, held back while one runs.
    fn job(&self, msg: SyncMsg) -> Option<SyncMsg> {
        self.tab.busy.is_none().then_some(msg)
    }

    /// The Apply button, disabled while a client runs (with a way to close
    /// them), or while there is nothing to apply.
    fn apply_row(
        &self,
        id: &'static str,
        ready: bool,
        apply: SyncMsg,
        cx: &mut Context<Self>,
    ) -> Div {
        let can = ready && self.tab.clients == 0 && self.tab.busy.is_none();
        let mut r = h_flex()
            .gap_2()
            .child(self.button(id, "Apply", can.then_some(apply), cx));
        if self.tab.clients > 0 {
            r = r
                .child(text(
                    format!(
                        "Close all EVE clients to apply ({} running).",
                        self.tab.clients
                    ),
                    DANGER,
                ))
                .child(self.button(
                    (id, 1usize),
                    "Stop EVE clients",
                    Some(SyncMsg::StopClients),
                    cx,
                ));
        }
        r
    }

    fn result_row(
        &self,
        id: &'static str,
        result: &Option<Result<String, String>>,
        undo: Option<SyncMsg>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let line = match result.as_ref()? {
            Ok(m) => text(m.clone(), SUCCESS),
            Err(e) => text(e.clone(), DANGER),
        };
        let mut r = h_flex().gap_2().child(line);
        if let Some(u) = undo {
            // Undo writes too: not while a client runs.
            let can = self.tab.clients == 0 && self.tab.busy.is_none();
            r = r.child(self.button(id, "Undo", can.then_some(u), cx));
        }
        Some(r)
    }

    fn copy_section(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.tab;
        let config = &self.config;
        let mut col = section(
            "Copy Settings",
            "Copies the main character's settings to the others. Character settings \
             (windows, overview, UI layout) go to each character; account settings \
             (keybinds, general settings, overview presets) go to each account. Each \
             account's files live in its launcher settings profile.",
        );
        let found = match &s.scan {
            Some(Ok(scan)) => text(
                format!(
                    "Found {} · logs {}",
                    scan.layout.root.display(),
                    scan.layout.logs.display()
                ),
                DIM,
            ),
            Some(Err(e)) => text(e.clone(), DANGER),
            None => text("Not scanned yet.", DIM),
        };
        col = col.child(
            h_flex()
                .gap_2()
                .child(label("Folder"))
                .child(div().flex_1().child(Input::new(&self.dir).small()))
                .child(
                    self.button(
                        "dir-auto",
                        "Auto",
                        config
                            .eve_settings_dir
                            .is_some()
                            .then_some(SyncMsg::DirReset)
                            .and_then(|m| self.job(m)),
                        cx,
                    ),
                )
                .child(self.button("rescan", "Rescan", self.job(SyncMsg::Rescan), cx)),
        );
        col = col.child(found);
        let Some(scan) = s.scan() else {
            return col;
        };

        // From.
        let from = match model::main_of(config) {
            None => text(
                "No main: tick \"main\" on a character in the Characters tab.",
                DANGER,
            ),
            Some(m) => h_flex()
                .gap_2()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(m.to_string()),
                )
                .child(text(model::main_details(s, scan, m), DIM)),
        };
        col = col.child(h_flex().gap_2().child(label("From")).child(from));

        // To: grouped by profile, then account.
        col = col.child(
            h_flex()
                .gap_2()
                .child(label("To"))
                .child(self.button("all", "All", Some(SyncMsg::AllTargets(true)), cx))
                .child(self.button("none", "None", Some(SyncMsg::AllTargets(false)), cx)),
        );
        let groups = model::target_groups(config, s, scan);
        if groups.is_empty() {
            col = col.child(text(
                "No other character in the cycle list (Characters tab).",
                TEXT,
            ));
        }
        let mut i = 0usize;
        for group in groups {
            col = col.child(div().pl_2().child(text(group.header, ACCENT)));
            for t in group.targets {
                let name = t.name.clone();
                col = col.child(
                    h_flex()
                        .pl_5()
                        .gap_2()
                        .child(
                            div().w(px(200.0)).child(
                                Checkbox::new(("target", i))
                                    .label(t.name)
                                    .checked(t.ticked)
                                    .disabled(!t.enabled)
                                    .on_click(cx.listener(move |this, on: &bool, window, cx| {
                                        this.dispatch(
                                            SyncMsg::TargetToggled(name.clone(), *on),
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                        )
                        .child(text(t.status, DIM)),
                );
                i += 1;
            }
        }

        // What.
        let what = WHATS.iter().position(|w| *w == config.sync.what);
        col = col.child(
            h_flex().gap_2().child(label("What")).child(
                RadioGroup::horizontal("what")
                    .child(Radio::new("both").label("Both"))
                    .child(Radio::new("char").label("Character only"))
                    .child(Radio::new("user").label("Account only"))
                    .selected_index(what)
                    .on_click(cx.listener(|this, ix: &usize, window, cx| {
                        this.dispatch(SyncMsg::WhatChanged(WHATS[*ix]), window, cx)
                    })),
            ),
        );
        col = col
            .child(
                Switch::new("full")
                    .checked(config.sync.full)
                    .label(
                        "Copy everything, even what belongs to each character (normally each \
                         keeps its own): its ships' HUD module positions, weapon and drone \
                         groups, module auto-repeat, default orbit, keep-at-range and warp-to \
                         distances, inventory state, selected chat and intel tabs, autopilot \
                         route, read notifications, industry jobs and tracked opportunities",
                    )
                    .on_click(cx.listener(|this, v: &bool, window, cx| {
                        this.dispatch(SyncMsg::FullToggled(*v), window, cx)
                    })),
            )
            .child(
                Switch::new("fix-tags")
                    .checked(config.sync.fix_tags)
                    .label(
                        "First fix overview filter names saved with escaped tags (\"<color=…>\" \
                         shown as text) in the main's own files",
                    )
                    .on_click(cx.listener(|this, v: &bool, window, cx| {
                        this.dispatch(SyncMsg::FixTagsToggled(*v), window, cx)
                    })),
            )
            .child(
                Switch::new("after-stop")
                    .checked(config.sync.after_stop)
                    .label(
                        "Sync after Stop EVE clients: once every client has closed (tray menu \
                         or the button here), copy with these choices, without a preview",
                    )
                    .on_click(cx.listener(|this, v: &bool, window, cx| {
                        this.dispatch(SyncMsg::AfterStopToggled(*v), window, cx)
                    })),
            );
        match s.auto {
            AutoSync::Idle => {}
            AutoSync::Waiting(_) => {
                col = col.child(text(
                    "Waiting for every EVE client to close, then syncing…",
                    TEXT,
                ))
            }
            AutoSync::Settling(_) | AutoSync::Syncing => {
                col = col.child(text("Clients closed. Syncing…", TEXT))
            }
        }
        col = col.child(h_flex().child(self.button(
            "preview",
            "Preview",
            self.job(SyncMsg::Preview),
            cx,
        )));

        let mut ready = false;
        match &s.plan {
            None => {}
            Some(Err(e)) => col = col.child(text(e.clone(), DANGER)),
            Some(Ok(plan)) => {
                ready = !plan.is_empty();
                col = col.child(plan_view(scan, plan));
            }
        }
        col = col.child(self.apply_row("apply", ready, SyncMsg::Apply, cx));
        col.children(self.result_row(
            "undo",
            &s.result,
            s.applied.is_some().then_some(SyncMsg::Undo),
            cx,
        ))
    }

    fn graphics_section(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.tab;
        let mut col = section(
            "Graphics Profiles",
            "Copies the graphics settings (quality, resolution, window mode, UI scale: the \
             device section of core_public__.yaml) from one launcher settings profile to \
             another, e.g. full graphics for the main and a low-graphics profile for alts.",
        );
        let Some(scan) = s.scan() else {
            return col;
        };
        if scan.profiles.len() < 2 {
            return col.child(text(
                "Only the Default profile exists. Create another in the launcher to use this.",
                TEXT,
            ));
        }
        col = col.child(
            h_flex()
                .gap_2()
                .child(label("From"))
                .child(
                    div()
                        .w(px(200.0))
                        .child(Select::new(&self.gfx_from.state).small()),
                )
                .child("to")
                .child(
                    div()
                        .w(px(200.0))
                        .child(Select::new(&self.gfx_to.state).small()),
                )
                .child(self.button("gfx-preview", "Preview", self.job(SyncMsg::GfxPreview), cx)),
        );
        let mut ready = false;
        match &s.gfx_plan {
            None => {}
            Some(Err(e)) => col = col.child(text(e.clone(), DANGER)),
            Some(Ok(plan)) => {
                ready = !plan.is_empty();
                if plan.is_empty() {
                    col = col.child(text("Already the same, nothing to copy.", TEXT));
                } else {
                    if plan.new_file {
                        col = col.child(text(
                            format!(
                                "{} has no settings file yet: it gets a copy of {}'s.",
                                plan.to, plan.from
                            ),
                            TEXT,
                        ));
                    }
                    // A long diff: only the lines in view are laid out.
                    let rows = plan.diff.len();
                    col = col.child(
                        uniform_list(
                            "gfx-diff",
                            rows,
                            cx.processor(|this, range: Range<usize>, _, _| diff_rows(this, range)),
                        )
                        .h(px(18.0 * rows.min(16) as f32))
                        .border_1()
                        .border_color(rgb(BORDER)),
                    );
                }
            }
        }
        col = col.child(self.apply_row("gfx-apply", ready, SyncMsg::GfxApply, cx));
        col.children(self.result_row(
            "gfx-undo",
            &s.gfx_result,
            s.gfx_applied.is_some().then_some(SyncMsg::GfxUndo),
            cx,
        ))
    }

    fn backups_section(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.tab;
        let mut col = section(
            "Backups",
            "Before every Apply, Restore or Undo here, and every sync after Stop EVE \
             clients, the settings of every character and account in every profile (the \
             main's too) are backed up, graphics included. Restore puts every file back as \
             it was then; Undo after it goes back to before the restore.",
        )
        .child(
            h_flex()
                .gap_2()
                .child(label("Keep"))
                .child(
                    div()
                        .w(px(110.0))
                        .child(NumberInput::new(&self.keep).small()),
                )
                .child(text(
                    "backups; older ones are removed when the next one is made",
                    DIM,
                )),
        )
        .child(text(format!("In {}", backup::root().display()), DIM));

        if s.backups.is_empty() {
            col = col.child(text("No backup yet.", TEXT));
        } else {
            let can = s.restore_pick.is_some() && s.clients == 0 && s.busy.is_none();
            let mut r = h_flex()
                .gap_2()
                .child(
                    div().flex_1().child(
                        Select::new(&self.restore.state)
                            .small()
                            .placeholder("Pick a backup"),
                    ),
                )
                .child(self.button(
                    "restore",
                    "Restore",
                    can.then_some(SyncMsg::RestoreApply),
                    cx,
                ));
            if s.clients > 0 {
                r = r.child(self.button(
                    "restore-stop",
                    "Stop EVE clients",
                    Some(SyncMsg::StopClients),
                    cx,
                ));
            }
            col = col.child(r);
            if s.clients > 0 {
                col = col.child(text(
                    format!("Close all EVE clients to restore ({} running).", s.clients),
                    DANGER,
                ));
            }
        }
        col.children(self.result_row(
            "restore-undo",
            &s.restore_result,
            s.restore_applied.is_some().then_some(SyncMsg::RestoreUndo),
            cx,
        ))
    }

    fn accounts_section(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.tab;
        let mut col = section(
            "Accounts",
            "Which account each character is on, and the launcher settings profile the \
             account runs with. EVE's files can't tell; Detect finds out from one client \
             session, or add characters by hand.",
        );
        let has_free = !model::free_characters(&self.config, s).is_empty();
        for a in &s.accounts.list {
            let id = a.id;
            let Some(row) = self.accounts.get(&id) else {
                continue;
            };
            col = col.child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(100.0)).child(id.to_string()))
                    .child(div().w(px(160.0)).child(Input::new(&row.name).small()))
                    .child("profile")
                    .child(
                        div()
                            .w(px(160.0))
                            .child(Select::new(&row.profile.state).small()),
                    )
                    .child(
                        self.button(
                            ("account-remove", id as usize),
                            "✕",
                            Some(SyncMsg::AccountRemove(id)),
                            cx,
                        )
                        .ghost(),
                    ),
            );
            let mut chars = h_flex().flex_wrap().pl_5().gap_2();
            if a.characters.is_empty() {
                chars = chars.child(text("no characters", DIM));
            }
            for c in &a.characters {
                chars = chars.child(
                    self.button(
                        SharedString::from(format!("unassign-{c}")),
                        format!("{c}  ✕"),
                        Some(SyncMsg::CharacterUnassign(c.clone())),
                        cx,
                    )
                    .xsmall(),
                );
            }
            if has_free {
                chars = chars.child(
                    div().w(px(180.0)).child(
                        Select::new(&row.add.state)
                            .xsmall()
                            .placeholder("add character"),
                    ),
                );
            }
            col = col.child(chars);
        }

        // Account files no account is listed for.
        for (id, file) in model::unmapped_accounts(s) {
            col = col.child(
                h_flex()
                    .gap_2()
                    .child(text(format!("Account {id} ({file}) isn't mapped"), DIM))
                    .child(self.button(
                        ("map-account", id as usize),
                        "Add",
                        Some(SyncMsg::MapAccount(id)),
                        cx,
                    )),
            );
        }

        let detect = (!s.detecting()).then_some(SyncMsg::DetectStart);
        let detect = detect.and_then(|m| self.job(m));
        col = col.child(h_flex().child(self.button("detect", "Detect account", detect, cx)));
        col = col.child(self.detect_view(cx));
        if let Some(e) = &s.accounts_error {
            col = col.child(text(e.clone(), DANGER));
        }
        col
    }

    fn detect_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.tab;
        let cancel = |cx: &mut Context<Self>| {
            self.button("detect-cancel", "Cancel", Some(SyncMsg::DetectCancel), cx)
        };
        match &s.detect {
            DetectState::Idle => div().into_any_element(),
            DetectState::Waiting(_) => h_flex()
                .gap_2()
                .child(text(
                    "Start ONE client, log in the character(s) of one account, then quit the \
                     game. Waiting for a client to start…",
                    TEXT,
                ))
                .child(cancel(cx))
                .into_any_element(),
            DetectState::Running(_) => h_flex()
                .gap_2()
                .child(text(
                    "Client running. Quit the game when done; waiting for every client to \
                     close…",
                    TEXT,
                ))
                .child(cancel(cx))
                .into_any_element(),
            DetectState::Settling(..) => {
                text("Client closed. Reading what it saved…", TEXT).into_any_element()
            }
            DetectState::Failed(e) => h_flex()
                .gap_2()
                .child(text(e.clone(), DANGER))
                .child(self.button("detect-ok", "OK", Some(SyncMsg::DetectCancel), cx))
                .into_any_element(),
            DetectState::Found(d) => {
                let show = |p: &std::path::Path| s.layout().map(|l| l.show(p)).unwrap_or_default();
                let mut col = v_flex().gap_1().child(text(
                    format!(
                        "Account {} ({}), profile {}",
                        d.account,
                        show(&d.user_file),
                        d.profile
                    ),
                    TEXT,
                ));
                if d.characters.is_empty() {
                    col = col.child(text(
                        "No character file was saved (no character logged in?).",
                        DIM,
                    ));
                }
                for (id, name) in &d.characters {
                    col = col.child(match name {
                        Some(n) => text(format!("    {n}"), TEXT),
                        None => text(
                            format!("    unknown character {id} (no game log names it): left out"),
                            DIM,
                        ),
                    });
                }
                col = col.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .w(px(260.0))
                                .child(Input::new(&self.detect_name).small()),
                        )
                        .child(self.button("detect-save", "Save", Some(SyncMsg::DetectSave), cx))
                        .child(cancel(cx)),
                );
                if let Some(e) = &s.detect_error {
                    col = col.child(text(e.clone(), DANGER));
                }
                col.into_any_element()
            }
        }
    }
}

impl Render for SyncView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.tab.busy.map(|label| {
            h_flex()
                .gap_2()
                .child(Spinner::new().small())
                .child(text(label, DIM))
        });
        let body = v_flex()
            .p_4()
            .gap_6()
            .children(busy)
            .child(self.copy_section(cx))
            .child(self.graphics_section(cx))
            .child(self.backups_section(cx))
            .child(self.accounts_section(cx));
        div()
            .id("sync")
            .size_full()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .text_sm()
            .child(body)
            .overflow_y_scrollbar()
    }
}

/// Set a text input's text, if it isn't that already: it moves the
/// cursor, so not on every edit.
fn set_text(state: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App) {
    if state.read(cx).value() != value {
        let value = value.to_string();
        state.update(cx, |s, cx| s.set_value(value, window, cx));
    }
}

fn text(s: impl Into<SharedString>, color: u32) -> Div {
    div().text_color(rgb(color)).child(s.into())
}

fn label(s: &'static str) -> Div {
    div().w(px(70.0)).child(s)
}

fn section(title: &'static str, caption: &'static str) -> Div {
    v_flex()
        .gap_2()
        .child(
            div()
                .pb_1()
                .border_b_1()
                .border_color(rgb(BORDER))
                .text_color(rgb(ACCENT))
                .font_weight(gpui::FontWeight::BOLD)
                .child(title),
        )
        .child(text(caption, DIM))
}

fn plan_view(scan: &Scan, plan: &Plan) -> AnyElement {
    let layout = &scan.layout;
    let mut lines: Vec<Div> = Vec::new();
    for fix in &plan.fixes {
        lines.push(text(
            format!("Fix {} ({}):", layout.show(&fix.file), plan.source),
            TEXT,
        ));
        for c in &fix.changes {
            lines.push(text(format!("    {c}"), DIM));
        }
    }
    if plan.nothing_to_fix {
        lines.push(text(
            format!("Nothing to fix in {}'s settings.", plan.source),
            DIM,
        ));
    }
    if !plan.copies.is_empty() {
        let fixed = if plan.fixes.is_empty() {
            ""
        } else {
            " (fixed)"
        };
        lines.push(text(format!("From {}{fixed}:", plan.source), TEXT));
        for c in &plan.copies {
            let extra = match c.base {
                Base::Target => "",
                Base::Default => ", new file, keeps its own from Default",
                Base::None => ", new file",
            };
            lines.push(text(
                format!(
                    "    {} → {}   ({}{extra})",
                    layout.show(&c.source),
                    layout.show(&c.target),
                    c.label
                ),
                TEXT,
            ));
        }
        if !plan.full {
            lines.push(text(
                "Each target keeps its own ship HUD module positions, weapon groups, drone \
                 groups and module auto-repeat.",
                DIM,
            ));
        }
    }
    for skip in &plan.skips {
        lines.push(text(format!("skip {skip}"), DIM));
    }
    if plan.is_empty() {
        lines.push(text(model::NOTHING_TO_COPY, TEXT));
    }
    // Many targets make a long plan: it scrolls on its own.
    div()
        .id("plan")
        .max_h(px(280.0))
        .border_1()
        .border_color(rgb(BORDER))
        .p_1()
        .child(v_flex().children(lines))
        .overflow_y_scrollbar()
        .into_any_element()
}

fn diff_rows(view: &mut SyncView, range: Range<usize>) -> Vec<AnyElement> {
    let Some(Ok(plan)) = &view.tab.gfx_plan else {
        return Vec::new();
    };
    plan.diff[range.start.min(plan.diff.len())..range.end.min(plan.diff.len())]
        .iter()
        .map(|line| {
            let (t, c) = match line {
                Line::Same(l) => (format!("  {l}"), DIM),
                Line::Removed(l) => (format!("- {l}"), DANGER),
                Line::Added(l) => (format!("+ {l}"), SUCCESS),
            };
            text(t, c)
                .h(px(18.0))
                .px_1()
                .whitespace_nowrap()
                .overflow_hidden()
                .into_any_element()
        })
        .collect()
}
