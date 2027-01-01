//! The details of an alert for threats: what's watched, and where that is
//! in the EVE window, with the same box as the Threats screen's.

use gpui::{div, prelude::*, AnyElement, Context, Window};

use super::super::draft::{already, Draft, Sort};
use super::super::popup::Popups;
use super::super::Alerts;
use super::{Editor, LOGS_HELP};
use crate::alerts::rules::Happening;
use crate::local_scan::{self, Watch};
use crate::panel::app::show_screen;
use crate::panel::kit::{column, row, Beta, HelpIcon, Link, Note, Radios, Section, Tone};
use crate::panel::screens::threats::{self, model};
use crate::panel::screens::Screen;
use crate::panel::theme::{size, text};

const LOCAL_HELP: &str = "Counts red, orange, yellow and teal flags in Local. Neutrals are white \
                          and aren't counted, unless you give them a colour in EVE's overview \
                          settings.";
const GRID_HELP: &str = "Counts ships, and rats if they're ticked, whatever their colour, while a \
                         tab that alerts is selected.";
const RATS_HELP: &str =
    "Needs EVE in English, at 100% UI Scaling, and the overview's Name and Type columns.";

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

    pub(super) fn threat(&self, d: &Draft, narrow: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        // One that's changed is of the other sort: this one has its page.
        let sorts = d.is_new().then(|| self.sorts(d, cx));
        // The ticks are there to be seen, whichever is chosen.
        let off = d.is_new() && d.is_tackled();
        let list: fn(&mut Draft) -> &mut Vec<Happening> = |d| {
            d.sort = Some(Sort::Any);
            &mut d.threat.happens.of
        };
        let had = Self::had(d, |h| h == Happening::Scrambled);
        let happenings = Happening::THREATS.iter().chain(&had);
        let mut ticks = div()
            .flex()
            .flex_col()
            .when(d.is_new(), |ticks| ticks.pl(size::S24))
            .children(happenings.map(|h| self.happening(*h, d, off, narrow, list)));
        for (watch, label, help) in [
            (Watch::Local, "A Hostile in Local", LOCAL_HELP),
            (Watch::Grid, "Something New on the Overview", GRID_HELP),
        ] {
            let ticked = !off && d.threat.of.contains(&watch);
            let check = self.ticks(label, watch, &d.threat.of, |d| {
                d.sort = Some(Sort::Any);
                &mut d.threat.of
            });
            let check = row()
                .child(check.disabled(off))
                .child(HelpIcon::new((label, 1usize), help));
            ticks = ticks.child(check).when(ticked, |s| {
                let mut watched = self.watched(watch, cx);
                if watch == Watch::Grid {
                    watched.extend(self.rats(d, cx));
                }
                let under = column(size::S8).pl(size::S24).pt(size::S4).pb(size::S16);
                s.when(!watched.is_empty(), |s| s.child(under.children(watched)))
            });
        }
        let section = Section::new("What Threat")
            .help(LOGS_HELP)
            .when(!d.is_new(), |s| {
                s.subtitle("Any one of these sets it off, for any of your characters.")
            })
            .children(self.rows_start(d))
            .children(sorts)
            .child(ticks)
            .children(self.beside_tackled(&had, cx));
        let whom = self.by_whom(d, narrow).filter(|_| !off);
        let whom = whom.map(|rows| Section::new("By Whom").children(rows).into_any_element());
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
        // The game's logs tell of the others.
        let watches = !off && !d.threat.of.is_empty();
        let blocked = local_scan::blocked().filter(|_| watches);
        let blocked = blocked.map(|why| Note::new(why, Tone::Negative));
        let top = column(size::S16)
            // In line with what's under the bar.
            .children(blocked.map(|note| div().px(size::S8).child(note)))
            .child(section.children(already));
        [top.into_any_element()].into_iter().chain(whom).collect()
    }

    /// Tackled, which is an alert of its own, or any of the others.
    fn sorts(&self, d: &Draft, cx: &Context<Self>) -> Radios {
        let there = self.shared.config(cx).alerts.tackled.is_there();
        let tackled = match there {
            true => {
                let state = self.state.clone();
                let edit = Link::to("edit-tackled", "Edit It", move |cx| {
                    state.update(cx, |s, cx| s.edit_tackled_instead(cx));
                });
                row()
                    .child(Note::new("You have this one already.", Tone::Secondary).dense())
                    .child(div().text_size(text::BODY).child(edit))
                    .into_any_element()
            }
            false => {
                let says = "Stays until it ends or you close it, with texts to copy and what to \
                            do. An alert of its own.";
                Note::new(says, Tone::Secondary).dense().into_any_element()
            }
        };
        let any = Note::new("For any of your characters.", Tone::Secondary).dense();
        let state = self.state.clone();
        Radios::new("sort", ["Tackled", "Any of These"])
            .selected(Sort::ALL.iter().position(|s| Some(*s) == d.sort))
            .under([tackled, any.into_any_element()])
            .on_select(move |i, _, cx| {
                state.update(cx, |s, cx| {
                    s.change(|d| d.sort = Some(Sort::ALL[i]), cx);
                });
            })
    }

    /// Whether rats set it off as well.
    fn rats(&self, d: &Draft, cx: &Context<Self>) -> Vec<AnyElement> {
        let counts = !d.threat.no_rats;
        let check = self.flag("Rats", counts, |d, on| d.threat.no_rats = !on);
        let check = row().child(check).child(HelpIcon::new("rats", RATS_HELP));
        let untold = !counts && self.shared.regions.read(cx).seen.rats_untold;
        let untold = untold.then(|| {
            let says = "Rats can't be told apart, so they alert as well.";
            let note = Note::new(says, Tone::Negative).dense();
            div().pl(size::S24).child(note).into_any_element()
        });
        [check.into_any_element()]
            .into_iter()
            .chain(untold)
            .collect()
    }

    /// What `watch` still needs, to be set here. Once it's set up, where
    /// it looks, or what's wrong there: one line for all clients. The rest
    /// is on the Threats screen.
    fn watched(&self, watch: Watch, cx: &Context<Self>) -> Vec<AnyElement> {
        let (config, regions) = (self.shared.config(cx), self.shared.regions.read(cx));
        let settings = model::settings(config, watch);
        let buttons = || {
            let (shared, title) = (&self.shared, Alerts::TITLE);
            threats::region_buttons(shared, watch, title, &self.focuses, cx).into_any_element()
        };
        let says = |note: Note| note.dense().into_any_element();
        if regions.picking == Some(watch) {
            let what = Note::new(threats::picking(watch), Tone::Normal);
            return vec![says(what), buttons()];
        }
        let blocked = local_scan::blocked().is_some();
        if model::lacks(config, watch).is_none() {
            let trouble = regions.seen.trouble[index(watch)].clone();
            let trouble = trouble.filter(|_| !blocked);
            let where_ = match watch {
                // A region may be of one character only, by hand.
                Watch::Local => settings.region.map(|_| "All characters.".into()),
                Watch::Grid => Some(model::on_tabs(settings)),
            };
            let note = match trouble {
                Some(trouble) => Some(Note::new(trouble, Tone::Negative)),
                None => where_.map(|w| Note::new(w, Tone::Secondary)),
            };
            let change = Link::to(("change", index(watch)), "Change in Intel Settings", |cx| {
                show_screen("Threats", cx)
            })
            .focus(self.focuses.region(watch));
            let line = row()
                .children(note.map(says))
                .child(div().text_size(text::BODY).child(change));
            return vec![line.into_any_element()];
        }
        if blocked {
            // Said at the top: it can't be set here.
            return Vec::new();
        }
        let problem = regions.note.as_ref().filter(|(of, _)| *of == watch);
        let problem = problem.and_then(|(_, said)| said.as_ref().err());
        let what = match (problem, watch) {
            (Some(problem), _) => problem,
            // The reason is there, in the button's place.
            _ if !settings.has_region() && !local_scan::can_pick() => "",
            (_, Watch::Local) => "Show Dopamisk where Local's member list is in the EVE window.",
            _ if !settings.has_region() => "Show Dopamisk where the overview is in the EVE window.",
            _ if !local_scan::can_pick() => "The overview's tabs aren't set up.",
            _ => "The overview's tabs aren't set up: have them in the box, with one selected.",
        };
        let what = (!what.is_empty()).then(|| says(Note::new(what.to_string(), Tone::Negative)));
        what.into_iter().chain([buttons()]).collect()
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
        // Of this alert as it was saved, if it's on: why is on the Intel tab.
        let alerts = &self.shared.config(cx).alerts;
        let original = d.original.as_ref().filter(|r| r.looks_up());
        let is_on = |w| original.is_some_and(|o| alerts.threats(w).any(|r| r.same(o)));
        let unnamed = self.shared.regions.read(cx).seen.unnamed;
        let unread = |w: &Watch| unnamed[index(*w)].is_some() && is_on(*w);
        let unread = shows && d.threat.names && d.watches().iter().any(unread);
        let unread = unread.then(|| {
            let says = "The last names couldn't be read.";
            let why = Link::to("unread", "See Why in Intel Settings", |cx| {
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
