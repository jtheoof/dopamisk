//! The Threats screen: the Local and grid scan watchers' switches and
//! alert urgency, their regions (set by dragging a box over an EVE
//! client, see `local_scan::picker`), the overview's tabs, and what the
//! watchers see in each client right now.
//!
//! [`Threats`] (the state) holds what the scanner last showed, the open
//! picker and the last note, and polls the scanner every second while
//! the screen is seen or the picker is open. The picker hands its region
//! back through `panel_bridge` (`UiRequest::RegionPicked`), which the
//! panel passes to [`Screen::request`]. [`ThreatsView`] holds the tab
//! name inputs and draws the screen. What it shows is worked out in
//! `model`, without widgets.

mod model;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, relative, AnyElement, App, Context, Entity, Hsla, IntoElement, Render,
    RenderImage, SharedString, Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::{OverviewTab, ScanRegion};
use crate::local_scan::{self, Watch};
use crate::notify::Urgency;
use crate::panel::kit::{
    column, icons, row, set_text, Beta, Button, ButtonRow, Checkbox, FormRow, GroupHeader,
    HelpIcon, InputEvent, InputState, Note, Radios, Section, TextInput, Tone, Truncated,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::UiRequest;
use model::{ClientLine, Seen, URGENCIES};

/// How often the clients' status is read while the screen is seen or
/// the picker is open: it changes on its own.
const POLL: Duration = Duration::from_secs(1);

/// The words of one watcher's section.
struct Words {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    help: &'static str,
    toggle: &'static str,
    no_region: &'static str,
    picking: &'static str,
    picking_help: &'static str,
}

const LOCAL: Words = Words {
    id: "local",
    title: "Local Threats",
    subtitle: "Alerts when a hostile standing flag shows up in Local.",
    help: "Watches the Local member list of every EVE client, even in the background, \
           and sends a \"Danger in local\" notification when a red, orange, yellow or teal \
           flag shows up (war, bad or terrible standing, criminal, suspect, low security \
           status, no standing, limited engagement): once per system, and again when more \
           arrive. Neutral standing is white and isn't counted: give it a colour in the \
           overview settings to count neutrals too.",
    toggle: "Watch Local for Threats",
    no_region: "No region yet: set one over an EVE client's Local member list.",
    picking: "Drag the box over Local's standing flags, then Apply.",
    picking_help: "Drag the box over the standing flags of the Local member list (its title \
                   strip or inside it moves it, its edges resize it). It outlines the flags \
                   it counts. Every client is watched at the same place in its window. To \
                   look up who they are, have their names in the box as well.",
};

const GRID: Words = Words {
    id: "grid",
    title: "Grid Scan",
    subtitle: "Alerts when the overview lists more entries than before.",
    help: "Watches the overview of every EVE client, even in the background, about once a \
           second, and sends a \"New on grid\" notification when it lists more entries than \
           before: ships or rats, whatever their colour. Clients on one grid alert once. \
           Only while a tab ticked Alert below is selected (the first tab, e.g. Combat, \
           when none is): on any other tab it waits.",
    toggle: "Watch the Grid (Overview)",
    no_region: "No region yet: set one over an EVE client's overview.",
    picking: "Drag the box over the tabs and entries, then Apply.",
    picking_help: "Drag the box from just left of the first tab's label to past the last tab \
                   to watch, and down to the bottom of the overview, with a tab selected. It \
                   outlines the selected tab's line and each entry it counts, and names the \
                   tab in its strip. Apply sets the tabs up as the box shows them: the grid \
                   scan then looks for them at that height only. To look up who they are, \
                   have the Name and Type columns in the box, whole.",
};

const NAMES_HELP: &str =
    "Reads the names of those an alert is about from the client's picture, and the ships on the \
     overview, then shows who they are in a notification of Dopamisk's, as it does for intel. \
     The names and the pilots' IDs go to EVE's public servers, and the IDs to zKillboard. Your \
     own characters are never looked up. The region has to hold the names: in Local's compact \
     list, or the overview's Name and Type columns.\n\n\
     Beta: it can't read names yet with EVE's UI Scaling at anything but 100%, on a screen \
     that's scaled, or in Local's list with portraits. The alerts themselves don't wait for names, nor need them.";

const URGENCY_HELP: &str = "How the desktop shows the alerts. Critical usually stays until \
                            dismissed and gets through Do Not Disturb; Low and Normal usually \
                            close after a few seconds and are held back by Do Not Disturb.";

const TABS_HELP: &str = "The overview's tabs, as the client under the box drew them when the \
                         region was applied. They stay as they are until it is applied again \
                         (Change Region…), e.g. after adding or moving tabs in the game. \
                         Tick Alert on the tabs to watch; with none ticked, the first tab \
                         alerts. The box next to each is the name its notifications use \
                         (\"3 entries on Friendly\"): Dopamisk can't read the label, so \
                         type it.";

fn words(watch: Watch) -> &'static Words {
    match watch {
        Watch::Local => &LOCAL,
        Watch::Grid => &GRID,
    }
}

pub struct Threats {
    shared: Shared,
    /// The picker is open, for this watcher.
    picking: Option<Watch>,
    /// The last thing to report, and under which watcher: Ok(info) or
    /// Err(problem).
    note: Option<(Watch, Result<String, String>)>,
    /// What the scanner showed at the last poll.
    seen: Seen,
    /// The tabs' label pictures, by the label's grid (see
    /// `local_scan::tab_picture`); `None` when there is none. Loaded
    /// once: a new image every render would upload it again each time.
    pictures: HashMap<String, Option<Arc<RenderImage>>>,
    visible: bool,
    polling: bool,
}

impl Screen for Threats {
    const TITLE: &'static str = "Threats";
    const ICON: IconName = icons::THREATS;
    type View = ThreatsView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Threats {
            shared: shared.clone(),
            picking: None,
            note: None,
            seen: Seen::default(),
            pictures: HashMap::new(),
            visible: false,
            polling: false,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ThreatsView>,
    ) -> ThreatsView {
        ThreatsView::new(state, shared, window, cx)
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.refresh(cx);
        }
        self.poll(cx);
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::RegionPicked(watch, region) = request {
            self.picked(*watch, *region, cx);
        }
    }
}

impl Threats {
    fn set_enabled(&mut self, watch: Watch, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| model::settings_mut(c, watch).enabled = on);
        self.refresh(cx);
    }

    fn set_names(&mut self, watch: Watch, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| model::settings_mut(c, watch).names = on);
        self.forget_unnamed(watch);
        self.refresh(cx);
    }

    /// What kept names from being read may be put right now.
    fn forget_unnamed(&self, watch: Watch) {
        #[cfg(unix)]
        if let Some(shared) = local_scan::shared() {
            shared.unnamed.forget(watch);
        }
        #[cfg(not(unix))]
        let _ = watch;
    }

    fn set_urgency(&mut self, watch: Watch, urgency: Urgency, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| model::settings_mut(c, watch).urgency = urgency);
    }

    fn rename_tab(&mut self, index: usize, name: String, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            if let Some(t) = c.grid_scan.tabs.get_mut(index) {
                t.name = name.clone();
            }
        });
    }

    fn set_tab_alert(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| {
            if let Some(t) = c.grid_scan.tabs.get_mut(index) {
                t.alert = on;
            }
        });
    }

    /// Open the region picker for `watch` over an EVE client.
    fn pick(&mut self, watch: Watch, cx: &mut Context<Self>) {
        if self.picking.is_some() {
            return;
        }
        let saved = model::settings(self.shared.config(cx), watch).region;
        match open_picker(watch, saved) {
            Ok(()) => {
                self.picking = Some(watch);
                self.note = None;
            }
            Err(e) => self.note = Some((watch, Err(e))),
        }
        self.poll(cx);
        cx.notify();
    }

    /// The picker closed: save its region, or nothing on Cancel.
    fn picked(&mut self, watch: Watch, region: Option<ScanRegion>, cx: &mut Context<Self>) {
        self.picking = None;
        let Some(r) = region else {
            self.note = None;
            cx.notify();
            return;
        };
        let mut note = Ok("Region saved.".to_string());
        let mut tabs: Option<Vec<OverviewTab>> = None;
        if watch == Watch::Grid {
            // The tabs the box had: set up from now on.
            let strip = local_scan::shared().and_then(|s| s.take_set_up_tabs());
            let saved = self.shared.config(cx).grid_scan.tabs.clone();
            let (merged, said) = model::grid_picked(&saved, &r, strip.as_deref());
            if let (Some(_), Some(strip)) = (&merged, &strip) {
                local_scan::save_tab_pictures(strip);
                self.pictures.clear();
            }
            tabs = merged;
            note = said;
        }
        self.shared.edit(cx, move |c| {
            let s = model::settings_mut(c, watch);
            s.region = Some(r);
            if let Some(tabs) = &tabs {
                s.tabs = tabs.clone();
            }
        });
        self.note = Some((watch, note));
        self.forget_unnamed(watch);
        self.refresh(cx);
        cx.notify();
    }

    fn snapshot(&mut self, watch: Watch, cx: &mut Context<Self>) {
        let note = if local_scan::request_snapshot() {
            Ok(format!(
                "Saving every client's next frame to {}.",
                local_scan::scan_dir().display()
            ))
        } else {
            Err("Nothing is captured: turn a watch on (or set a region) first.".into())
        };
        self.note = Some((watch, note));
        cx.notify();
    }

    /// Lift the threat toggle hotkey's pause.
    fn resume(&mut self, cx: &mut Context<Self>) {
        if let Some(shared) = local_scan::shared() {
            shared.set_paused(false);
        }
        self.refresh(cx);
    }

    /// Read what the scanner sees now, and the tabs' pictures not loaded
    /// yet; redraw if anything changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let seen = Seen::read(local_scan::shared().as_deref());
        let mut changed = seen != self.seen;
        self.seen = seen;
        for t in &self.shared.config(cx).grid_scan.tabs {
            if !self.pictures.contains_key(&t.grid) {
                let picture = local_scan::tab_picture(&t.grid).map(|p| {
                    let frame = image::Frame::new(model::label_pixels(&p));
                    Arc::new(RenderImage::new([frame]))
                });
                self.pictures.insert(t.grid.clone(), picture);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// Read the scanner every second while the screen is seen or the
    /// picker is open.
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling || !self.watching() {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(POLL).await;
            let go_on = this.update(cx, |s, cx| {
                if !s.watching() {
                    s.polling = false;
                    return false;
                }
                s.refresh(cx);
                true
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    fn watching(&self) -> bool {
        self.visible || self.picking.is_some()
    }
}

/// Apply or cancel the open picker.
fn picker_send(apply: bool) {
    #[cfg(unix)]
    {
        use local_scan::picker::{self, PickerCommand};
        picker::send(if apply {
            PickerCommand::Apply
        } else {
            PickerCommand::Cancel
        });
    }
    #[cfg(not(unix))]
    let _ = apply;
}

/// Open the picker; its region comes back as `UiRequest::RegionPicked`.
#[cfg(unix)]
fn open_picker(watch: Watch, saved: Option<ScanRegion>) -> Result<(), String> {
    let shared =
        local_scan::shared().ok_or("The scanner isn't running in this process.".to_string())?;
    let done = move |region| {
        crate::panel_bridge::request(UiRequest::RegionPicked(watch, region));
    };
    local_scan::picker::open(shared, watch, saved, done)
}

#[cfg(not(unix))]
fn open_picker(_watch: Watch, _saved: Option<ScanRegion>) -> Result<(), String> {
    Err("Not supported on this platform yet.".into())
}

pub struct ThreatsView {
    state: Entity<Threats>,
    shared: Shared,
    /// A name input per overview tab, left to right.
    names: Vec<(Entity<InputState>, Subscription)>,
    _subs: Vec<Subscription>,
}

impl ThreatsView {
    fn new(
        state: Entity<Threats>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![cx.observe_in(&shared.store, window, |this, _, window, cx| {
            this.sync_widgets(window, cx)
        })];
        let mut view = ThreatsView {
            state,
            shared: shared.clone(),
            names: Vec::new(),
            _subs: subs,
        };
        view.sync_widgets(window, cx);
        view
    }

    /// One name input per tab, showing its name. Each write is skipped
    /// when the input already shows it, so typing isn't disturbed.
    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names: Vec<String> = self
            .shared
            .config(cx)
            .grid_scan
            .tabs
            .iter()
            .map(|t| t.name.clone())
            .collect();
        self.names.truncate(names.len());
        while self.names.len() < names.len() {
            let i = self.names.len();
            let input = cx.new(|cx| InputState::new(window, cx));
            let sub = cx.subscribe_in(
                &input,
                window,
                move |this, input, ev: &InputEvent, _, cx| {
                    if let InputEvent::Change = ev {
                        let name = input.read(cx).value().to_string();
                        this.state.update(cx, |s, cx| s.rename_tab(i, name, cx));
                    }
                },
            );
            self.names.push((input, sub));
        }
        for ((input, _), name) in self.names.iter().zip(&names) {
            set_text(input, name, window, cx);
        }
    }
}

/// Drawing: reads the state, builds kit widgets. Nothing here changes
/// state; clicks call `Threats`.
impl ThreatsView {
    /// A click handler calling `f` on the state.
    fn on(
        &self,
        f: impl Fn(&mut Threats, &mut Context<Threats>) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |_, _, cx| state.update(cx, |s, cx| f(s, cx))
    }

    /// The pause the threat toggle hotkey set, with a way out.
    fn paused(&self) -> AnyElement {
        // What's wrong first, then the way out.
        row()
            .child(Note::new(
                "Threat watch is paused (hotkey): no captures, no alerts.",
                Tone::Negative,
            ))
            .child(
                ButtonRow::new().button(
                    Button::new("resume", "Resume").on_click(self.on(|s, cx| s.resume(cx))),
                ),
            )
            .into_any_element()
    }

    /// A watcher's switch, urgency, region, picker buttons and note.
    fn controls(&self, s: &Threats, watch: Watch, cx: &App) -> Vec<AnyElement> {
        let w = words(watch);
        let config = model::settings(self.shared.config(cx), watch);
        let state = self.state.clone();
        let mut out = vec![Checkbox::new((w.id, 0usize))
            .label(w.toggle)
            .checked(config.enabled)
            .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_enabled(watch, on, cx)))
            .into_any_element()];

        let state = self.state.clone();
        let names = Checkbox::new((w.id, 7usize))
            .label("Look Up Who They Are")
            .checked(config.names)
            .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set_names(watch, on, cx)));
        out.push(
            row()
                .child(names)
                .child(Beta)
                .child(HelpIcon::new((w.id, 8usize), NAMES_HELP))
                .into_any_element(),
        );
        let unnamed = s.seen.unnamed[usize::from(watch == Watch::Grid)];
        if let Some(why) = unnamed.filter(|_| config.enabled && config.names) {
            out.push(Note::new(why, Tone::Negative).into_any_element());
        }

        let state = self.state.clone();
        out.push(
            FormRow::new("Alert Urgency")
                .child(
                    Radios::new(
                        SharedString::from(format!("{}-urgency", w.id)),
                        URGENCIES.map(|u| u.to_string()),
                    )
                    .selected(model::urgency_index(config.urgency))
                    .on_select(move |i, _, cx| {
                        state.update(cx, |s, cx| s.set_urgency(watch, URGENCIES[i], cx))
                    }),
                )
                .child(HelpIcon::new((w.id, 1usize), URGENCY_HELP))
                .into_any_element(),
        );

        out.push(
            FormRow::new("Region")
                .child(match &config.region {
                    Some(r) => Note::new(model::describe(r), Tone::Normal),
                    None => Note::new(w.no_region, Tone::Negative),
                })
                .into_any_element(),
        );

        let buttons = if s.picking == Some(watch) {
            ButtonRow::new()
                .button(
                    Button::new((w.id, 2usize), "Apply")
                        .primary()
                        .on_click(|_, _, _| picker_send(true)),
                )
                .button(
                    Button::new((w.id, 3usize), "Cancel").on_click(|_, _, _| picker_send(false)),
                )
                .trailing(HelpIcon::new((w.id, 6usize), w.picking_help))
        } else {
            let set = if config.region.is_some() {
                "Change Region…"
            } else {
                "Set Region…"
            };
            ButtonRow::new()
                .button(
                    // One picker at a time.
                    Button::new((w.id, 4usize), set)
                        .disabled(s.picking.is_some())
                        .on_click(self.on(move |s, cx| s.pick(watch, cx))),
                )
                .button(
                    Button::new((w.id, 5usize), "Save Snapshot")
                        .on_click(self.on(move |s, cx| s.snapshot(watch, cx))),
                )
        };
        out.push(buttons.into_any_element());
        if s.picking == Some(watch) {
            out.push(Note::new(w.picking, Tone::Secondary).into_any_element());
        }
        if let Some((_, n)) = s.note.as_ref().filter(|(at, _)| *at == watch) {
            out.push(
                match n {
                    Ok(m) => Note::new(m.clone(), Tone::Positive),
                    Err(e) => Note::new(e.clone(), Tone::Negative),
                }
                .into_any_element(),
            );
        }
        out
    }

    /// A watcher's clients: character, system and what it sees, in
    /// words and colour. Off, what they last showed is stale: nothing.
    fn clients(&self, s: &Threats, watch: Watch, window: &Window, cx: &App) -> Vec<AnyElement> {
        let on = model::settings(self.shared.config(cx), watch).enabled || s.picking == Some(watch);
        let lines = match watch {
            Watch::Local => &s.seen.local,
            Watch::Grid => &s.seen.grid,
        };
        let mut out = vec![GroupHeader::new("Clients").into_any_element()];
        if !on {
            out.push(
                Note::new(
                    "Turn the watch on to see what it finds in each client.",
                    Tone::Secondary,
                )
                .into_any_element(),
            );
        } else if lines.is_empty() {
            out.push(Note::new("No EVE client frames yet.", Tone::Secondary).into_any_element());
        } else {
            let t = tokens(window, cx);
            out.push(
                list_row(
                    SharedString::from(format!("{watch:?}-clients")),
                    ["Character".into(), "System".into(), "Status".into()],
                    [color(t.text_secondary); 3],
                )
                .text_size(text::DETAIL)
                .into_any_element(),
            );
            out.extend(lines.iter().enumerate().map(|(i, l)| {
                let id = SharedString::from(format!("{watch:?}-client-{i}"));
                client_row(id, l, window, cx)
            }));
        }
        out
    }

    fn local_section(&self, s: &Threats, window: &Window, cx: &App) -> Section {
        Section::new(LOCAL.title)
            .subtitle(LOCAL.subtitle)
            .help(LOCAL.help)
            .children(self.controls(s, Watch::Local, cx))
            .children(self.clients(s, Watch::Local, window, cx))
    }

    fn grid_section(&self, s: &Threats, window: &Window, cx: &App) -> Section {
        Section::new(GRID.title)
            .subtitle(GRID.subtitle)
            .help(GRID.help)
            .children(self.controls(s, Watch::Grid, cx))
            .children(self.tabs(s, window, cx))
            .children(self.clients(s, Watch::Grid, window, cx))
    }

    /// The overview's tabs, as set up when the region was applied, left
    /// to right: each with its label, name, Alert, and the clients where
    /// it is selected now.
    fn tabs(&self, s: &Threats, window: &Window, cx: &App) -> Vec<AnyElement> {
        let config = &self.shared.config(cx).grid_scan;
        let t = tokens(window, cx);
        let mut out = vec![div()
            .flex()
            .items_center()
            .gap(size::S8)
            .pt(size::S12)
            .pb(size::S4)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child("Tabs")
            .child(HelpIcon::new("tabs-help", TABS_HELP))
            .into_any_element()];
        if !model::tabs_set_up(config) {
            out.push(
                Note::new(
                    "The tabs aren't set up: Change Region…, with the overview's tabs in the \
                     box and one of them selected, then Apply.",
                    Tone::Negative,
                )
                .into_any_element(),
            );
        }
        for (i, (tab, (input, _))) in config.tabs.iter().zip(&self.names).enumerate() {
            let look = match s.pictures.get(&tab.grid) {
                // At its own size: scaled, the text would blur.
                Some(Some(picture)) => img(picture.clone()).flex_none().into_any_element(),
                _ => row()
                    .child(div().flex_none().size(size::CHECKBOX).bg(tab_colour(tab)))
                    .child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text))
                            .child(format!("Tab {}", i + 1)),
                    )
                    .into_any_element(),
            };
            let state = self.state.clone();
            let selected = s.seen.selected_in.get(&i).filter(|n| !n.is_empty());
            out.push(
                div()
                    .flex()
                    .items_start()
                    // The label where form rows have theirs, level with
                    // the name when the note wraps under it.
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .h(size::FORM_ROW)
                            .w(size::LABEL_COLUMN)
                            .pr(size::S12)
                            .overflow_hidden()
                            .child(look),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            // The name and Alert on one form row...
                            .child(
                                row()
                                    .min_h(size::FORM_ROW)
                                    .child(
                                        div().flex_1().min_w(size::FIELD_MIN).child(
                                            TextInput::new(input).placeholder(format!(
                                                "Name in alerts (Tab {})",
                                                i + 1
                                            )),
                                        ),
                                    )
                                    .child(
                                        Checkbox::new(("tab-alert", i))
                                            .label("Alert")
                                            .checked(tab.alert)
                                            .on_change(move |on, _, cx| {
                                                state.update(cx, |s, cx| s.set_tab_alert(i, on, cx))
                                            }),
                                    ),
                            )
                            // ...and where the tab is selected under it.
                            .children(selected.map(|names| {
                                Note::new(
                                    format!("Selected in {}", names.join(", ")),
                                    Tone::Positive,
                                )
                                .dense()
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}

/// An overview tab's label colour, as EVE drew it (data, not a theme
/// colour).
fn tab_colour(tab: &OverviewTab) -> Hsla {
    let [r, g, b] = tab.colour.map(|c| f32::from(c) / f32::from(u8::MAX));
    gpui::Rgba { r, g, b, a: 1. }.into()
}

/// A line of the clients' list: character, system and status, each in
/// its colour; the status wraps.
fn list_row(
    id: impl Into<gpui::ElementId>,
    cells: [SharedString; 3],
    colours: [Hsla; 3],
) -> gpui::Stateful<gpui::Div> {
    let [name, system, seen] = cells;
    let [name_colour, system_colour, seen_colour] = colours;
    div()
        .id(id)
        .flex()
        .items_start()
        .gap(size::S8)
        .child(
            div()
                .w(relative(0.35))
                .flex_none()
                .min_w_0()
                .text_color(name_colour)
                .child(Truncated::new("name", name)),
        )
        .child(
            div()
                .w(relative(0.2))
                .flex_none()
                .min_w_0()
                .text_color(system_colour)
                .child(Truncated::new("system", system)),
        )
        .child(div().flex_1().min_w_0().text_color(seen_colour).child(seen))
}

fn client_row(id: SharedString, l: &ClientLine, window: &Window, cx: &App) -> AnyElement {
    let t = tokens(window, cx);
    let seen = match l.tone {
        Tone::Normal => t.text,
        Tone::Secondary => t.text_secondary,
        Tone::Positive => t.positive,
        Tone::Negative => t.negative,
    };
    list_row(
        id,
        [
            l.name.clone().into(),
            l.system.clone().into(),
            l.seen.clone().into(),
        ],
        [color(t.text), color(t.text_secondary), color(seen)],
    )
    .text_size(text::BODY)
    .into_any_element()
}

impl Render for ThreatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let s = state.read(cx);
        column(size::SECTION_GAP)
            .when(s.seen.paused, |d| d.child(self.paused()))
            .child(self.local_section(s, window, cx))
            .child(self.grid_section(s, window, cx))
    }
}
