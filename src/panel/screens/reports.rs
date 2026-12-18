//! Intel Reports, in its own window: the intel channels' messages, with
//! the systems, pilots, ships and the rest standing out, and how far
//! each system is from the nearest character.
//!
//! [`Reports`] (the state) only changes how they're shown, in the
//! config: the messages are in `shared.intel`. [`ReportsView`] holds the
//! search, the channel to show and the list, which draws only the
//! messages in sight. They differ in height, so the list is told which
//! came and went rather than starting over, and stays where it's
//! scrolled to.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, list, prelude::*, AnyElement, App, Context, Entity, FollowMode, Hsla, IntoElement,
    ListAlignment, ListOffset, ListState, Render, SharedString, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::{Screen, Shared};
use crate::clock::LocalTime;
use crate::config::IntelReports;
use crate::eve_data;
use crate::intel::follow::Heard;
use crate::intel::read::{Keyword, Kind, Token};
use crate::panel::kit::{
    icons, Button, Checkbox, Choice, Choices, Dropdown, InputEvent, InputState, Note, TextInput,
    Tone,
};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;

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
    /// The messages that match, in the order shown.
    shown: Rc<Vec<Rc<Heard>>>,
    list: ListState,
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
            cx.observe_in(&shared.intel, window, |this, _, window, cx| {
                this.update(window, cx)
            }),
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
            list: new_list(&options),
            options,
            shown: Rc::default(),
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

        if options.newest_last != self.options.newest_last {
            self.list = new_list(&options);
            self.list.reset(shown.len());
        } else {
            self.splice(&shown);
            if options != self.options {
                // Rows of another height.
                self.list.remeasure();
            }
        }
        self.shown = Rc::new(shown);
        self.options = options;
        cx.notify();
    }

    /// Tell the list which rows aren't the same any more.
    fn splice(&self, new: &[Rc<Heard>]) {
        let Some((old_range, count)) = changed(&self.shown, new) else {
            return;
        };
        let top = self.list.logical_scroll_top();
        let at_top = top.item_ix == 0 && top.offset_in_item <= size::LINE;
        self.list.splice(old_range, count);
        if at_top && !self.options.newest_last {
            // New ones come in at the top: stay there, not on the old one.
            self.list.scroll_to(ListOffset::default());
        }
    }
}

fn new_list(options: &IntelReports) -> ListState {
    let (alignment, follow) = if options.newest_last {
        (ListAlignment::Bottom, FollowMode::Tail)
    } else {
        (ListAlignment::Top, FollowMode::Normal)
    };
    let list = ListState::new(0, alignment, size::PREVIEW_MAX);
    list.set_follow_mode(follow);
    list
}

/// What turns `old` into `new`: the rows replaced, and by how many. Rows
/// come in at one end and go at the other, or a search leaves others.
fn changed(old: &[Rc<Heard>], new: &[Rc<Heard>]) -> Option<(std::ops::Range<usize>, usize)> {
    let same = |(a, b): &(&Rc<Heard>, &Rc<Heard>)| Rc::ptr_eq(a, b);
    let start = old.iter().zip(new).take_while(same).count();
    if start == old.len() && start == new.len() {
        return None;
    }
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let end = (old_rest.iter().rev().zip(new_rest.iter().rev()))
        .take_while(same)
        .count();
    Some((start..old.len() - end, new_rest.len() - end))
}

/// Whether a message has `term` (lowercase), as written or in what it
/// means: a shortened system's name, a ship's.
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
            _ => false,
        })
}

fn ship_name(ship: u32) -> Option<&'static str> {
    eve_data::types().get(ship).map(|t| t.name.as_str())
}

/// EVE time, as in the game's chat.
fn clock(time: i64) -> String {
    let t = LocalTime::from_secs(time);
    format!("{:02}:{:02}", t.hour, t.minute)
}

impl Render for ReportsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let view = cx.entity();
        let toolbar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .px(size::S12)
            .py(size::S8)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextInput::new(&self.search).placeholder("Search").search()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Dropdown::new(&self.channels).accessibility_label("Channel")),
            )
            .child(
                Button::icon_only("options", icons::SETTINGS, "Options").on_click(
                    move |_, _, cx| {
                        view.update(cx, |v, cx| {
                            v.options_open = !v.options_open;
                            cx.notify();
                        })
                    },
                ),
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
            .child(self.body(cx))
    }
}

impl ReportsView {
    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let intel = self.shared.intel.read(cx);
        let empty = |note: Note, button: Option<Button>| {
            div()
                .flex()
                .flex_col()
                .gap(size::S8)
                .items_start()
                .p(size::S12)
                .child(note)
                .children(button)
                .into_any_element()
        };
        if self.shared.config(cx).intel.channels.is_empty() {
            let note = Note::new(
                "Choose the chat channels where intel is reported, and it shows here.",
                Tone::Secondary,
            );
            let choose = Button::new("choose", "Choose Intel Channels")
                .on_click(|_, _, cx| crate::panel::app::show_screen("Intel", cx));
            return empty(note, Some(choose));
        }
        if intel.heard.is_empty() {
            let note = "Nothing was reported in the last hour.";
            return empty(Note::new(note, Tone::Secondary), None);
        }
        if self.shown.is_empty() {
            let note = "No message matches.";
            return empty(Note::new(note, Tone::Secondary), None);
        }
        let shown = self.shown.clone();
        let jumps = intel.jumps.clone();
        let options = self.options.clone();
        let rows = list(self.list.clone(), move |i, window, cx| match shown.get(i) {
            Some(heard) => row(heard, &options, &jumps, window, cx),
            None => div().into_any_element(),
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.size_full())
            .vertical_scrollbar(&self.list)
            .into_any_element()
    }
}

/// A message: when, by whom and where if asked for, and what it says.
fn row(
    heard: &Heard,
    options: &IntelReports,
    jumps: &HashMap<usize, u32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = tokens(window, cx);
    let report = &heard.report;
    let aside = |text: SharedString| div().text_color(color(t.text_secondary)).child(text);
    let gap = if options.compact { size::S2 } else { size::S8 };
    let mut words: Vec<AnyElement> = Vec::new();
    for token in &report.tokens {
        say(token, options, jumps, &t, &mut words);
    }
    div()
        .flex()
        .w_full()
        .gap(size::S12)
        .px(size::S12)
        .py(gap)
        .when(!options.compact, |d| {
            d.border_b_1().border_color(color(t.divider))
        })
        .child(aside(clock(report.time).into()).flex_none())
        .child(
            div()
                .flex()
                .flex_wrap()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_x(size::S8)
                .when(options.show_channel, |d| {
                    d.child(aside(report.channel.clone().into()))
                })
                .when(options.show_reporter, |d| {
                    d.child(aside(format!("{}:", report.author).into()))
                })
                .children(words),
        )
        .into_any_element()
}

/// Add what some words say to a message's.
fn say(
    token: &Token,
    options: &IntelReports,
    jumps: &HashMap<usize, u32>,
    t: &Tokens,
    words: &mut Vec<AnyElement>,
) {
    let (strong, aside) = (color(t.text_strong), color(t.text_secondary));
    let accent = color(t.primary);
    let part = |color: Hsla, text: SharedString| div().text_color(color).child(text);
    let marked = |icon: IconName, color: Hsla, text: SharedString| {
        div()
            .flex()
            .items_center()
            .gap(size::S4)
            .text_color(color)
            .child(
                Icon::new(icon)
                    .size(size::ICON)
                    .flex_none()
                    .text_color(aside),
            )
            .child(text)
    };
    // "N2IS-B 3 j", with what was said around its name.
    let system = |i: usize, before: String, after: &str| {
        let universe = eve_data::universe();
        let system = &universe.systems[i];
        let away = jumps.get(&i).map(|n| format!("{n} j"));
        let region = (universe.region(system.region)).filter(|_| options.show_region);
        marked(
            icons::SYSTEM,
            accent,
            format!("{before}{}{after}", system.name).into(),
        )
        .children(region.map(|r| part(aside, r.name.clone().into())))
        .children(away.map(|n| part(aside, n.into())))
        .into_any_element()
    };
    let text: SharedString = token.text.clone().into();
    let element = match &token.kind {
        None => {
            // Word by word, to wrap like a sentence.
            let plain = token.text.split_whitespace();
            words.extend(plain.map(|w| div().child(w.to_string()).into_any_element()));
            return;
        }
        Some(Kind::System(i)) => system(*i, String::new(), ""),
        Some(Kind::Gate { to, ansiblex }) => system(
            *to,
            String::new(),
            if *ansiblex { " Ansiblex" } else { " gate" },
        ),
        Some(Kind::Movement { to }) => {
            let verb = token.text.split_whitespace().next().unwrap_or_default();
            system(*to, format!("{verb} "), "")
        }
        Some(Kind::Pilot(_)) => marked(icons::PILOT, strong, text).into_any_element(),
        Some(Kind::Ship { ship, count }) => {
            let name = ship_name(*ship).unwrap_or(&token.text);
            let name = match count {
                1 => name.to_string(),
                n => format!("{n} × {name}"),
            };
            marked(icons::SHIP, strong, name.into()).into_any_element()
        }
        Some(Kind::Count { .. }) => part(strong, text).into_any_element(),
        Some(Kind::Keyword(Keyword::Clear)) => part(color(t.positive), text).into_any_element(),
        Some(Kind::Keyword(Keyword::NoVisual)) => part(aside, text).into_any_element(),
        Some(Kind::Keyword(_)) => part(color(t.warning), text).into_any_element(),
        Some(Kind::Question(_)) => part(strong, text).into_any_element(),
        Some(Kind::Kill { .. }) => part(color(t.negative), text).into_any_element(),
        Some(Kind::Url) => {
            let url = token.text.clone();
            part(accent, text)
                .id(("url", words.len()))
                .cursor_pointer()
                .hover(|s| s.underline())
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        }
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
        let h = heard("n2is 剑齿虎级 and friends");
        for term in ["n2is-b", "sabre", "friends", "scout", ""] {
            assert!(matches(&h, term), "{term}");
        }
        assert!(!matches(&h, "loki"));
    }

    #[test]
    fn says_what_changed() {
        let all: Vec<Rc<Heard>> = (0..6).map(|i| heard(&i.to_string())).collect();
        let pick = |of: &[usize]| of.iter().map(|&i| all[i].clone()).collect::<Vec<_>>();
        let change = |old: &[usize], new: &[usize]| changed(&pick(old), &pick(new));
        assert_eq!(change(&[1, 2], &[1, 2]), None);
        assert_eq!(change(&[1, 2], &[0, 1, 2]), Some((0..0, 1)));
        assert_eq!(change(&[1, 2], &[1, 2, 3, 4]), Some((2..2, 2)));
        assert_eq!(change(&[1, 2, 3], &[3]), Some((0..2, 0)));
        assert_eq!(change(&[], &[3]), Some((0..0, 1)));
        assert_eq!(change(&[3], &[]), Some((0..1, 0)));
        // One in, one out: the middle is told again, which is right too.
        assert_eq!(change(&[1, 2, 3], &[0, 1, 2]), Some((0..3, 3)));
    }

    #[test]
    fn eve_time() {
        assert_eq!(clock(1_797_588_060), "10:01");
    }
}
