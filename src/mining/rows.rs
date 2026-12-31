//! The Mining window's two tables: the ores and the miners, what's in their
//! columns and in which order they are.

use super::holds::Inside;
use super::price::Prices;
use super::tally::{Mining, Rate, Summary};
use crate::mining::words::{name, pace, percent, short, soon};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// What there's to say of an ore: of the scan, mined, or both.
#[derive(Debug, Clone, PartialEq)]
pub struct Ore {
    pub id: u32,
    pub name: &'static str,
    /// In m³, and out of how much. None without it in a scan.
    pub left: Option<(f64, f64)>,
    pub isk: Option<f64>,
    /// What a m³ of it is worth.
    pub each: Option<f64>,
    /// EVE has no price for it as asked: `isk` is at the other one.
    pub other_price: bool,
    /// This session, in m³.
    pub mined: f64,
    /// By others, up to the last scan.
    pub others: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Miner {
    pub of: Mining,
    pub ship: Option<&'static str>,
    pub hold: Option<Inside>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OreColumn {
    Ore,
    Left,
    Share,
    #[default]
    Isk,
    Each,
    Mined,
    Others,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MinerColumn {
    #[default]
    Pilot,
    Ship,
    Pace,
    Isk,
    Mined,
    Hold,
    /// The same in m³.
    Room,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sort<C: Default> {
    pub by: C,
    pub largest_first: bool,
}

impl<C: Default + Column> Default for Sort<C> {
    fn default() -> Self {
        let by = C::default();
        Sort {
            by,
            largest_first: by.is_number(),
        }
    }
}

pub trait Column: Copy + PartialEq {
    fn title(self) -> &'static str;
    /// What it says, in a tooltip.
    fn help(self) -> Option<&'static str>;
    fn is_number(self) -> bool;
}

impl<C: Default + Column> Sort<C> {
    /// After a click on a column's title.
    pub fn picked(self, by: C) -> Self {
        let again = self.by == by;
        Sort {
            by,
            largest_first: match again {
                true => !self.largest_first,
                false => by.is_number(),
            },
        }
    }

    /// Equal ones, and those without a number, stay as they were, these last.
    fn order(self, a: Option<f64>, b: Option<f64>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if self.largest_first => b.total_cmp(&a),
            (Some(a), Some(b)) => a.total_cmp(&b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }

    fn words(self, a: &str, b: &str) -> Ordering {
        match self.largest_first {
            true => b.cmp(a),
            false => a.cmp(b),
        }
    }
}

impl Column for OreColumn {
    fn title(self) -> &'static str {
        match self {
            OreColumn::Ore => "Ore",
            OreColumn::Left => "Left",
            OreColumn::Share => "Share",
            OreColumn::Isk => "ISK Left",
            OreColumn::Each => "ISK per m³",
            OreColumn::Mined => "Mined",
            OreColumn::Others => "Others",
        }
    }

    fn help(self) -> Option<&'static str> {
        match self {
            OreColumn::Left | OreColumn::Mined => Some("In m³"),
            OreColumn::Others => Some("In m³, as of the last scan"),
            OreColumn::Ore | OreColumn::Share | OreColumn::Isk | OreColumn::Each => None,
        }
    }

    fn is_number(self) -> bool {
        self != OreColumn::Ore
    }
}

impl Column for MinerColumn {
    fn title(self) -> &'static str {
        match self {
            MinerColumn::Pilot => "Miner",
            MinerColumn::Ship => "Ship",
            MinerColumn::Pace => "m³/h",
            MinerColumn::Isk => "ISK/h",
            MinerColumn::Mined => "Mined",
            MinerColumn::Hold => "Hold",
            MinerColumn::Room => "In Hold",
        }
    }

    fn help(self) -> Option<&'static str> {
        match self {
            MinerColumn::Pace | MinerColumn::Isk => Some("Last 10 minutes"),
            MinerColumn::Mined | MinerColumn::Room => Some("In m³"),
            // The colours of the first are in a legend.
            MinerColumn::Pilot | MinerColumn::Ship | MinerColumn::Hold => None,
        }
    }

    fn is_number(self) -> bool {
        !matches!(self, MinerColumn::Pilot | MinerColumn::Ship)
    }
}

const NONE: &str = "–";
/// Of a hold.
pub const AT_LEAST: &str = "At least\nCopy the hold in EVE for the exact amount";
pub const UNKNOWN: &str = "Copy the hold in EVE, or clear it if it's empty";

fn amount(n: Option<f64>) -> String {
    n.filter(|n| *n > 0.).map_or(NONE.into(), short)
}

/// What's left, what the player's characters mined and what others did, each
/// with its share of `all`.
fn parts(amounts: [f64; 3], all: f64) -> [Option<String>; 3] {
    let mut shares = amounts.map(|m3| percent(m3, all) as i32);
    // Each was rounded. What's left is in a column too, so it's the last
    // to change.
    let more = 100 - shares.iter().sum::<i32>();
    let add_up = more.abs() <= 2;
    if add_up {
        let largest = if shares[1] > shares[2] { 1 } else { 2 };
        let of = if shares[largest] + more > 0 {
            largest
        } else {
            0
        };
        if amounts[of] > 0. {
            shares[of] += more;
        }
    }
    let names = ["Left", "Mined", "By Others"];
    std::array::from_fn(|i| {
        let (name, m3) = (names[i], short(amounts[i]));
        (amounts[i] > 0.).then(|| match add_up || i == 0 {
            true => format!("{name} {}%, {m3} m³", shares[i]),
            false => format!("{name} {m3} m³"),
        })
    })
}

impl Ore {
    /// Those of the scan, and those mined that aren't in it.
    pub fn all(summary: &Summary, prices: Prices) -> Vec<Ore> {
        let worth = |id| prices.worth(id);
        let other = |id| worth(id).is_some_and(|w| w.other);
        let each = |id| worth(id).map(|w| w.each_m3);
        let mined = |id| summary.by_ore.get(&id).map_or(0., |a| a.m3);
        let rests = summary.left.iter().flat_map(|l| &l.ores);
        let mut all: Vec<Ore> = rests
            .map(|rest| Ore {
                id: rest.ore,
                name: name(rest.ore),
                left: Some((rest.left, rest.at_first)),
                isk: rest.isk,
                each: each(rest.ore),
                other_price: other(rest.ore),
                mined: mined(rest.ore),
                others: rest.others,
            })
            .collect();
        for &id in summary.by_ore.keys() {
            if !all.iter().any(|o| o.id == id) {
                all.push(Ore {
                    id,
                    name: name(id),
                    left: None,
                    isk: None,
                    each: each(id),
                    other_price: other(id),
                    mined: mined(id),
                    others: 0.,
                });
            }
        }
        all
    }

    /// There's nothing left of it.
    pub fn is_gone(&self) -> bool {
        self.left.is_some_and(|(left, _)| left <= 0.)
    }

    /// From 0 to 1.
    pub fn share(&self) -> f32 {
        let share = self.left.map_or(0., |(left, all)| left / all.max(1.));
        share as f32
    }

    /// What the player's characters mined of it, as a share of the same.
    pub fn own_share(&self) -> f32 {
        let share = self.left.map_or(0., |(_, all)| self.mined / all.max(1.));
        share as f32
    }

    /// Both as its row's bar has them, the second only if the parts are told
    /// apart.
    pub fn bar(&self, parted: bool) -> [f32; 2] {
        [self.share(), if parted { self.own_share() } else { 0. }]
    }

    /// What became of it, as far as it's known: what's left, what the player's
    /// characters mined and what others did. Their shares add up to 100%: where
    /// they can't, as something was mined before the first scan, only what's left
    /// has one.
    pub fn parts(&self) -> [Option<String>; 3] {
        self.left.map_or(Default::default(), |(left, all)| {
            parts([left, self.mined, self.others], all)
        })
    }

    /// The same of all that are in the scan together.
    pub fn parts_of_all(ores: &[Ore]) -> [Option<String>; 3] {
        let known = ores.iter().filter_map(|ore| Some((ore, ore.left?)));
        let (amounts, all) = known.fold(([0.; 3], 0.), |(sum, all), (ore, (left, first))| {
            let [l, m, o] = sum;
            ([l + left, m + ore.mined, o + ore.others], all + first)
        });
        parts(amounts, all)
    }

    pub fn says(&self, column: OreColumn) -> String {
        match column {
            OreColumn::Ore => self.name.into(),
            OreColumn::Left => self.left.map_or(NONE.into(), |(left, _)| short(left)),
            OreColumn::Share => {
                let share = self.left.map(|(left, all)| percent(left, all));
                share.map_or(NONE.into(), |s| format!("{s}%"))
            }
            OreColumn::Isk | OreColumn::Each => {
                let says = amount(match column {
                    OreColumn::Isk => self.isk,
                    _ => self.each,
                });
                match self.other_price && says != NONE {
                    true => format!("{says}*"),
                    false => says,
                }
            }
            OreColumn::Mined => amount(Some(self.mined)),
            OreColumn::Others => amount(Some(self.others)),
        }
    }

    /// Why there's a dash in a column, where the row's tooltip doesn't tell.
    pub fn why(&self, column: OreColumn) -> Option<&'static str> {
        match column {
            OreColumn::Mined | OreColumn::Others => None,
            OreColumn::Isk if self.is_gone() => None,
            OreColumn::Isk | OreColumn::Each if self.each.is_none() => Some("No price in EVE"),
            _ => Some("Not in a survey scan"),
        }
    }

    fn number(&self, column: OreColumn) -> Option<f64> {
        match column {
            OreColumn::Ore => None,
            OreColumn::Left => self.left.map(|(left, _)| left),
            OreColumn::Share => self.left.map(|_| f64::from(self.share())),
            OreColumn::Isk => self.isk,
            OreColumn::Each => self.each,
            OreColumn::Mined => Some(self.mined),
            OreColumn::Others => Some(self.others),
        }
    }

    pub fn sort(all: &mut [Ore], sort: Sort<OreColumn>) {
        all.sort_by(|a, b| {
            let by = match sort.by {
                OreColumn::Ore => sort.words(a.name, b.name),
                by => sort.order(a.number(by), b.number(by)),
            };
            // Without a scan, what was mined most is first.
            let mined = |ore: &Ore| ore.number(OreColumn::Mined).unwrap_or(0.);
            by.then(mined(b).total_cmp(&mined(a)))
                .then(a.name.cmp(b.name))
        });
    }
}

/// "11.5k" or "60k": a ship's hold isn't rounded further.
fn in_hold(m3: f64) -> String {
    match m3 {
        m3 if m3 < 999.5 => format!("{m3:.0}"),
        m3 => {
            let says = format!("{:.1}", m3 / 1e3);
            format!("{}k", says.strip_suffix(".0").unwrap_or(&says))
        }
    }
}

/// "~4.4k / 60k", in m³: about, unless it's what the player copied. "4.4k+ /
/// 60k" has at least that in it.
pub fn room(hold: &Inside) -> Option<String> {
    let says = in_hold(hold.m3?);
    let says = match () {
        _ if hold.is_exact => says,
        _ if hold.is_at_least => format!("{says}+"),
        _ => format!("~{says}"),
    };
    Some(match hold.size {
        Some(size) => format!("{says} / {}", in_hold(size)),
        None => says,
    })
}

impl Miner {
    /// One who didn't mine this session, but has something in the hold.
    pub fn who(name: String) -> Mining {
        Mining {
            name,
            rate: None,
            rate_in: None,
            gathered: Default::default(),
            is_mining: false,
            full: false,
            nearly_full: false,
        }
    }

    /// How full the hold is, from 0 to 1, if that's known.
    pub fn share(&self) -> Option<f64> {
        self.hold.as_ref()?.share()
    }

    fn is_at_least(&self) -> bool {
        self.hold.as_ref().is_some_and(|hold| hold.is_at_least)
    }

    /// What a dash, or a number that isn't sure, needs to have said.
    pub fn why(&self, column: MinerColumn, ended: bool) -> Option<&'static str> {
        let (of, says) = (&self.of, self.says(column));
        let is_dash = says == NONE;
        Some(match column {
            MinerColumn::Pace | MinerColumn::Isk => match of.rate {
                None if of.rate_in.is_some() => "Within 5 minutes",
                Some(rate) if rate.is_early => "Rough, just started",
                _ if !is_dash => return None,
                Some(rate) if rate.m3 > 0. => "No price in EVE",
                None if ended => "Mined too briefly",
                _ => "Not mining",
            },
            MinerColumn::Room | MinerColumn::Hold if self.is_at_least() && !of.full => AT_LEAST,
            _ if !is_dash => return None,
            MinerColumn::Ship => "Needs a login",
            MinerColumn::Mined => return None,
            MinerColumn::Hold if self.hold.as_ref().is_some_and(|h| h.m3.is_some()) => {
                "Hold size unknown"
            }
            _ => UNKNOWN,
        })
    }

    pub fn says(&self, column: MinerColumn) -> String {
        let of = &self.of;
        match column {
            MinerColumn::Pilot => of.name.clone(),
            MinerColumn::Ship => self.ship.unwrap_or(NONE).into(),
            MinerColumn::Pace | MinerColumn::Isk => match (of.rate, of.rate_in) {
                (None, Some(secs)) => soon(secs),
                (rate, _) => {
                    let one = |r: Rate| match column {
                        MinerColumn::Pace => (r.m3, r.is_early),
                        _ => (r.isk, r.is_early),
                    };
                    // A pace of nothing isn't one.
                    let paced = rate.map(one).filter(|(n, _)| *n > 0.);
                    paced.map_or(NONE.into(), |(n, early)| pace(n, early))
                }
            },
            MinerColumn::Mined => amount(Some(of.gathered.m3)),
            MinerColumn::Hold => match () {
                _ if of.full => "Hold full".into(),
                _ if of.nearly_full => "Nearly full".into(),
                _ => self.share().map_or(NONE.into(), |share| match share > 0. {
                    true if self.is_at_least() => format!("{}%+", percent(share, 1.)),
                    true => format!("{}%", percent(share, 1.)),
                    false => "Empty".into(),
                }),
            },
            MinerColumn::Room => self.hold.as_ref().and_then(room).unwrap_or(NONE.into()),
        }
    }

    fn number(&self, column: MinerColumn) -> Option<f64> {
        match column {
            MinerColumn::Pilot | MinerColumn::Ship => None,
            MinerColumn::Pace => self.of.rate.map(|r| r.m3),
            MinerColumn::Isk => self.of.rate.map(|r| r.isk),
            MinerColumn::Mined => Some(self.of.gathered.m3),
            MinerColumn::Hold if self.of.full => Some(1.),
            MinerColumn::Hold => self.share(),
            MinerColumn::Room => self.hold.as_ref().and_then(|h| h.m3),
        }
    }

    /// They come in the characters' order: that's the one by miner, and of
    /// those that are the same in another column.
    pub fn sort(all: &mut [Miner], sort: Sort<MinerColumn>) {
        if sort.by == MinerColumn::Pilot && sort.largest_first {
            all.reverse();
        }
        all.sort_by(|a, b| match sort.by {
            MinerColumn::Pilot => Ordering::Equal,
            MinerColumn::Ship => sort.words(a.ship.unwrap_or(""), b.ship.unwrap_or("")),
            by => sort.order(a.number(by), b.number(by)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ore(name: &'static str, left: Option<(f64, f64)>, isk: Option<f64>) -> Ore {
        Ore {
            id: 0,
            name,
            left,
            isk,
            each: isk.map(|_| 157.),
            other_price: false,
            mined: 1_000.,
            others: 0.,
        }
    }

    #[test]
    fn its_parts_add_up() {
        let parts = |left, mined, others, all| {
            let ore = Ore {
                mined,
                others,
                ..ore("Veldspar", Some((left, all)), None)
            };
            ore.parts().into_iter().flatten().collect::<Vec<_>>()
        };
        assert_eq!(
            parts(190_000., 110_000., 700_000., 1e6),
            [
                "Left 19%, 190k m³",
                "Mined 11%, 110k m³",
                "By Others 70%, 700k m³"
            ]
        );
        // Rounded they'd be 101.
        assert_eq!(
            parts(425., 325., 250., 1_000.),
            [
                "Left 43%, 425 m³",
                "Mined 32%, 325 m³",
                "By Others 25%, 250 m³"
            ]
        );
        assert_eq!(
            parts(992., 4., 4., 1_000.),
            ["Left 98%, 992 m³", "Mined 1%, 4 m³", "By Others 1%, 4 m³"]
        );
        // Nobody knows what others did, or there's none left, or all of it.
        assert_eq!(
            parts(505., 495., 0., 1_000.),
            ["Left 51%, 505 m³", "Mined 49%, 495 m³"]
        );
        assert_eq!(parts(0., 0., 800., 800.), ["By Others 100%, 800 m³"]);
        assert_eq!(parts(800., 0., 0., 800.), ["Left 100%, 800 m³"]);
        // Mined before anybody scanned it.
        assert_eq!(
            parts(1_000., 40., 0., 1_000.),
            ["Left 100%, 1.0k m³", "Mined 40 m³"]
        );
        // It's in no scan.
        let unknown = ore("Veldspar", None, None);
        assert_eq!(unknown.parts(), [None, None, None]);
        // All of a site: what isn't in a scan doesn't count.
        let one = |left, mined, others, all| Ore {
            mined,
            others,
            ..ore("Scordite", Some((left, all)), None)
        };
        let site = [one(400., 100., 0., 500.), one(0., 0., 500., 500.), unknown];
        assert_eq!(
            Ore::parts_of_all(&site).map(Option::unwrap),
            [
                "Left 40%, 400 m³",
                "Mined 10%, 100 m³",
                "By Others 50%, 500 m³"
            ]
        );
    }

    #[test]
    fn sorted_with_those_without_a_number_last() {
        let mut all = [
            ore("Bistot", None, None),
            ore("Arkonor", Some((500., 1_000.)), Some(5e6)),
            ore("Veldspar", Some((900., 1_000.)), Some(9e6)),
        ];
        let names = |all: &[Ore]| all.iter().map(|o| o.name).collect::<Vec<_>>();
        let usual = Sort::<OreColumn>::default();
        Ore::sort(&mut all, usual);
        assert_eq!(names(&all), ["Veldspar", "Arkonor", "Bistot"]);
        // Also the other way round.
        Ore::sort(&mut all, usual.picked(OreColumn::Isk));
        assert_eq!(names(&all), ["Arkonor", "Veldspar", "Bistot"]);
        Ore::sort(&mut all, usual.picked(OreColumn::Ore));
        assert_eq!(names(&all), ["Arkonor", "Bistot", "Veldspar"]);
    }

    #[test]
    fn miners_that_are_the_same_stay_in_order() {
        let mut all = ["Cleo", "Ana", "Bram"].map(|name| Miner {
            of: Miner::who(name.into()),
            ship: Some("Hulk"),
            hold: None,
        });
        let names = |all: &[Miner]| all.iter().map(|m| m.of.name.clone()).collect::<Vec<_>>();
        let by = |by, largest_first| Sort { by, largest_first };
        Miner::sort(&mut all, by(MinerColumn::Ship, false));
        assert_eq!(names(&all), ["Cleo", "Ana", "Bram"]);
        Miner::sort(&mut all, by(MinerColumn::Pilot, false));
        assert_eq!(names(&all), ["Cleo", "Ana", "Bram"], "not by name");
        Miner::sort(&mut all, by(MinerColumn::Pilot, true));
        assert_eq!(names(&all), ["Bram", "Ana", "Cleo"]);
    }

    #[test]
    fn what_is_not_known_is_a_dash() {
        let bistot = ore("Bistot", None, None);
        assert_eq!(bistot.says(OreColumn::Left), "–");
        assert_eq!(bistot.says(OreColumn::Share), "–");
        assert_eq!(bistot.says(OreColumn::Mined), "1.0k");
        let mut other = ore("Arkonor", None, Some(5e6));
        assert_eq!(other.says(OreColumn::Isk), "5.0M");
        other.other_price = true;
        assert_eq!(other.says(OreColumn::Isk), "5.0M*");
        let half = ore("Arkonor", Some((500., 1_000.)), None);
        assert_eq!(half.says(OreColumn::Share), "50%");
        assert_eq!(half.says(OreColumn::Isk), "–");
    }

    #[test]
    fn each_dash_says_why() {
        let mut miner = Miner {
            of: Miner::who("Ana Prime".into()),
            ship: None,
            hold: None,
        };
        let all = [
            MinerColumn::Ship,
            MinerColumn::Pace,
            MinerColumn::Isk,
            MinerColumn::Mined,
            MinerColumn::Hold,
            MinerColumn::Room,
        ];
        for column in all {
            assert_eq!(miner.says(column), "–");
            let tells = column != MinerColumn::Mined;
            assert_eq!(miner.why(column, false).is_some(), tells);
        }
        // The first minutes are counted down.
        miner.of.rate_in = Some(170);
        assert_eq!(miner.says(MinerColumn::Pace), "in 3m");
        miner.of.rate_in = None;
        let mut rate = Rate {
            m3: 71_234.,
            isk: 0.,
            is_early: true,
        };
        miner.of.rate = Some(rate);
        assert_eq!(miner.says(MinerColumn::Pace), "~71k");
        assert_eq!(miner.says(MinerColumn::Isk), "–");
        rate.is_early = false;
        miner.of.rate = Some(rate);
        assert_eq!(miner.says(MinerColumn::Pace), "71k");
        assert_eq!(miner.why(MinerColumn::Pace, false), None);
        let price = Some("No price in EVE");
        assert_eq!(miner.why(MinerColumn::Isk, false), price);
        let known = ore("Arkonor", None, Some(5e6));
        assert_eq!(known.says(OreColumn::Each), "157");
        let unknown = ore("Arkonor", Some((500., 1_000.)), None);
        assert_eq!(unknown.why(OreColumn::Isk), Some("No price in EVE"));
        assert_eq!(unknown.why(OreColumn::Others), None);
        assert_eq!(known.why(OreColumn::Left), Some("Not in a survey scan"));
    }

    #[test]
    fn what_a_hold_says() {
        let mut miner = Miner {
            of: Mining {
                rate_in: None,
                name: "Ana Prime".into(),
                rate: None,
                gathered: Default::default(),
                is_mining: true,
                full: false,
                nearly_full: false,
            },
            ship: None,
            hold: None,
        };
        let says = |m: &Miner| m.says(MinerColumn::Hold);
        assert_eq!(says(&miner), "–");
        miner.hold = Some(Inside {
            m3: Some(7_176.),
            size: Some(11_500.),
            is_full: false,
            is_exact: false,
            is_at_least: false,
            is_unloaded: false,
            said: None,
            stacks: Vec::new(),
            other: 0.,
            is_size_set: false,
        });
        assert_eq!(says(&miner), "62%");
        assert_eq!(miner.says(MinerColumn::Room), "~7.2k / 11.5k");
        assert_eq!(miner.why(MinerColumn::Room, false), None);
        miner.hold.as_mut().unwrap().is_at_least = true;
        assert_eq!(says(&miner), "62%+");
        assert_eq!(miner.says(MinerColumn::Room), "7.2k+ / 11.5k");
        assert_eq!(miner.why(MinerColumn::Hold, false), Some(AT_LEAST));
        miner.of.nearly_full = true;
        assert_eq!(says(&miner), "Nearly full");
        miner.of.full = true;
        assert_eq!(says(&miner), "Hold full");
    }
}
