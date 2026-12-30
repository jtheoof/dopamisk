//! What happened in each system in the last hour, and who holds it, from
//! EVE's public API, which counts it once an hour.

use crate::eve_api::Api;
use crate::eve_data::universe::Universe;
use crate::notifications::tidy;
use crate::pilots::Page;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// EVE's answers stay the same for an hour.
const FRESH: Duration = Duration::from_secs(3600);
/// After no answer.
const RETRY: Duration = Duration::from_secs(300);
/// Players name their alliances.
const LONGEST_NAME: usize = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Activity {
    pub jumps: u32,
    /// Ships destroyed, and pods.
    pub ships: u32,
    pub pods: u32,
    pub npc_kills: u32,
}

/// Who holds a system: an alliance, or a faction of EVE's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Holder {
    Faction(u64),
    Alliance(u64),
}

impl Holder {
    pub fn id(self) -> u64 {
        match self {
            Holder::Faction(id) | Holder::Alliance(id) => id,
        }
    }

    /// Its page on Dotlan. A faction has none, but its corporations are listed
    /// under its `name`, as EVE says it.
    pub fn on_dotlan(self, name: &str) -> Option<String> {
        match self {
            Holder::Alliance(id) => Page::Alliance(id).on_dotlan(),
            Holder::Faction(_) if name.is_empty() => None,
            Holder::Faction(_) => {
                let mut at = String::new();
                for byte in name.bytes() {
                    match byte {
                        b' ' => at.push('_'),
                        b if b.is_ascii_alphanumeric() || b"-._~'".contains(&b) => {
                            at.push(b.into())
                        }
                        b => at.push_str(&format!("%{b:02X}")),
                    }
                }
                Some(format!("https://evemaps.dotlan.net/npc#{at}"))
            }
        }
    }
}

/// By the systems' index in the universe.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// A system that isn't there had none. None: EVE didn't say.
    pub activity: Option<HashMap<usize, Activity>>,
    pub holders: Option<HashMap<usize, Holder>>,
    pub names: HashMap<Holder, String>,
}

#[derive(Deserialize)]
struct Jumps {
    system_id: u32,
    ship_jumps: u32,
}

#[derive(Deserialize)]
struct Kills {
    system_id: u32,
    npc_kills: u32,
    pod_kills: u32,
    ship_kills: u32,
}

#[derive(Deserialize)]
struct Sovereignty {
    solar_systems: Vec<Claimed>,
}

#[derive(Deserialize)]
struct Claimed {
    solar_system_id: u32,
    #[serde(default)]
    claim: Claim,
}

/// One of the two, or neither for a system nobody claims.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Claim {
    alliance: Option<Alliance>,
    faction: Option<Faction>,
}

#[derive(Deserialize)]
struct Alliance {
    alliance_id: u64,
}

#[derive(Deserialize)]
struct Faction {
    faction_id: u64,
}

fn activity(
    by_id: &HashMap<u32, usize>,
    jumps: &[Jumps],
    kills: &[Kills],
) -> HashMap<usize, Activity> {
    let mut all: HashMap<usize, Activity> = HashMap::new();
    for j in jumps {
        if let Some(&i) = by_id.get(&j.system_id) {
            all.entry(i).or_default().jumps = j.ship_jumps;
        }
    }
    for k in kills {
        if let Some(&i) = by_id.get(&k.system_id) {
            let a = all.entry(i).or_default();
            (a.ships, a.pods, a.npc_kills) = (k.ship_kills, k.pod_kills, k.npc_kills);
        }
    }
    all
}

fn holders(by_id: &HashMap<u32, usize>, sovereignty: &Sovereignty) -> HashMap<usize, Holder> {
    let holder = |c: &Claimed| {
        let alliance = c
            .claim
            .alliance
            .as_ref()
            .map(|a| Holder::Alliance(a.alliance_id));
        let faction = || {
            c.claim
                .faction
                .as_ref()
                .map(|f| Holder::Faction(f.faction_id))
        };
        Some((*by_id.get(&c.solar_system_id)?, alliance.or_else(faction)?))
    };
    sovereignty
        .solar_systems
        .iter()
        .filter_map(holder)
        .collect()
}

/// Those of `unnamed` that EVE's `names` have, by their ID.
fn named(unnamed: &[Holder], names: &HashMap<u64, String>) -> HashMap<Holder, String> {
    let named = |h: &Holder| Some((*h, tidy(names.get(&h.id())?, LONGEST_NAME)));
    let named = unnamed.iter().filter_map(named);
    named.filter(|(_, name)| !name.is_empty()).collect()
}

impl Status {
    /// Ask EVE: it takes a while, so from a worker thread. What it doesn't
    /// answer stays as in `last`.
    pub fn ask(api: &Api, data: &Universe, last: Status) -> Status {
        let by_id: HashMap<u32, usize> = (data.systems.iter().enumerate())
            .map(|(i, s)| (s.id, i))
            .collect();
        let jumps = api.get::<Vec<Jumps>>("universe/system_jumps");
        let kills = api.get::<Vec<Kills>>("universe/system_kills");
        let sovereignty = api.get::<Sovereignty>("sovereignty/systems");
        let mut status = last;
        if let (Some(jumps), Some(kills)) = (jumps, kills) {
            status.activity = Some(activity(&by_id, &jumps, &kills));
        }
        if let Some(sovereignty) = sovereignty {
            let holders = holders(&by_id, &sovereignty);
            let mut unnamed: Vec<Holder> = holders.values().copied().collect();
            unnamed.sort_unstable();
            unnamed.dedup();
            unnamed.retain(|h| !status.names.contains_key(h));
            if !unnamed.is_empty() {
                let ids: Vec<u64> = unnamed.iter().map(|h| h.id()).collect();
                let names = api.names(&ids);
                status.names.extend(named(&unnamed, &names));
            }
            status.holders = Some(holders);
        }
        status
    }

    pub fn is_complete(&self) -> bool {
        self.activity.is_some() && self.holders.is_some()
    }
}

/// When to ask again.
#[derive(Debug, Default)]
pub struct Timer {
    asked: Option<Instant>,
    answered: bool,
    asking: bool,
}

impl Timer {
    /// Whether to ask now; if so, it's taken as being asked.
    pub fn start(&mut self, now: Instant) -> bool {
        let wait = if self.answered { FRESH } else { RETRY };
        let due = self.asked.is_none_or(|at| now.duration_since(at) >= wait);
        if self.asking || !due {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }

    pub fn is_asking(&self) -> bool {
        self.asking
    }

    pub fn done(&mut self, answered: bool) {
        self.asking = false;
        self.answered = answered;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_holds_a_system_is_on_dotlan() {
        let alliance = Holder::Alliance(99_000_001).on_dotlan("Example Alliance");
        let wanted = "https://evemaps.dotlan.net/alliance/99000001";
        assert_eq!(alliance.unwrap(), wanted);
        let faction = |name| Holder::Faction(500_018).on_dotlan(name);
        let wanted = "https://evemaps.dotlan.net/npc#Mordu's_Legion_Command";
        assert_eq!(faction("Mordu's Legion Command").unwrap(), wanted);
        // Nothing in a name leads elsewhere.
        let odd = faction("A/b?c#d \"é").unwrap();
        assert_eq!(
            odd,
            "https://evemaps.dotlan.net/npc#A%2Fb%3Fc%23d_%22%C3%A9"
        );
        assert_eq!(faction(""), None);
    }

    #[test]
    fn names_are_on_one_line_and_short() {
        let [faction, alliance, hidden, unknown] = [
            Holder::Faction(500_018),
            Holder::Alliance(1),
            Holder::Alliance(2),
            Holder::Alliance(3),
        ];
        let long = format!("Example\n\u{202e}Alliance {}", "x".repeat(200));
        let names = HashMap::from([
            (500_018, "Mordu's Legion Command".to_string()),
            (1, long),
            (2, "\u{200b}".to_string()),
        ]);
        let named = named(&[faction, alliance, hidden, unknown], &names);
        assert_eq!(named.len(), 2);
        assert!(named[&alliance].starts_with("Example Alliance xxx"));
        assert_eq!(named[&alliance].chars().count(), LONGEST_NAME + 1);
        // It leads to the same place as before.
        assert_eq!(
            faction.on_dotlan(&named[&faction]).unwrap(),
            "https://evemaps.dotlan.net/npc#Mordu's_Legion_Command"
        );
    }

    #[test]
    fn reads_the_answers() {
        let by_id = HashMap::from([(30000142, 5), (30000144, 6), (30000001, 7)]);
        let jumps: Vec<Jumps> =
            serde_json::from_str(r#"[{"ship_jumps":8,"system_id":30000142}]"#).unwrap();
        let kills: Vec<Kills> = serde_json::from_str(
            r#"[{"npc_kills":100,"pod_kills":2,"ship_kills":3,"system_id":30000142},
                {"npc_kills":7,"pod_kills":0,"ship_kills":0,"system_id":30000144},
                {"npc_kills":7,"pod_kills":0,"ship_kills":0,"system_id":1}]"#,
        )
        .unwrap();
        let all = activity(&by_id, &jumps, &kills);
        let jita = Activity {
            jumps: 8,
            ships: 3,
            pods: 2,
            npc_kills: 100,
        };
        assert_eq!((all.len(), all[&5], all[&6].jumps), (2, jita, 0));

        let sovereignty: Sovereignty = serde_json::from_str(
            r#"{"solar_systems":[
                {"solar_system_id":30000142,"claim":{"faction":{"faction_id":500001}}},
                {"solar_system_id":30000144,"claim":{"alliance":{"alliance_id":99,
                    "corporation_id":98,"is_capital_system":false}}},
                {"solar_system_id":30000001,"claim":{"unclaimed":true}}]}"#,
        )
        .unwrap();
        let held = holders(&by_id, &sovereignty);
        assert_eq!(held.len(), 2);
        assert_eq!(held[&5], Holder::Faction(500001));
        assert_eq!(held[&6], Holder::Alliance(99));
    }

    #[test]
    fn asks_once_an_hour_and_sooner_after_no_answer() {
        let mut timer = Timer::default();
        let start = Instant::now();
        assert!(timer.start(start));
        assert!(!timer.start(start + FRESH * 2), "still asking");
        timer.done(false);
        assert!(!timer.start(start + RETRY / 2));
        assert!(timer.start(start + RETRY));
        timer.done(true);
        assert!(!timer.start(start + RETRY * 3));
        assert!(timer.start(start + RETRY + FRESH));
    }

    /// Asks the real servers. `cargo test -- --ignored map::status`
    #[test]
    #[ignore]
    fn real_answers() {
        let data = crate::eve_data::universe();
        let status = Status::ask(Api::shared(), data, Status::default());
        assert!(status.is_complete());
        let jita = data.find("Jita").unwrap();
        println!("{:?}", status.activity.as_ref().unwrap()[&jita]);
        let holder = status.holders.as_ref().unwrap()[&jita];
        assert_eq!(status.names[&holder], "Caldari State");
    }
}
