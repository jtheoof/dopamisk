//! What the Threats screen shows, worked out from the scanner's state
//! and the config without gpui widgets, so it can be tested: each
//! client's line, where each overview tab is selected, the region in
//! words, what applying the picker's box saves.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use image::RgbImage;

use crate::alerts::kind::Kind;
use crate::alerts::rules::{Rule, When};
use crate::config::{Config, OverviewTab, ScanRegion, ScanSettings};
use crate::local_scan::{self, overview, ClientStatus, GridStatus, GridView, SeenTab, Watch};
use crate::panel::kit::Tone;
use crate::panel::lineup::Order;

/// One client in a watcher's list: its character, its system, and what
/// the watcher sees there, in words and a tone.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientLine {
    pub name: String,
    pub system: String,
    pub seen: String,
    pub tone: Tone,
}

/// What the scanner sees right now, as the screen shows it.
#[derive(Default, PartialEq, Eq)]
pub struct Seen {
    /// Every client's Local, in the characters' order.
    pub local: Vec<ClientLine>,
    /// Every client's overview, in the characters' order.
    pub grid: Vec<ClientLine>,
    /// For each overview tab (by its place from the left), the clients
    /// where it is selected now, in the characters' order.
    pub selected_in: HashMap<usize, Vec<String>>,
    /// Why the names in Local, and those on grid, can't be read.
    pub unnamed: [Option<&'static str>; 2],
    /// Rats can't be told apart on the overview.
    pub rats_untold: bool,
    /// What has to be put right in some of the clients, in Local and in the
    /// overview: see [`trouble`].
    pub trouble: [Option<String>; 2],
    /// The characters whose overview shows no tab, with their systems where
    /// known: they may be docked.
    pub no_tab: Vec<(String, String)>,
}

impl Seen {
    /// What the scanner's shared state says now. `docked`: whether each
    /// character is, for those EVE told of. `order`: the characters'.
    pub fn read(
        shared: Option<&local_scan::Shared>,
        docked: &HashMap<String, bool>,
        order: &Order,
    ) -> Seen {
        let Some(shared) = shared else {
            return Seen::default();
        };
        let local = shared.status();
        let grid = shared.grid_status();
        Seen {
            local: sorted(&local, order, local_line),
            grid: sorted(&grid, order, |n, s| grid_line(n, s, docked.get(n).copied())),
            selected_in: selected_in(&grid, order),
            trouble: [local_trouble(&local), grid_trouble(&grid)],
            no_tab: no_tab(&grid),
            rats_untold: shared.rats_untold.load(Ordering::Relaxed),
            #[cfg(unix)]
            unnamed: [Watch::Local, Watch::Grid].map(|w| Some(shared.unnamed.get(w)?.describe(w))),
            #[cfg(not(unix))]
            unnamed: [None; 2],
        }
    }
}

/// One line per client, in the characters' `order`.
fn sorted<S>(
    status: &HashMap<String, S>,
    order: &Order,
    line: impl Fn(&str, &S) -> ClientLine,
) -> Vec<ClientLine> {
    let mut lines: Vec<ClientLine> = status.iter().map(|(n, s)| line(n, s)).collect();
    order.sort(&mut lines, |l| &l.name);
    lines
}

/// The system, or "?" when it isn't known yet.
fn system(system: &Option<String>) -> String {
    system.clone().unwrap_or_else(|| "?".into())
}

/// What the Local watcher sees in a client.
pub fn local_line(name: &str, s: &ClientStatus) -> ClientLine {
    let (seen, tone) = match (s.last_shot.elapsed() < s.fresh_for, s.threats) {
        (false, _) => (STALE.to_string(), Tone::Negative),
        (true, None) => (OUTSIDE_WINDOW.to_string(), Tone::Negative),
        (true, Some(0)) => ("clear".to_string(), Tone::Positive),
        (true, Some(n)) => (local_scan::threats_label(n), Tone::Negative),
    };
    ClientLine {
        name: name.to_string(),
        system: system(&s.system),
        seen,
        tone,
    }
}

/// What a client shows when it sent no frame lately.
const STALE: &str = "no frames (minimized?)";

/// What a smaller client may show.
const OUTSIDE_WINDOW: &str = "region outside the window";

/// What an overview without a selected tab's line shows, also with a guess
/// after it.
const NO_TAB: &str = "no tab selected";

/// What the grid scan sees in a client: red when it can't watch or
/// alerts, green when a tab that alerts is empty, dim otherwise (a tab
/// that doesn't alert, or none selected). `docked`: whether the character
/// is, if EVE told.
pub fn grid_line(name: &str, s: &GridStatus, docked: Option<bool>) -> ClientLine {
    let fresh = s.fresh();
    let tone = match (fresh, &s.view) {
        (false, _)
        | (
            _,
            GridView::Outside
            | GridView::NotSetUp
            | GridView::UnknownTab
            | GridView::Changed { .. },
        ) => Tone::Negative,
        (
            _,
            GridView::Tab {
                alert: true,
                entries: 0,
                ..
            },
        ) => Tone::Positive,
        (_, GridView::Tab { alert: true, .. }) => Tone::Negative,
        _ => Tone::Secondary,
    };
    ClientLine {
        name: name.to_string(),
        system: system(&s.system),
        seen: match &s.view {
            _ if !fresh => STALE.to_string(),
            // Nothing is wrong, or another tab's is out of the box.
            GridView::NoTab => match docked {
                Some(true) => "docked, so no overview".to_string(),
                Some(false) => NO_TAB.to_string(),
                None => format!("{NO_TAB} (docked?)"),
            },
            GridView::Outside => OUTSIDE_WINDOW.to_string(),
            view => view.describe(),
        },
        tone,
    }
}

/// The characters whose overview shows no tab now, by name, with their
/// systems. Those in a system that isn't known are left out: whether EVE's
/// answer still counts couldn't be told.
fn no_tab(status: &HashMap<String, GridStatus>) -> Vec<(String, String)> {
    let shows_none = |s: &GridStatus| s.fresh() && s.view == GridView::NoTab;
    let mut found: Vec<(String, String)> = (status.iter())
        .filter(|(_, s)| shows_none(s))
        .filter_map(|(name, s)| Some((name.clone(), s.system.clone()?)))
        .collect();
    found.sort();
    found
}

/// How old EVE's answer on where a character is may be.
const ANSWER_AGE: Duration = Duration::from_secs(5);

/// What to believe of EVE's answers to a question asked at `asked`, on
/// characters who have had no tab `since` then. One that just docked may
/// still be in space in an answer from before.
pub fn believed(
    mut answers: HashMap<String, bool>,
    since: &HashMap<String, Instant>,
    asked: Instant,
) -> HashMap<String, bool> {
    let long = |at: &Instant| asked.saturating_duration_since(*at) > ANSWER_AGE;
    answers.retain(|name, docked| *docked || since.get(name).is_some_and(long));
    answers
}

const OUTSIDE: &str = "the region is outside the window";
const CHANGED: &str = "the tabs changed since they were set up";
const NOT_SET_UP: &str = "the tabs aren't set up";

/// What's wrong in clients, for all of them in a line: only what one has to
/// put right, the worst. A client that's minimized, or docked without an
/// overview, is fine.
fn trouble(clients: &[Option<&str>]) -> Option<String> {
    let found = |what: &&str| clients.contains(&Some(what));
    let what = [OUTSIDE, NOT_SET_UP, CHANGED].into_iter().find(found)?;
    let n = clients.iter().filter(|c| **c == Some(what)).count();
    Some(match clients.len() {
        all if all == n => format!("{}.", capitalized(what)),
        all => format!("In {n} of {all} clients, {what}."),
    })
}

pub fn local_trouble(status: &HashMap<String, ClientStatus>) -> Option<String> {
    let wrong = |s: &ClientStatus| {
        let fresh = s.last_shot.elapsed() < s.fresh_for;
        (fresh && s.threats.is_none()).then_some(OUTSIDE)
    };
    trouble(&status.values().map(wrong).collect::<Vec<_>>())
}

pub fn grid_trouble(status: &HashMap<String, GridStatus>) -> Option<String> {
    let wrong = |s: &GridStatus| match s.view {
        _ if !s.fresh() => None,
        GridView::Outside => Some(OUTSIDE),
        GridView::NotSetUp => Some(NOT_SET_UP),
        GridView::UnknownTab | GridView::Changed { .. } => Some(CHANGED),
        GridView::NoTab | GridView::Tab { .. } => None,
    };
    trouble(&status.values().map(wrong).collect::<Vec<_>>())
}

/// For each tab, the clients where it is selected right now, in the
/// characters' `order`.
pub fn selected_in(
    status: &HashMap<String, GridStatus>,
    order: &Order,
) -> HashMap<usize, Vec<String>> {
    let mut by_tab: HashMap<usize, Vec<String>> = HashMap::new();
    for (name, s) in status {
        if let (true, GridView::Tab { index, .. }) = (s.fresh(), &s.view) {
            by_tab.entry(*index).or_default().push(name.clone());
        }
    }
    for names in by_tab.values_mut() {
        order.sort(names, |n| n);
    }
    by_tab
}

/// "420×300 at 12,340 on 1920×1080": the box, and the size of the
/// client window it was drawn on. Short, to fit beside its label.
pub fn describe(r: &ScanRegion) -> String {
    let on = match r.client {
        Some([w, h]) => format!(" on {w}×{h}"),
        None => String::new(),
    };
    format!("{}×{} at {},{}{on}", r.width, r.height, r.x, r.y)
}

/// Whether the overview's tabs were set up with the region (by applying
/// the picker with a tab selected in the box).
pub fn tabs_set_up(s: &ScanSettings) -> bool {
    s.region.is_some_and(|r| r.tab_line.is_some())
        && !s.tabs.is_empty()
        && s.tabs.iter().all(|t| t.span.is_some())
}

/// What of `watch` still has to be set for it to see anything: "its …".
pub fn lacks(config: &Config, watch: Watch) -> Option<&'static str> {
    let s = settings(config, watch);
    match watch {
        _ if !s.has_region() => Some("region isn't set"),
        Watch::Grid if !tabs_set_up(s) => Some("tabs aren't set up"),
        _ => None,
    }
}

/// What to say of an alert about these, if one of them can't see anything
/// yet. `blocked`: see [`local_scan::blocked`].
pub fn cant_go_off(config: &Config, of: &[Watch], blocked: Option<&'static str>) -> Option<String> {
    if let Some(why) = blocked.filter(|_| !of.is_empty()) {
        return Some(format!("This can't go off. {why}"));
    }
    let lacking = |w: &Watch| Some(format!("{}'s {}", name(*w), lacks(config, *w)?));
    let lacking: Vec<String> = of.iter().filter_map(lacking).collect();
    if lacking.is_empty() {
        return None;
    }
    if lacking.len() == of.len() {
        return Some(format!(
            "This can't go off yet: {}.",
            lacking.join(", and ")
        ));
    }
    let works = of.iter().find(|w| lacks(config, **w).is_none());
    let says = format!("{}, so only {} sets it off.", lacking[0], name(*works?));
    Some(capitalized(&says))
}

/// In the middle of a sentence.
fn name(watch: Watch) -> &'static str {
    match watch {
        Watch::Local => "Local",
        Watch::Grid => "the overview",
    }
}

/// All of `of`, in the middle of a sentence.
pub fn names(of: &[Watch]) -> String {
    let names: Vec<&str> = of.iter().map(|w| name(*w)).collect();
    names.join(" and ")
}

fn capitalized(text: &str) -> String {
    let (first, rest) = text.split_at(text.len().min(1));
    first.to_uppercase() + rest
}

/// Whether the user is told of what `watch` sees.
pub struct Told {
    pub says: String,
    pub tone: Tone,
    /// There's no alert for it, not even one that's off.
    pub is_none: bool,
}

pub fn told(config: &Config, watch: Watch, blocked: bool) -> Told {
    let (alerts, name) = (&config.alerts, name(watch));
    let its = |r: &&Rule| matches!(&r.when, When::Threat(t) if t.of.contains(&watch));
    let on = alerts.threats(watch).count();
    let all: Vec<&Rule> = alerts.rules.iter().filter(its).collect();
    let is = |says: String, tone| Told {
        says,
        tone,
        is_none: all.is_empty(),
    };
    if on > 0 {
        let on = match on {
            1 => format!("1 alert is on for {name}"),
            n => format!("{n} alerts are on for {name}"),
        };
        if blocked {
            // Why is said at the top.
            return is(format!("{on}, but can't go off."), Tone::Negative);
        }
        return match lacks(config, watch) {
            None => is(format!("{on}."), Tone::Positive),
            Some(lacks) => is(format!("{on}, but its {lacks}."), Tone::Negative),
        };
    }
    let kind = Kind::Threat;
    if !all.is_empty() && !alerts.is_kind_on(kind) {
        let says = format!("{} is off: no alerts for {name}.", kind.label());
        return is(says, Tone::Negative);
    }
    match &all[..] {
        [] => {
            let says = format!("No alert for {name}: you won't be told.");
            // Who only wants the other one isn't to see red for ever.
            match settings(config, watch).has_region() {
                true => is(says, Tone::Negative),
                false => is(says, Tone::Secondary),
            }
        }
        [one] => {
            let group = one.group.as_ref().filter(|_| one.enabled);
            let with = group.map(|g| format!(", with its group “{g}”"));
            let says = format!("Your alert for {name} is off{}.", with.unwrap_or_default());
            is(says, Tone::Negative)
        }
        _ => is(format!("Your alerts for {name} are off."), Tone::Negative),
    }
}

/// Where the overview alerts: on which of its tabs.
pub fn on_tabs(s: &ScanSettings) -> String {
    let mut on: Vec<usize> = (0..s.tabs.len()).filter(|&i| s.tabs[i].alert).collect();
    if on.is_empty() {
        on.push(0);
    }
    let names = on.into_iter().map(|i| local_scan::tab_name(&s.tabs, i));
    let names: Vec<String> = names.collect();
    let names = match &names[..] {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        all => all.concat(),
    };
    format!("All characters, on {names}.")
}

/// A watcher's settings in the config.
pub fn settings(config: &Config, watch: Watch) -> &ScanSettings {
    match watch {
        Watch::Local => &config.local_scan,
        Watch::Grid => &config.grid_scan,
    }
}

pub fn settings_mut(config: &mut Config, watch: Watch) -> &mut ScanSettings {
    match watch {
        Watch::Local => &mut config.local_scan,
        Watch::Grid => &mut config.grid_scan,
    }
}

/// Why the box over the overview isn't saved, if so: without a selected tab
/// in it, the tabs that are set up would be lost, and nothing would alert.
/// `docked`: the character under it, if EVE says it's docked.
pub fn refused(saved: &ScanSettings, region: &ScanRegion, docked: Option<&str>) -> Option<String> {
    if region.tab_line.is_some() || !tabs_set_up(saved) {
        return None;
    }
    Some(match docked {
        Some(name) => format!(
            "Nothing changed: {name} is docked, so there's no overview in the box. Undock, then \
             press Change Region again."
        ),
        None => "Nothing changed: no overview tab is selected in the box. Undock if you're \
                 docked, have the tabs in the box, then press Change Region again."
            .into(),
    })
}

/// The grid scan's region was applied: the tabs to save (`None`: leave
/// them as they are) and what to say. `strip` is the tabs the picker's
/// box had, when it had a selected tab.
pub fn grid_picked(
    saved: &[OverviewTab],
    region: &ScanRegion,
    strip: Option<&[SeenTab]>,
) -> (Option<Vec<OverviewTab>>, Result<String, String>) {
    match strip {
        Some(strip) if region.tab_line.is_some() => (
            Some(local_scan::merge_tabs(saved, strip)),
            Ok(format!(
                "Region saved, with {} tab{}.",
                strip.len(),
                if strip.len() == 1 { "" } else { "s" }
            )),
        ),
        _ => (
            None,
            Err(
                "Region saved, but the box had no selected tab: the tabs aren't set up. \
                 Press Change Region with the overview's tabs in the box."
                    .into(),
            ),
        ),
    }
}

/// A tab label's picture as gpui draws it (BGRA), with only the label's
/// text kept, on a clear background: it reads as coloured text in the
/// list, not a snippet of the game.
pub fn label_pixels(picture: &RgbImage) -> image::RgbaImage {
    let (w, h) = picture.dimensions();
    image::RgbaImage::from_fn(w, h, |x, y| {
        let p = picture.get_pixel(x, y);
        let alpha = if overview::label_text(picture, x, y) {
            u8::MAX
        } else {
            0
        };
        image::Rgba([p[2], p[1], p[0], alpha])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{BuiltIn, Threat};

    fn region(tab_line: Option<u32>) -> ScanRegion {
        ScanRegion {
            x: 12,
            y: 340,
            width: 420,
            height: 300,
            client: Some([1920, 1080]),
            tab_line,
        }
    }

    fn local(threats: Option<u32>, age: Duration) -> ClientStatus {
        ClientStatus {
            system: Some("Jita".into()),
            threats,
            flags: Vec::new(),
            last_shot: Instant::now() - age,
            fresh_for: Duration::from_secs(5),
        }
    }

    fn grid(view: GridView, age: Duration) -> GridStatus {
        GridStatus {
            system: None,
            view,
            picked: 0,
            marks: Vec::new(),
            last_shot: Instant::now() - age,
        }
    }

    fn tab_view(index: usize, alert: bool, entries: u32) -> GridView {
        GridView::Tab {
            index,
            name: format!("Tab {}", index + 1),
            alert,
            entries,
        }
    }

    /// `Tone` has no `Debug`: compare its name.
    fn tone(t: Tone) -> &'static str {
        match t {
            Tone::Normal => "normal",
            Tone::Secondary => "secondary",
            Tone::Positive => "positive",
            Tone::Negative => "negative",
        }
    }

    /// What a line says, and its tone's name.
    fn said(l: &ClientLine) -> (&str, &'static str) {
        (l.seen.as_str(), tone(l.tone))
    }

    #[test]
    fn local_lines_say_what_the_flags_are() {
        let now = Duration::ZERO;
        let clear = local_line("A", &local(Some(0), now));
        assert_eq!(said(&clear), ("clear", "positive"));
        assert_eq!(clear.system, "Jita");
        let red = local_line("A", &local(Some(3), now));
        assert_eq!(said(&red), ("3 hostiles", "negative"));
        let out = local_line("A", &local(None, now));
        assert_eq!(said(&out), (OUTSIDE_WINDOW, "negative"));
        let stale = local_line("A", &local(Some(0), Duration::from_secs(10)));
        assert_eq!(said(&stale), (STALE, "negative"));
    }

    #[test]
    fn grid_lines_are_red_when_blind_or_alerting() {
        let now = Duration::ZERO;
        let line = |view| grid_line("A", &grid(view, now), None);
        let tone_of = |view| tone(line(view).tone);
        assert_eq!(
            said(&line(tab_view(0, true, 0))),
            ("Tab 1: 0 entries", "positive")
        );
        assert_eq!(
            said(&line(tab_view(0, true, 2))),
            ("Tab 1: 2 entries", "negative")
        );
        assert_eq!(
            said(&line(tab_view(1, false, 2))),
            ("Tab 2: no alert", "secondary")
        );
        assert_eq!(tone_of(GridView::Outside), "negative");
        assert_eq!(tone_of(GridView::NotSetUp), "negative");
        assert_eq!(line(tab_view(0, false, 0)).system, "?");
        let stale = grid(tab_view(0, true, 0), Duration::from_secs(60));
        let stale = grid_line("A", &stale, None);
        assert_eq!(said(&stale), (STALE, "negative"));
    }

    #[test]
    fn no_tab_is_said_to_be_for_being_docked() {
        let now = Duration::ZERO;
        let line = |view, ago, docked| grid_line("A", &grid(view, ago), docked);
        let none = |docked| line(GridView::NoTab, now, docked);
        let (yes, no, unknown) = (none(Some(true)), none(Some(false)), none(None));
        assert_eq!(said(&yes), ("docked, so no overview", "secondary"));
        assert_eq!(said(&no), ("no tab selected", "secondary"));
        let says = "no tab selected (docked?)";
        assert_eq!(said(&unknown), (says, "secondary"));
        // What the client shows is newer than EVE's answer.
        let undocked = line(tab_view(0, true, 2), now, Some(true));
        assert_eq!(said(&undocked), ("Tab 1: 2 entries", "negative"));
        let stale = line(GridView::NoTab, Duration::from_secs(60), Some(true));
        assert_eq!(said(&stale), (STALE, "negative"));
    }

    #[test]
    fn in_space_counts_once_it_cant_be_from_before() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let since = HashMap::from([("Amy".to_string(), at(0)), ("Zed".to_string(), at(8))]);
        let told = |docked| ["Amy", "Zed"].map(|n| (n.to_string(), docked)).into();
        let in_space = believed(told(false), &since, at(10));
        assert_eq!(in_space, HashMap::from([("Amy".to_string(), false)]));
        assert_eq!(believed(told(true), &since, at(10)).len(), 2);
    }

    #[test]
    fn asks_only_about_those_without_a_tab() {
        let at = |view, system: Option<&str>, ago| GridStatus {
            system: system.map(String::from),
            ..grid(view, Duration::from_secs(ago))
        };
        let jita = Some("Jita");
        let status = HashMap::from([
            ("Zed".to_string(), at(GridView::NoTab, jita, 0)),
            ("Amy".to_string(), at(GridView::NoTab, Some("Amarr"), 0)),
            ("Bob".to_string(), at(tab_view(0, true, 0), jita, 0)),
            ("Old".to_string(), at(GridView::NoTab, jita, 60)),
            ("Lost".to_string(), at(GridView::NoTab, None, 0)),
        ]);
        let expected = [("Amy", "Amarr"), ("Zed", "Jita")];
        assert_eq!(
            no_tab(&status),
            expected.map(|(n, s)| (n.to_string(), s.to_string()))
        );
    }

    #[test]
    fn tabs_list_where_they_are_selected_now() {
        let now = Duration::ZERO;
        let status = HashMap::from([
            ("Zed".to_string(), grid(tab_view(0, true, 0), now)),
            ("Amy".to_string(), grid(tab_view(0, true, 0), now)),
            ("Bob".to_string(), grid(tab_view(2, false, 0), now)),
            (
                "Old".to_string(),
                grid(tab_view(1, false, 0), Duration::from_secs(60)),
            ),
            ("Off".to_string(), grid(GridView::NoTab, now)),
        ]);
        let by_tab = selected_in(&status, &Order::default());
        assert_eq!(by_tab[&0], ["Amy", "Zed"]);
        assert_eq!(by_tab[&2], ["Bob"]);
        assert!(!by_tab.contains_key(&1));
        assert_eq!(by_tab.len(), 2);
    }

    #[test]
    fn clients_are_in_the_characters_order() {
        let status: HashMap<String, GridStatus> = ["Amy", "Bob", "Zed"]
            .map(|n| (n.into(), grid(tab_view(0, true, 0), Duration::ZERO)))
            .into();
        let order = vec!["Zed".to_string(), "Amy".to_string()].into();
        let lines = sorted(&status, &order, |n, s| grid_line(n, s, None));
        let names: Vec<&str> = lines.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Zed", "Amy", "Bob"]);
        assert_eq!(selected_in(&status, &order)[&0], names);
    }

    #[test]
    fn regions_read_as_words() {
        assert_eq!(describe(&region(None)), "420×300 at 12,340 on 1920×1080");
        let bare = ScanRegion {
            client: None,
            ..region(None)
        };
        assert_eq!(describe(&bare), "420×300 at 12,340");
    }

    fn tab(span: Option<[u32; 2]>) -> OverviewTab {
        OverviewTab {
            name: String::new(),
            grid: "00".repeat(32),
            colour: [1, 2, 3],
            alert: false,
            version: overview::LABEL_VERSION,
            span,
        }
    }

    #[test]
    fn tabs_are_set_up_with_a_tab_line_and_spans() {
        let mut s = ScanSettings::default();
        s.region = Some(region(Some(4)));
        s.tabs = vec![tab(Some([0, 20])), tab(Some([30, 50]))];
        assert!(tabs_set_up(&s));
        s.tabs[1].span = None;
        assert!(!tabs_set_up(&s));
        s.tabs.clear();
        assert!(!tabs_set_up(&s));
        s.tabs = vec![tab(Some([0, 20]))];
        s.region = Some(region(None));
        assert!(!tabs_set_up(&s));
        s.region = None;
        assert!(!tabs_set_up(&s));
    }

    fn seen_tab(left: u32) -> SeenTab {
        SeenTab {
            label: overview::Label {
                bits: [left as u64, 0, 0, 0],
                colour: [200, 100, 50],
            },
            span: [left, left + 20],
            picture: RgbImage::new(4, 2),
        }
    }

    #[test]
    fn applying_the_box_sets_the_tabs_up_only_with_a_tab_line() {
        let strip = [seen_tab(0), seen_tab(40)];
        let (tabs, note) = grid_picked(&[], &region(Some(4)), Some(&strip));
        let tabs = tabs.expect("tabs set up");
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[1].span, Some([40, 60]));
        assert_eq!(note, Ok("Region saved, with 2 tabs.".into()));

        let (_, one) = grid_picked(&[], &region(Some(4)), Some(&strip[..1]));
        assert_eq!(one, Ok("Region saved, with 1 tab.".into()));

        let (tabs, note) = grid_picked(&[], &region(None), Some(&strip));
        assert!(tabs.is_none());
        assert!(note.is_err());
        let (tabs, note) = grid_picked(&[], &region(Some(4)), None);
        assert!(tabs.is_none());
        assert!(note.is_err());
    }

    #[test]
    fn a_box_without_a_tab_doesnt_replace_tabs_that_are_set_up() {
        let mut saved = ScanSettings::default();
        // Nothing to lose yet.
        assert_eq!(refused(&saved, &region(None), None), None);
        saved.region = Some(region(None));
        assert_eq!(refused(&saved, &region(None), Some("Ana Prime")), None);

        saved.region = Some(region(Some(4)));
        saved.tabs = vec![tab(Some([0, 20]))];
        assert_eq!(refused(&saved, &region(Some(9)), None), None);
        let why = refused(&saved, &region(None), None).unwrap();
        assert!(why.starts_with("Nothing changed: no overview tab is selected"));
        let why = refused(&saved, &region(None), Some("Ana Prime")).unwrap();
        assert!(why.starts_with("Nothing changed: Ana Prime is docked"));
    }

    fn rule(of: &[Watch]) -> Rule {
        let when = When::Threat(Threat {
            of: of.to_vec(),
            ..Default::default()
        });
        Rule::new(when, BuiltIn::Warning)
    }

    #[test]
    fn says_whether_one_is_told() {
        use Watch::*;
        let mut c = Config::build_default(1920, 1080);
        let says = |c: &Config, watch| {
            let told = told(c, watch, false);
            (told.says, tone(told.tone), told.is_none)
        };
        let is = |says: &str, tone, is_none| (says.to_string(), tone, is_none);
        let none = "No alert for Local: you won't be told.";
        assert_eq!(says(&c, Local), is(none, "secondary", true));
        c.local_scan.region = Some(region(None));
        assert_eq!(says(&c, Local), is(none, "negative", true));
        c.alerts.rules = vec![rule(&[Local, Grid])];
        let on = "1 alert is on for Local.";
        assert_eq!(says(&c, Local), is(on, "positive", false));
        let lacks = "1 alert is on for the overview, but its region isn't set.";
        assert_eq!(says(&c, Grid), is(lacks, "negative", false));
        c.alerts.rules[0].group = Some("Home".into());
        c.alerts.groups_off = vec!["Home".into()];
        let off = "Your alert for Local is off, with its group “Home”.";
        assert_eq!(says(&c, Local), is(off, "negative", false));
        // The whole type comes before its group.
        c.alerts.switch_kind(Kind::Threat, false);
        let off = "In-Game Threat is off: no alerts for Local.";
        assert_eq!(says(&c, Local), is(off, "negative", false));
        let off = "In-Game Threat is off: no alerts for the overview.";
        assert_eq!(says(&c, Grid), is(off, "negative", false));
        c.alerts.switch_kind(Kind::Threat, true);
        c.alerts.rules[0].enabled = false;
        assert_eq!(says(&c, Local).0, "Your alert for Local is off.");
        c.alerts.rules.push(Rule {
            enabled: false,
            ..rule(&[Local])
        });
        assert_eq!(says(&c, Local).0, "Your alerts for Local are off.");
        c.alerts.rules[1].enabled = true;
        let blocked = told(&c, Local, true);
        assert_eq!(blocked.says, "1 alert is on for Local, but can't go off.");
    }

    #[test]
    fn says_what_keeps_an_alert_from_going_off() {
        use Watch::*;
        let mut c = Config::build_default(1920, 1080);
        let says = |c: &Config, of: &[Watch]| cant_go_off(c, of, None).unwrap_or_default();
        assert_eq!(
            says(&c, &[Local]),
            "This can't go off yet: Local's region isn't set."
        );
        assert_eq!(
            says(&c, &[Local, Grid]),
            "This can't go off yet: Local's region isn't set, and the overview's region isn't \
             set."
        );
        c.local_scan.region = Some(region(None));
        c.grid_scan.region = Some(region(None));
        assert_eq!(says(&c, &[Local]), "");
        let blocked = cant_go_off(&c, &[Local], Some("Not here."));
        assert_eq!(blocked.as_deref(), Some("This can't go off. Not here."));
        assert_eq!(cant_go_off(&c, &[], Some("Not here.")), None);
        assert_eq!(
            says(&c, &[Local, Grid]),
            "The overview's tabs aren't set up, so only Local sets it off."
        );
    }

    #[test]
    fn says_which_tabs_alert() {
        let mut s = ScanSettings::default();
        s.tabs = vec![tab(None), tab(None)];
        s.tabs[1].name = "Combat".into();
        // The first one, as none is ticked.
        assert_eq!(on_tabs(&s), "All characters, on Tab 1.");
        s.tabs[1].alert = true;
        let one = "All characters, on Combat.";
        assert_eq!(on_tabs(&s), one);
        s.tabs.push(tab(None));
        s.tabs[2].alert = true;
        let two = "All characters, on Combat and Tab 3.";
        assert_eq!(on_tabs(&s), two);
        s.tabs[0].alert = true;
        s.tabs[1].name.clear();
        let three = "All characters, on Tab 1, Tab 2 and Tab 3.";
        assert_eq!(on_tabs(&s), three);
    }

    #[test]
    fn only_what_has_to_be_put_right_is_trouble() {
        let now = Duration::ZERO;
        let of = |views: Vec<GridView>| {
            let views = views.into_iter().enumerate();
            let status = views.map(|(i, v)| (i.to_string(), grid(v, now)));
            grid_trouble(&status.collect())
        };
        let changed = || GridView::Changed {
            index: 0,
            name: "Combat".into(),
        };
        let fine = || tab_view(0, true, 2);
        // Docked, or on a tab that isn't watched.
        assert_eq!(of(vec![GridView::NoTab, fine()]), None);
        assert_eq!(of(vec![]), None);
        assert_eq!(
            of(vec![changed(), GridView::UnknownTab]).unwrap(),
            "The tabs changed since they were set up."
        );
        assert_eq!(
            of(vec![changed(), fine(), GridView::NoTab]).unwrap(),
            "In 1 of 3 clients, the tabs changed since they were set up."
        );
        // One line, for the worst.
        let both = of(vec![changed(), changed(), GridView::Outside]);
        let says = "In 1 of 3 clients, the region is outside the window.";
        assert_eq!(both.unwrap(), says);

        let of = |threats, ago| {
            let clients = [("A", Some(0), now), ("B", threats, ago)];
            let clients = clients.map(|(n, t, ago)| (n.to_string(), local(t, ago)));
            local_trouble(&clients.into())
        };
        assert_eq!(of(Some(3), now), None);
        let says = "In 1 of 2 clients, the region is outside the window.";
        assert_eq!(of(None, now).unwrap(), says);
        // Minimized.
        assert_eq!(of(None, Duration::from_secs(60)), None);
    }

    #[test]
    fn label_pictures_keep_only_the_text_in_bgra() {
        // A dark picture: no label text in it, so all clear.
        let picture = RgbImage::from_pixel(3, 2, image::Rgb([10, 20, 30]));
        let pixels = label_pixels(&picture);
        assert_eq!(pixels.dimensions(), (3, 2));
        assert!(pixels.pixels().all(|p| p[3] == 0));
        assert_eq!(pixels.get_pixel(0, 0).0[..3], [30, 20, 10]);
    }
}
