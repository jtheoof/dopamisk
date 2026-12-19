//! The map's Mining colours: where there's something to mine, where all is
//! mined out, and what's said of it by a system's name.

use super::colors::{Hollow, Note, Painted, AVAILABLE, MINED};
use crate::mining::book::{Back, Now, Site, Source};
use crate::mining::settings::Filter;
use crate::mining::time::span;
use std::collections::{HashMap, HashSet};

/// The most sites by a system's name, and of one that's pointed at.
const LINES: usize = 3;
const ALL_LINES: usize = 12;
/// The longest name by a system's, in characters: all of the game's fit.
const LONGEST: usize = 50;

/// By the system's index.
pub type Sites = HashMap<usize, Vec<Site>>;

/// What a system is like, by the best of its sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Has {
    Mined,
    /// Nobody said whether it's there now.
    Maybe,
    Available,
}

fn has(sites: &[Site], filter: Filter) -> Option<Has> {
    let sites = sites.iter().filter(|s| filter.takes(s.kind));
    let has = sites.map(|s| match s.now {
        now if now.is_available() => Has::Available,
        Now::There => Has::Maybe,
        _ => Has::Mined,
    });
    has.max()
}

/// The colours of all `systems`, and the legend of those `shown`.
pub fn paint(sites: &Sites, filter: Filter, systems: usize, shown: &[usize]) -> Painted {
    let mut painted = Painted {
        systems: vec![None; systems],
        legend: Vec::new(),
        hollow: Hollow::default(),
    };
    let mut hollow = HashSet::new();
    for (&system, sites) in sites {
        let Some(has) = has(sites, filter).filter(|_| system < systems) else {
            continue;
        };
        painted.systems[system] = Some(match has {
            Has::Mined => MINED,
            Has::Available | Has::Maybe => AVAILABLE,
        });
        if has == Has::Maybe {
            hollow.insert(system);
        }
    }
    let count = |has: Has| {
        let of = |system: &&usize| self::has(sites.get(system)?, filter);
        shown.iter().filter(|s| of(s) == Some(has)).count()
    };
    for (ink, label, n) in [
        (AVAILABLE, "Available", count(Has::Available)),
        (MINED, "All mined out", count(Has::Mined)),
    ] {
        if n > 0 {
            painted.legend.push((ink, format!("{label} ({n})")));
        }
    }
    let n = count(Has::Maybe);
    if n > 0 {
        let maybe = shown.iter().filter(|s| hollow.contains(s));
        let maybe = maybe
            .flat_map(|s| &sites[s])
            .filter(|s| s.now == Now::There);
        let label = match maybe.filter(|s| filter.takes(s.kind)).all(is_upgrade) {
            true => "Upgrade installed",
            false => "Could be there",
        };
        painted.hollow.legend = Some((AVAILABLE, format!("{label} ({n})")));
    }
    painted.hollow.systems = hollow;
    painted
}

fn is_upgrade(site: &Site) -> bool {
    site.source == Source::Hub
}

/// What a site is like now, in words.
pub fn state(site: &Site, now: i64) -> String {
    match site.now {
        Now::Available => "available".into(),
        Now::Expected(_) => "back by now".into(),
        Now::Mined(Back::At(t)) => format!("back in {}", span(t - now)),
        Now::Mined(Back::By(t)) => format!("back in {} at most", span(t - now)),
        Now::Mined(Back::Unknown) => "mined out".into(),
        Now::There if is_upgrade(site) => "upgrade installed".into(),
        Now::There => "could be there".into(),
    }
}

/// For by a system's name: what's available, or else the next one back and
/// what may be there.
pub fn short(sites: &[Site], filter: Filter, now: i64) -> Vec<Note> {
    let sites: Vec<&Site> = sites.iter().filter(|s| filter.takes(s.kind)).collect();
    let available = sites.iter().filter(|s| s.now.is_available());
    let mut said: Vec<&Site> = available.copied().collect();
    if said.is_empty() {
        // They come in the order they're back: the first is enough.
        let next = sites.iter().position(|s| matches!(s.now, Now::Mined(_)));
        let says = |(i, s): &(usize, &&Site)| Some(*i) == next || s.now == Now::There;
        let sites = sites.iter().enumerate().filter(says);
        said = sites.map(|(_, site)| *site).collect();
    }
    lines(&said, LINES, |site| line(site, cut(&site.name), now))
}

/// All the sites of a system, for when it's pointed at.
pub fn all(sites: &[Site], filter: Filter, now: i64) -> Vec<Note> {
    let sites: Vec<&Site> = sites.iter().filter(|s| filter.takes(s.kind)).collect();
    lines(&sites, ALL_LINES, |site| line(site, site.name.clone(), now))
}

fn lines(sites: &[&Site], most: usize, line: impl Fn(&Site) -> Note) -> Vec<Note> {
    // One more takes as much room as saying that there is.
    let most = match sites.len() == most + 1 {
        true => most + 1,
        false => most,
    };
    let mut lines: Vec<Note> = sites.iter().take(most).map(|s| line(s)).collect();
    if sites.len() > most {
        lines.push(Note::quiet(format!("+{} more", sites.len() - most)));
    }
    lines
}

/// Only what isn't plain is said of one that's available.
fn line(site: &Site, name: String, now: i64) -> Note {
    let text = match site.now {
        Now::Available => name,
        _ => format!("{name}, {}", state(site, now)),
    };
    Note {
        text,
        stands_out: site.now.is_available(),
    }
}

/// A name no longer than has room; pointing at the system shows all of it.
fn cut(name: &str) -> String {
    match name.char_indices().nth(LONGEST) {
        Some(_) => {
            let start: String = name.chars().take(LONGEST - 1).collect();
            format!("{}…", start.trim_end())
        }
        None => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;

    fn site(name: &str, kind: Kind, now: Now, source: Source) -> Site {
        Site {
            name: name.into(),
            kind,
            now,
            respawn: None,
            source,
            heard: 0,
        }
    }

    fn sites() -> Sites {
        let mined = Now::Mined(Back::At(15_660));
        let ore = |now| site("Veldspar Deposit", Kind::Ore, now, Source::Copied);
        let ice = |now| site("Blue Ice Belt", Kind::Ice, now, Source::Copied);
        let hub = site("Veldspar Array", Kind::Ore, Now::There, Source::Hub);
        [
            (1, vec![ore(Now::Available), ice(mined)]),
            (2, vec![ore(mined)]),
            (3, vec![hub.clone()]),
            (4, vec![ore(Now::Expected(0)), hub]),
        ]
        .into()
    }

    #[test]
    fn the_best_of_a_system_is_its_colour() {
        let painted = paint(&sites(), Filter::All, 6, &[0, 1, 2, 3]);
        let [blue, dim] = [Some(AVAILABLE), Some(MINED)];
        assert_eq!(painted.systems, [None, blue, dim, blue, blue, None]);
        // An upgrade doesn't say that it's there now: a dot of its own.
        assert_eq!(painted.hollow.systems, [3].into());
        let hollow = painted.hollow.legend.map(|l| l.1);
        assert_eq!(hollow.as_deref(), Some("Upgrade installed (1)"));
        // Of what's in the chart.
        let legend: Vec<&str> = painted.legend.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(legend, ["Available (1)", "All mined out (1)"]);
        // Only what's asked for.
        let ice = paint(&sites(), Filter::Ice, 6, &[1]);
        assert_eq!(ice.systems, [None, dim, None, None, None, None]);
    }

    /// What isn't known may be there: not all is mined out.
    #[test]
    fn unknown_ranks_above_mined_out() {
        let hub = site("Veldspar Array", Kind::Ore, Now::There, Source::Hub);
        let told = site("Omber Deposit", Kind::Ore, Now::There, Source::Copied);
        let ice = Now::Mined(Back::Unknown);
        let ice = site("Blue Ice Belt", Kind::Ice, ice, Source::Copied);
        let sites: Sites = [(0, vec![ice, hub]), (1, vec![told])].into();
        let legend = |shown: &[usize]| {
            let painted = paint(&sites, Filter::All, 2, shown);
            assert_eq!(painted.systems, [Some(AVAILABLE); 2]);
            assert_eq!(painted.hollow.systems, [0, 1].into());
            assert_eq!(painted.legend, []);
            painted.hollow.legend.map(|l| l.1).unwrap()
        };
        // Of the systems shown, and of the sites that nothing is known of.
        assert_eq!(legend(&[0]), "Upgrade installed (1)");
        assert_eq!(legend(&[0, 1]), "Could be there (2)");
        let ice = paint(&sites, Filter::Ice, 2, &[0, 1]);
        assert_eq!(ice.systems, [Some(MINED), None]);
    }

    /// The lines, with a star before those that stand out.
    fn starred(notes: Vec<Note>) -> Vec<String> {
        let star = |n: Note| format!("{}{}", if n.stands_out { "*" } else { "" }, n.text);
        notes.into_iter().map(star).collect()
    }

    #[test]
    fn what_is_said_by_a_name() {
        let of = |system, filter| starred(short(&sites()[&system], filter, 0));
        let all = |system, filter| starred(all(&sites()[&system], filter, 0));
        let both = ["*Veldspar Deposit", "Blue Ice Belt, back in 4h 21m"];
        assert_eq!(of(1, Filter::All), both[..1]);
        assert_eq!(all(1, Filter::All), both);
        // Of what's asked for, nothing is available.
        assert_eq!(of(1, Filter::Ice), both[1..]);
        assert_eq!(all(1, Filter::Ice), both[1..]);
        assert_eq!(of(3, Filter::All), ["Veldspar Array, upgrade installed"]);
        let back = "*Veldspar Deposit, back by now";
        assert_eq!(of(4, Filter::Ore), [back]);
        let both = [back, "Veldspar Array, upgrade installed"];
        assert_eq!(all(4, Filter::Ore), both);
    }

    #[test]
    fn the_next_one_back_is_enough() {
        let ore = |name, now| site(name, Kind::Ore, now, Source::Copied);
        let mined = [
            ore("Omber Deposit", Now::Mined(Back::By(7_200))),
            ore("Veldspar Deposit", Now::Mined(Back::At(10_800))),
            ore("Scordite Deposit", Now::Mined(Back::Unknown)),
        ];
        let of = |sites: &[Site]| starred(short(sites, Filter::All, 0));
        let next = "Omber Deposit, back in 2h 00m at most";
        assert_eq!(of(&mined), [next]);
        assert_eq!(of(&mined[2..]), ["Scordite Deposit, mined out"]);
        let mut sites = mined.to_vec();
        sites.push(ore("Kernite Deposit", Now::There));
        assert_eq!(of(&sites), [next, "Kernite Deposit, could be there"]);
        assert_eq!(all(&sites, Filter::All, 0).len(), 4);
    }

    /// What's counted is only what would be shown.
    #[test]
    fn many_sites_and_long_names() {
        let mined = Now::Mined(Back::At(60));
        let mut sites = vec![site("Veldspar Deposit", Kind::Ore, mined, Source::Scan); 20];
        let mut of = |n| {
            let one = site("Omber Deposit", Kind::Ore, Now::Available, Source::Scan);
            sites.splice(0..0, vec![one; n]);
            starred(short(&sites, Filter::All, 0))
        };
        assert_eq!(of(4), ["*Omber Deposit"; 4]);
        assert_eq!(of(5)[3..], ["+6 more"]);
        assert_eq!(starred(all(&sites, Filter::All, 0))[12..], ["+17 more"]);

        let long = format!("Veldspar {}", "é".repeat(60));
        let long = [site(&long, Kind::Ore, mined, Source::Copied)];
        let said = &of_one(&long);
        assert!(said.ends_with("é…, back in 1m"), "{said}");
        assert_eq!(said.split(',').next().unwrap().chars().count(), LONGEST);
        let all = starred(all(&long, Filter::All, 0));
        assert_eq!(all, [format!("{}, back in 1m", long[0].name)]);
        let game = "Average Hedbergite, Hemorphite and Jaspet Deposit";
        let game = [site(game, Kind::Ore, Now::Available, Source::Copied)];
        assert_eq!(of_one(&game), format!("*{}", game[0].name));
    }

    fn of_one(sites: &[Site]) -> String {
        starred(short(sites, Filter::All, 0)).remove(0)
    }

    /// Whatever a page calls it, the words here are ours.
    #[test]
    fn a_page_in_another_language() {
        use crate::mining::{book::Book, columns, table::Table};
        let text = "Système\tGisement\tÉtat\tRetour\n\
            Jita\tGisement de kernite\tbof\t4:21:15\nJita\tCeinture de glace bleue\touf\t-\n\
            Amarr\tGisement de kernite\tbof\t0:12:05\nAmarr\tCeinture de glace bleue\tbof\t2:00:00";
        let table = Table::from_text(text).unwrap();
        let reading = columns::read(&table, &Default::default(), 0);
        let mut book = Book::default();
        book.replace(&Source::Copied, reading.reports);
        let sites = book.sites(0);
        let of = |system: u32| starred(short(&sites[&system], Filter::All, 0));
        assert_eq!(of(30000142), ["*Blue Ice Belt"]);
        let [next] = &of(30002187)[..] else { panic!() };
        assert!(next.ends_with(", back in 12m"), "{next}");
        let words = ["bof", "ouf", "Retour"];
        assert!(!words.iter().any(|w| next.contains(w)), "{next}");
    }
}
