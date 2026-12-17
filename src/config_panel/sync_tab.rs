//! The Sync tab's view on iced. Its state and logic are in
//! `crate::sync_model`, shared with any other UI.

use iced::widget::{
    button, checkbox, column, pick_list, radio, row, text, text_input, Column, Space,
};
use iced::{Alignment, Element, Length};

use crate::eve_settings::backup::{self, MAX_KEEP};
use crate::eve_settings::graphics::Line;
use crate::eve_settings::sync::{Base, Plan, Scan, What};
pub use crate::sync_model::SyncMsg;
use crate::sync_model::{self as model, AutoSync, BackupChoice, DetectState, SyncTab};

use super::ui::{accent, danger, ink, section_header, success, BOLD};
use super::{Message, Panel, CAPTION_SIZE};

pub(super) fn update(panel: &mut Panel, msg: SyncMsg) {
    let effect = model::update(&mut panel.config, &mut panel.sync, msg);
    // iced runs the jobs here, on the UI thread, as it always has.
    if model::run_inline(&panel.config, &mut panel.sync, effect) {
        panel.last_change = Some(std::time::Instant::now());
    }
}

fn note<'a>(s: impl Into<String>) -> Element<'a, Message> {
    text(s.into()).size(CAPTION_SIZE).color(ink()).into()
}

fn dim<'a>(s: impl Into<String>) -> Element<'a, Message> {
    text(s.into())
        .size(CAPTION_SIZE)
        .color(iced::Color { a: 0.65, ..ink() })
        .into()
}

fn bad<'a>(s: impl Into<String>) -> Element<'a, Message> {
    text(s.into()).size(CAPTION_SIZE).color(danger()).into()
}

fn good<'a>(s: impl Into<String>) -> Element<'a, Message> {
    text(s.into()).size(CAPTION_SIZE).color(success()).into()
}

fn msg(m: SyncMsg) -> Message {
    Message::Sync(m)
}

fn label<'a>(s: &'a str) -> Element<'a, Message> {
    text(s).width(Length::Fixed(70.0)).into()
}

pub(super) fn view(panel: &Panel) -> Element<'_, Message> {
    column![
        copy_section(panel),
        graphics_section(panel),
        backups_section(panel),
        accounts_section(panel),
    ]
    .spacing(20)
    .into()
}

/// The Apply button, disabled while a client runs (with a way to close
/// them), or while there is nothing to apply.
fn apply_row<'a>(s: &SyncTab, ready: bool, apply: SyncMsg) -> Element<'a, Message> {
    let can = ready && s.clients == 0;
    let mut r = row![button(text("Apply")).on_press_maybe(can.then(|| msg(apply)))]
        .spacing(8)
        .align_y(Alignment::Center);
    if s.clients > 0 {
        r = r
            .push(bad(format!(
                "Close all EVE clients to apply ({} running).",
                s.clients
            )))
            .push(button(text("Stop EVE clients")).on_press(msg(SyncMsg::StopClients)));
    }
    r.into()
}

fn result_row<'a>(
    result: &Option<Result<String, String>>,
    undo: Option<SyncMsg>,
    clients: usize,
) -> Option<Element<'a, Message>> {
    let r = result.as_ref()?;
    let line = match r {
        Ok(m) => good(m.clone()),
        Err(e) => bad(e.clone()),
    };
    let mut r = row![line].spacing(8).align_y(Alignment::Center);
    if let Some(u) = undo {
        // Undo writes too: not while a client runs.
        r = r.push(button(text("Undo")).on_press_maybe((clients == 0).then(|| msg(u))));
    }
    Some(r.into())
}

fn copy_section(panel: &Panel) -> Element<'_, Message> {
    let s = &panel.sync;
    let config = &panel.config;
    let mut col: Column<'_, Message> = column![
        section_header("Copy Settings"),
        super::ui::caption(
            "Copies the main character's settings to the others. Character settings \
             (windows, overview, UI layout) go to each character; account settings \
             (keybinds, general settings, overview presets) go to each account. Each \
             account's files live in its launcher settings profile."
        ),
    ]
    .spacing(8);

    // Settings folder.
    let found = match &s.scan {
        Some(Ok(scan)) => dim(format!(
            "Found {} · logs {}",
            scan.layout.root.display(),
            scan.layout.logs.display()
        )),
        Some(Err(e)) => bad(e.clone()),
        None => dim("Not scanned yet."),
    };
    col = col.push(
        row![
            text("Folder").width(Length::Fixed(70.0)),
            text_input("found automatically", &s.dir_input)
                .on_input(|v| msg(SyncMsg::DirChanged(v)))
                .on_submit(msg(SyncMsg::DirSubmit))
                .width(Length::Fill),
            button(text("Auto")).on_press_maybe(
                config
                    .eve_settings_dir
                    .is_some()
                    .then(|| msg(SyncMsg::DirReset))
            ),
            button(text("Rescan")).on_press(msg(SyncMsg::Rescan)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );
    col = col.push(found);

    let Some(scan) = s.scan() else {
        return col.into();
    };

    // From.
    let main = model::main_of(config);
    let from: Element<'_, Message> = match main {
        None => bad("No main: tick \"main\" on a character in the Characters tab."),
        Some(m) => row![
            text(m.to_string()).font(BOLD),
            dim(model::main_details(s, scan, m)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
    };
    col = col.push(
        row![label("From"), from]
            .spacing(6)
            .align_y(Alignment::Center),
    );

    // To: grouped by profile, then account.
    col = col.push(
        row![
            label("To"),
            button(text("All")).on_press(msg(SyncMsg::AllTargets(true))),
            button(text("None")).on_press(msg(SyncMsg::AllTargets(false))),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );
    let groups = model::target_groups(config, s, scan);
    if groups.is_empty() {
        col = col.push(note(
            "No other character in the cycle list (Characters tab).",
        ));
    }
    for group in groups {
        col = col.push(row![
            Space::new().width(Length::Fixed(8.0)),
            text(group.header).size(CAPTION_SIZE).color(accent())
        ]);
        for t in group.targets {
            let n = t.name.clone();
            let mut cb = checkbox(t.ticked).label(t.name);
            if t.enabled {
                cb = cb.on_toggle(move |v| msg(SyncMsg::TargetToggled(n.clone(), v)));
            }
            col = col.push(
                row![
                    Space::new().width(Length::Fixed(20.0)),
                    cb.width(Length::Fixed(200.0)),
                    dim(t.status),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
    }

    // What.
    let what = config.sync.what;
    col = col.push(
        row![
            label("What"),
            radio("Both", What::Both, Some(what), |w| msg(
                SyncMsg::WhatChanged(w)
            )),
            radio("Character only", What::CharOnly, Some(what), |w| msg(
                SyncMsg::WhatChanged(w)
            )),
            radio("Account only", What::UserOnly, Some(what), |w| msg(
                SyncMsg::WhatChanged(w)
            )),
        ]
        .spacing(14)
        .align_y(Alignment::Center),
    );
    col = col.push(
        checkbox(config.sync.full)
            .label(
                "Copy everything, even what belongs to each character (normally each keeps \
                 its own): its ships' HUD module positions, weapon and drone groups, module \
                 auto-repeat, default orbit, keep-at-range and warp-to distances, inventory state, \
                 selected chat and intel tabs, autopilot route, read notifications, industry \
                 jobs and tracked opportunities",
            )
            .on_toggle(|v| msg(SyncMsg::FullToggled(v))),
    );
    col = col.push(
        checkbox(config.sync.fix_tags)
            .label(
                "First fix overview filter names saved with escaped tags (\"<color=…>\" shown \
                 as text) in the main's own files",
            )
            .on_toggle(|v| msg(SyncMsg::FixTagsToggled(v))),
    );
    col = col.push(
        checkbox(config.sync.after_stop)
            .label(
                "Sync after Stop EVE clients: once every client has closed (tray menu or \
                 the button here), copy with these choices, without a preview",
            )
            .on_toggle(|v| msg(SyncMsg::AfterStopToggled(v))),
    );
    match s.auto {
        AutoSync::Idle => {}
        AutoSync::Waiting(_) => {
            col = col.push(note("Waiting for every EVE client to close, then syncing…"))
        }
        AutoSync::Settling(_) | AutoSync::Syncing => {
            col = col.push(note("Clients closed. Syncing…"))
        }
    }

    col = col.push(button(text("Preview")).on_press(msg(SyncMsg::Preview)));

    // The plan.
    let mut ready = false;
    match &s.plan {
        None => {}
        Some(Err(e)) => col = col.push(bad(e.clone())),
        Some(Ok(plan)) => {
            ready = !plan.is_empty();
            col = col.push(plan_view(scan, plan));
        }
    }
    col = col.push(apply_row(s, ready, SyncMsg::Apply));
    if let Some(r) = result_row(
        &s.result,
        s.applied.is_some().then_some(SyncMsg::Undo),
        s.clients,
    ) {
        col = col.push(r);
    }
    col.into()
}

fn plan_view<'a>(scan: &Scan, plan: &Plan) -> Element<'a, Message> {
    let layout = &scan.layout;
    let mut col = Column::new().spacing(2);
    for fix in &plan.fixes {
        col = col.push(note(format!(
            "Fix {} ({}):",
            layout.show(&fix.file),
            plan.source
        )));
        for c in &fix.changes {
            col = col.push(dim(format!("    {c}")));
        }
    }
    if plan.nothing_to_fix {
        col = col.push(dim(format!(
            "Nothing to fix in {}'s settings.",
            plan.source
        )));
    }
    if !plan.copies.is_empty() {
        let fixed = if plan.fixes.is_empty() {
            ""
        } else {
            " (fixed)"
        };
        col = col.push(note(format!("From {}{fixed}:", plan.source)));
        for c in &plan.copies {
            let extra = match c.base {
                Base::Target => "",
                Base::Default => ", new file, keeps its own from Default",
                Base::None => ", new file",
            };
            col = col.push(note(format!(
                "    {} → {}   ({}{extra})",
                layout.show(&c.source),
                layout.show(&c.target),
                c.label
            )));
        }
        if !plan.full {
            col = col.push(dim(
                "Each target keeps its own ship HUD module positions, weapon groups, drone \
                 groups and module auto-repeat.",
            ));
        }
    }
    for skip in &plan.skips {
        col = col.push(dim(format!("skip {skip}")));
    }
    if plan.is_empty() {
        col = col.push(note("Nothing to copy."));
    }
    col.into()
}

fn graphics_section(panel: &Panel) -> Element<'_, Message> {
    let s = &panel.sync;
    let mut col = column![
        section_header("Graphics Profiles"),
        super::ui::caption(
            "Copies the graphics settings (quality, resolution, window mode, UI scale: the \
             device section of core_public__.yaml) from one launcher settings profile to \
             another, e.g. full graphics for the main and a low-graphics profile for alts."
        ),
    ]
    .spacing(8);
    let Some(scan) = s.scan() else {
        return col.into();
    };
    if scan.profiles.len() < 2 {
        col = col.push(note(
            "Only the Default profile exists. Create another in the launcher to use this.",
        ));
        return col.into();
    }
    let profiles = scan.profiles.clone();
    col = col.push(
        row![
            label("From"),
            pick_list(profiles.clone(), s.gfx_from.clone(), |p| msg(
                SyncMsg::GfxFrom(p)
            )),
            text("to"),
            pick_list(profiles, s.gfx_to.clone(), |p| msg(SyncMsg::GfxTo(p))),
            button(text("Preview")).on_press(msg(SyncMsg::GfxPreview)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    let mut ready = false;
    match &s.gfx_plan {
        None => {}
        Some(Err(e)) => col = col.push(bad(e.clone())),
        Some(Ok(plan)) => {
            ready = !plan.is_empty();
            if plan.is_empty() {
                col = col.push(note("Already the same, nothing to copy."));
            } else {
                let mut diff = Column::new().spacing(0);
                if plan.new_file {
                    diff = diff.push(note(format!(
                        "{} has no settings file yet: it gets a copy of {}'s.",
                        plan.to, plan.from
                    )));
                }
                for line in &plan.diff {
                    diff = diff.push(match line {
                        Line::Same(l) => dim(format!("  {l}")),
                        Line::Removed(l) => bad(format!("- {l}")),
                        Line::Added(l) => good(format!("+ {l}")),
                    });
                }
                col = col.push(diff);
            }
        }
    }
    col = col.push(apply_row(s, ready, SyncMsg::GfxApply));
    if let Some(r) = result_row(
        &s.gfx_result,
        s.gfx_applied.is_some().then_some(SyncMsg::GfxUndo),
        s.clients,
    ) {
        col = col.push(r);
    }
    col.into()
}

fn backups_section(panel: &Panel) -> Element<'_, Message> {
    let s = &panel.sync;
    let keep = panel.config.sync.backups.clamp(1, MAX_KEEP);
    let mut col = column![
        section_header("Backups"),
        super::ui::caption(
            "Before every Apply, Restore or Undo here, and every sync after Stop EVE \
             clients, the settings of every character and account in every profile (the \
             main's too) are backed up, graphics included. Restore puts every file back as \
             it was then; Undo after it goes back to before the restore."
        ),
        row![
            label("Keep"),
            button(text("−"))
                .on_press_maybe((keep > 1).then(|| msg(SyncMsg::BackupsKeep(keep - 1)))),
            text(keep.to_string())
                .width(Length::Fixed(30.0))
                .align_x(Alignment::Center),
            button(text("+"))
                .on_press_maybe((keep < MAX_KEEP).then(|| msg(SyncMsg::BackupsKeep(keep + 1)))),
            dim("backups; older ones are removed when the next one is made"),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        dim(format!("In {}", backup::root().display())),
    ]
    .spacing(8);

    if s.backups.is_empty() {
        col = col.push(note("No backup yet."));
    } else {
        let choices: Vec<BackupChoice> = s.backups.iter().map(BackupChoice::of).collect();
        let picked = choices
            .iter()
            .find(|c| Some(&c.dir) == s.restore_pick.as_ref())
            .cloned();
        let can = picked.is_some() && s.clients == 0;
        let mut r = row![
            pick_list(choices, picked, |c| msg(SyncMsg::RestorePick(c)))
                .placeholder("Pick a backup")
                .width(Length::Fill),
            button(text("Restore")).on_press_maybe(can.then(|| msg(SyncMsg::RestoreApply))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if s.clients > 0 {
            r = r.push(button(text("Stop EVE clients")).on_press(msg(SyncMsg::StopClients)));
        }
        col = col.push(r);
        if s.clients > 0 {
            col = col.push(bad(format!(
                "Close all EVE clients to restore ({} running).",
                s.clients
            )));
        }
    }
    if let Some(r) = result_row(
        &s.restore_result,
        s.restore_applied.is_some().then_some(SyncMsg::RestoreUndo),
        s.clients,
    ) {
        col = col.push(r);
    }
    col.into()
}

fn accounts_section(panel: &Panel) -> Element<'_, Message> {
    let s = &panel.sync;
    let mut col = column![
        section_header("Accounts"),
        super::ui::caption(
            "Which account each character is on, and the launcher settings profile the \
             account runs with. EVE's files can't tell; Detect finds out from one client \
             session, or add characters by hand."
        ),
    ]
    .spacing(8);

    let profiles = model::profiles(s);
    let free = model::free_characters(&panel.config, s);

    for a in &s.accounts.list {
        let id = a.id;
        let opts = model::profile_options(&profiles, a);
        col = col.push(
            row![
                text(id.to_string()).width(Length::Fixed(100.0)),
                text_input("account name", &a.name)
                    .on_input(move |v| msg(SyncMsg::AccountName(id, v)))
                    .width(Length::Fixed(160.0)),
                text("profile"),
                pick_list(opts, Some(a.profile_name().to_string()), move |p| {
                    msg(SyncMsg::AccountProfile(id, p))
                }),
                button(text("✕")).on_press(msg(SyncMsg::AccountRemove(id))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
        let mut chars = row![Space::new().width(Length::Fixed(20.0))]
            .spacing(6)
            .align_y(Alignment::Center);
        if a.characters.is_empty() {
            chars = chars.push(dim("no characters"));
        }
        for c in &a.characters {
            chars = chars.push(
                button(text(format!("{c}  ✕")).size(CAPTION_SIZE))
                    .on_press(msg(SyncMsg::CharacterUnassign(c.clone()))),
            );
        }
        if !free.is_empty() {
            chars = chars.push(
                pick_list(free.clone(), None::<String>, move |c| {
                    msg(SyncMsg::AccountAddCharacter(id, c))
                })
                .placeholder("add character")
                .text_size(CAPTION_SIZE),
            );
        }
        col = col.push(chars.wrap());
    }

    // Account files no account is listed for.
    for (id, file) in model::unmapped_accounts(s) {
        col = col.push(
            row![
                dim(format!("Account {id} ({file}) isn't mapped")),
                button(text("Add")).on_press(msg(SyncMsg::MapAccount(id))),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    col = col.push(
        button(text("Detect account"))
            .on_press_maybe((!s.detecting()).then(|| msg(SyncMsg::DetectStart))),
    );
    col = col.push(detect_view(s));
    if let Some(e) = &s.accounts_error {
        col = col.push(bad(e.clone()));
    }
    col.into()
}

fn detect_view(s: &SyncTab) -> Element<'_, Message> {
    let cancel = || button(text("Cancel")).on_press(msg(SyncMsg::DetectCancel));
    match &s.detect {
        DetectState::Idle => Space::new().into(),
        DetectState::Waiting(_) => row![
            note("Start ONE client, log in the character(s) of one account, then quit the game. Waiting for a client to start…"),
            cancel(),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        DetectState::Running(_) => row![
            note("Client running. Quit the game when done; waiting for every client to close…"),
            cancel(),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        DetectState::Settling(..) => note("Client closed. Reading what it saved…"),
        DetectState::Failed(e) => row![bad(e.clone()), button(text("OK")).on_press(msg(SyncMsg::DetectCancel))]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        DetectState::Found(d) => {
            let layout = s.layout();
            let show = |p: &std::path::Path| layout.map(|l| l.show(p)).unwrap_or_default();
            let mut col = column![
                note(format!("Account {} ({}), profile {}", d.account, show(&d.user_file), d.profile)),
            ]
            .spacing(4);
            if d.characters.is_empty() {
                col = col.push(dim("No character file was saved (no character logged in?)."));
            }
            for (id, name) in &d.characters {
                col = col.push(match name {
                    Some(n) => note(format!("    {n}")),
                    None => dim(format!("    unknown character {id} (no game log names it): left out")),
                });
            }
            col = col.push(
                row![
                    text_input("account name (e.g. your launcher login)", &s.detect_name)
                        .on_input(|v| msg(SyncMsg::DetectName(v)))
                        .on_submit(msg(SyncMsg::DetectSave))
                        .width(Length::Fixed(260.0)),
                    button(text("Save")).on_press(msg(SyncMsg::DetectSave)),
                    cancel(),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
            if let Some(e) = &s.detect_error {
                col = col.push(bad(e.clone()));
            }
            col.into()
        }
    }
}
