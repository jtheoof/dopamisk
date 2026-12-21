//! Intel Reports, in its own window: the intel channels' messages, with
//! the systems, pilots, ships and the rest standing out, and how far
//! each system is from the nearest character.
//!
//! [`Reports`] (the state) only has the window's menu, which changes how
//! they're shown, in the config: the messages are in `shared.intel`.
//! [`ReportsView`] holds the search, the channel to show and the list
//! (`intel_rows`), and has the pictures of what's in sight looked up
//! (`intel_pictures`).

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, IntoElement, Pixels, Render, SharedString,
    Subscription, Task, Window,
};
use gpui_kit_assets::IconName;

use super::intel_pictures::{self, line, Pictured, Pictures};
use super::intel_rows::{self, alert, known_pilot, part, ship_name, system, Rows};
use super::intel_search::{Flying, STILL_ASKING};
use super::{Screen, Shared};
use crate::clock::LocalTime;
use crate::config::IntelReports;
use crate::eve_data;
use crate::intel::follow::Heard;
use crate::intel::read::{Keyword, Kind, Token};
use crate::panel::intel::is_alerted;
use crate::panel::kit::{
    icons, Button, Choice, Choices, Dropdown, Groups, InputEvent, InputState, Link, MenuItem,
    TextInput, Tip as _,
};
use crate::panel::pilots::{Known, Viewer};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;
use crate::pilots::pictures::Picture;
use crate::standings::Standings;

pub struct Reports {
    shared: Shared,
}

impl Screen for Reports {
    const TITLE: &'static str = "Intel Reports";
    const ICON: IconName = icons::REPORTS;
    const DEFAULT_SIZE: (u32, u32) = (640, 480);
    type View = ReportsView;

    fn new(shared: &Shared, _cx: &mut Context<Self>) -> Self {
        Reports {
            shared: shared.clone(),
        }
    }

    fn view(
        _state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ReportsView>,
    ) -> ReportsView {
        ReportsView::new(shared, window, cx)
    }

    fn menu(&self, cx: &App) -> Groups {
        let options = &self.shared.config(cx).intel.reports;
        let switch = |set: fn(&mut IntelReports, bool)| {
            let shared = self.shared.clone();
            move |on, _: &mut Window, cx: &mut App| {
                shared.edit(cx, move |c| set(&mut c.intel.reports, on))
            }
        };
        let compact = MenuItem::compact_mode(options.compact, switch(|o, on| o.compact = on));
        let parts =
            OPTIONS.map(|(label, get, set)| MenuItem::check(label, get(options), switch(set)));
        let order = |last: bool| {
            let set = switch(|o, last| o.newest_last = last);
            move |window: &mut Window, cx: &mut App| set(last, window, cx)
        };
        let last = options.newest_last;
        let orders = vec![
            MenuItem::radio("Order", "Newest First", !last, order(false)),
            MenuItem::radio("Order", "Newest Last", last, order(true)),
        ];
        vec![vec![compact], orders, parts.into()]
    }
}

/// The parts of a message that can be left out.
#[allow(clippy::type_complexity)]
const OPTIONS: [(&str, fn(&IntelReports) -> bool, fn(&mut IntelReports, bool)); 4] = [
    ("Pictures", |o| o.pictures, |o, on| o.pictures = on),
    (
        "Reporter",
        |o| o.show_reporter,
        |o, on| o.show_reporter = on,
    ),
    ("Channel", |o| o.show_channel, |o, on| o.show_channel = on),
    ("Region", |o| o.show_region, |o, on| o.show_region = on),
];

pub struct ReportsView {
    shared: Shared,
    search: Entity<InputState>,
    channels: Choices<Choice<Option<String>>>,
    options: IntelReports,
    /// All the messages, as of the last update.
    heard: Rc<Vec<Rc<Heard>>>,
    /// The messages that match, in the order shown.
    shown: Rows<Heard>,
    /// Who flies for what's searched for, and how many corporations and
    /// alliances were known then.
    flying: Flying,
    answered: usize,
    /// While it looks which rows are in sight, for their pictures.
    looking: Option<Task<()>>,
    /// Pixels to a logical one, when last drawn.
    scale: f32,
    _subs: Vec<Subscription>,
}

impl ReportsView {
    fn new(shared: &Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let (channels, pick) = Choices::new(
            window,
            cx,
            |this: &mut Self, channel: Option<String>, _, cx| {
                (this.shared).edit(cx, move |c| c.intel.reports.channel = channel.clone());
            },
        );
        let subs = vec![
            pick,
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::Change = ev {
                    this.update(window, cx);
                }
            }),
            cx.observe_in(&shared.intel, window, |this, intel, window, cx| {
                if Rc::ptr_eq(&intel.read(cx).heard, &this.heard) {
                    // The jumps, or intel this doesn't show.
                    cx.notify();
                } else {
                    this.update(window, cx)
                }
            }),
            // Who turned out to be a friend, or to fly for what's searched
            // for.
            cx.observe_in(&shared.standings, window, |this, _, window, cx| match this
                .term(cx)
                .is_empty()
            {
                true => cx.notify(),
                false => this.update(window, cx),
            }),
            // More about the pilots shown, or searched for.
            cx.observe_in(&shared.pilots, window, |this, known, window, cx| {
                let more = known.read(cx).answered() != this.answered;
                if more && !this.term(cx).is_empty() {
                    this.update(window, cx);
                } else if this.options.pictures {
                    cx.notify();
                }
            }),
            cx.on_release(|this, cx| {
                this.shared.pilots.update(cx, |known, _| {
                    known.close(Viewer::Reports);
                    known.close(Viewer::ReportsSearch);
                });
            }),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.update(window, cx)
            }),
        ];
        let options = shared.config(cx).intel.reports.clone();
        let mut view = ReportsView {
            shared: shared.clone(),
            search,
            channels,
            shown: Rows::new(options.newest_last, cx),
            options,
            flying: Flying::default(),
            answered: 0,
            heard: Rc::default(),
            looking: None,
            scale: window.scale_factor(),
            _subs: subs,
        };
        view.update(window, cx);
        view
    }

    /// What's searched for.
    fn term(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// Show the messages as they are now, with what's chosen.
    fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = &self.shared.config(cx).intel;
        let options = config.reports.clone();
        let names: Vec<String> = config.channels.iter().map(|c| c.name.clone()).collect();
        // One that isn't read any more may be again.
        let channel = options.channel.clone().filter(|c| names.contains(c));
        let mut choices = vec![Choice::new(None, "All Channels")];
        choices.extend((names.into_iter()).map(|n| Choice::new(Some(n.clone()), n)));
        self.channels.set(choices, Some(&channel), window, cx);

        let term = self.term(cx);
        let heard = self.shared.intel.read(cx).heard.clone();
        let mut shown: Vec<Rc<Heard>> = (heard.iter())
            .filter(|h| channel.as_ref().is_none_or(|c| *c == h.report.channel))
            .cloned()
            .collect();
        // The last of them first: they're looked at first.
        let pilots = shown.iter().rev().flat_map(|h| pilots(h));
        self.flying = Flying::find(Viewer::ReportsSearch, &term, pilots, &self.shared, cx);
        self.answered = self.shared.pilots.read(cx).answered();
        shown.retain(|h| matches(h, &term, &self.flying));
        if !options.newest_last {
            shown.reverse();
        }

        self.shown.set_newest_last(options.newest_last);
        if options != self.options {
            self.shown.remeasure();
        }
        let line = line(side(&options));
        (self.shown).set(shown, intel_rows::row_height(options.compact, line), None);
        self.heard = heard;
        self.options = options;
        cx.notify();
    }
}

impl Pictured for ReportsView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        self.shown.drawn()
    }

    fn want_pictures(&self, cx: &mut Context<Self>) {
        let (rows, side) = (&self.shown, side(&self.options));
        intel_pictures::want(
            Viewer::Reports,
            rows,
            named,
            side,
            self.scale,
            &self.shared,
            cx,
        );
    }
}

fn side(options: &IntelReports) -> Option<Pixels> {
    intel_pictures::side(options.pictures, options.compact)
}

/// The pilots and ships a message names.
fn named(heard: &Heard) -> Vec<Picture> {
    let kinds = heard.report.tokens.iter().filter_map(|t| t.kind.as_ref());
    let named = kinds.filter_map(|kind| match kind {
        Kind::Pilot(id) => Some(Picture::Pilot(*id)),
        Kind::Ship { ship, .. } => Some(Picture::Item(*ship)),
        _ => None,
    });
    named.collect()
}

impl intel_rows::Row for Heard {
    fn key(heard: &Rc<Self>) -> usize {
        Rc::as_ptr(heard) as usize
    }
}

/// The pilots a message names.
fn pilots(heard: &Heard) -> impl Iterator<Item = u64> + '_ {
    heard.report.tokens.iter().filter_map(|t| match t.kind {
        Some(Kind::Pilot(id)) => Some(id),
        _ => None,
    })
}

/// Whether a message has `term` (lowercase), as written or in what it
/// means: a shortened system's name, a ship's, "clr", or who its pilots fly
/// for.
fn matches(heard: &Heard, term: &str, flying: &Flying) -> bool {
    if term.is_empty() {
        return true;
    }
    let report = &heard.report;
    let has = |text: &str| text.to_lowercase().contains(term);
    let text: Vec<&str> = report.tokens.iter().map(|t| t.text.as_str()).collect();
    has(&text.join(" "))
        || has(&report.author)
        || report.tokens.iter().any(|t| match &t.kind {
            Some(Kind::System(i) | Kind::Movement { to: i } | Kind::Gate { to: i, .. }) => {
                has(&eve_data::universe().systems[*i].name)
            }
            Some(Kind::Ship { ship, .. }) => ship_name(*ship).is_some_and(has),
            Some(Kind::Pilot(id)) => flying.has(*id),
            Some(Kind::Keyword(Keyword::Clear)) => has(intel_rows::CLEAR),
            _ => false,
        })
}

/// EVE time, as in the game's chat.
pub fn clock(time: i64) -> String {
    let t = LocalTime::from_secs(time);
    format!("{:02}:{:02}", t.hour, t.minute)
}

impl Render for ReportsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        intel_pictures::look(self, cx);
        let t = tokens(window, cx);
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let channel = Dropdown::new(&self.channels).accessibility_label("Channel");
        let toolbar = intel_rows::toolbar()
            .child(intel_rows::field(search))
            .child(intel_rows::field(channel));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            .child(self.body(window, cx))
    }
}

impl ReportsView {
    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let no_channels = self.shared.config(cx).intel.channels.is_empty();
        if no_channels || self.heard.is_empty() {
            return intel_rows::no_intel(&self.shared, cx).unwrap_or_else(|| {
                intel_rows::instead("Nothing was reported in the last hour.", None)
            });
        }
        if self.shown.is_empty() {
            if self.flying.waits {
                return intel_rows::instead(STILL_ASKING, None);
            }
            let config = &self.shared.config(cx).intel;
            let read = |name: &&String| config.channels.iter().any(|c| c.name == **name);
            let Some(channel) = self.options.channel.as_ref().filter(read) else {
                return intel_rows::instead("No message matches.", None);
            };
            // It may have been chosen days ago.
            let note = match self.search.read(cx).value().trim().is_empty() {
                true => format!("Nothing was reported in {channel} in the last hour."),
                false => format!("No message in {channel} matches."),
            };
            let shared = self.shared.clone();
            let all = Button::new("all-channels", "Show All Channels")
                .on_click(move |_, _, cx| shared.edit(cx, |c| c.intel.reports.channel = None));
            return intel_rows::instead(note, Some(all));
        }
        let intel = self.shared.intel.read(cx);
        let (jumps, alerted) = (intel.jumps.clone(), intel.alerted());
        let options = self.options.clone();
        let who = self.shared.standings.read(cx).known();
        let known = self.shared.pilots.clone();
        let draw = move |heard: &Rc<Heard>, window: &mut Window, cx: &mut App| {
            let t = tokens(window, cx);
            let drawing = Drawing {
                options: &options,
                jumps: &jumps,
                who: &who,
                known: known.read(cx),
                t: &t,
            };
            let row = drawing.row(heard);
            if !is_alerted(heard, &alerted) {
                return row;
            }
            // The bar its notification has.
            let bar = div().absolute().left_0().top_0().bottom_0().w(size::S2);
            div()
                .id(("alerted", intel_rows::Row::key(heard)))
                .relative()
                .w_full()
                .tip("Set off an alert")
                .child(row)
                .child(bar.bg(color(t.warning)))
                .into_any_element()
        };
        (self.shown.element("messages", draw, window, cx)).into_any_element()
    }
}

/// What the messages are drawn from.
struct Drawing<'a> {
    options: &'a IntelReports,
    jumps: &'a HashMap<usize, u32>,
    who: &'a Standings,
    known: &'a Known,
    t: &'a Tokens,
}

impl Drawing<'_> {
    /// A message: when, by whom and where if asked for, and what it says.
    fn row(&self, heard: &Rc<Heard>) -> AnyElement {
        let (report, options) = (&heard.report, self.options);
        let aside = |text: String| part(color(self.t.text_secondary), text);
        let mut words: Vec<AnyElement> = Vec::new();
        if options.show_channel {
            words.push(aside(format!("{} ›", report.channel)).into_any_element());
        }
        if options.show_reporter {
            words.push(aside(format!("{}:", report.author)).into_any_element());
        }
        for token in &report.tokens {
            self.say(token, &mut words);
        }
        let when = aside(clock(report.time)).flex_none();
        let key = intel_rows::Row::key(heard);
        // Without any picture its lines are those of a text.
        let side = side(options).filter(|_| !named(heard).is_empty());
        intel_rows::row(key, options.compact, line(side), when, words, self.t)
    }

    /// Pilots and ships with their pictures, if they're to have some.
    fn pictures(&self) -> Option<Pictures<'_>> {
        Some(Pictures {
            known: self.known,
            who: self.who,
            viewer: Viewer::Reports,
            side: side(self.options)?,
            t: self.t,
        })
    }

    /// Add what some words say to a message's.
    fn say(&self, token: &Token, words: &mut Vec<AnyElement>) {
        let t = self.t;
        let (strong, aside) = (color(t.text_strong), color(t.text_secondary));
        let id = words.len();
        let system = |i: usize, around: (&str, &str)| {
            let jumps = self.jumps.get(&i).copied();
            system(id, i, around, self.options.show_region, jumps, t)
        };
        let text: SharedString = token.text.clone().into();
        let element = match &token.kind {
            None => {
                // Word by word, to wrap like a sentence.
                let plain = token.text.split_whitespace();
                words.extend(plain.map(|w| div().child(w.to_string()).into_any_element()));
                return;
            }
            Some(Kind::System(i)) => system(*i, ("", "")),
            Some(Kind::Gate { to, ansiblex }) => {
                system(*to, ("", if *ansiblex { " Ansiblex" } else { " gate" }))
            }
            Some(Kind::Movement { to }) => {
                let verb = token.text.split_whitespace().next().unwrap_or_default();
                system(*to, (&format!("{verb} "), ""))
            }
            Some(Kind::Pilot(id)) => match self.pictures() {
                Some(pictures) => pictures.pilot(*id, &token.text, true),
                None => known_pilot(*id, text, true, self.who, t),
            },
            Some(Kind::Ship { ship, count }) => {
                let name = ship_name(*ship).unwrap_or(&token.text);
                let pictures = self.pictures();
                let id = ("ship", id);
                intel_pictures::ship(id, *ship, name, *count, strong, pictures.as_ref())
                    .into_any_element()
            }
            Some(Kind::Count { .. }) => part(strong, text).into_any_element(),
            Some(Kind::Keyword(Keyword::Clear)) => intel_rows::clear(t),
            Some(Kind::Keyword(Keyword::NoVisual)) => part(aside, text).into_any_element(),
            Some(Kind::Keyword(_)) => alert(text, t),
            Some(Kind::Question(_)) => part(strong, text).into_any_element(),
            Some(Kind::Kill { .. }) => part(color(t.negative), text).into_any_element(),
            Some(Kind::Url) => Link::new(("link", words.len()), text).into_any_element(),
        };
        words.push(element);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::{Activity, Pilot};
    use crate::intel::read::{read, Names};
    use crate::intel::state::Report;

    fn heard(text: &str) -> Rc<Heard> {
        said(text, &Names::new())
    }

    fn said(text: &str, names: &Names) -> Rc<Heard> {
        let tokens = read(text, &[], names);
        let report = Report::new(0, "intel".into(), "Some Scout".into(), tokens);
        Rc::new(Heard {
            sense: report.sense.clone(),
            report,
            system: None,
        })
    }

    #[test]
    fn finds_what_is_meant() {
        let h = heard("hed 剑齿虎级 and friends");
        for term in ["hed-gp", "sabre", "friends", "scout", ""] {
            assert!(matches(&h, term, &Flying::default()), "{term}");
        }
        assert!(!matches(&h, "loki", &Flying::default()));
        let h = heard("hed clr");
        let finds = |term| matches(&h, term, &Flying::default());
        assert!(finds("clr") && finds("clear"));
    }

    #[test]
    fn finds_who_the_pilots_fly_for() {
        let ana = Pilot {
            id: 7,
            name: "Ana Prime".into(),
            activity: Activity::Active,
        };
        let names = Names::from([(ana.name.clone(), Some(ana))]);
        let h = said("HED-GP  Ana Prime", &names);
        assert_eq!(pilots(&h).collect::<Vec<_>>(), [7]);
        assert!(matches(&h, "federation", &Flying::of([7])));
        assert!(!matches(&h, "federation", &Flying::of([8])));
    }

    #[test]
    fn eve_time() {
        assert_eq!(clock(1_797_588_060), "10:01");
    }
}
