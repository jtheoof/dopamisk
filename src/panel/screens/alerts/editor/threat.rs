//! The details of an alert for threats: what's watched, and where that is
//! in the EVE window, with the same box as the Threats screen's.

use gpui::{div, prelude::*, AnyElement, Context, Window};

use super::super::draft::{already, Draft};
use super::super::popup::Popups;
use super::super::Alerts;
use super::Editor;
use crate::local_scan::{self, Watch};
use crate::panel::app::show_screen;
use crate::panel::kit::{column, row, Beta, HelpIcon, Link, Note, Section, Tone};
use crate::panel::screens::threats::{self, model};
use crate::panel::screens::Screen;
use crate::panel::theme::{size, text};

/// The most clients listed under what's watched.
const CLIENTS: usize = 4;

const LOCAL_HELP: &str = "Counts red, orange, yellow and teal flags in Local. Neutrals are white \
                          and aren't counted, unless you give them a colour in EVE's overview \
                          settings.";
const GRID_HELP: &str = "Counts ships and rats alike, whatever their colour, while a tab that \
                         alerts is selected.";

const NAMES_HELP: &str =
    "Reads the names of those an alert is about from the client's picture, and the ships on the \
     overview, then adds who they are to the alert's notification as it's found out. \
     The names and the pilots' IDs go to EVE's public servers, and the IDs to zKillboard. Your \
     own characters are never looked up. The region has to hold the names: in Local's compact \
     list, or the overview's Name and Type columns.\n\n\
     Beta: it can't read names yet with EVE's UI Scaling at anything but 100%, on a screen \
     that's scaled, or in Local's list with portraits. The alerts themselves don't wait for names, nor need them.";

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
                    .children(self.watched(watch, cx));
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
    fn watched(&self, watch: Watch, cx: &Context<Self>) -> Vec<AnyElement> {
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
        out
    }

    /// Under Show a Notification: whether who they are is looked up, for
    /// all that it watches. Saved with the alert: the names are sent to
    /// others' servers.
    pub(super) fn names(&self, d: &Draft, cx: &Context<Self>) -> Option<AnyElement> {
        if d.watches().is_empty() || !d.does().popup {
            return None;
        }
        let shows = Popups::supported(cx) != Some(false);
        let names = self
            .flag("Look Up Who They Are", d.threat.names && shows, |d, on| {
                d.threat.names = on
            })
            .disabled(!shows);
        let cant = "Alerts can't show names on this desktop.";
        let says = match d.watches().contains(&Watch::Grid) {
            _ if !shows => cant,
            true => "Their names, ships and how dangerous they are.",
            false => "Their names, corporations and how dangerous they are.",
        };
        // Of this alert as it was saved, if it's on: why is on Threats.
        let alerts = &self.shared.config(cx).alerts;
        let original = d.original.as_ref().filter(|r| r.looks_up());
        let is_on = |w| original.is_some_and(|o| alerts.threats(w).any(|r| r.same(o)));
        let unnamed = self.shared.regions.read(cx).seen.unnamed;
        let unread = |w: &Watch| unnamed[index(*w)].is_some() && is_on(*w);
        let unread = shows && d.threat.names && d.watches().iter().any(unread);
        let unread = unread.then(|| {
            let says = "The last names couldn't be read.";
            let why = Link::to("unread", "See Why on Threats", |cx| {
                show_screen("Threats", cx)
            });
            row()
                .child(Note::new(says, Tone::Negative).dense())
                .child(div().text_size(text::BODY).child(why))
        });
        let row = row()
            .child(names)
            .child(Beta)
            .child(HelpIcon::new("names-help", NAMES_HELP));
        let under = column(size::S2)
            .pl(size::S24)
            .child(Note::new(says, Tone::Secondary).dense())
            .children(unread);
        let all = column(size::S4).pl(size::NESTED_INDENT).pb(size::S8);
        Some(all.child(row).child(under).into_any_element())
    }
}
