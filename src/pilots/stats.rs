//! What zKillboard makes of a pilot: how dangerous, in how large a gang,
//! in which ships, and what that suggests about them.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A fleet commander's score from which zKillboard itself says so.
const FLEET_COMMANDER: u32 = 61;
/// Ships kept of those flown, most first.
const SHIPS: usize = 10;
const DAY: i64 = 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    /// Percent: how much of their fights they win. None without fights.
    pub danger: Option<u32>,
    /// Percent of kills made in company.
    pub gang: Option<u32>,
    /// Pilots on their kills, on average.
    pub gang_size: Option<u32>,
    pub kills: u32,
    pub losses: u32,
    pub solo: u32,
    pub cynos: Cynos,
    /// 0 to 100.
    pub fleet_commander: u32,
    pub tags: Vec<Tag>,
    pub seen: Seen,
    /// Kills by kind of space, most first.
    pub space: Vec<(Space, u32)>,
    /// Flown lately, most first.
    pub recent_ships: Vec<Ship>,
    /// Flown most, ever.
    pub top_ships: Vec<Ship>,
    /// Alliances they fight alongside, with the kills shared.
    pub affiliates: Vec<(u64, u32)>,
    /// Pilots they fight alongside, by ID.
    pub associates: Vec<u64>,
}

/// Ships lost with a cynosural field generator fitted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cynos {
    pub all: u32,
    pub standard: u32,
    pub covert: u32,
    pub industrial: u32,
}

/// How many times zKillboard saw what the other tags are about: baits and
/// ganks in a year, the ships in 90 days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub bait: u32,
    pub ganks: u32,
    pub capital: u32,
    pub supercarrier: u32,
    pub titan: u32,
    pub black_ops: u32,
    pub logistics: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ship {
    pub type_id: u32,
    pub kills: u32,
    pub losses: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Space {
    Highsec,
    Lowsec,
    Nullsec,
    Wormholes,
    Pochven,
    Abyssal,
}

impl Space {
    const ALL: [(Space, &str); 6] = [
        (Space::Highsec, "loc:highsec"),
        (Space::Lowsec, "loc:lowsec"),
        (Space::Nullsec, "loc:nullsec"),
        (Space::Wormholes, "loc:w-space"),
        (Space::Pochven, "loc:pochven"),
        (Space::Abyssal, "loc:abyssal"),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Space::Highsec => "High",
            Space::Lowsec => "Low",
            Space::Nullsec => "Null",
            Space::Wormholes => "Wormholes",
            Space::Pochven => "Pochven",
            Space::Abyssal => "Abyssal",
        }
    }
}

/// What a pilot is likely to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tag {
    FleetCommander,
    Cyno,
    Bait,
    Titan,
    Supercarrier,
    Capital,
    BlackOps,
    Logistics,
    Ganker,
    Rookie,
}

impl Tag {
    pub fn name(self) -> &'static str {
        match self {
            Tag::FleetCommander => "FC",
            Tag::Cyno => "Cyno",
            Tag::Bait => "Bait",
            Tag::Titan => "Titan",
            Tag::Supercarrier => "Super",
            Tag::Capital => "Capital",
            Tag::BlackOps => "Black Ops",
            Tag::Logistics => "Logi",
            Tag::Ganker => "Ganker",
            Tag::Rookie => "Rookie",
        }
    }

    /// How much it matters who has it, when they're near: what can bring
    /// a fleet first.
    pub fn threat(self) -> u32 {
        match self {
            Tag::Cyno => 9,
            Tag::Titan => 8,
            Tag::Supercarrier => 7,
            Tag::BlackOps => 6,
            Tag::Capital => 5,
            Tag::Bait => 4,
            Tag::FleetCommander => 3,
            Tag::Ganker => 2,
            Tag::Logistics => 1,
            Tag::Rookie => 0,
        }
    }
}

/// A tag, and how many times it was earned; 0 when that isn't counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub tag: Tag,
    pub count: u32,
}

impl Stats {
    /// zKillboard's answer to `stats/characterID/<id>/kills/`, `now` in
    /// seconds since 1970. A pilot it has never seen has none of it.
    pub fn read(answer: &Value, now: i64) -> Stats {
        let count = |key: &str| number(&answer[key]).unwrap_or(0);
        let label = |name: &str| number(&answer["labels"][name]["shipsDestroyed"]).unwrap_or(0);
        let (kills, losses) = (count("shipsDestroyed"), count("shipsLost"));
        let fought = kills + losses > 0;
        let flown = |key: &str| number(&answer["activityTags"][key]).unwrap_or(0);
        let cyno = |key: &str| number(&answer["cyno"][key]).unwrap_or(0);
        let mut space: Vec<(Space, u32)> = Space::ALL
            .iter()
            .map(|&(space, name)| (space, label(name)))
            .filter(|(_, kills)| *kills > 0)
            .collect();
        space.sort_by_key(|&(_, kills)| std::cmp::Reverse(kills));
        let mut stats = Stats {
            danger: number(&answer["dangerRatio"]).filter(|_| fought),
            gang: number(&answer["gangRatio"]).filter(|_| kills > 0),
            gang_size: number(&answer["avgGangSize"]).filter(|&n| n > 0),
            kills,
            losses,
            solo: count("soloKills"),
            cynos: Cynos {
                all: cyno("count"),
                standard: cyno("standard"),
                covert: cyno("covert"),
                industrial: cyno("industrial"),
            },
            fleet_commander: number(&answer["fc"]["score"]).unwrap_or(0),
            tags: Vec::new(),
            seen: Seen {
                bait: number(&answer["bait"]["count"]).unwrap_or(0),
                ganks: count("gankerCount"),
                capital: flown("capital"),
                supercarrier: flown("super"),
                titan: flown("titan"),
                black_ops: flown("blops"),
                logistics: flown("logi"),
            },
            space,
            recent_ships: ships(&answer["recentShips"]),
            top_ships: ships(&answer["topShips"]),
            affiliates: pairs(&answer["affiliates"], "allianceID"),
            associates: pairs(&answer["associates"], "characterID")
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        };
        stats.tags = stats.tags_from(answer, now);
        stats
    }

    /// The tags as zKillboard's pages have them, the greatest threat first:
    /// one ship lost with a cyno is enough there, where the scanner, which
    /// tells the likely cynos of a whole Local, waits for a second.
    pub fn marks(&self) -> Vec<Mark> {
        let cyno = self.cynos.all > 0;
        let mut tags = self.tags.clone();
        if cyno {
            tags.retain(|&t| t != Tag::Rookie);
            if !tags.contains(&Tag::Cyno) {
                tags.push(Tag::Cyno);
            }
        }
        tags.sort_by_key(|t| std::cmp::Reverse(t.threat()));
        let count = |tag| match tag {
            Tag::Cyno => self.cynos.all,
            Tag::Bait => self.seen.bait,
            Tag::Titan => self.seen.titan,
            Tag::Supercarrier => self.seen.supercarrier,
            Tag::Capital => self.seen.capital,
            Tag::BlackOps => self.seen.black_ops,
            Tag::Logistics => self.seen.logistics,
            Tag::Ganker => self.seen.ganks,
            Tag::FleetCommander | Tag::Rookie => 0,
        };
        let mark = |tag| Mark {
            tag,
            count: count(tag),
        };
        tags.into_iter().map(mark).collect()
    }

    fn tags_from(&self, answer: &Value, now: i64) -> Vec<Tag> {
        let seen = &self.seen;
        let biggest = if seen.titan > 0 {
            Some(Tag::Titan)
        } else if seen.supercarrier > 0 {
            Some(Tag::Supercarrier)
        } else {
            (seen.capital > 0).then_some(Tag::Capital)
        };
        let cyno = self.cynos.all >= 2;
        let bait = seen.bait >= 2;
        let born = answer["info"]["birthday"].as_str().and_then(date);
        let new = born.is_some_and(|born| now - born < 180 * DAY);
        let loses = self.kills == 0 || self.losses > self.kills;
        let rookie = new && loses && biggest.is_none() && !cyno && !bait;
        let is = |tag: Tag, on: bool| on.then_some(tag);
        [
            is(Tag::FleetCommander, self.fleet_commander >= FLEET_COMMANDER),
            is(Tag::Cyno, cyno),
            is(Tag::Bait, bait),
            biggest,
            is(Tag::BlackOps, seen.black_ops > 0),
            is(Tag::Logistics, seen.logistics > 0),
            is(Tag::Ganker, seen.ganks >= 3),
            is(Tag::Rookie, rookie),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// A number, whole or not, or none where there's anything else: the
/// answers leave out or empty what doesn't apply.
fn number(value: &Value) -> Option<u32> {
    let n = value.as_f64()?;
    (n >= 0.).then(|| n.round() as u32)
}

fn list<T: DeserializeOwned>(value: &Value) -> Vec<T> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .filter_map(|i| serde_json::from_value(i.clone()).ok())
        .collect()
}

fn ships(value: &Value) -> Vec<Ship> {
    #[derive(Deserialize)]
    struct Flown {
        #[serde(rename = "shipTypeID")]
        type_id: u32,
        #[serde(default)]
        kills: u32,
        #[serde(default)]
        losses: u32,
    }
    let ship = |f: Flown| Ship {
        type_id: f.type_id,
        kills: f.kills,
        losses: f.losses,
    };
    list(value).into_iter().map(ship).take(SHIPS).collect()
}

fn pairs(value: &Value, id: &str) -> Vec<(u64, u32)> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .filter_map(|i| Some((i[id].as_u64()?, number(&i["sharedKills"]).unwrap_or(0))))
        .collect()
}

/// The start of the day in "2010-11-07T05:38:00Z", in seconds since 1970.
pub fn date(text: &str) -> Option<i64> {
    let mut parts = text.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970-01-01 from a civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * DAY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_797_600_000; // 2026-12-18

    #[test]
    fn an_old_hand() {
        let answer = json!({
            "dangerRatio": 55, "gangRatio": 91, "avgGangSize": 12.6,
            "shipsDestroyed": 1589, "shipsLost": 869, "soloKills": 153,
            "labels": {
                "loc:lowsec": {"shipsDestroyed": 400, "shipsLost": 2},
                "loc:nullsec": {"shipsDestroyed": 1100},
                "loc:highsec": {"shipsLost": 3},
            },
            "cyno": {"count": 4, "standard": 2, "covert": 2, "industrial": 0},
            "fc": {"score": 70},
            "activityTags": {"logi": 3, "capital": 2, "titan": 1},
            "recentShips": [{"shipTypeID": 12005, "kills": 22, "losses": 44}, {"odd": 1}],
            "affiliates": [{"allianceID": 99, "sharedKills": 111}],
            "associates": [{"characterID": 7, "sharedKills": 21}],
            "info": {"birthday": "2011-12-17T13:11:00Z"},
        });
        let s = Stats::read(&answer, NOW);
        assert_eq!(
            (s.danger, s.gang, s.gang_size),
            (Some(55), Some(91), Some(13))
        );
        assert_eq!((s.kills, s.losses, s.solo), (1589, 869, 153));
        assert_eq!(s.space, [(Space::Nullsec, 1100), (Space::Lowsec, 400)]);
        assert_eq!(
            s.tags,
            [Tag::FleetCommander, Tag::Cyno, Tag::Titan, Tag::Logistics]
        );
        assert_eq!(s.recent_ships.len(), 1);
        assert_eq!(s.affiliates, [(99, 111)]);
        assert_eq!(s.associates, [7]);
        let marks: Vec<(Tag, u32)> = s.marks().iter().map(|m| (m.tag, m.count)).collect();
        assert_eq!(
            marks,
            [
                (Tag::Cyno, 4),
                (Tag::Titan, 1),
                (Tag::FleetCommander, 0),
                (Tag::Logistics, 3)
            ]
        );
        // It's remembered on disk.
        let kept = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Stats>(&kept).unwrap(), s);
    }

    #[test]
    fn newcomers_and_strangers() {
        let new = json!({
            "shipsLost": 1, "cyno": null, "labels": [], "gangRatio": 0,
            "info": {"birthday": "2026-12-16T00:51:08Z"},
        });
        let s = Stats::read(&new, NOW);
        assert_eq!(s.tags, [Tag::Rookie]);
        assert_eq!((s.danger, s.gang), (None, None));
        for nothing in [json!(null), json!([]), json!({"error": "Invalid"})] {
            assert_eq!(Stats::read(&nothing, NOW), Stats::default());
        }
    }

    #[test]
    fn one_cyno_is_enough_for_a_mark() {
        let new = json!({
            "shipsLost": 1, "cyno": {"count": 1, "standard": 1},
            "info": {"birthday": "2026-12-16T00:51:08Z"},
        });
        let s = Stats::read(&new, NOW);
        assert_eq!(s.tags, [Tag::Rookie]);
        let cyno = Mark {
            tag: Tag::Cyno,
            count: 1,
        };
        assert_eq!(s.marks(), [cyno]);
        assert_eq!(Stats::default().marks(), []);
    }

    #[test]
    fn dates() {
        assert_eq!(date("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(date("2000-02-29T12:00:00Z"), Some(951_782_400));
        assert_eq!(date("2026-13-01"), None);
        assert_eq!(date("soon"), None);
    }
}
