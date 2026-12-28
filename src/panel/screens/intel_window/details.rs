//! What's below a system's row once it's open: who's there with what
//! zKillboard makes of them, what each source said word for word, and what
//! can be done about it.
//!
//! What was said is a stranger's: it's drawn as plain text, never as links.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Div, Window};

use super::messages::clock;
use super::model::{self, Says, System};
use super::Drawing;
use crate::config::IntelWindow as Filters;
use crate::eve_data;
use crate::feed::entry::{lost_by, Entry, What};
use crate::intel::follow::Heard;
use crate::intel::kills::Kill;
use crate::intel::popup::Popup;
use crate::intel::source::Source;
use crate::intel::state::Found;
use crate::notifications::card::card;
use crate::notifications::{tidy, Notification, Origin};
use crate::panel::kit::{icons, Button, ButtonRow, Link};
use crate::panel::pilots::Viewer;
use crate::panel::screens::intel_card::{self, Look};
use crate::panel::screens::intel_rows::{part, source_icon};
use crate::panel::screens::{tackled, Shared};
use crate::panel::theme::{color, size, text};
use crate::panel_bridge::{self, UiRequest};

/// The most messages of a source: Messages has them all.
const LAST: usize = 5;
/// The longest of them, in characters.
const LONGEST: usize = 300;

pub struct Details {
    viewer: u32,
    system: usize,
    /// Who and what is there, if anyone's named.
    there: Option<Popup>,
    said: Vec<(Source, Vec<Said>)>,
    /// The entry whose alert asked for it.
    alerted: Option<u64>,
}

enum Said {
    Heard(Rc<Heard>),
    Kill(Rc<Kill>),
    Event(Rc<Entry>),
}

impl Said {
    fn time(&self) -> i64 {
        match self {
            Said::Heard(heard) => heard.report.time,
            Said::Kill(kill) => kill.time,
            Said::Event(entry) => entry.time,
        }
    }
}

impl Details {
    pub fn of(row: &System, own: &Filters, viewer: u32, shared: &Shared, cx: &App) -> Details {
        let system = row.system;
        let (intel, happened) = (shared.intel.read(cx), shared.happened.read(cx));
        let who = shared.standings.read(cx).known();
        let mut said: Vec<(Source, Vec<Said>)> = Vec::new();
        let mut add = |from: Source, what: Said| {
            if !from.is_shown(own) {
                return;
            }
            match said.iter_mut().find(|(source, _)| *source == from) {
                Some((_, all)) => all.push(what),
                None => said.push((from, vec![what])),
            }
        };
        for heard in intel
            .heard
            .iter()
            .filter(|h| model::about(h).contains(&system))
        {
            let from = Source::channel(&heard.report.channel);
            add(from, Said::Heard(heard.clone()));
        }
        for kill in happened.kills().iter().filter(|k| k.system == system) {
            add(Source::ZKILLBOARD, Said::Kill(kill.clone()));
        }
        let entries = happened.kept().iter();
        let here = entries.filter(|e| e.system == Some(system));
        for entry in here.filter(|e| !matches!(e.what, What::Intel(_))) {
            if let Some(from) = entry.sources().into_iter().next() {
                add(from, Said::Event(entry.clone()));
            }
        }
        for (_, all) in &mut said {
            all.sort_by_key(|s| std::cmp::Reverse(s.time()));
            all.truncate(LAST);
        }
        said.sort_by_key(|(_, all)| std::cmp::Reverse(all[0].time()));
        // Of what's quiet since, who was there last.
        let shown = |by: &Source| by.is_shown(own);
        let found: Vec<Found> = match row.says {
            Says::Now(_) => {
                let there = intel.known.get(&system).into_iter().flatten();
                let there = there
                    .filter(|d| d.cleared.is_none() && d.mentions.iter().any(|m| shown(&m.by)));
                there.map(|d| d.found.clone()).collect()
            }
            Says::Wormhole(_) => vec![Found::Wormhole],
            Says::Earlier(..) => (happened.kept().iter())
                .filter(|e| row.entries.contains(&e.id) && !e.is_clear())
                .find_map(|e| e.told_by(shown))
                .map(|e| e.details(&who).found)
                .unwrap_or_default(),
        };
        let note = Notification {
            system: Some(eve_data::universe().systems[system].id),
            found,
            ..Notification::new(row.time, Origin::Intel, "")
        };
        let known = shared.pilots.read(cx);
        let there = card(&note, true, &who, |id| known.stats(id)).map(|card| card.popup);
        let asked = |e: &&Rc<Entry>| row.entries.contains(&e.id) && !e.alerts.is_empty();
        Details {
            viewer,
            system,
            there,
            said,
            alerted: happened.kept().iter().find(asked).map(|e| e.id),
        }
    }

    /// Have what isn't known of those there looked up.
    pub fn look_up(&self, shared: &Shared, window: &Window, cx: &mut App) {
        let shown: Vec<(&Popup, bool)> = self.there.iter().map(|popup| (popup, true)).collect();
        // Whoever looks at a friend wants their tags as well.
        let friends: Vec<u64> = (self.there.iter())
            .flat_map(|popup| popup.friends.clone())
            .collect();
        let side = (f32::from(size::POPUP_PICTURE) * window.scale_factor()).round() as u32;
        let (viewer, map) = (Viewer::IntelOpen(self.viewer), &shared.config(cx).map);
        let missing = (shared.pilots.read(cx)).missing(viewer, &shown, &friends, map, side);
        if let Some(missing) = missing {
            let pilots = shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |known, cx| {
                    known.open(viewer, cx);
                    known.want(viewer, missing, cx);
                })
            });
        }
    }

    pub fn draw(
        &self,
        drawing: &Drawing,
        shared: &Shared,
        messages: impl Fn(&mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let t = drawing.t;
        let map = &shared.config(cx).map;
        let look = Look {
            t,
            now: drawing.now,
            data: eve_data::universe(),
            known: drawing.known,
            who: drawing.who,
            viewer: Viewer::IntelOpen(self.viewer),
            tags: map.tags,
            pictures: map.pictures,
            ages: false,
            links: true,
            all: true,
            keys: true,
        };
        let there = self.there.as_ref().map(|popup| {
            let rows = intel_card::rows(popup, self.system, &look, window, cx).0;
            // They have their own room at the sides.
            div().mx(-size::S8).children(rows)
        });
        let said = self.said.iter().map(|(from, all)| {
            let title = div()
                .flex()
                .items_center()
                .gap(size::S8)
                .h(size::POPUP_ROW)
                .text_color(color(t.text_secondary))
                .child(source_icon(from).size(size::ICON).flex_none())
                .child(from.name().to_string());
            let lines = all.iter().map(|said| self.line(said, drawing));
            div().flex().flex_col().child(title).children(lines)
        });
        let held = tackled::lately(self.system, shared, t, cx);
        // Level with the rest.
        let held = held.into_iter().map(|held| div().mx(-size::S8).child(held));
        div()
            .flex()
            .flex_col()
            .gap(size::S4)
            .pl(size::S12 + size::POPUP_AGE + size::S12)
            .pr(size::S16)
            .pb(size::S12)
            .text_size(text::DETAIL)
            .children(held)
            .children(there)
            .children(said)
            .child(div().pt(size::S8).child(self.buttons(shared, messages, cx)))
    }

    fn line(&self, said: &Said, drawing: &Drawing) -> AnyElement {
        let t = drawing.t;
        let aside = |s: String| part(color(t.text_secondary), s).flex_none();
        let words = |s: String| part(color(t.text), s).flex_1();
        let line = (div().flex().gap(size::S8))
            .pl(size::ICON + size::S8)
            .child(aside(clock(said.time())));
        match said {
            Said::Heard(heard) => {
                let report = &heard.report;
                let text: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
                line.child(aside(format!("{}:", tidy(&report.author, LONGEST))))
                    .child(words(tidy(&text.join(" "), LONGEST)))
            }
            Said::Kill(kill) => {
                let lost = super::crowds::lost_name(kill.lost);
                let victim = kill.victim.as_ref().map(|v| v.name.as_str());
                let url = format!("https://zkillboard.com/kill/{}/", kill.id);
                let link =
                    Link::new(("said-kill", kill.id), url).label(lost_by(Some(lost), victim));
                line.child(link)
            }
            Said::Event(entry) => {
                let note = entry.details(drawing.who);
                let mut all = vec![note.title.clone(), note.said()];
                all.extend(
                    note.facts
                        .iter()
                        .map(|(what, said)| format!("{what}: {said}")),
                );
                all.retain(|s| !s.is_empty());
                all.dedup();
                line.child(words(all.join(". ")))
            }
        }
        .into_any_element()
    }

    fn buttons(
        &self,
        shared: &Shared,
        messages: impl Fn(&mut App) + 'static,
        cx: &App,
    ) -> ButtonRow {
        let at = &eve_data::universe().systems[self.system];
        let id = at.id;
        let mut buttons = Vec::new();
        if at.map.is_some() {
            let show = Button::new("map", "Show on Map").on_click(move |_, _, cx| {
                cx.stop_propagation();
                panel_bridge::request(UiRequest::ShowOnMap(Some(id)));
            });
            buttons.push(show.icon(icons::MAP));
        }
        // The map alone has no Intel window.
        let alerts = !shared.status.read(cx).one_window;
        if alerts {
            let all =
                Button::new("messages", "Show Messages").on_click(move |_, _, cx| messages(cx));
            buttons.push(all.icon(icons::REPORTS));
        }
        let (alert, icon) = match self.alerted {
            Some(entry) => {
                let edit = Button::new("alert", "Edit Alert").on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::EditAlertOf(entry));
                });
                (edit, icons::EDIT)
            }
            None => {
                let new = Button::new("alert", "New Alert").on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::NewAlertFor(id));
                });
                (new, icons::ALERTS)
            }
        };
        buttons.extend(alerts.then(|| alert.icon(icon)));
        ButtonRow::new().buttons(buttons)
    }
}
