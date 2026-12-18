//! What zKillboard tags a pilot with, by its own rules and in its own
//! colours, so that a click on the pilot never says otherwise.
//!
//! From its source, as of 2026-12: the labels of its FAQ
//! (<https://zkillboard.com/information/faq/#character-labels>),
//! `templates/components/info_top_image.pug` for their rules and colours,
//! and `getCharacterTags` in `classes/Stats.php` for the ships and Rookie.

use super::stats::{date, number, DAY};
use crate::scanner::thousands;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tag {
    Awox,
    AllianceAwox,
    FactionAwox,
    Ganker,
    FleetCommander,
    Bait,
    Cyno,
    BlackOps,
    Logistics,
    Capital,
    Supercarrier,
    Titan,
    Rookie,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Level {
    Low,
    Medium,
    High,
}

/// A tag of a pilot's, and what earned it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mark {
    pub tag: Tag,
    /// How many times, over a year, or 90 days for the ships; 0 when
    /// that isn't counted.
    pub count: u32,
    /// Of [`Tag::FleetCommander`] and [`Tag::Bait`].
    pub level: Option<Level>,
}

/// zKillboard's colours, all behind white text. The first is its
/// `zkb-label-danger`, the last Bootstrap's `bg-secondary` in its theme.
const RED: u32 = 0x2f0202;
const ORANGE: u32 = 0x963800;
const GREY: u32 = 0x555555;

impl Tag {
    /// In the order of zKillboard's pages.
    pub const ALL: [Tag; 13] = [
        Tag::Awox,
        Tag::AllianceAwox,
        Tag::FactionAwox,
        Tag::Ganker,
        Tag::FleetCommander,
        Tag::Bait,
        Tag::Cyno,
        Tag::BlackOps,
        Tag::Logistics,
        Tag::Capital,
        Tag::Supercarrier,
        Tag::Titan,
        Tag::Rookie,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tag::Awox => "Awox",
            Tag::AllianceAwox => "Alliance Awox",
            Tag::FactionAwox => "Faction Awox",
            Tag::Ganker => "Ganker",
            Tag::FleetCommander => "FC",
            Tag::Bait => "Bait",
            Tag::Cyno => "Cyno",
            Tag::BlackOps => "Blops",
            Tag::Logistics => "Logi",
            Tag::Capital => "Capital",
            Tag::Supercarrier => "Super",
            Tag::Titan => "Titan",
            Tag::Rookie => "Rookie",
        }
    }

    /// Where room is scarce.
    pub fn short(self) -> &'static str {
        match self {
            Tag::AllianceAwox | Tag::FactionAwox => Tag::Awox.name(),
            Tag::Capital => "Cap",
            tag => tag.name(),
        }
    }

    /// How much it matters who has it, when they're near: what can bring
    /// a fleet first. Those who shoot their own side are no news to
    /// another.
    pub fn threat(self) -> u32 {
        match self {
            Tag::Cyno => 12,
            Tag::Titan => 11,
            Tag::Supercarrier => 10,
            Tag::BlackOps => 9,
            Tag::Capital => 8,
            Tag::Bait => 7,
            Tag::FleetCommander => 6,
            Tag::Ganker => 5,
            Tag::Logistics => 4,
            Tag::Awox => 3,
            Tag::AllianceAwox => 2,
            Tag::FactionAwox => 1,
            Tag::Rookie => 0,
        }
    }

    /// Can bring a fleet, or is one.
    pub fn is_grave(self) -> bool {
        self.threat() >= Tag::Capital.threat()
    }

    /// Says something of a whole system when one pilot there has it.
    pub fn is_news(self) -> bool {
        self.threat() >= Tag::Logistics.threat()
    }

    /// Of tags that say the same of a pilot only the first by threat is
    /// shown: who flies titans has Capital as well.
    fn family(self) -> Tag {
        match self {
            Tag::Titan | Tag::Supercarrier => Tag::Capital,
            Tag::AllianceAwox | Tag::FactionAwox => Tag::Awox,
            tag => tag,
        }
    }
}

impl Level {
    fn read(value: &Value) -> Option<Level> {
        match value.as_str()?.to_ascii_lowercase().as_str() {
            "low" => Some(Level::Low),
            "medium" => Some(Level::Medium),
            "high" => Some(Level::High),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Level::Low => "Low",
            Level::Medium => "Medium",
            Level::High => "High",
        }
    }
}

impl Mark {
    /// What fills its badge, behind white text: `0xrrggbb`.
    pub fn color(self) -> u32 {
        match (self.tag, self.level) {
            (Tag::Awox | Tag::AllianceAwox | Tag::FactionAwox | Tag::Ganker, _) => RED,
            (Tag::FleetCommander, _) => ORANGE,
            (Tag::Bait, Some(Level::High)) => RED,
            (Tag::Bait, Some(Level::Medium)) => ORANGE,
            (Tag::Bait, _) => GREY,
            (Tag::Cyno, _) => 0x633399,
            (Tag::BlackOps, _) => 0x4f246b,
            (Tag::Logistics, _) => 0x2f5f55,
            (Tag::Capital, _) => 0x6e331f,
            (Tag::Supercarrier, _) => 0x6b2f45,
            (Tag::Titan, _) => 0x604515,
            (Tag::Rookie, _) => 0x24536f,
        }
    }

    /// With its number, as zKillboard writes it: "Cyno (4)".
    pub fn label(self) -> String {
        let name = match (self.tag, self.level) {
            (Tag::FleetCommander, Some(level)) => return format!("FC ({})", level.name()),
            (Tag::Bait, Some(level)) => format!("Bait {}", level.name()),
            (tag, _) => tag.name().to_string(),
        };
        match self.count {
            0 => name,
            n => format!("{name} ({})", thousands(n.into())),
        }
    }

    /// For a tooltip: which, and what it means.
    pub fn explained(self) -> String {
        let name = match (self.tag, self.level) {
            (Tag::FleetCommander | Tag::Bait, Some(level)) => {
                format!("{} ({})", self.tag.name(), level.name())
            }
            (tag, _) => tag.name().to_string(),
        };
        format!("{name}: {}", self.meaning())
    }

    /// What it means, in the words of zKillboard's FAQ, shortened.
    pub fn meaning(self) -> String {
        let n = self.count;
        let of = |one: &str, many: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{} {many}", thousands(n.into())),
        };
        let own = |whose: &str| {
            let blows = of("final blow", "final blows");
            format!("{blows} on their own {whose} in a year")
        };
        let flew = |what: &str| format!("{} in a {what} in 90 days", of("kill", "kills"));
        match self.tag {
            Tag::Awox => own("corporation"),
            Tag::AllianceAwox => own("alliance"),
            Tag::FactionAwox => own("faction"),
            Tag::Ganker => format!("{} in high security in a year", of("gank", "ganks")),
            Tag::FleetCommander => {
                "flew Monitors, Command Ships or in large fleets this past year".into()
            }
            Tag::Bait => format!(
                "{} lost in a year, with a gang killing close by within five minutes",
                of("cheap ship", "cheap ships")
            ),
            Tag::Cyno => format!("{} lost in a year with a cyno fitted", of("ship", "ships")),
            Tag::BlackOps => flew("Black Ops"),
            Tag::Logistics => flew("Logistics ship"),
            Tag::Capital => flew("capital"),
            Tag::Supercarrier => flew("supercarrier"),
            Tag::Titan => flew("titan"),
            Tag::Rookie => "under 180 days old, more losses than kills in 90 days".into(),
        }
    }
}

/// All the tags of a pilot, in zKillboard's order, from its answer to
/// `stats/characterID/<id>/kills/`.
pub fn read(answer: &Value, now: i64) -> Vec<Mark> {
    let count = |value: &Value| number(value).unwrap_or(0);
    // Left out, null or empty where it doesn't apply.
    let there = |key: &str| {
        let value = &answer[key];
        value.as_object().is_some_and(|o| !o.is_empty())
    };
    let flown = |key: &str| count(&answer["activityTags"][key]);
    let (fc, bait, cyno) = (&answer["fc"], &answer["bait"], &answer["cyno"]);

    let born = answer["info"]["birthday"].as_str().and_then(date);
    let young = born.is_some_and(|born| now - born < 180 * DAY);
    let lately = &answer["rankings"]["recent"]["all"]["metrics"];
    let loses = count(&lately["shipsLost"]) > count(&lately["shipsDestroyed"]);
    let big = flown("capital") + flown("super") + flown("titan") > 0;
    let rookie = young && loses && !big && !there("cyno") && !there("bait");

    let marked = |tag: Tag| {
        let at_least = |least: u32, n: u32| (n >= least).then_some((n, None));
        let (count, level) = match tag {
            Tag::Awox => at_least(10, count(&answer["awoxCount"])),
            Tag::AllianceAwox => at_least(15, count(&answer["allianceAwoxCount"])),
            Tag::FactionAwox => at_least(20, count(&answer["factionAwoxCount"])),
            Tag::Ganker => at_least(10, count(&answer["gankerCount"])),
            Tag::FleetCommander => there("fc").then(|| (0, Level::read(&fc["level"]))),
            Tag::Bait => {
                there("bait").then(|| (count(&bait["count"]), Level::read(&bait["level"])))
            }
            Tag::Cyno => there("cyno").then(|| (count(&cyno["count"]), None)),
            Tag::BlackOps => at_least(1, flown("blops")),
            Tag::Logistics => at_least(1, flown("logi")),
            Tag::Capital => at_least(1, flown("capital")),
            Tag::Supercarrier => at_least(1, flown("super")),
            Tag::Titan => at_least(1, flown("titan")),
            Tag::Rookie => rookie.then_some((0, None)),
        }?;
        Some(Mark { tag, count, level })
    };
    Tag::ALL.into_iter().filter_map(marked).collect()
}

/// Those worth showing, the greatest threat first.
pub fn worst_first(tags: &[Mark]) -> Vec<Mark> {
    let mut sorted = tags.to_vec();
    sorted.sort_by_key(|m| std::cmp::Reverse(m.tag.threat()));
    let mut marks: Vec<Mark> = Vec::new();
    for mark in sorted {
        if !marks.iter().any(|m| m.tag.family() == mark.tag.family()) {
            marks.push(mark);
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_797_600_000; // 2026-12-18

    fn labels(answer: Value) -> Vec<String> {
        read(&answer, NOW).into_iter().map(Mark::label).collect()
    }

    #[test]
    fn as_zkillboard_tags_them() {
        let all = json!({
            "awoxCount": 10, "allianceAwoxCount": 15, "factionAwoxCount": 1234,
            "gankerCount": 10,
            "fc": {"level": "medium", "score": 60, "monitorAppearances": 0},
            "bait": {"level": "low", "count": 4},
            "cyno": {"count": 1, "standard": 1, "covert": 0, "industrial": 0},
            "activityTags": {"blops": 2, "logi": 3, "capital": 4, "super": 1, "titan": 1},
        });
        assert_eq!(
            labels(all.clone()),
            [
                "Awox (10)",
                "Alliance Awox (15)",
                "Faction Awox (1,234)",
                "Ganker (10)",
                "FC (Medium)",
                "Bait Low (4)",
                "Cyno (1)",
                "Blops (2)",
                "Logi (3)",
                "Capital (4)",
                "Super (1)",
                "Titan (1)",
            ]
        );
        let light: Vec<Tag> = worst_first(&read(&all, NOW))
            .iter()
            .map(|m| m.tag)
            .collect();
        assert_eq!(
            light,
            [
                Tag::Cyno,
                Tag::Titan,
                Tag::BlackOps,
                Tag::Bait,
                Tag::FleetCommander,
                Tag::Ganker,
                Tag::Logistics,
                Tag::Awox,
            ]
        );
        let few = json!({
            "awoxCount": 9, "allianceAwoxCount": 14, "factionAwoxCount": 19,
            "gankerCount": 9, "fc": null, "bait": [], "cyno": null,
            "activityTags": {"blops": 0, "logi": 0, "capital": 0, "super": 0, "titan": 0},
        });
        assert!(labels(few).is_empty());
        for nothing in [json!(null), json!([]), json!({"error": "Invalid"})] {
            assert!(labels(nothing).is_empty());
        }
    }

    #[test]
    fn rookies_are_new_and_lose_lately() {
        let pilot = |birthday: &str, kills: u32, losses: u32, more: Value| {
            let mut answer = json!({
                // A kill long ago doesn't count.
                "shipsDestroyed": 50, "shipsLost": 1,
                "rankings": {"recent": {"all": {"metrics":
                    {"shipsDestroyed": kills, "shipsLost": losses}}}},
                "info": {"birthday": birthday},
            });
            let more = more.as_object().unwrap().clone();
            answer.as_object_mut().unwrap().extend(more);
            labels(answer)
        };
        let new = "2026-12-16T00:51:08Z";
        assert_eq!(pilot(new, 1, 2, json!({})), ["Rookie"]);
        assert!(pilot(new, 2, 2, json!({})).is_empty());
        assert!(pilot("2025-12-16T00:51:08Z", 1, 2, json!({})).is_empty());
        let cyno = json!({"cyno": {"count": 1}});
        assert_eq!(pilot(new, 1, 2, cyno), ["Cyno (1)"]);
        let capital = json!({"activityTags": {"capital": 1}});
        assert_eq!(pilot(new, 1, 2, capital), ["Capital (1)"]);
    }

    #[test]
    fn colors_go_by_the_level() {
        let bait = |level| {
            let (tag, count) = (Tag::Bait, 5);
            Mark { tag, count, level }.color()
        };
        let levels = [Level::Low, Level::Medium, Level::High];
        assert_eq!(levels.map(|l| bait(Some(l))), [GREY, ORANGE, RED]);
    }

    #[test]
    fn says_what_it_means() {
        let said = |tag, count| {
            let level = None;
            Mark { tag, count, level }.meaning()
        };
        assert_eq!(
            said(Tag::Awox, 12),
            "12 final blows on their own corporation in a year"
        );
        assert_eq!(
            said(Tag::Cyno, 1),
            "1 ship lost in a year with a cyno fitted"
        );
        assert_eq!(said(Tag::Titan, 2), "2 kills in a titan in 90 days");
    }
}
