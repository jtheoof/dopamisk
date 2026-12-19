//! The map's Mining colours: where there's something to mine, where all is
//! mined out, and what's said of it by a system's name.

use super::colors::{Hollow, Painted, AVAILABLE, MINED};
use crate::mining::book::{Back, Now, Site, Source};
use crate::mining::settings::Filter;
use crate::mining::time::span;
use std::collections::{HashMap, HashSet};

/// The most sites by a system's name.
const LINES: usize = 3;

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

/// The sites of a system, for by its name: only what isn't plain is said of
/// one that's available.
pub fn lines(sites: &[Site], filter: Filter, now: i64) -> Vec<String> {
    let sites: Vec<&Site> = sites.iter().filter(|s| filter.takes(s.kind)).collect();
    // One more takes as much room as saying that there is.
    let most = if sites.len() == LINES + 1 {
        LINES + 1
    } else {
        LINES
    };
    let line = |site: &&Site| match site.now {
        Now::Available => site.name.clone(),
        _ => format!("{}, {}", site.name, state(site, now)),
    };
    let mut lines: Vec<String> = sites.iter().take(most).map(line).collect();
    if sites.len() > most {
        lines.push(format!("+{} more", sites.len() - most));
    }
    lines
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

    #[test]
    fn what_is_said_by_a_name() {
        let of = |system, filter| lines(&sites()[&system], filter, 0);
        let both = ["Veldspar Deposit", "Blue Ice Belt, back in 4h 21m"];
        assert_eq!(of(1, Filter::All), both);
        assert_eq!(of(1, Filter::Ice), both[1..]);
        assert_eq!(of(3, Filter::All), ["Veldspar Array, upgrade installed"]);
        assert_eq!(of(4, Filter::Ore)[0], "Veldspar Deposit, back by now");
        let many = |n| {
            let one = site("Veldspar Deposit", Kind::Ore, Now::Available, Source::Scan);
            lines(&vec![one; n], Filter::All, 0)
        };
        assert_eq!(
            (many(4).len(), many(4)[3].as_str()),
            (4, "Veldspar Deposit")
        );
        assert_eq!((many(9).len(), many(9)[3].as_str()), (4, "+6 more"));
    }
}
