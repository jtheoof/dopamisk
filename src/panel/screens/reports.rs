//! Intel Reports, in its own window: the intel channels' messages, with
//! the systems, pilots, ships and the rest standing out, and how far
//! each system is from the nearest character.
//!
//! [`Reports`] (the state) only changes how they're shown, in the
//! config: the messages are in `shared.intel`. [`ReportsView`] holds the
//! search, the channel to show and the list (`intel_rows`).

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, IntoElement, Render, SharedString,
    Subscription, Window,
};
use gpui_kit_assets::IconName;

use super::intel_rows::{self, alert, known_pilot, part, ship_name, ships, system, Rows};
use super::{Screen, Shared};
use crate::clock::LocalTime;
use crate::config::IntelReports;
use crate::eve_data;
use crate::intel::follow::Heard;
use crate::intel::read::{Keyword, Kind, Token};
use crate::panel::intel::is_alerted;
use crate::panel::kit::{
    icons, Checkbox, Choice, Choices, Dropdown, InputEvent, InputState, Link, TextInput, Tip as _,
};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;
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
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<ReportsView>,
    ) -> ReportsView {
        ReportsView::new(state, shared, window, cx)
    }
}

impl Reports {
    fn set(&mut self, set: fn(&mut IntelReports, bool), on: bool, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| set(&mut c.intel.reports, on));
    }
}

/// The options, as checkboxes.
#[allow(clippy::type_complexity)]
const OPTIONS: [(&str, fn(&IntelReports) -> bool, fn(&mut IntelReports, bool)); 5] = [
    ("Newest Last", |o| o.newest_last, |o, on| o.newest_last = on),
    ("Compact", |o| o.compact, |o, on| o.compact = on),
    (
        "Reporter",
        |o| o.show_reporter,
        |o, on| o.show_reporter = on,
    ),
    ("Channel", |o| o.show_channel, |o, on| o.show_channel = on),
    ("Region", |o| o.show_region, |o, on| o.show_region = on),
];

pub struct ReportsView {
    state: Entity<Reports>,
    shared: Shared,
    search: Entity<InputState>,
    /// The channel to show alone.
    channel: Option<String>,
    channels: Choices<Choice<Option<String>>>,
    options_open: bool,
    options: IntelReports,
    /// All the messages, as of the last update.
    heard: Rc<Vec<Rc<Heard>>>,
    /// The messages that match, in the order shown.
    shown: Rows<Heard>,
    _subs: Vec<Subscription>,
}

impl ReportsView {
    fn new(
        state: Entity<Reports>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let (channels, pick) = Choices::new(window, cx, |this: &mut Self, channel, window, cx| {
            this.channel = channel;
            this.update(window, cx);
        });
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
            // Who turned out to be a friend.
            cx.observe(&shared.standings, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.update(window, cx)
            }),
        ];
        let options = shared.config(cx).intel.reports.clone();
        let mut view = ReportsView {
            state,
            shared: shared.clone(),
            search,
            channel: None,
            channels,
            options_open: false,
            shown: Rows::new(options.newest_last, cx),
            options,
            heard: Rc::default(),
            _subs: subs,
        };
        view.update(window, cx);
        view
    }

    /// Show the messages as they are now, with what's chosen.
    fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = &self.shared.config(cx).intel;
        let options = config.reports.clone();
        let names: Vec<String> = config.channels.iter().map(|c| c.name.clone()).collect();
        if self.channel.as_ref().is_some_and(|c| !names.contains(c)) {
            self.channel = None;
        }
        let mut choices = vec![Choice::new(None, "All Channels")];
        choices.extend((names.into_iter()).map(|n| Choice::new(Some(n.clone()), n)));
        self.channels.set(choices, Some(&self.channel), window, cx);

        let term = self.search.read(cx).value().trim().to_lowercase();
        let heard = self.shared.intel.read(cx).heard.clone();
        let mut shown: Vec<Rc<Heard>> = (heard.iter())
            .filter(|h| self.channel.as_ref().is_none_or(|c| *c == h.report.channel))
            .filter(|h| matches(h, &term))
            .cloned()
            .collect();
        if !options.newest_last {
            shown.reverse();
        }

        self.shown.set_newest_last(options.newest_last);
        if options != self.options {
            self.shown.remeasure();
        }
        (self.shown).set(shown, intel_rows::row_height(options.compact), None);
        self.heard = heard;
        self.options = options;
        cx.notify();
    }
}

impl intel_rows::Row for Heard {
    fn key(heard: &Rc<Self>) -> usize {
        Rc::as_ptr(heard) as usize
    }
}

/// Whether a message has `term` (lowercase), as written or in what it
/// means: a shortened system's name, a ship's, "clr".
fn matches(heard: &Heard, term: &str) -> bool {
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
        let t = tokens(window, cx);
        let view = cx.entity();
        let search = TextInput::new(&self.search).placeholder("Search").search();
        let channel = Dropdown::new(&self.channels).accessibility_label("Channel");
        let toolbar = intel_rows::toolbar()
            .child(intel_rows::field(search))
            .child(intel_rows::field(channel))
            .child(
                intel_rows::options_button(self.options_open).on_click(move |_, _, cx| {
                    view.update(cx, |v, cx| {
                        v.options_open = !v.options_open;
                        cx.notify();
                    })
                }),
            );
        let options = self.options_open.then(|| {
            let boxes = OPTIONS.iter().map(|&(label, get, set)| {
                let state = self.state.clone();
                Checkbox::new(label)
                    .label(label)
                    .checked(get(&self.options))
                    .on_change(move |on, _, cx| state.update(cx, |s, cx| s.set(set, on, cx)))
            });
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .gap_x(size::S16)
                .px(size::S12)
                .pb(size::S8)
                .children(boxes)
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .children(options)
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
            return intel_rows::instead("No message matches.", None);
        }
        let intel = self.shared.intel.read(cx);
        let (jumps, alerted) = (intel.jumps.clone(), intel.alerted());
        let options = self.options.clone();
        let who = self.shared.standings.read(cx).known();
        let draw = move |heard: &Rc<Heard>, window: &mut Window, cx: &mut App| {
            let t = tokens(window, cx);
            let row = row(heard, &options, &jumps, &who, &t);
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

/// A message: when, by whom and where if asked for, and what it says.
fn row(
    heard: &Rc<Heard>,
    options: &IntelReports,
    jumps: &HashMap<usize, u32>,
    who: &Standings,
    t: &Tokens,
) -> AnyElement {
    let report = &heard.report;
    let aside = |text: String| part(color(t.text_secondary), text);
    let mut words: Vec<AnyElement> = Vec::new();
    if options.show_channel {
        words.push(aside(format!("{} ›", report.channel)).into_any_element());
    }
    if options.show_reporter {
        words.push(aside(format!("{}:", report.author)).into_any_element());
    }
    for token in &report.tokens {
        say(token, options, jumps, who, t, &mut words);
    }
    let when = aside(clock(report.time)).flex_none();
    let key = intel_rows::Row::key(heard);
    intel_rows::row(key, options.compact, when, words, t)
}

/// Add what some words say to a message's.
fn say(
    token: &Token,
    options: &IntelReports,
    jumps: &HashMap<usize, u32>,
    who: &Standings,
    t: &Tokens,
    words: &mut Vec<AnyElement>,
) {
    let (strong, aside) = (color(t.text_strong), color(t.text_secondary));
    let id = words.len();
    let system = |i: usize, around: (&str, &str)| {
        system(
            id,
            i,
            around,
            options.show_region,
            jumps.get(&i).copied(),
            t,
        )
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
        Some(Kind::Pilot(id)) => known_pilot(*id, text, true, who, t),
        Some(Kind::Ship { ship, count }) => {
            let name = ship_name(*ship).unwrap_or(&token.text);
            ships(name, *count, strong, t)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::read::{read, Names};
    use crate::intel::state::Report;

    fn heard(text: &str) -> Rc<Heard> {
        let tokens = read(text, &[], &Names::new());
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
            assert!(matches(&h, term), "{term}");
        }
        assert!(!matches(&h, "loki"));
        let h = heard("hed clr");
        assert!(matches(&h, "clr") && matches(&h, "clear"));
    }

    #[test]
    fn eve_time() {
        assert_eq!(clock(1_797_588_060), "10:01");
    }
}
