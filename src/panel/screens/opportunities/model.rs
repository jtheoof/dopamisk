//! What the Opportunities window lists, worked out from what EVE told.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::Shelf;
use crate::config::{OpportunitySettings, OpportunitySort};
use crate::projects::words::{Career, Corporation, One, Spot};
use crate::scanner::thousands;

/// What's left out. The settings keep all but the corporations: which those
/// are is in the window only, and gone with it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    /// Only those that pay ISK.
    pub pays: bool,
    /// Only those a character of the player's contributed to.
    pub given: bool,
    /// Only those that a character of the player's may still give to.
    pub open: bool,
    /// Only those so many jumps away at the most.
    pub within: Option<u32>,
    /// Corporations, by ID.
    pub left_out: Vec<u64>,
}

impl Filters {
    pub fn new(kept: &OpportunitySettings) -> Self {
        Filters {
            pays: kept.pays,
            given: kept.given,
            open: kept.open,
            within: kept.within,
            left_out: Vec::new(),
        }
    }

    pub fn keep_in(&self, settings: &mut OpportunitySettings) {
        settings.pays = self.pays;
        settings.given = self.given;
        settings.open = self.open;
        settings.within = self.within;
    }

    /// How many are on.
    pub fn count(&self) -> usize {
        let on = [self.pays, self.given, self.open, self.within.is_some()];
        on.iter().filter(|on| **on).count() + usize::from(!self.left_out.is_empty())
    }

    fn lets(&self, corporation: &Corporation, one: &One, jumps: Option<u32>) -> bool {
        let within = |most| jumps.is_some_and(|jumps| jumps <= most);
        !self.left_out.contains(&corporation.id)
            && (!self.pays || one.reward.is_some_and(|r| r.remaining > 0.))
            && (!self.given || one.givers().next().is_some())
            && (!self.open || corporation.members.iter().any(|id| one.takes(*id)))
            && self.within.is_none_or(within)
    }
}

pub struct Asked<'a> {
    pub active: bool,
    pub shelf: Shelf,
    /// In lowercase.
    pub term: &'a str,
    pub filters: &'a Filters,
    pub sort: OpportunitySort,
    /// By corporation: how many jumps each system is from the nearest of the
    /// player's characters in it.
    pub jumps: &'a HashMap<u64, HashMap<usize, u32>>,
}

/// A project, by its index in its corporation's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub project: usize,
    pub jumps: Option<u32>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Listed {
    /// The corporations, by their index, with what's listed of each.
    pub groups: Vec<(usize, Vec<Row>)>,
    pub shown: usize,
    /// How many there are on each shelf, whatever is searched for.
    pub shelves: Vec<(Shelf, usize)>,
}

/// A project, by its corporation's ID and its own.
pub type Which = (u64, String);

impl Listed {
    /// All that's listed, in order.
    pub fn order(&self, all: &[Corporation]) -> Vec<Which> {
        let of = |(c, rows): &(usize, Vec<Row>)| {
            let of = &all[*c];
            let ids = rows.iter().map(|row| of.projects[row.project].id.clone());
            ids.map(|id| (of.id, id)).collect::<Vec<_>>()
        };
        self.groups.iter().flat_map(of).collect()
    }

    /// Have what was listed before in the order it was in, and what's new
    /// after it. Whether that's another order than it had.
    pub fn keep_order(&mut self, before: &[Which], all: &[Corporation]) -> bool {
        let was = before.iter().enumerate();
        let was: HashMap<(u64, &str), usize> =
            was.map(|(i, (of, id))| ((*of, &id[..]), i)).collect();
        let mut moved = false;
        for (c, rows) in &mut self.groups {
            let of = &all[*c];
            let place = |row: &Row| {
                let id = &of.projects[row.project].id[..];
                was.get(&(of.id, id)).copied().unwrap_or(usize::MAX)
            };
            moved |= !rows.is_sorted_by_key(place);
            rows.sort_by_key(place);
        }
        moved
    }

    pub fn on(&self, shelf: Shelf) -> usize {
        let there = self.shelves.iter().find(|(s, _)| *s == shelf);
        there.map_or(0, |(_, count)| *count)
    }
}

impl Shelf {
    fn has(self, one: &One) -> bool {
        match self {
            Shelf::All | Shelf::Projects => true,
            Shelf::Career(career) => one.career == Some(career),
            Shelf::Tag(tag) => one.kind.is_some_and(|k| k.tags.contains(&tag)),
        }
    }
}

pub fn find<'a>(
    all: &'a [Corporation],
    corporation: u64,
    id: &str,
) -> Option<(&'a Corporation, &'a One)> {
    let corporation = all.iter().find(|c| c.id == corporation)?;
    let one = corporation.projects.iter().find(|p| p.id == id)?;
    Some((corporation, one))
}

/// The nearest of the places where it can be done, and how far it is.
pub fn nearest<'a>(
    spots: &'a [Spot],
    jumps: Option<&HashMap<usize, u32>>,
) -> Option<(&'a Spot, Option<u32>)> {
    let far = |spot: &Spot| {
        let systems = spot.systems.iter();
        systems.filter_map(|s| jumps?.get(s).copied()).min()
    };
    let all = spots.iter().map(|spot| (spot, far(spot)));
    all.min_by_key(|(_, far)| far.unwrap_or(u32::MAX))
}

pub fn list(all: &[Corporation], asked: &Asked) -> Listed {
    let mut listed = Listed::default();
    let mut shelves: Vec<(Shelf, usize)> = [Shelf::All, Shelf::Projects]
        .into_iter()
        .chain(Career::ALL.map(Shelf::Career))
        .map(|shelf| (shelf, 0))
        .collect();
    let mut tags: Vec<(&'static str, usize)> = Vec::new();
    for (at, corporation) in all.iter().enumerate() {
        let jumps = asked.jumps.get(&corporation.id);
        let mut rows = Vec::new();
        for (project, one) in corporation.projects.iter().enumerate() {
            if asked.active && !one.is_active() {
                continue;
            }
            for (_, count) in shelves.iter_mut().filter(|(shelf, _)| shelf.has(one)) {
                *count += 1;
            }
            for tag in one.kind.iter().flat_map(|k| k.tags) {
                match tags.iter_mut().find(|(there, _)| there == tag) {
                    Some((_, count)) => *count += 1,
                    None => tags.push((tag, 1)),
                }
            }
            let jumps = nearest(&one.spots, jumps).and_then(|(_, far)| far);
            let found = asked.term.split_whitespace().all(|word| one.says(word));
            if asked.shelf.has(one) && found && asked.filters.lets(corporation, one, jumps) {
                rows.push(Row { project, jumps });
            }
        }
        let one = |row: &Row| &corporation.projects[row.project];
        rows.sort_by(|a, b| {
            let by = compare(asked.sort, (one(a), a.jumps), (one(b), b.jumps));
            by.then_with(|| one(a).name.to_lowercase().cmp(&one(b).name.to_lowercase()))
        });
        listed.shown += rows.len();
        if !rows.is_empty() {
            listed.groups.push((at, rows));
        }
    }
    tags.sort_unstable();
    shelves.extend(
        tags.into_iter()
            .map(|(tag, count)| (Shelf::Tag(tag), count)),
    );
    listed.shelves = shelves;
    listed
}

type With<'a> = (&'a One, Option<u32>);

/// What isn't known is last.
fn compare(sort: OpportunitySort, (a, near_a): With, (b, near_b): With) -> Ordering {
    let isk = |one: &One| one.reward.map_or(0., |r| r.remaining);
    match sort {
        OpportunitySort::Name => Ordering::Equal,
        OpportunitySort::Progress => b.share().total_cmp(&a.share()),
        OpportunitySort::Reward => isk(b).total_cmp(&isk(a)),
        OpportunitySort::Distance => (near_a.unwrap_or(u32::MAX)).cmp(&near_b.unwrap_or(u32::MAX)),
        OpportunitySort::Expires => {
            (a.expires.unwrap_or(i64::MAX)).cmp(&b.expires.unwrap_or(i64::MAX))
        }
        OpportunitySort::Newest => b.created.cmp(&a.created),
    }
}

pub fn number(n: i64) -> String {
    thousands(n.max(0).unsigned_abs())
}

/// "26,705,000 ISK". A pay of less than one has its cents.
pub fn isk(amount: f64) -> String {
    match amount {
        a if a > 0. && a < 1. => format!("{a:.2} ISK"),
        a => format!("{} ISK", thousands(a.max(0.).round() as u64)),
    }
}

/// "1d 7h", "7h 4m" or "4m". None once it's over.
pub fn left(until: i64, now: i64) -> Option<String> {
    let minutes = until.saturating_sub(now) / 60;
    let (days, hours, rest) = (minutes / (24 * 60), minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        _ if until <= now => None,
        (0, 0) => Some(format!("{}m", rest.max(1))),
        (0, _) => Some(format!("{hours}h {rest}m")),
        _ => Some(format!("{days}d {hours}h")),
    }
}

/// How far a place is, as the game says it.
pub fn away(jumps: u32) -> String {
    match jumps {
        0 => "Current System".into(),
        1 => "1 jump".into(),
        jumps => format!("{jumps} jumps"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{Progress, Reward, State, Terms};

    const ANA: u64 = 90_000_001;

    fn one(name: &str) -> One {
        One {
            id: name.into(),
            name: name.into(),
            kind: None,
            career: None,
            description: String::new(),
            state: State::Active,
            progress: Progress {
                current: 10,
                desired: 100,
            },
            reward: None,
            terms: Terms::default(),
            expires: None,
            created: None,
            spots: Vec::new(),
            facts: Vec::new(),
            given: Default::default(),
        }
    }

    fn at(system: usize) -> Spot {
        Spot {
            name: Some(format!("System {system}")),
            seen_by: None,
            systems: vec![system],
            goal: None,
            is_system: true,
            kind: "System",
        }
    }

    fn corporation(projects: Vec<One>) -> Vec<Corporation> {
        vec![Corporation {
            id: 1,
            name: Some("Example Corp".into()),
            members: vec![ANA],
            told: None,
            projects,
        }]
    }

    fn names(all: &[Corporation], asked: &Asked) -> Vec<String> {
        let listed = list(all, asked);
        let rows = listed.groups.iter().flat_map(|(c, rows)| {
            rows.iter()
                .map(|row| all[*c].projects[row.project].name.clone())
        });
        rows.collect()
    }

    #[test]
    fn filters_and_sorts() {
        let pays = One {
            reward: Some(Reward {
                initial: 100.,
                remaining: 50.,
            }),
            spots: vec![at(7), at(8)],
            career: Some(Career::Explorer),
            ..one("Beacon")
        };
        let given = One {
            given: [(ANA, 5)].into(),
            progress: Progress {
                current: 90,
                desired: 100,
            },
            spots: vec![at(9)],
            expires: Some(5),
            ..one("anchor")
        };
        let full = One {
            given: [(ANA, 5)].into(),
            terms: Terms {
                participation_limit: Some(5),
                ..Terms::default()
            },
            ..one("Cargo")
        };
        let all = corporation(vec![pays, given, full]);
        let jumps = HashMap::from([(1, HashMap::from([(8, 0), (7, 1), (9, 3)]))]);
        let ask = |active, shelf, term, filters: &Filters, sort| {
            names(
                &all,
                &Asked {
                    active,
                    shelf,
                    term,
                    filters,
                    sort,
                    jumps: &jumps,
                },
            )
        };
        let (none, by_name) = (Filters::default(), OpportunitySort::Name);
        let every = |sort| ask(false, Shelf::Projects, "", &none, sort);
        assert_eq!(every(by_name), ["anchor", "Beacon", "Cargo"]);
        assert_eq!(every(OpportunitySort::Progress)[0], "anchor");
        assert_eq!(every(OpportunitySort::Reward)[0], "Beacon");
        let near = every(OpportunitySort::Distance);
        assert_eq!(near, ["Beacon", "anchor", "Cargo"]);
        assert_eq!(every(OpportunitySort::Expires)[0], "anchor");
        // The limit of the third is reached.
        assert_eq!(ask(true, Shelf::All, "", &none, by_name), ["anchor"]);
        let explorer = Shelf::Career(Career::Explorer);
        assert_eq!(ask(false, explorer, "", &none, by_name), ["Beacon"]);
        assert_eq!(
            ask(false, Shelf::All, "system 9", &none, by_name),
            ["anchor"]
        );
        let with = |set: fn(&mut Filters)| {
            let mut filters = Filters::default();
            set(&mut filters);
            assert_eq!(filters.count(), 1);
            ask(false, Shelf::All, "", &filters, by_name)
        };
        assert_eq!(with(|f| f.pays = true), ["Beacon"]);
        assert_eq!(with(|f| f.given = true), ["anchor", "Cargo"]);
        assert_eq!(with(|f| f.open = true), ["anchor", "Beacon"]);
        assert_eq!(with(|f| f.within = Some(0)), ["Beacon"]);
        assert!(with(|f| f.left_out = vec![1]).is_empty());
    }

    #[test]
    fn cards_stay_in_their_place_when_something_changes() {
        let list_by = |all: &[Corporation]| {
            let asked = Asked {
                active: false,
                shelf: Shelf::All,
                term: "",
                filters: &Filters::default(),
                sort: OpportunitySort::Progress,
                jumps: &HashMap::new(),
            };
            list(all, &asked)
        };
        let done = |name, current| One {
            progress: Progress {
                current,
                desired: 100,
            },
            ..one(name)
        };
        let ids = |order: Vec<Which>| -> Vec<String> { order.into_iter().map(|w| w.1).collect() };
        let all = corporation(vec![done("Beacon", 60), done("Cargo", 50)]);
        let before = list_by(&all).order(&all);
        assert_eq!(ids(before.clone()), ["Beacon", "Cargo"]);
        let all = corporation(vec![
            done("Anchor", 99),
            done("Beacon", 60),
            done("Cargo", 70),
        ]);
        let mut listed = list_by(&all);
        assert_eq!(ids(listed.order(&all)), ["Anchor", "Cargo", "Beacon"]);
        assert!(listed.keep_order(&before, &all));
        assert_eq!(ids(listed.order(&all)), ["Beacon", "Cargo", "Anchor"]);
        // One that's gone leaves no hole.
        let all = corporation(vec![done("Cargo", 70)]);
        let mut listed = list_by(&all);
        assert!(!listed.keep_order(&before, &all));
        assert_eq!(ids(listed.order(&all)), ["Cargo"]);
    }

    #[test]
    fn the_settings_keep_no_corporation() {
        let filters = Filters {
            pays: true,
            within: Some(5),
            left_out: vec![98_000_001],
            ..Filters::default()
        };
        let mut settings = OpportunitySettings::default();
        filters.keep_in(&mut settings);
        let kept = Filters::new(&settings);
        assert!(kept.pays && kept.within == Some(5) && kept.left_out.is_empty());
        let file = toml::to_string(&settings).unwrap();
        assert!(!file.contains("98000001"), "{file}");
    }

    #[test]
    fn counts_shelves_whatever_is_searched() {
        let explorer = One {
            career: Some(Career::Explorer),
            ..one("Beacon")
        };
        let all = corporation(vec![explorer, one("Cargo")]);
        let listed = list(
            &all,
            &Asked {
                active: false,
                shelf: Shelf::All,
                term: "nothing like it",
                filters: &Filters::default(),
                sort: OpportunitySort::Name,
                jumps: &HashMap::new(),
            },
        );
        assert_eq!((listed.shown, listed.on(Shelf::All)), (0, 2));
        assert_eq!(listed.on(Shelf::Career(Career::Explorer)), 1);
        assert_eq!(listed.on(Shelf::Career(Career::Soldier)), 0);
    }

    #[test]
    fn numbers_and_times() {
        assert_eq!(isk(26_705_000.4), "26,705,000 ISK");
        assert_eq!(isk(0.25), "0.25 ISK");
        assert_eq!(isk(0.), "0 ISK");
        let said = [(0, None), (30, Some("1m")), (3_600, Some("1h 0m"))];
        for (seconds, text) in said {
            assert_eq!(left(1_000 + seconds, 1_000).as_deref(), text);
        }
        let days = left(86_400 + 7 * 3_600 + 60, 0);
        assert_eq!(days.as_deref(), Some("1d 7h"));
        assert_eq!(away(0), "Current System");
        assert_eq!((away(1), away(8)), ("1 jump".into(), "8 jumps".into()));
    }
}
