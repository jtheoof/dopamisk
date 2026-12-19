//! The details of an alert for threats: what's watched, and where that is
//! in the EVE window, with the same box as the Threats screen's.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};

use super::super::draft::{already, Draft};
use super::super::popup::Popups;
use super::super::Alerts;
use super::Editor;
use crate::local_scan::{self, Watch};
use crate::panel::app::show_screen;
use crate::panel::kit::{column, row, Beta, Checkbox, HelpIcon, Link, Note, Section, Tone};
use crate::panel::screens::threats::{self, model};
use crate::panel::screens::{Screen, Shared};
use crate::panel::theme::{size, text};

/// The most clients listed under what's watched.
const CLIENTS: usize = 4;

const LOCAL_HELP: &str = "Counts red, orange, yellow and teal flags in Local. Neutrals are white \
                          and aren't counted, unless you give them a colour in EVE's overview \
                          settings.";
const GRID_HELP: &str = "Counts ships and rats alike, whatever their colour, while a tab that \
                         alerts is selected.";

/// The one of a pair, Local's first.
pub fn index(watch: Watch) -> usize {
    usize::from(watch == Watch::Grid)
}

impl Editor {
    /// The box opened or closed, or what's seen changed.
    pub(super) fn regions_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let watched = self.state.read(cx).watched();
        let shows = |w| watched.contains(&w);
        self.focuses
            .follow(&self.shared, Alerts::TITLE, shows, window, cx);
        cx.notify();
    }

    pub(super) fn threat(&self, d: &Draft, cx: &Context<Self>) -> Vec<AnyElement> {
        let regions = self.shared.regions.read(cx);
        let mut section = Section::new("What Is Seen")
            .subtitle("Any one of these sets it off.")
            .children(self.rows_start(d));
        for (watch, label, help) in [
            (Watch::Local, "A Hostile in Local", LOCAL_HELP),
            (Watch::Grid, "Something New on the Overview", GRID_HELP),
        ] {
            let ticked = d.threat.of.contains(&watch);
            let check = self.check(label, watch, &d.threat.of, |d| &mut d.threat.of);
            let check = row()
                .child(check)
                .child(HelpIcon::new((label, 1usize), help));
            section = section.child(check).when(ticked, |s| {
                let under = column(size::S8)
                    .pl(size::S24)
                    .pt(size::S4)
                    .pb(size::S16)
                    .children(self.watched(d, watch, cx));
                s.child(under)
            });
        }
        let already = already(&self.shared.config(cx).alerts, d);
        let already = already.map(|(rule, of)| {
            let (state, rule) = (self.state.clone(), rule.clone());
            let edit = Link::to("already", "Edit It", move |cx| {
                state.update(cx, |s, cx| s.edit_instead(&rule, cx));
            });
            let says = format!("You already have an alert for {}.", model::names(&of));
            row()
                .pt(size::S8)
                .child(Note::new(says, Tone::Normal).dense())
                .child(div().text_size(text::BODY).child(edit))
        });
        let blocked = local_scan::blocked().map(|why| Note::new(why, Tone::Negative));
        let paused = regions.seen.paused.then(|| threats::paused(&self.shared));
        let top = column(size::S16)
            .children(blocked)
            .children(paused)
            .child(section.children(already));
        vec![top.into_any_element()]
    }

    /// What's known of where `watch` looks and what it sees, and what can
    /// be done about it.
    fn watched(&self, d: &Draft, watch: Watch, cx: &Context<Self>) -> Vec<AnyElement> {
        let (config, regions) = (self.shared.config(cx), self.shared.regions.read(cx));
        let settings = model::settings(config, watch);
        let has_region = settings.has_region();
        let mut out = Vec::new();
        let mut lines_of = Vec::new();
        let mut say = |note: Note| lines_of.push(note.dense());
        let note = regions.note.as_ref().filter(|(of, _)| *of == watch);
        let problem = note.and_then(|(_, said)| said.as_ref().err());
        let has_problem = problem.is_some();
        if regions.picking == Some(watch) {
            say(Note::new(threats::picking(watch), Tone::Normal));
        } else if !has_region && !local_scan::can_pick() {
            // The reason is all there is, in the buttons' place.
        } else if !has_region {
            say(Note::new(
                match watch {
                    Watch::Local => "Show Dopamisk where Local's member list is in the EVE window.",
                    Watch::Grid => "Show Dopamisk where the overview is in the EVE window.",
                },
                Tone::Negative,
            ));
        } else if model::lacks(config, watch).is_some() && has_problem {
            // It's the same one.
        } else if model::lacks(config, watch).is_some() {
            say(Note::new(
                "The overview's tabs aren't set up: have them in the box, with one selected.",
                Tone::Negative,
            ));
        } else if !regions.seen.paused && local_scan::blocked().is_none() {
            let lines = match watch {
                Watch::Local => &regions.seen.local,
                Watch::Grid => &regions.seen.grid,
            };
            if lines.is_empty() {
                say(Note::new("No EVE client is in sight yet.", Tone::Secondary));
            }
            for line in lines.iter().take(CLIENTS) {
                say(Note::new(
                    format!("{}: {}", line.name, line.seen),
                    line.tone,
                ));
            }
            if lines.len() > CLIENTS {
                let more = format!("And {} more.", lines.len() - CLIENTS);
                say(Note::new(more, Tone::Secondary));
            }
        }
        if let Some(problem) = problem {
            say(Note::new(problem.clone(), Tone::Negative));
        }
        // Those of a list close together.
        out.push(column(size::S2).children(lines_of).into_any_element());
        if watch == Watch::Grid && model::tabs_set_up(settings) {
            let tabs = Note::new(model::tabs_that_alert(settings), Tone::Secondary).dense();
            out.push(tabs.into_any_element());
            let choose = Link::to("tabs", "Choose Tabs on the Threats Screen", |cx| {
                show_screen("Threats", cx)
            });
            let choose = div().flex().text_size(text::BODY).child(choose);
            out.push(choose.into_any_element());
        }
        if local_scan::blocked().is_none() {
            let (shared, title) = (&self.shared, Alerts::TITLE);
            let buttons = threats::region_buttons(shared, watch, title, &self.focuses, cx);
            out.push(buttons.into_any_element());
        }
        out.push(names(&self.state, d, watch, &self.shared, cx));
        out
    }
}

/// Whether who they are is looked up. It's saved with the alert: they're
/// sent to others' servers.
fn names(state: &Entity<Alerts>, d: &Draft, watch: Watch, shared: &Shared, cx: &App) -> AnyElement {
    let i = index(watch);
    let cards = Popups::supported(cx) != Some(false);
    let state = state.clone();
    let check = Checkbox::new(("names", i))
        .label("Look Up Who They Are")
        .checked(d.names[i] && cards)
        .disabled(!cards)
        .on_change(move |on, _, cx| {
            state.update(cx, |s, cx| s.change(|d| d.names[i] = on, cx));
        });
    let help = HelpIcon::new(("names-help", i), threats::NAMES_HELP);
    let on_none = (!cards).then(|| {
        let why = "Dopamisk can't show its own notifications on this desktop, so it can't add \
                   names.";
        Note::new(why, Tone::Secondary).dense()
    });
    let unnamed = shared.regions.read(cx).seen.unnamed[i];
    let unnamed = unnamed.filter(|_| cards && model::settings(shared.config(cx), watch).names);
    let unnamed = unnamed.map(|why| Note::new(SharedString::from(why), Tone::Negative).dense());
    column(size::S4)
        .child(row().child(check).child(Beta).child(help))
        .children(on_none)
        .children(unnamed)
        .into_any_element()
}
