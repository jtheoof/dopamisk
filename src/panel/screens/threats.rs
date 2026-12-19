//! The Threats screen: the regions of the Local and grid scan watchers
//! (set by dragging a box over an EVE client, see `local_scan::picker`),
//! the overview's tabs, and what the watchers see in each client right
//! now. What to do about it is for the alerts to say.
//!
//! [`Regions`], which other screens share, holds what the scanner last
//! showed, the open box and the last note. [`ThreatsView`] holds the tab
//! name inputs and draws the screen. What it shows is worked out in
//! `model`, without widgets.

pub mod model;
mod regions;

use gpui::{
    div, img, prelude::*, relative, AnyElement, App, Context, Div, Entity, FocusHandle, Hsla,
    IntoElement, Render, SharedString, Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::config::OverviewTab;
use crate::local_scan::{self, Watch};
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, icons, row, set_text, Beta, Button, ButtonRow, Checkbox, FormRow, GroupHeader,
    HelpIcon, InputEvent, InputState, Link, Note, Section, TextInput, Tone, Truncated,
};
use crate::panel::layer;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::{self, UiRequest};
use model::ClientLine;
use regions::picker_send;
pub use regions::Regions;

/// The words of one watcher's section.
struct Words {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    help: &'static str,
    /// What looking them up adds.
    names: &'static str,
    no_region: &'static str,
    picking: &'static str,
    picking_help: &'static str,
}

const LOCAL: Words = Words {
    id: "local",
    title: "Local Threats",
    subtitle: "Counts the hostiles in Local.",
    help: "Watches the Local member list of every EVE client, even in the background, \
           and counts the red, orange, yellow and teal \
           flags (war, bad or terrible standing, criminal, suspect, low security \
           status, no standing, limited engagement). An In-Game Threat alert goes off once per system, \
           and again when more arrive. Neutral standing is white and isn't counted: give it a colour in the \
           overview settings to count neutrals too.",
    names: "Shows their names, corporations and how dangerous they are.",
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
    subtitle: "Counts what the overview lists.",
    help: "Watches the overview of every EVE client, even in the background, about once a \
           second, and counts its entries: ships or rats, whatever their colour. An In-Game \
           Threat alert goes off when it lists more than before, once for the clients on one \
           grid. Only while a tab ticked Alert below is selected (the first tab, e.g. Combat, \
           when none is): on any other tab it waits.",
    names: "Shows their names, ships and how dangerous they are.",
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
     overview, then adds who they are to the alert's notification as it's found out. \
     The names and the pilots' IDs go to EVE's public servers, and the IDs to zKillboard. Your \
     own characters are never looked up. The region has to hold the names: in Local's compact \
     list, or the overview's Name and Type columns.\n\n\
     Beta: it can't read names yet with EVE's UI Scaling at anything but 100%, on a screen \
     that's scaled, or in Local's list with portraits. The alerts themselves don't wait for names, nor need them.";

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
    visible: bool,
}

impl Screen for Threats {
    const TITLE: &'static str = "Threats";
    const ICON: IconName = icons::THREATS;
    type View = ThreatsView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Threats {
            shared: shared.clone(),
            visible: false,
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
        let watches = visible.then(|| Watch::ALL.to_vec());
        (self.shared.regions).update(cx, |r, cx| r.shown(Self::TITLE, watches, cx));
    }

    fn request(&mut self, request: &UiRequest, cx: &mut Context<Self>) {
        if let UiRequest::RegionPicked(watch, region) = request {
            (self.shared.regions).update(cx, |r, cx| r.picked(*watch, *region, cx));
        }
    }
}

impl Threats {
    fn set_names(&mut self, watch: Watch, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| model::settings_mut(c, watch).names = on);
        self.shared.regions.update(cx, |r, cx| {
            r.forget_unnamed(watch);
            r.refresh(cx);
        });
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
}

/// The pause the threat toggle hotkey set, with a way out.
pub fn paused(shared: &Shared) -> AnyElement {
    let regions = shared.regions.clone();
    // What's wrong first, then the way out.
    row()
        .child(Note::new(
            "Threat watch is paused (hotkey): no captures, no alerts.",
            Tone::Negative,
        ))
        .child(
            ButtonRow::new().button(
                Button::new("resume", "Resume")
                    .on_click(move |_, _, cx| regions.update(cx, |r, cx| r.resume(cx))),
            ),
        )
        .into_any_element()
}

/// Where the keyboard goes when a screen's box opens, and when it closes.
pub struct Focuses {
    apply: FocusHandle,
    region: [FocusHandle; 2],
    /// The box, when it was last looked at.
    picking: Option<Watch>,
}

impl Focuses {
    pub fn new(shared: &Shared, cx: &mut App) -> Self {
        Focuses {
            apply: cx.focus_handle(),
            region: [cx.focus_handle(), cx.focus_handle()],
            picking: shared.regions.read(cx).picking,
        }
    }

    /// To be called as the regions change. `shows`: whether `screen` has
    /// the watcher's buttons in sight.
    pub fn follow(
        &mut self,
        shared: &Shared,
        screen: &str,
        shows: impl Fn(Watch) -> bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let regions = shared.regions.read(cx);
        let (now, from) = (regions.picking, regions.from);
        let before = std::mem::replace(&mut self.picking, now);
        let changed = now.or(before).filter(|_| now != before);
        // The other screen's box isn't a reason to take the keyboard.
        let Some(watch) = changed.filter(|w| from == screen && shows(*w)) else {
            return;
        };
        let to = match now {
            Some(_) => &self.apply,
            None => &self.region[usize::from(watch == Watch::Grid)],
        };
        let to = to.clone();
        // Once it's there.
        window.on_next_frame(move |window, cx| to.focus(window, cx));
    }
}

/// Whether who they are is looked up, with what it does and what's in the
/// way.
pub fn names_row(
    shared: &Shared,
    watch: Watch,
    on: bool,
    set: impl Fn(bool, &mut App) + 'static,
    below: Vec<AnyElement>,
    cx: &App,
) -> Div {
    let w = words(watch);
    let shows = layer::screens(cx).read(cx).supported() != Some(false);
    let names = Checkbox::new((w.id, 7usize))
        .label("Look Up Who They Are")
        .checked(on && shows)
        .disabled(!shows)
        .on_change(move |on, _, cx| set(on, cx));
    let cant = "Alerts can't show names on this desktop.";
    let cant = (!shows).then(|| Note::new(cant, Tone::Secondary).dense());
    let looked_up = on && shows && model::settings(shared.config(cx), watch).names;
    let unnamed = shared.regions.read(cx).seen.unnamed[usize::from(watch == Watch::Grid)];
    let unnamed = unnamed.filter(|_| looked_up);
    column(size::S4)
        .child(
            row()
                .child(names)
                .child(Beta)
                .child(HelpIcon::new((w.id, 8usize), NAMES_HELP)),
        )
        .child(
            // Under the label.
            column(size::S2)
                .pl(size::S24)
                .child(Note::new(w.names, Tone::Secondary).dense())
                .children(cant)
                .children(unnamed.map(|why| Note::new(why, Tone::Negative).dense()))
                .children(below),
        )
}

/// What to do with the open box.
pub fn picking(watch: Watch) -> &'static str {
    words(watch).picking
}

/// To set where `watch` looks: a button for the box, or while it's open
/// those that apply or close it. `screen`: the one they're on, by its
/// title. There are none where the box can't be opened, but words.
pub fn region_buttons(
    shared: &Shared,
    watch: Watch,
    screen: &'static str,
    focuses: &Focuses,
    cx: &App,
) -> ButtonRow {
    let w = words(watch);
    let (picking, paused) = {
        let regions = shared.regions.read(cx);
        (regions.picking, regions.seen.paused)
    };
    if picking == Some(watch) {
        // In a form, what goes on is the primary one.
        let apply =
            Button::new((w.id, 2usize), "Apply Region").on_click(|_, _, _| picker_send(true));
        let apply = match screen == Threats::TITLE {
            true => apply.primary(),
            false => apply,
        };
        let apply = apply.focus(&focuses.apply);
        let close =
            Button::new((w.id, 3usize), "Close the Box").on_click(|_, _, _| picker_send(false));
        return ButtonRow::new()
            .button(apply)
            .button(close)
            .trailing(HelpIcon::new((w.id, 6usize), w.picking_help));
    }
    if !local_scan::can_pick() {
        let why = "Setting a region only works on Hyprland for now.";
        // Without one, it's what's in the way.
        let tone = match model::settings(shared.config(cx), watch).has_region() {
            true => Tone::Secondary,
            false => Tone::Negative,
        };
        return ButtonRow::new().trailing(Note::new(why, tone));
    }
    let set = match model::settings(shared.config(cx), watch).has_region() {
        true => "Change Region…",
        false => "Set Region…",
    };
    let regions = shared.regions.clone();
    let set = Button::new((w.id, 4usize), set)
        // One box at a time, and none that can't see anything.
        .disabled(picking.is_some() || paused)
        .focus(&focuses.region[usize::from(watch == Watch::Grid)])
        .on_click(move |_, _, cx| regions.update(cx, |r, cx| r.pick(watch, screen, cx)));
    ButtonRow::new().button(set)
}

pub struct ThreatsView {
    state: Entity<Threats>,
    shared: Shared,
    /// A name input per overview tab, left to right.
    names: Vec<(Entity<InputState>, Subscription)>,
    focuses: Focuses,
    _subs: Vec<Subscription>,
}

impl ThreatsView {
    fn new(
        state: Entity<Threats>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
            cx.observe_in(&shared.regions, window, |this, _, window, cx| {
                let visible = this.state.read(cx).visible;
                let (shared, title) = (&this.shared, Threats::TITLE);
                this.focuses.follow(shared, title, |_| visible, window, cx);
                cx.notify();
            }),
        ];
        let mut view = ThreatsView {
            state,
            shared: shared.clone(),
            names: Vec::new(),
            focuses: Focuses::new(shared, cx),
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
    /// A click handler calling `f` on the regions.
    fn on(
        &self,
        f: impl Fn(&mut Regions, &mut Context<Regions>) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let regions = self.shared.regions.clone();
        move |_, _, cx| regions.update(cx, |s, cx| f(s, cx))
    }

    /// Whether one is told of what a watcher sees, its names, its region
    /// with the buttons to set it, and the last note.
    fn controls(&self, s: &Regions, watch: Watch, cx: &App) -> Vec<AnyElement> {
        let w = words(watch);
        let config = model::settings(self.shared.config(cx), watch);
        let blocked = local_scan::blocked().is_some();
        let told = model::told(self.shared.config(cx), watch, blocked);
        let act = match told.is_none {
            true => Button::new((w.id, 0usize), "New Alert…").on_click(move |_, _, _| {
                panel_bridge::request(UiRequest::NewThreatAlert(watch));
            }),
            false => Button::new((w.id, 0usize), "Open Alerts")
                .on_click(|_, _, cx| show_screen("Alerts", cx)),
        };
        let mut out = vec![column(size::S8)
            .items_start()
            .pb(size::S8)
            .child(Note::new(told.says, told.tone))
            .child(act)
            .into_any_element()];

        let state = self.state.clone();
        let set = move |on, cx: &mut App| state.update(cx, |s, cx| s.set_names(watch, on, cx));
        let shows = layer::screens(cx).read(cx).supported() != Some(false);
        let without = model::without_names(self.shared.config(cx), watch);
        let without = without.filter(|_| shows).map(|says| {
            let edit = Link::to((w.id, 9usize), "Edit Alert", move |_| {
                panel_bridge::request(UiRequest::EditThreatAlert(watch));
            });
            let edit = match self.shared.config(cx).alerts.threats(watch).count() {
                1 => edit,
                _ => edit.tip("Opens the first of them"),
            };
            [
                Note::new(says, Tone::Normal).dense().into_any_element(),
                div()
                    .flex()
                    .text_size(text::BODY)
                    .child(edit)
                    .into_any_element(),
            ]
        });
        let below = without.into_iter().flatten().collect();
        out.push(
            names_row(&self.shared, watch, config.names, set, below, cx)
                .pb(size::S8)
                .into_any_element(),
        );

        let is_on = (self.shared.config(cx).alerts.threats(watch))
            .next()
            .is_some();
        out.push(
            FormRow::new("Region")
                .child(match &config.region {
                    Some(r) => Note::new(model::describe(r), Tone::Normal),
                    // Who doesn't want it isn't to see red for ever.
                    None if !is_on => Note::new(w.no_region, Tone::Secondary),
                    None => Note::new(w.no_region, Tone::Negative),
                })
                .into_any_element(),
        );

        let mut buttons = region_buttons(&self.shared, watch, Threats::TITLE, &self.focuses, cx);
        if s.picking != Some(watch) {
            buttons = buttons.button(
                Button::new((w.id, 5usize), "Save Snapshot")
                    .on_click(self.on(move |s, cx| s.snapshot(watch, cx))),
            );
        }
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
    /// words and colour.
    fn clients(&self, s: &Regions, watch: Watch, window: &Window, cx: &App) -> Vec<AnyElement> {
        let lines = match watch {
            Watch::Local => &s.seen.local,
            Watch::Grid => &s.seen.grid,
        };
        let mut out = vec![GroupHeader::new("Clients").into_any_element()];
        if !model::settings(self.shared.config(cx), watch).has_region() && s.picking != Some(watch)
        {
            let note = "What's seen in each client shows here once the region is set.";
            out.push(Note::new(note, Tone::Secondary).into_any_element());
        } else if lines.is_empty() {
            out.push(
                Note::new("No EVE client is in sight yet.", Tone::Secondary).into_any_element(),
            );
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

    fn subtitle(&self, watch: Watch, cx: &App) -> String {
        let alerts = &self.shared.config(cx).alerts;
        let says = words(watch).subtitle;
        match alerts.threats(watch).next() {
            Some(_) => says.into(),
            // Only to see whether it works.
            None => format!("{says} Watched while this screen is open."),
        }
    }

    fn local_section(&self, s: &Regions, window: &Window, cx: &App) -> Section {
        Section::new(LOCAL.title)
            .subtitle(self.subtitle(Watch::Local, cx))
            .help(LOCAL.help)
            .children(self.controls(s, Watch::Local, cx))
            .children(self.clients(s, Watch::Local, window, cx))
    }

    fn grid_section(&self, s: &Regions, window: &Window, cx: &App) -> Section {
        Section::new(GRID.title)
            .subtitle(self.subtitle(Watch::Grid, cx))
            .help(GRID.help)
            .children(self.controls(s, Watch::Grid, cx))
            .children(self.tabs(s, window, cx))
            .children(self.clients(s, Watch::Grid, window, cx))
    }

    /// The overview's tabs, as set up when the region was applied, left
    /// to right: each with its label, name, Alert, and the clients where
    /// it is selected now.
    fn tabs(&self, s: &Regions, window: &Window, cx: &App) -> Vec<AnyElement> {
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
        if config.has_region() && !model::tabs_set_up(config) {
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
        let regions = self.shared.regions.clone();
        let s = regions.read(cx);
        column(size::SECTION_GAP)
            .children(local_scan::blocked().map(|why| Note::new(why, Tone::Negative)))
            .when(s.seen.paused, |d| d.child(paused(&self.shared)))
            .child(self.local_section(s, window, cx))
            .child(self.grid_section(s, window, cx))
    }
}
