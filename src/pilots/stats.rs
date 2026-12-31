//! What zKillboard makes of a pilot: how dangerous, in how large a gang,
//! in which ships, and what that suggests about them.

use super::tags::{self, Mark, Tag};
use crate::map::colors::{security_color, WORMHOLE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Ships kept of those flown, most first.
const SHIPS: usize = 10;
pub const DAY: i64 = 24 * 3600;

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
    /// All of zKillboard's; see [`Stats::marks`] for those to show.
    pub tags: Vec<Mark>,
    /// Kills by how many took part, as in [`GROUPS`].
    pub group_sizes: [u32; 4],
    /// Kills by kind of space, most first.
    pub space: Vec<(Space, u32)>,
    /// Flown lately, most first.
    pub recent_ships: Vec<Ship>,
    /// Flown most. zKillboard doesn't say since when.
    pub top_ships: Vec<Ship>,
    /// Alliances they fight alongside, with the kills shared.
    pub affiliates: Vec<(u64, u32)>,
    /// Pilots they fight alongside, by ID.
    pub associates: Vec<u64>,
}

/// How many took part in a kill, with zKillboard's labels for it. A kill has
/// only the largest that applies.
pub const GROUPS: [(&str, &[&str]); 4] = [
    ("Solo", &["#:1"]),
    ("2 to 4", &["#:2+"]),
    ("5 to 9", &["#:5+"]),
    (
        "10 or more",
        &["#:10+", "#:25+", "#:50+", "#:100+", "#:1000+"],
    ),
];

/// Kills shared with an alliance before it counts as one they fight
/// alongside, and how many of those are named.
const TOGETHER: u32 = 4;
const AFFILIATES: usize = 5;

/// Ships lost with a cynosural field generator fitted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cynos {
    pub all: u32,
    pub standard: u32,
    pub covert: u32,
    pub industrial: u32,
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
    /// From the safest on.
    pub const ALL: [(Space, &str); 6] = [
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

    /// `0xrrggbb`: security's and wormholes' as on the map.
    pub fn color(self) -> u32 {
        match self {
            Space::Highsec => security_color(0.8),
            Space::Lowsec => security_color(0.4),
            Space::Nullsec => security_color(0.),
            Space::Wormholes => WORMHOLE,
            Space::Pochven => 0xb02c2c,
            Space::Abyssal => 0x3f9d8c,
        }
    }
}

impl Stats {
    /// zKillboard's answer to `stats/characterID/<id>/kills/`, `now` in
    /// seconds since 1970. A pilot it has never seen has none of it.
    pub fn read(answer: &Value, now: i64) -> Stats {
        let count = |key: &str| number(&answer[key]).unwrap_or(0);
        let label = |name: &str| number(&answer["labels"][name]["shipsDestroyed"]).unwrap_or(0);
        let (kills, losses) = (count("shipsDestroyed"), count("shipsLost"));
        let fought = kills + losses > 0;
        let cyno = |key: &str| number(&answer["cyno"][key]).unwrap_or(0);
        let mut space: Vec<(Space, u32)> = Space::ALL
            .iter()
            .map(|&(space, name)| (space, label(name)))
            .filter(|(_, kills)| *kills > 0)
            .collect();
        space.sort_by_key(|&(_, kills)| std::cmp::Reverse(kills));
        Stats {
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
            tags: tags::read(answer, now),
            group_sizes: GROUPS.map(|(_, names)| {
                let kills = names.iter().map(|name| label(name));
                kills.fold(0, u32::saturating_add)
            }),
            space,
            recent_ships: ships(&answer["recentShips"]),
            top_ships: ships(&answer["topShips"]),
            affiliates: pairs(&answer["affiliates"], "allianceID"),
            associates: pairs(&answer["associates"], "characterID")
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        }
    }

    /// The alliances they fight alongside most, by ID.
    pub fn fights_alongside(&self) -> impl Iterator<Item = u64> + '_ {
        let mut most = self.affiliates.clone();
        most.retain(|(_, kills)| *kills >= TOGETHER);
        most.sort_by_key(|(_, kills)| std::cmp::Reverse(*kills));
        most.into_iter().take(AFFILIATES).map(|(id, _)| id)
    }

    /// The tags worth showing, the greatest threat first.
    pub fn marks(&self) -> Vec<Mark> {
        tags::worst_first(&self.tags)
    }

    /// For a tooltip: all the tags with what they mean, a line each.
    pub fn explained(&self) -> Vec<String> {
        let mut tags = self.tags.clone();
        tags.sort_by_key(|m| std::cmp::Reverse(m.tag.threat()));
        let said = |mark: Mark| match mark.tag {
            Tag::Cyno => {
                let c = self.cynos;
                let kinds = [
                    (c.standard, "standard"),
                    (c.covert, "covert"),
                    (c.industrial, "industrial"),
                ];
                let kinds: Vec<String> = (kinds.iter().filter(|(n, _)| *n > 0))
                    .map(|(n, kind)| format!("{n} {kind}"))
                    .collect();
                match kinds.is_empty() {
                    true => mark.explained(),
                    false => format!("{}: {}", mark.explained(), kinds.join(", ")),
                }
            }
            _ => mark.explained(),
        };
        tags.into_iter().map(said).collect()
    }
}

/// A number, whole or not, or none where there's anything else: the
/// answers leave out or empty what doesn't apply.
pub fn number(value: &Value) -> Option<u32> {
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
                "#:1": {"shipsDestroyed": 153}, "#:10+": {"shipsDestroyed": 900},
            },
            "cyno": {"count": 4, "standard": 2, "covert": 2, "industrial": 0},
            "fc": {"score": 70, "level": "medium"},
            "activityTags": {"logi": 3, "capital": 2, "titan": 1},
            "recentShips": [{"shipTypeID": 12005, "kills": 22, "losses": 44}, {"odd": 1}],
            "affiliates": [{"allianceID": 98, "sharedKills": 3}, {"allianceID": 99, "sharedKills": 111}],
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
        assert_eq!(s.recent_ships.len(), 1);
        assert_eq!(s.group_sizes, [153, 0, 0, 900]);
        assert_eq!(s.fights_alongside().collect::<Vec<_>>(), [99]);
        assert_eq!(s.associates, [7]);
        let marks: Vec<String> = s.marks().into_iter().map(Mark::label).collect();
        assert_eq!(marks, ["Cyno (4)", "Titan (1)", "FC (Medium)", "Logi (3)"]);
        assert_eq!(s.fleet_commander, 70);
        let explained = s.explained();
        assert_eq!(
            explained[0],
            "Cyno: 4 ships lost in a year with a cyno fitted: 2 standard, 2 covert"
        );
        // All of them, also what the biggest stands for.
        assert_eq!(explained.len(), s.marks().len() + 1);
        // It's remembered on disk.
        let kept = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Stats>(&kept).unwrap(), s);
    }

    #[test]
    fn large_groups_have_labels_of_their_own() {
        let answer = json!({"shipsDestroyed": 517, "labels": {
            "#:1": {"shipsDestroyed": 10}, "#:10+": {"shipsDestroyed": 1},
            "#:25+": {"shipsDestroyed": 2}, "#:50+": {"shipsDestroyed": 500},
            "#:100+": {"shipsDestroyed": 3}, "#:1000+": {"shipsDestroyed": 1},
        }});
        assert_eq!(Stats::read(&answer, NOW).group_sizes, [10, 0, 0, 507]);
    }

    #[test]
    fn newcomers_and_strangers() {
        let new = json!({
            "shipsLost": 1, "cyno": null, "labels": [], "gangRatio": 0,
            "info": {"birthday": "2026-12-16T00:51:08Z"},
        });
        let s = Stats::read(&new, NOW);
        assert_eq!((s.danger, s.gang), (None, None));
        for nothing in [json!(null), json!([]), json!({"error": "Invalid"})] {
            assert_eq!(Stats::read(&nothing, NOW), Stats::default());
        }
    }

    #[test]
    fn dates() {
        assert_eq!(date("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(date("2000-02-29T12:00:00Z"), Some(951_782_400));
        assert_eq!(date("2026-13-01"), None);
        assert_eq!(date("soon"), None);
    }
}
