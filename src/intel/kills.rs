//! The kills of all of New Eden as zKillboard gets them, in the order it
//! does: each has a number, and the next one isn't there until it
//! happens. It's a minute or two behind the game.

use super::chat_log::parse_time;
use super::positions::now;
use crate::eve_api::{Affiliation, Api};
use crate::eve_data;
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const FEED: &str = "https://r2z2.zkillboard.com/ephemeral";
/// Between two looks for a kill that isn't there yet.
const POLL: Duration = Duration::from_secs(6);
/// Between two kills that are there already.
const NEXT: Duration = Duration::from_millis(100);
/// Between two kills of the past, read to know what happened just before.
const PAST: Duration = Duration::from_millis(500);
/// After a failure.
const RETRY: Duration = Duration::from_secs(10);
/// With no new kill for this long, the count must have moved on.
const STALLED: Duration = Duration::from_secs(60);
/// How far back to read to begin with, at most, in seconds.
const MAX_PAST: i64 = 900;
/// Kills of the past missing in a row before giving up on them.
const MAX_MISSING: u32 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Kill {
    /// As in `https://zkillboard.com/kill/<id>/`.
    pub id: u64,
    /// Unix time.
    pub time: i64,
    /// Index in the universe.
    pub system: usize,
    /// The type of what was lost, mostly a ship.
    pub lost: u32,
    /// Nobody for a structure.
    pub victim: Option<Pilot>,
    pub attackers: Vec<Pilot>,
    /// The attackers' ships: their type, and how many.
    pub ships: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pilot {
    pub id: u64,
    pub name: String,
    pub corporation: Option<u64>,
    pub alliance: Option<u64>,
    /// What they flew, if it's a ship: for the victim, it's what was lost.
    pub ship: Option<u32>,
}

impl Pilot {
    /// Their alliance, or their corporation out of one.
    pub fn side(&self) -> Option<u64> {
        self.alliance.or(self.corporation)
    }

    #[allow(dead_code)] // Until something asks.
    pub fn who(&self) -> Option<Affiliation> {
        Some(Affiliation {
            pilot: self.id,
            corporation: self.corporation?,
            alliance: self.alliance,
            faction: None,
        })
    }

    /// Nobody in particular, for tests.
    #[cfg(test)]
    pub fn made_up(id: u64, name: &str) -> Pilot {
        Pilot {
            id,
            name: name.into(),
            corporation: None,
            alliance: None,
            ship: None,
        }
    }
}

#[derive(Deserialize)]
struct Posted {
    killmail_id: u64,
    /// When zKillboard got it, in Unix time.
    uploaded_at: i64,
    esi: Killmail,
}

#[derive(Deserialize)]
struct Killmail {
    killmail_time: String,
    solar_system_id: u32,
    victim: Party,
    attackers: Vec<Party>,
}

#[derive(Deserialize)]
struct Party {
    /// Nobody for rats and structures.
    character_id: Option<u64>,
    corporation_id: Option<u64>,
    alliance_id: Option<u64>,
    ship_type_id: Option<u32>,
}

impl Posted {
    fn pilots(&self) -> Vec<u64> {
        let all = self.esi.attackers.iter().chain([&self.esi.victim]);
        all.filter_map(|p| p.character_id).collect()
    }

    /// None for a system there's no telling about.
    fn read(self, systems: &HashMap<u32, usize>, names: &HashMap<u64, String>) -> Option<Kill> {
        let types = eve_data::types();
        let pilot = |p: &Party| {
            let id = p.character_id?;
            Some(Pilot {
                id,
                name: names.get(&id)?.clone(),
                corporation: p.corporation_id,
                alliance: p.alliance_id,
                ship: p.ship_type_id.filter(|&s| types.is_ship(s)),
            })
        };
        let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
        for attacker in &self.esi.attackers {
            let ship = (attacker.ship_type_id).filter(|_| attacker.character_id.is_some());
            let ship = ship.filter(|&s| types.is_ship(s));
            if let Some(ship) = ship {
                *ships.entry(ship).or_default() += 1;
            }
        }
        Some(Kill {
            id: self.killmail_id,
            time: parse_time(&self.esi.killmail_time)?,
            system: *systems.get(&self.esi.solar_system_id)?,
            lost: self.esi.victim.ship_type_id?,
            victim: pilot(&self.esi.victim),
            attackers: self.esi.attackers.iter().filter_map(pilot).collect(),
            ships: ships.into_iter().collect(),
        })
    }
}

/// Follows the kills on a thread of its own, until dropped.
pub struct Watch {
    kills: Receiver<Kill>,
    _running: Arc<()>,
}

impl Watch {
    /// `past`: how far back to begin, in seconds.
    pub fn start(past: i64) -> Watch {
        let (sender, kills) = channel();
        let running = Arc::new(());
        let wanted = Arc::downgrade(&running);
        let since = now() - past.min(MAX_PAST);
        let spawned = std::thread::Builder::new()
            .name("kills".into())
            .spawn(move || run(&wanted, &sender, since));
        if let Err(e) = spawned {
            eprintln!("Kills: couldn't start: {e}");
        }
        Watch {
            kills,
            _running: running,
        }
    }

    /// Those since the last call.
    pub fn new_kills(&self) -> Vec<Kill> {
        self.kills.try_iter().collect()
    }
}

fn run(wanted: &Weak<()>, kills: &Sender<Kill>, since: i64) {
    let systems: HashMap<u32, usize> = (eve_data::universe().systems.iter().enumerate())
        .map(|(i, s)| (s.id, i))
        .collect();
    let send = |posted: Posted| {
        let names = Api::shared().names(&posted.pilots());
        if let Some(kill) = posted.read(&systems, &names) {
            let _ = kills.send(kill);
        }
    };
    let mut next: Option<u64> = None;
    let mut past: Option<u64> = None;
    let mut missing = 0;
    let mut begun = false;
    let mut last_kill = Instant::now();
    let mut look_at = Instant::now();
    while wanted.strong_count() > 0 {
        if Instant::now() >= look_at {
            let wait = match next {
                None => match latest() {
                    Some(latest) => {
                        next = Some(latest + 1);
                        if !begun {
                            past = Some(latest);
                        }
                        begun = true;
                        last_kill = Instant::now();
                        NEXT
                    }
                    None => RETRY,
                },
                Some(id) => match ask::<Posted>(&id.to_string()) {
                    Answer::Is(posted) => {
                        send(posted);
                        next = Some(id + 1);
                        last_kill = Instant::now();
                        NEXT
                    }
                    Answer::NotThere => {
                        if last_kill.elapsed() > STALLED {
                            next = None;
                        }
                        POLL
                    }
                    Answer::Failed(wait) => wait,
                },
            };
            look_at = Instant::now() + wait;
        }
        if let Some(id) = past {
            past = match ask::<Posted>(&id.to_string()) {
                Answer::Is(posted) => {
                    missing = 0;
                    // Those posted before it happened before it was.
                    let end = posted.uploaded_at < since;
                    send(posted);
                    id.checked_sub(1).filter(|_| !end)
                }
                Answer::NotThere | Answer::Failed(_) => {
                    missing += 1;
                    id.checked_sub(1).filter(|_| missing < MAX_MISSING)
                }
            };
            std::thread::sleep(PAST);
        } else {
            let wait = look_at.saturating_duration_since(Instant::now());
            std::thread::sleep(wait.min(Duration::from_secs(1)));
        }
    }
}

enum Answer<T> {
    Is(T),
    NotThere,
    /// Try again after this long.
    Failed(Duration),
}

/// The number of the last kill.
fn latest() -> Option<u64> {
    #[derive(Deserialize)]
    struct Last {
        sequence: u64,
    }
    match ask::<Last>("sequence") {
        Answer::Is(last) => Some(last.sequence),
        _ => None,
    }
}

fn ask<T: DeserializeOwned>(name: &str) -> Answer<T> {
    let request = Api::shared().client().get(format!("{FEED}/{name}.json"));
    let answer = match request.send() {
        Ok(answer) => answer,
        Err(e) => {
            eprintln!("Kills: couldn't ask zKillboard: {e}");
            return Answer::Failed(RETRY);
        }
    };
    let status = answer.status();
    if status.as_u16() == 404 {
        return Answer::NotThere;
    }
    if !status.is_success() {
        eprintln!("Kills: zKillboard answered {status}");
        let after = answer.headers().get("retry-after");
        let after = after.and_then(|s| s.to_str().ok()?.parse().ok());
        return Answer::Failed(after.map_or(RETRY, Duration::from_secs).max(RETRY));
    }
    match answer.json() {
        Ok(answer) => Answer::Is(answer),
        Err(e) => {
            eprintln!("Kills: couldn't read zKillboard's answer: {e}");
            Answer::NotThere
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_kill() {
        // Two pilots, one of them in a ship of the same type as the
        // other's, a rat and a structure.
        let posted = r#"{"killmail_id": 7, "uploaded_at": 1797603156, "hash": "", "zkb": {},
            "esi": {"killmail_time": "2026-12-18T14:11:24Z", "solar_system_id": 30002187,
                "victim": {"character_id": 1, "ship_type_id": 22456, "damage_taken": 3},
                "attackers": [{"character_id": 2, "ship_type_id": 587,
                        "corporation_id": 8, "alliance_id": 9},
                    {"character_id": 3, "ship_type_id": 587, "corporation_id": 8},
                    {"character_id": 4},
                    {"ship_type_id": 587}, {"ship_type_id": 35832}]}}"#;
        let posted: Posted = serde_json::from_str(posted).unwrap();
        assert_eq!(posted.pilots(), [2, 3, 4, 1]);
        let names = [(1, "Ana"), (2, "Bob"), (3, "Cyd")];
        let names = names.map(|(id, name)| (id, name.to_string())).into();
        let kill = posted.read(&[(30002187, 5)].into(), &names).unwrap();
        assert_eq!((kill.id, kill.time, kill.system), (7, 1_797_603_084, 5));
        assert_eq!(
            (kill.lost, kill.victim.unwrap().name),
            (22456, "Ana".into())
        );
        let attackers: Vec<&str> = kill.attackers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(attackers, ["Bob", "Cyd"]);
        let sides: Vec<_> = kill.attackers.iter().map(Pilot::side).collect();
        assert_eq!(sides, [Some(9), Some(8)]);
        assert_eq!(kill.ships, [(587, 2)]);
        assert_eq!(kill.attackers[0].ship, Some(587));
        let who = kill.attackers[0].who().unwrap();
        assert_eq!((who.corporation, who.alliance), (8, Some(9)));
    }

    /// `DOPAMISK_TEST_PAST=300 cargo test real_kills -- --ignored --nocapture`
    #[test]
    #[ignore = "asks zKillboard and EVE's servers"]
    fn real_kills() {
        let past = std::env::var("DOPAMISK_TEST_PAST").map_or(60, |s| s.parse().unwrap());
        let watch = Watch::start(past);
        std::thread::sleep(Duration::from_secs(45));
        let kills = watch.new_kills();
        for k in &kills {
            println!(
                "{} {} s ago, {}: {} of {:?}, by {} in {:?}",
                k.id,
                now() - k.time,
                eve_data::universe().systems[k.system].name,
                eve_data::types().get(k.lost).map_or("?", |t| &t.name),
                k.victim.as_ref().map(|p| &p.name),
                k.attackers.len(),
                k.ships
            );
        }
        assert!(!kills.is_empty());
    }
}
