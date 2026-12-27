//! Who knows of a mining site, at a glance: a small icon for the player's own
//! scan and one for the web (docs/design.md, Mining). Both of one ink, they
//! agree. If not, the one that counts is bright and the other is faint. Each
//! has a place of its own, the same on all rows. Their tooltip has it in words.

use std::collections::{BTreeMap, BTreeSet};

use gpui::{div, prelude::*, App, ElementId, IntoElement, SharedString, Window};
use gpui_component::Icon;

use crate::clock::ago;
use crate::map::mining::{capital, word};
use crate::mining::book::{Now, Site, Source, Word};
use crate::mining::settings::MiningSettings;
use crate::panel::kit::{icons, Tip as _};
use crate::panel::theme::{color, size, tokens};

/// How one of them looks, the more telling last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Look {
    Overruled,
    Agrees,
    /// Others say something else, and this one is newer.
    Counts,
}

/// What has an icon, from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    Scan,
    /// Websites, and the tables copied from one.
    Web,
}

impl Mark {
    /// None for a hub: it doesn't know whether the site is there now.
    fn of(source: &Source) -> Option<Mark> {
        match source {
            Source::Scan => Some(Mark::Scan),
            Source::Set(_) | Source::Copied => Some(Mark::Web),
            Source::Hub => None,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Mark::Scan => icons::probe(),
            Mark::Web => Icon::new(icons::GLOBE),
        }
    }
}

/// Those that tell of `site`. The scan that hasn't got it is one, too.
fn looks(site: &Site) -> BTreeMap<Mark, Look> {
    let missing = matches!(site.now, Now::Missing(_));
    let there = site.now.is_available();
    // Some only tell that there is one.
    let differs = |w: &Word| missing || (w.now != Now::There && w.now.is_available() != there);
    let agree = !site.words.iter().any(differs);
    let mut looks = BTreeMap::new();
    for word in &site.words {
        let Some(mark) = Mark::of(&word.source) else {
            continue;
        };
        let look = match agree || word.now == Now::There {
            _ if differs(word) => Look::Overruled,
            true => Look::Agrees,
            false => Look::Counts,
        };
        let kept = looks.entry(mark).or_insert(look);
        *kept = look.max(*kept);
    }
    if missing {
        looks.insert(Mark::Scan, Look::Counts);
    }
    looks
}

/// The icons that a card of `sites` has room for. None if they'd say nothing,
/// as all sites are from the same one.
pub fn places<'a>(sites: impl IntoIterator<Item = &'a Site>) -> Vec<Mark> {
    let all = sites.into_iter().flat_map(|site| looks(site).into_keys());
    let all: Vec<Mark> = all.collect::<BTreeSet<_>>().into_iter().collect();
    match all.len() {
        1 => Vec::new(),
        _ => all,
    }
}

/// What a website is called in the settings.
fn called<'a>(source: &Source, settings: &'a MiningSettings) -> &'a str {
    match source {
        Source::Scan => "Probe Scanner",
        Source::Hub => "Sovereignty Hub",
        Source::Copied => "Copied Table",
        Source::Set(id) => (settings.sources.iter().find(|s| s.id == *id))
            .map_or("A website", |source| source.name.as_str()),
    }
}

/// Who says what of `site`, a line each: the source, and what it says.
pub fn lines(site: &Site, settings: &MiningSettings, now: i64) -> Vec<(SharedString, String)> {
    let missing = match site.now {
        Now::Missing(at) => Some((
            "Probe Scanner".into(),
            format!("Not there {} ago", ago(now - at)),
        )),
        _ => None,
    };
    let words = site.words.iter().map(|w| {
        let said = match &w.id {
            Some(id) => id.clone(),
            None => capital(&word(w.now, w.source == Source::Hub, now)),
        };
        let who = called(&w.source, settings).to_string();
        (who.into(), format!("{said}, {} ago", ago(now - w.heard)))
    });
    missing.into_iter().chain(words).collect()
}

/// The same in sentences, for a tooltip.
pub fn says(site: &Site, settings: &MiningSettings, now: i64) -> String {
    let missing = match site.now {
        Now::Missing(at) => Some(format!("Not in your scan {} ago", ago(now - at))),
        _ => None,
    };
    let words = site.words.iter().map(|w| {
        let (since, who) = (ago(now - w.heard), called(&w.source, settings));
        let said = capital(&word(w.now, w.source == Source::Hub, now));
        match (&w.source, &w.id) {
            (Source::Scan, Some(id)) => format!("In your scan {since} ago, ID {id}"),
            (Source::Scan, None) => format!("In your scan {since} ago"),
            (Source::Hub, _) => format!("{said}, by the hub {since} ago"),
            (Source::Copied, _) => format!("{said} in a copied table, {since} ago"),
            (Source::Set(_), _) => format!("{said} on {who}, {since} ago"),
        }
    });
    let all: Vec<String> = missing.into_iter().chain(words).collect();
    all.join("\n")
}

/// The icons of `site`, in the [`places`] that its card has for them.
#[derive(IntoElement)]
pub struct Sources {
    id: ElementId,
    /// None where this source doesn't know it.
    looks: Vec<(Mark, Option<Look>)>,
    says: String,
}

impl Sources {
    pub fn new(id: impl Into<ElementId>, site: &Site, places: &[Mark], says: String) -> Self {
        let looks = looks(site);
        let place = |mark: &Mark| (*mark, looks.get(mark).copied());
        Sources {
            id: id.into(),
            looks: places.iter().map(place).collect(),
            says,
        }
    }
}

impl RenderOnce for Sources {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let marks = self.looks.into_iter().map(|(mark, look)| {
            let ink = look.map(|look| match look {
                Look::Agrees => t.text_secondary,
                Look::Counts => t.text_strong,
                Look::Overruled => t.text_disabled,
            });
            let place = div().flex_none().size(size::SITE_SOURCE);
            place.children(ink.map(|ink| {
                let icon = mark.icon().size(size::SITE_SOURCE);
                icon.text_color(color(ink))
            }))
        });
        let row = div().flex().flex_none().items_center().gap(size::S4);
        row.id(self.id).tip(self.says).children(marks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;
    use crate::mining::book::{Back, Book, Report, State};

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    const HED: u32 = 30001161;

    fn report(name: &str, state: State, heard: i64) -> Report {
        Report {
            system: HED,
            name: name.into(),
            kind: Kind::Ore,
            state,
            respawn: None,
            heard,
            since: None,
            id: None,
        }
    }

    /// Of the site alone in a book with these.
    fn site(told: Vec<(Source, Report)>, whole: Option<i64>) -> Site {
        let mut book = Book::default();
        for (source, report) in told {
            book.replace_in(&source, &[HED], vec![report]);
        }
        if let Some(at) = whole {
            let other = report("Small Veldspar Deposit", State::Available, at);
            book.add(&Source::Scan, vec![other]);
            book.is_whole(&Source::Scan, HED, at);
        }
        book.sites(NOW).remove(&HED).unwrap().pop().unwrap()
    }

    #[test]
    fn who_says_so_and_whether_they_agree() {
        let web = Source::Set("page".into());
        let looks = |site: &Site| looks(site).into_iter().collect::<Vec<_>>();
        let mut scanned = report("Large Kylixium Deposit", State::Available, NOW - 300);
        scanned.id = Some("ABC-123".into());
        let array = "Mexallon Prospecting Array 3";
        let there = report(array, State::Available, NOW - 240);
        let settings = MiningSettings::default();

        let both = site(
            vec![
                (Source::Scan, scanned.clone()),
                (web.clone(), there.clone()),
            ],
            None,
        );
        let agree = [(Mark::Scan, Look::Agrees), (Mark::Web, Look::Agrees)];
        assert_eq!(looks(&both), agree);
        assert_eq!(
            says(&both, &settings, NOW),
            "Available on A website, 4m ago\nIn your scan 5m ago, ID ABC-123"
        );
        let of = |line: &(SharedString, String)| format!("{}: {}", line.0, line.1);
        let lines: Vec<String> = lines(&both, &settings, NOW).iter().map(of).collect();
        assert_eq!(
            lines,
            [
                "A website: Available, 4m ago",
                "Probe Scanner: ABC-123, 5m ago"
            ]
        );

        let mined = State::Mined(Back::At(NOW + 3600));
        let mined = report(array, mined, NOW - 240);
        let differ = site(
            vec![(Source::Scan, scanned.clone()), (web.clone(), mined)],
            None,
        );
        let looks_differ = [(Mark::Scan, Look::Overruled), (Mark::Web, Look::Counts)];
        assert_eq!(looks(&differ), looks_differ);

        let missing = site(vec![(web.clone(), there)], Some(NOW - 60));
        let not_there = [(Mark::Scan, Look::Counts), (Mark::Web, Look::Overruled)];
        assert_eq!(looks(&missing), not_there);
        assert!(says(&missing, &settings, NOW).starts_with("Not in your scan 1m ago\n"));

        let hub = report(array, State::There, NOW - 60);
        let brought = site(
            vec![(Source::Scan, scanned.clone()), (Source::Hub, hub)],
            None,
        );
        assert_eq!(
            looks(&brought),
            [(Mark::Scan, Look::Agrees)],
            "it can't tell"
        );

        // All from one: that's no news.
        let alone = || site(vec![(Source::Scan, scanned.clone())], None);
        assert_eq!(places(&[alone(), alone()]), []);
        assert_eq!(places(&[alone(), both]), [Mark::Scan, Mark::Web]);
        assert_eq!(places(&[]), []);
    }
}
