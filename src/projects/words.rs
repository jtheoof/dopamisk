//! The projects as they're shown: EVE's keys and IDs in the game's words, and
//! what's worked out of its numbers.

use super::load::Projects;
use super::{Details, Place, Progress, Project, Reward, State, Task, Terms, Thing};
use crate::eve_data;
use crate::intel::chat_log::parse_time;
use crate::notifications::tidy;
use crate::structures::{self, kinds};
use std::collections::BTreeMap;

/// A corporation of the player's characters.
#[derive(Clone)]
pub struct Corporation {
    pub id: u64,
    pub name: Option<String>,
    /// The player's characters in it.
    pub members: Vec<u64>,
    /// When EVE last said what projects there are, in Unix time.
    pub told: Option<i64>,
    pub projects: Vec<One>,
}

/// A project.
#[derive(Clone)]
pub struct One {
    pub id: String,
    pub name: String,
    /// None until EVE said.
    pub kind: Option<&'static Kind>,
    pub career: Option<Career>,
    pub description: String,
    pub state: State,
    pub progress: Progress,
    pub reward: Option<Reward>,
    pub terms: Terms,
    /// Unix times.
    pub expires: Option<i64>,
    pub created: Option<i64>,
    /// Where it's to be done. None: anywhere.
    pub spots: Vec<Spot>,
    /// What else there is to know of what's to be done.
    pub facts: Vec<Fact>,
    /// What each of the player's characters gave, by ID.
    pub given: BTreeMap<u64, i64>,
}

#[derive(Clone, PartialEq)]
pub struct Spot {
    /// None if EVE doesn't tell.
    pub name: Option<String>,
    /// Whose login told of it: it goes with them.
    pub seen_by: Option<u64>,
    /// Their indices in `eve_data::universe`: several of a constellation or
    /// a region.
    pub systems: Vec<usize>,
    /// Where a route can lead to, by ID.
    pub goal: Option<u64>,
    pub is_system: bool,
    /// What a route leads to: `kinds::SYSTEM`, `kinds::STATIONS` or the
    /// structure's type.
    pub kind: &'static str,
}

#[derive(Clone, PartialEq)]
pub struct Fact {
    pub label: &'static str,
    pub icon: Mark,
    pub says: String,
}

/// The path a project is on, as EVE sorts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Career {
    Enforcer,
    Explorer,
    Industrialist,
    Soldier,
}

impl Career {
    pub const ALL: [Career; 4] = [
        Career::Enforcer,
        Career::Explorer,
        Career::Industrialist,
        Career::Soldier,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Career::Enforcer => "Enforcer",
            Career::Explorer => "Explorer",
            Career::Industrialist => "Industrialist",
            Career::Soldier => "Soldier of Fortune",
        }
    }

    fn of(name: &str) -> Option<Career> {
        Career::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// What a drawing says, whatever it looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    Rats,
    Ships,
    Complex,
    Deliver,
    Make,
    Mine,
    Boost,
    Scan,
    Salvage,
    Points,
    Isk,
    Whom,
    Other,
}

/// What there is to do for a project.
#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    key: &'static str,
    pub name: &'static str,
    /// What the progress counts.
    pub counts: &'static str,
    /// What's paid for.
    pub per: &'static str,
    pub mark: Mark,
    pub tags: &'static [&'static str],
}

const fn kind(
    key: &'static str,
    name: &'static str,
    counts: &'static str,
    per: &'static str,
    mark: Mark,
    tags: &'static [&'static str],
) -> Kind {
    Kind {
        key,
        name,
        counts,
        per,
        mark,
        tags,
    }
}

const COMBAT: &str = "Combat";
const FLEET: &str = "Fleet";
const LOGISTICS: &str = "Logistics";
const WARFARE: &str = "Factional Warfare";

#[rustfmt::skip]
static KINDS: [Kind; 16] = [
    kind("capture_fw_complex", "Capture Complex", "Complexes captured", "per complex", Mark::Complex, &[COMBAT, WARFARE]),
    kind("damage_ship", "Damage Capsuleer Ships", "Damage dealt", "per hit point", Mark::Ships, &[COMBAT]),
    kind("defend_fw_complex", "Defend Complex", "Complexes defended", "per complex", Mark::Complex, &[COMBAT, WARFARE]),
    kind("deliver_item", "Deliver Item", "Items delivered", "per item", Mark::Deliver, &["Hauling"]),
    kind("destroy_npc", "Destroy Non-Capsuleers", "Non-capsuleers destroyed", "per kill", Mark::Rats, &[COMBAT]),
    kind("destroy_ship", "Destroy Capsuleer Ships", "Ships destroyed", "per ship", Mark::Ships, &[COMBAT]),
    kind("earn_loyalty_point", "Earn Loyalty Points", "Loyalty points earned", "per loyalty point", Mark::Points, &["Loyalty Points"]),
    kind("lost_ship", "Lose Ship", "Ships lost", "per ship", Mark::Ships, &[COMBAT]),
    kind("manual", "Manual", "Done", "per contribution", Mark::Other, &[]),
    kind("manufacture_item", "Manufacture Item", "Items manufactured", "per item", Mark::Make, &["Manufacturing"]),
    kind("mine_material", "Mine Material", "Units mined", "per unit", Mark::Mine, &["Mining"]),
    kind("remote_boost_shield", "Boost Shield", "Hit points boosted", "per hit point", Mark::Boost, &[FLEET, LOGISTICS]),
    kind("remote_repair_armor", "Repair Armor", "Hit points repaired", "per hit point", Mark::Boost, &[FLEET, LOGISTICS]),
    kind("salvage_wreck", "Salvage Wreck", "Wrecks salvaged", "per wreck", Mark::Salvage, &["Salvaging"]),
    kind("scan_signature", "Scan Signatures", "Signatures scanned", "per signature", Mark::Scan, &["Cosmic Signatures"]),
    kind("ship_insurance", "Ship Insurance", "Losses covered", "per ISK lost", Mark::Isk, &[COMBAT]),
];

/// One that came to EVE after this was written: it has no name here.
static NEW_KIND: Kind = kind("", "", "Done", "per contribution", Mark::Other, &[]);

fn kind_of(details: &Details) -> &'static Kind {
    let known = |key: &str| KINDS.iter().find(|k| k.key == key);
    details.kind().and_then(known).unwrap_or(&NEW_KIND)
}

impl Corporation {
    pub fn new<'a>(
        id: u64,
        members: &[u64],
        told: Option<i64>,
        projects: impl Iterator<Item = &'a Project>,
        known: &Projects,
    ) -> Corporation {
        Corporation {
            id,
            name: known.name(id).map(String::from),
            members: members.to_vec(),
            told,
            projects: projects.map(|p| One::new(p, known)).collect(),
        }
    }

    /// Drop what only others than these characters may see. Whether anybody
    /// is left in it.
    pub fn keep_only(&mut self, characters: &[u64]) -> bool {
        self.members.retain(|c| characters.contains(c));
        for project in &mut self.projects {
            project.given.retain(|c, _| characters.contains(c));
            for spot in &mut project.spots {
                if spot.seen_by.is_some_and(|by| !characters.contains(&by)) {
                    *spot = Spot::unknown(spot.goal);
                }
            }
        }
        !self.members.is_empty()
    }
}

impl One {
    fn new(project: &Project, known: &Projects) -> One {
        let details = project.details.as_ref();
        let about = details.map(|d| &d.details);
        let task = details.and_then(|d| Some((d.kind()?, d.task()?)));
        One {
            id: project.listed.id.clone(),
            name: project.listed.name.clone(),
            kind: details.map(kind_of),
            career: about.and_then(|a| Career::of(&a.career)),
            description: about.map_or_else(String::new, |a| plain(&a.description)),
            state: project.listed.state,
            progress: project.listed.progress,
            reward: project.listed.reward,
            terms: details.map(|d| d.contribution.clone()).unwrap_or_default(),
            expires: about.and_then(|a| parse_time(a.expires.as_deref()?)),
            created: about.and_then(|a| parse_time(&a.created)),
            spots: details.map_or_else(Vec::new, |d| {
                d.places().map(|p| Spot::new(p, known)).collect()
            }),
            facts: task.map_or_else(Vec::new, |(key, task)| facts(key, task, known)),
            given: project.given.clone(),
        }
    }

    /// How far it is, from 0 to 1.
    pub fn share(&self) -> f32 {
        let Progress { current, desired } = self.progress;
        match desired {
            ..=0 => 0.,
            _ => (current as f64 / desired as f64).clamp(0., 1.) as f32,
        }
    }

    /// Whether EVE has told what's to be done, and what each of these gave.
    pub fn is_read(&self, members: &[u64]) -> bool {
        self.kind.is_some() && members.iter().all(|id| self.given.contains_key(id))
    }

    pub fn is_completed(&self) -> bool {
        self.state == State::Completed || self.progress.desired > 0 && self.share() >= 1.
    }

    /// How much one character may still give. None: as much as there is.
    fn own_left(&self, character: u64) -> Option<i64> {
        let given = self.given.get(&character).copied().unwrap_or(0);
        let limit = self.terms.participation_limit?;
        Some(limit.saturating_sub(given).max(0))
    }

    /// Whether this character gave all it may.
    pub fn is_at_limit(&self, character: u64) -> bool {
        self.own_left(character) == Some(0)
    }

    /// Whether it still takes something of this character.
    pub fn takes(&self, character: u64) -> bool {
        !self.is_completed() && !self.is_at_limit(character)
    }

    /// What a character can still earn, in ISK. EVE doesn't say, so it's the
    /// smaller of what it may give and what's missing, times the pay, and
    /// never more than what's left of the ISK. None: it pays nothing.
    pub fn can_earn(&self, character: u64) -> Option<f64> {
        let (reward, each) = (self.reward?, self.terms.reward_per_contribution?);
        if !self.takes(character) {
            return Some(0.);
        }
        let missing = self.progress.desired.saturating_sub(self.progress.current);
        // A contribution can count for more than one towards the progress.
        let counts = self.terms.submission_multiplier.filter(|m| *m > 0.);
        let missing = missing.max(0) as f64 / counts.unwrap_or(1.);
        let may = self
            .own_left(character)
            .map_or(missing, |own| missing.min(own as f64));
        Some((may * each).min(reward.remaining).max(0.))
    }

    /// Those of these characters who gave something.
    pub fn givers(&self) -> impl Iterator<Item = u64> + '_ {
        let gave = self.given.iter().filter(|(_, given)| **given > 0);
        gave.map(|(id, _)| *id)
    }

    /// One of the player's takes part, and still can.
    pub fn is_active(&self) -> bool {
        self.givers().any(|id| self.takes(id))
    }

    /// Whether `term`, in lowercase, is in what's said of it.
    pub fn says(&self, term: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(term);
        has(&self.name)
            || has(&self.description)
            || self
                .kind
                .is_some_and(|k| has(k.name) || k.tags.iter().any(|t| has(t)))
            || self.career.is_some_and(|c| has(c.name()))
            || self
                .spots
                .iter()
                .any(|s| s.name.as_deref().is_some_and(has))
            || self.facts.iter().any(|f| has(&f.says))
    }
}

impl Spot {
    fn unknown(goal: Option<u64>) -> Spot {
        Spot {
            name: None,
            seen_by: None,
            systems: Vec::new(),
            goal,
            is_system: false,
            kind: structures::UNKNOWN,
        }
    }

    fn new(place: Place, known: &Projects) -> Spot {
        let universe = eve_data::universe();
        let all = |is_in: &dyn Fn(&eve_data::universe::System) -> bool| {
            let there = universe.systems.iter().enumerate();
            there.filter(|(_, s)| is_in(s)).map(|(i, _)| i).collect()
        };
        let named = Spot {
            name: known.place(place).map(String::from),
            ..Spot::unknown(None)
        };
        match place {
            Place::System(id) => Spot {
                systems: universe.with_id(id).into_iter().collect(),
                goal: Some(id.into()),
                is_system: true,
                kind: kinds::SYSTEM,
                ..named
            },
            Place::Constellation(id) => Spot {
                systems: all(&|s| s.constellation == id),
                ..named
            },
            Place::Region(id) => Spot {
                systems: all(&|s| s.region == id),
                ..named
            },
            Place::Station(id) => Spot {
                systems: universe.of_station(id).into_iter().collect(),
                goal: Some(id),
                kind: kinds::STATIONS,
                ..named
            },
            Place::Structure(id) => match known.structure(id) {
                Some((by, there)) => {
                    let kind = there.type_id.and_then(|id| eve_data::types().get(id));
                    Spot {
                        seen_by: Some(by),
                        systems: (universe.with_id(there.solar_system_id).into_iter()).collect(),
                        goal: Some(id),
                        kind: kind.map_or(structures::UNKNOWN, |kind| kind.name.as_str()),
                        ..named
                    }
                }
                None => Spot::unknown(Some(id)),
            },
            Place::Other(_) => named,
        }
    }
}

/// A description without its colours and links: it's a player's text.
fn plain(text: &str) -> String {
    const LINES: usize = 60;
    const LONGEST: usize = 1000;
    let text = text.replace("<br>", "\n").replace("<br/>", "\n");
    let (mut out, mut rest) = (String::new(), text.as_str());
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        // Only what EVE's own tags begin with: "<3" is none.
        let is_tag = rest[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest[at..].find('>').filter(|_| is_tag) {
            Some(end) => rest = &rest[at + end + 1..],
            None => {
                out.push('<');
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    let lines = out.lines().take(LINES).map(|line| tidy(line, LONGEST));
    let lines: Vec<String> = lines.collect();
    lines.join("\n").trim().to_string()
}

/// "a, b and 3 more": a long list is in the game. None if EVE names none of
/// them.
fn listed(names: impl Iterator<Item = Option<String>>) -> Option<String> {
    const MOST: usize = 6;
    let names: Vec<Option<String>> = names.collect();
    let count = names.len();
    let mut known: Vec<String> = names.into_iter().flatten().collect();
    known.truncate(MOST);
    let more = count - known.len();
    match (known.len(), more) {
        (0, _) => None,
        (_, 0) => Some(known.join(", ")),
        _ => Some(format!("{} and {more} more", known.join(", "))),
    }
}

fn facts(key: &str, task: &Task, known: &Projects) -> Vec<Fact> {
    let types = eve_data::types();
    let item = |thing: &Thing| match thing {
        Thing::Type(id) => types.get(*id).map(|t| t.name.clone()),
        Thing::Group(id) => types.group_called(*id).map(String::from),
        Thing::Other(_) => None,
    };
    // Its groups are of the ship tree, which has no names outside the game.
    let ship = |thing: &Thing| match thing {
        Thing::Type(_) => item(thing),
        _ => None,
    };
    let who = |ids: &[u64]| listed(ids.iter().map(|id| known.name(*id).map(String::from)));
    let (items, items_mark) = match key {
        "mine_material" => ("Material", Mark::Mine),
        _ => ("Item", Mark::Other),
    };
    let whose = match key {
        "lost_ship" | "ship_insurance" => "Lost To",
        "remote_boost_shield" | "remote_repair_armor" => "Whom to Help",
        _ => "Target",
    };
    let owner = match task.owner.as_deref() {
        Some("Corporation") => Some("The corporation"),
        Some("Character") => Some("The character"),
        _ => None,
    };
    let covers = match task.conflict_type.as_deref() {
        Some("Pvp") => Some("Losses to other capsuleers"),
        Some("Pve") => Some("Losses to non-capsuleers"),
        _ => None,
    };
    let implants = (task.reimburse_implants == Some(true)).then_some("Paid as well");
    // What EVE has no name for isn't said.
    let all = [
        (items, items_mark, listed(task.items.iter().map(item))),
        ("Ship", Mark::Ships, listed(task.ships.iter().map(ship))),
        (whose, Mark::Whom, who(&task.identities)),
        ("Faction", Mark::Whom, who(&task.factions)),
        ("Loyalty Points Of", Mark::Points, who(&task.corporations)),
        ("Made For", Mark::Whom, owner.map(String::from)),
        ("Covers", Mark::Ships, covers.map(String::from)),
        ("Implants", Mark::Isk, implants.map(String::from)),
    ];
    let said = all.into_iter().filter_map(|(label, icon, says)| {
        let says = says?;
        Some(Fact { label, icon, says })
    });
    said.collect()
}
