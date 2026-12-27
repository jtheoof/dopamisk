//! The map's Mining colours: where there's something to mine, where all is
//! mined out, and what's said of it by a system's name.

use super::colors::{Hollow, Note, Painted, AVAILABLE, MINED};
use crate::eve_data;
use crate::mining::book::{Back, Now, Site, Source};
use crate::mining::settings::Filter;
use crate::mining::time::span;
use crate::scanner::thousands;
use std::collections::{HashMap, HashSet};

/// The most sites by a system's name, and of one that's pointed at.
const LINES: usize = 3;
const ALL_LINES: usize = 12;
/// The longest name by a system's, in characters: all of the game's fit.
pub const LONGEST: usize = 50;
/// The same of a label, where a whole one has no room.
pub const SHORT: usize = 24;
/// The most icons by a system's name.
const ICONS: usize = 4;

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

/// The sites that need no words by a system's name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Icons {
    /// Each by its place in the system's list, and what's mined there first.
    pub shown: Vec<(usize, u32)>,
    /// How many more there are of them.
    pub more: usize,
    /// And how many that are available as well, but take words.
    pub in_words: usize,
}

impl Icons {
    /// How many have a line each when they have labels, and how many are
    /// left to count on one more: as many lines as words take.
    pub fn with_labels(&self) -> (usize, usize) {
        let all = self.shown.len() + self.more + self.in_words;
        let shown = match all == LINES + 1 && self.shown.len() == all {
            true => all,
            false => self.shown.len().min(LINES),
        };
        (shown, all - shown)
    }
}

/// What an icon is enough for: a site that's known to be there now, if
/// there's a picture of what's mined at it.
fn icon(site: &Site, pictured: &[u32]) -> Option<u32> {
    let ore = site.ores.first().filter(|ore| pictured.contains(ore));
    ore.filter(|_| site.now == Now::Available).copied()
}

/// For under a system's name: an icon for each site that one is enough for.
/// [`short`] has the rest.
pub fn icons(sites: &[Site], filter: Filter, pictured: &[u32]) -> Icons {
    let sites = sites.iter().enumerate();
    let sites = sites.filter(|(_, s)| filter.takes(s.kind) && s.now.is_available());
    let mut icons = Icons::default();
    for (i, site) in sites {
        match icon(site, pictured) {
            Some(ore) if icons.shown.len() < ICONS => icons.shown.push((i, ore)),
            Some(_) => icons.more += 1,
            None => icons.in_words += 1,
        }
    }
    icons
}

/// For by a system's name: what's available, but for those with an icon, or
/// else the next one back and what may be there.
pub fn short(sites: &[Site], filter: Filter, pictured: &[u32], now: i64) -> Vec<Note> {
    let sites: Vec<&Site> = sites.iter().filter(|s| filter.takes(s.kind)).collect();
    let available = sites.iter().filter(|s| s.now.is_available());
    let mut said: Vec<&Site> = available.copied().collect();
    if !said.is_empty() {
        said.retain(|site| icon(site, pictured).is_none());
    } else {
        // They come in the order they're back: the first is enough.
        let next = sites.iter().position(|s| matches!(s.now, Now::Mined(_)));
        let says = |(i, s): &(usize, &&Site)| Some(*i) == next || s.now == Now::There;
        let sites = sites.iter().enumerate().filter(says);
        said = sites.map(|(_, site)| *site).collect();
    }
    lines(&said, LINES, |site| {
        line(site, cut(&site.name, LONGEST), now)
    })
}

/// All the sites of a system, for when it's pointed at.
pub fn all(sites: &[Site], filter: Filter, pictured: &[u32], now: i64) -> Vec<Note> {
    let sites: Vec<&Site> = sites.iter().filter(|s| filter.takes(s.kind)).collect();
    lines(&sites, ALL_LINES, |site| {
        let ore = site.ores.first().filter(|ore| pictured.contains(ore));
        let gone = matches!(site.now, Now::Mined(_));
        Note {
            ore: ore.map(|ore| (*ore, gone)),
            ..line(site, site.name.clone(), now)
        }
    })
}

/// What an ore is worth, by EVE's average prices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worth {
    /// In ISK, for each m³ that's mined.
    pub each_m3: f64,
    /// It's the price of the raw ore: EVE has none for the compressed one,
    /// which is what's traded.
    pub raw: bool,
}

pub fn worth(ore: u32, prices: &HashMap<u32, f64>) -> Option<Worth> {
    let volume = eve_data::types().get(ore)?.volume;
    let price = |id: u32| prices.get(&id).filter(|p| **p > 0.0 && volume > 0.0);
    // One unit of it is one compressed.
    let pressed = eve_data::sites().compressed(ore).and_then(price);
    let (price, raw) = match pressed {
        Some(price) => (price, false),
        None => (price(ore)?, true),
    };
    Some(Worth {
        each_m3: price / volume,
        raw,
    })
}

impl Worth {
    /// "about 186 ISK per m³".
    pub fn said(&self) -> String {
        let isk = match self.each_m3 {
            isk if isk < 9.95 => format!("{isk:.1}"),
            isk => thousands(isk.round() as u64),
        };
        format!("about {isk} ISK per m³")
    }
}

/// How much room a unit of an ore takes: "4 m³ per unit".
pub fn volume(ore: u32) -> Option<String> {
    let volume = eve_data::types().get(ore)?.volume;
    let volume = match volume.fract() == 0.0 {
        true => thousands(volume as u64),
        false => volume.to_string(),
    };
    Some(format!("{volume} m³ per unit"))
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
        ore: None,
    }
}

/// A name of no more characters than `most`; pointing at the system shows
/// all of it. A number at its end stays: it's all that tells an array from
/// the next.
pub fn cut(name: &str, most: usize) -> String {
    if name.chars().count() <= most {
        return name.to_string();
    }
    let is_number = |end: &str| end.len() < 3 && end.chars().all(|c| c.is_ascii_digit());
    let number = name.rsplit_once(' ').filter(|(_, end)| is_number(end));
    let end = number.map_or("…".into(), |(_, end)| format!("… {end}"));
    let room = most - end.chars().count();
    let start: String = name.chars().take(room).collect();
    format!("{}{end}", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::sites::Kind;

    fn site(name: &str, kind: Kind, now: Now, source: Source) -> Site {
        Site {
            name: name.into(),
            kind,
            ores: eve_data::sites().ores(name),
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
        let of = |system, filter| starred(short(&sites()[&system], filter, &[], 0));
        let all = |system, filter| starred(all(&sites()[&system], filter, &[], 0));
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
        let of = |sites: &[Site]| starred(short(sites, Filter::All, &[], 0));
        let next = "Omber Deposit, back in 2h 00m at most";
        assert_eq!(of(&mined), [next]);
        assert_eq!(of(&mined[2..]), ["Scordite Deposit, mined out"]);
        let mut sites = mined.to_vec();
        sites.push(ore("Kernite Deposit", Now::There));
        assert_eq!(of(&sites), [next, "Kernite Deposit, could be there"]);
        assert_eq!(all(&sites, Filter::All, &[], 0).len(), 4);
    }

    /// What's counted is only what would be shown.
    #[test]
    fn many_sites_and_long_names() {
        let mined = Now::Mined(Back::At(60));
        let mut sites = vec![site("Veldspar Deposit", Kind::Ore, mined, Source::Scan); 20];
        let mut of = |n| {
            let one = site("Omber Deposit", Kind::Ore, Now::Available, Source::Scan);
            sites.splice(0..0, vec![one; n]);
            starred(short(&sites, Filter::All, &[], 0))
        };
        assert_eq!(of(4), ["*Omber Deposit"; 4]);
        assert_eq!(of(5)[3..], ["+6 more"]);
        assert_eq!(
            starred(all(&sites, Filter::All, &[], 0))[12..],
            ["+17 more"]
        );

        let long = format!("Veldspar {}", "é".repeat(60));
        let long = [site(&long, Kind::Ore, mined, Source::Copied)];
        let said = &of_one(&long);
        assert!(said.ends_with("é…, back in 1m"), "{said}");
        assert_eq!(said.split(',').next().unwrap().chars().count(), LONGEST);
        let all = starred(all(&long, Filter::All, &[], 0));
        assert_eq!(all, [format!("{}, back in 1m", long[0].name)]);
        let game = "Average Hedbergite, Hemorphite and Jaspet Deposit";
        let game = [site(game, Kind::Ore, Now::Available, Source::Copied)];
        assert_eq!(of_one(&game), format!("*{}", game[0].name));
    }

    fn of_one(sites: &[Site]) -> String {
        starred(short(sites, Filter::All, &[], 0)).remove(0)
    }

    #[test]
    fn an_icon_is_enough_for_what_is_there_now() {
        let at = |name, now| site(name, Kind::Ore, now, Source::Copied);
        let mined = Now::Mined(Back::At(60));
        let sites = [
            at("Nocxite III-Grade Deposit", Now::Available),
            at("Small Asteroid Cluster", Now::Available),
            at("Dark Ochre and Gneiss Deposit", Now::Available),
            at("Veldspar Deposit", Now::Expected(0)),
            at("Omber Deposit", mined),
        ];
        let first = |i: usize| sites[i].ores[0];
        let pictured = [0, 2, 3, 4].map(first);
        let icons = |sites: &[Site], filter| super::icons(sites, filter, &pictured);
        let there = icons(&sites, Filter::All);
        // By their place in the list, one each.
        assert_eq!(there.shown, [(0, first(0)), (2, first(2))]);
        assert_eq!((there.more, there.in_words), (0, 2));
        let said = |sites: &[Site]| starred(short(sites, Filter::All, &pictured, 0));
        // Without a picture, or not seen since: in words.
        let words = ["*Small Asteroid Cluster", "*Veldspar Deposit, back by now"];
        assert_eq!(said(&sites), words);
        // With nothing else there, what's mined out isn't told of.
        assert_eq!(said(&[sites[0].clone(), sites[4].clone()]), [""; 0]);
        // What's gone has no icon alone.
        assert_eq!(icons(&sites[4..], Filter::All), Icons::default());
        assert_eq!(said(&sites[4..]), ["Omber Deposit, back in 1m"]);
        assert_eq!(icons(&sites, Filter::Ice), Icons::default());
        // Pointed at, all have words, after what's mined there.
        let all = all(&sites, Filter::All, &pictured, 0);
        let ores: Vec<_> = all.iter().map(|n| n.ore).collect();
        let ore = |i, gone| Some((first(i), gone));
        let each = [
            ore(0, false),
            None,
            ore(2, false),
            ore(3, false),
            ore(4, true),
        ];
        assert_eq!(ores, each);
        // Four, and how many more.
        let many = vec![sites[0].clone(); 6];
        let many = icons(&many, Filter::All);
        assert_eq!((many.shown.len(), many.more, many.in_words), (4, 2, 0));
        // Not yet there: as without pictures.
        assert_eq!(super::icons(&sites, Filter::All, &[]).shown, []);
        assert_eq!(starred(short(&sites, Filter::All, &[], 0)).len(), 4);
    }

    #[test]
    fn what_an_ore_is_worth() {
        let ore = |name| eve_data::sites().ores(name)[0];
        let (nocxite, veldspar) = (ore("Nocxite"), ore("Veldspar"));
        let pressed = eve_data::sites().compressed(nocxite).unwrap();
        let prices = HashMap::from([(veldspar, 9.6), (nocxite, 2_000.0), (pressed, 7_428.0)]);
        let said = |ore| worth(ore, &prices).map(|w| (w.said(), w.raw));
        assert_eq!(said(veldspar), Some(("about 96 ISK per m³".into(), true)));
        // One unit of it is one compressed; the room is the raw one's.
        let nocxite = said(nocxite);
        assert_eq!(nocxite, Some(("about 1,857 ISK per m³".into(), false)));
        assert_eq!(said(ore("Mercoxit")), None);
        let cheap = Worth {
            each_m3: 4.24,
            raw: false,
        };
        assert_eq!(cheap.said(), "about 4.2 ISK per m³");
        assert_eq!(volume(veldspar).as_deref(), Some("0.1 m³ per unit"));
        let ice = volume(ore("Blue Ice"));
        assert_eq!(ice.as_deref(), Some("1,000 m³ per unit"));
    }

    #[test]
    fn a_label_loses_only_its_end() {
        let long = "Average Hedbergite, Hemorphite and Jaspet Deposit";
        assert_eq!(cut(long, LONGEST), long);
        assert_eq!(cut(long, SHORT), "Average Hedbergite, Hem…");
        assert_eq!(
            cut("Enormous Mercoxit Deposit", SHORT),
            "Enormous Mercoxit Depos…"
        );
        assert_eq!(cut("White Glaze Belt", SHORT), "White Glaze Belt");
        let array = cut("Isogen Prospecting Array 3", SHORT);
        assert_eq!(array, "Isogen Prospecting Ar… 3");
        // No two of the game's names are the same then.
        let file = include_str!("../../assets/eve/sites.json");
        let file: serde_json::Value = serde_json::from_str(file).unwrap();
        let sites = file["sites"].as_array().unwrap();
        let short = sites
            .iter()
            .map(|site| cut(site[1].as_str().unwrap(), SHORT));
        let short: Vec<String> = short.collect();
        assert!(short.iter().all(|name| name.chars().count() <= SHORT));
        assert_eq!(short.iter().collect::<HashSet<_>>().len(), sites.len());
    }

    #[test]
    fn labels_take_as_many_lines_as_words() {
        let of = |shown, more, in_words| {
            let icons = Icons {
                shown: vec![(0, 0); shown],
                more,
                in_words,
            };
            icons.with_labels()
        };
        assert_eq!(of(2, 0, 0), (2, 0));
        // "+1" would take the line of the fourth.
        assert_eq!(of(4, 0, 0), (4, 0));
        assert_eq!(of(4, 1, 0), (3, 2));
        // One that has no icon is counted.
        assert_eq!(of(4, 0, 1), (3, 2));
        assert_eq!(of(1, 0, 1), (1, 1));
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
        let of = |system: u32| starred(short(&sites[&system], Filter::All, &[], 0));
        assert_eq!(of(30000142), ["*Blue Ice Belt"]);
        let [next] = &of(30002187)[..] else { panic!() };
        assert!(next.ends_with(", back in 12m"), "{next}");
        let words = ["bof", "ouf", "Retour"];
        assert!(!words.iter().any(|w| next.contains(w)), "{next}");
    }
}
