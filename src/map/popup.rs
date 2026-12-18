//! The popup over a system with intel: what it says, and where it goes.
//! How it's drawn is in `panel::screens::map::popup`.

use crate::eve_data::types::Types;
use crate::intel::state::{Dated, Found};
use crate::map::intel::NEW;
use crate::pilots::stats::{Mark, Stats};

/// What's said of a system, a row each.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// When the last of it was said, Unix time.
    pub time: i64,
    /// Said to be clear, of all there was.
    pub clear: bool,
    /// How many hostiles; 0 when nobody said.
    pub count: u32,
    pub rows: Vec<Row>,
    /// Every pilot named, also those there's no row for.
    pub pilots: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// When it was said.
    pub time: i64,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Camps, bubbles and the like, which ask for attention.
    Alert(Vec<&'static str>),
    Pilot {
        id: u64,
        name: String,
    },
    /// Hostiles there's no row for: named or not.
    MorePilots(u32),
    Ship {
        ship: u32,
        count: u32,
    },
    MoreShips(u32),
    /// They're at the gate, or Ansiblex, to this system.
    Gate {
        to: usize,
        ansiblex: bool,
    },
    Said(&'static str),
    Lost {
        kill: u64,
        ship: u32,
        victim: Option<String>,
    },
    MoreLost(u32),
}

/// The most rows of each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Most {
    pub pilots: usize,
    pub ships: usize,
    pub lost: usize,
}

impl Popup {
    /// `stats`: what zKillboard makes of a pilot, when that's known.
    pub fn new<'a>(
        found: &[Dated],
        most: Most,
        types: &Types,
        stats: impl Fn(u64) -> Option<&'a Stats>,
    ) -> Popup {
        let there = || found.iter().filter(|d| d.cleared.is_none());
        let newest = |times: &mut dyn Iterator<Item = i64>| times.max().unwrap_or(0);
        let mut pilots: Vec<(i64, u64, &str)> = Vec::new();
        let mut ships: Vec<(i64, u32, u32)> = Vec::new();
        let mut lost: Vec<(i64, &Found)> = Vec::new();
        let (mut others, mut others_time) = (0, 0);
        let (mut alerts, mut alerts_time) = (Vec::new(), 0);
        let mut rest = Vec::new();
        for Dated { time, found, .. } in there() {
            let mut alert = |said| {
                alerts.push(said);
                alerts_time = alerts_time.max(*time);
            };
            let mut say = |what| rest.push(Row { time: *time, what });
            match found {
                Found::Pilot { id, name } => pilots.push((*time, *id, name)),
                Found::Others(n) => (others, others_time) = (others + n, *time),
                Found::Ship { ship, count } => ships.push((*time, *ship, (*count).max(1))),
                Found::GateCamp => alert("Gate camp"),
                Found::Bubbles => alert("Bubbles"),
                Found::Spike => alert("Spike"),
                Found::CombatProbes => alert("Combat probes"),
                Found::Gate { to, ansiblex } => say(What::Gate {
                    to: *to,
                    ansiblex: *ansiblex,
                }),
                Found::NoVisual => say(What::Said("No visual")),
                Found::Wormhole => say(What::Said("Wormhole")),
                Found::Ess => say(What::Said("ESS")),
                Found::Skyhook => say(What::Said("Skyhook")),
                Found::Kill { .. } => lost.push((*time, found)),
            }
        }
        let named = pilots.len() as u32;
        let flown: u32 = ships.iter().map(|s| s.2).sum();
        // The worst first; the last seen, of those alike.
        pilots.sort_by_key(|&(time, id, _)| std::cmp::Reverse((threat(stats(id)), time)));
        let mass = |ship| types.get(ship).map_or(0, |t| t.mass as u64);
        ships.sort_by_key(|&(_, ship, _)| std::cmp::Reverse(mass(ship)));
        lost.sort_by_key(|(time, _)| std::cmp::Reverse(*time));

        let mut rows = Vec::new();
        if !alerts.is_empty() {
            rows.push(Row {
                time: alerts_time,
                what: What::Alert(alerts),
            });
        }
        let shown = room(pilots.len(), most.pilots);
        rows.extend(pilots[..shown].iter().map(|&(time, id, name)| Row {
            time,
            what: What::Pilot {
                id,
                name: name.to_string(),
            },
        }));
        let more = others + named - shown as u32;
        if more > 0 {
            let left = pilots[shown..].iter().map(|p| p.0);
            rows.push(Row {
                time: newest(&mut left.chain((others > 0).then_some(others_time))),
                what: What::MorePilots(more),
            });
        }
        let shown = room(ships.len(), most.ships);
        rows.extend(ships[..shown].iter().map(|&(time, ship, count)| Row {
            time,
            what: What::Ship { ship, count },
        }));
        if shown < ships.len() {
            rows.push(Row {
                time: newest(&mut ships[shown..].iter().map(|s| s.0)),
                what: What::MoreShips(ships[shown..].iter().map(|s| s.2).sum()),
            });
        }
        rows.extend(rest);
        let shown = room(lost.len(), most.lost);
        rows.extend(lost[..shown].iter().filter_map(|&(time, found)| {
            let Found::Kill { id, lost, victim } = found else {
                return None;
            };
            let what = What::Lost {
                kill: *id,
                ship: *lost,
                victim: victim.clone(),
            };
            Some(Row { time, what })
        }));
        if shown < lost.len() {
            rows.push(Row {
                time: newest(&mut lost[shown..].iter().map(|l| l.0)),
                what: What::MoreLost((lost.len() - shown) as u32),
            });
        }
        Popup {
            time: newest(&mut found.iter().map(|d| d.cleared.unwrap_or(d.time))),
            clear: there().next().is_none(),
            count: (named + others).max(flown),
            rows,
            pilots: pilots.iter().map(|p| p.1).collect(),
        }
    }

    /// The pilots with a row.
    pub fn shown(&self) -> impl Iterator<Item = u64> + '_ {
        self.rows.iter().filter_map(|row| match row.what {
            What::Pilot { id, .. } => Some(id),
            _ => None,
        })
    }
}

/// The worst tag of all these pilots, and how many of them have it.
pub fn worst<'a>(pilots: &[u64], stats: impl Fn(u64) -> Option<&'a Stats>) -> Option<(Mark, u32)> {
    let first = |id: &u64| stats(*id)?.marks().first().copied();
    let marks: Vec<Mark> = pilots.iter().filter_map(first).collect();
    let worst = *marks.iter().max_by_key(|m| (m.tag.threat(), m.count))?;
    // A lone rookie is no tag for a whole system.
    let says = worst.tag.threat() > 0;
    let same = marks.iter().filter(|m| m.tag == worst.tag).count();
    says.then_some((worst, same as u32))
}

/// Rows for `count` of them, at most `most`: no row to say that there's
/// one more, which would take the one's place.
fn room(count: usize, most: usize) -> usize {
    if count <= most + 1 {
        count
    } else {
        most
    }
}

/// What to fear of a pilot, to put the worst first. One not known is
/// between the dangerous and the harmless.
fn threat(stats: Option<&Stats>) -> (u32, u32) {
    let Some(stats) = stats else { return (0, 50) };
    let tag = stats.marks().first().map_or(0, |m| m.tag.threat());
    // zKillboard has never seen them fight: not known either.
    (tag, stats.danger.unwrap_or(50))
}

/// For how long, in seconds, a popup that opened by itself fades before
/// it goes. It's all there again when it's pointed at.
const FADES: i64 = 10;
const FADED: f32 = 0.55;

/// How much of a popup that opened by itself is left to see, `age`
/// seconds after the last report: none once it isn't new any more.
pub fn left(age: i64) -> f32 {
    let left = NEW - age;
    match left {
        ..=0 => 0.0,
        FADES.. => 1.0,
        _ => FADED + (1.0 - FADED) * left as f32 / FADES as f32,
    }
}

/// In how many seconds that's another answer.
pub fn steps_in(age: i64) -> i64 {
    (NEW - FADES + 1 - age).max(1)
}

pub type XY = (f32, f32);
/// From a corner to the other.
pub type Area = (XY, XY);

pub fn overlaps((a, b): Area, (c, d): Area) -> bool {
    a.0 < d.0 && b.0 > c.0 && a.1 < d.1 && b.1 > c.1
}

pub fn contains((a, b): Area, at: XY) -> bool {
    at.0 >= a.0 && at.0 <= b.0 && at.1 >= a.1 && at.1 <= b.1
}

/// On which side of its system a popup is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
    Below,
    Above,
}

/// How far along that side it's pushed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    Middle,
    /// Its near corner by the system, the rest of it further right or down.
    After,
    /// The same, further left or up.
    Before,
}

pub type Spot = (Side, Along);

/// What a popup has to keep clear of.
pub struct Room<'a> {
    /// The window's part it may use, from its corner.
    pub size: XY,
    /// What it mustn't cover: other popups.
    pub taken: &'a [Area],
    /// What it had better not: systems with intel or characters.
    pub systems: &'a [XY],
}

/// Where a popup of `size` goes by the system at `at`, `aside` from its
/// middle: never over it, inside the window, over no other popup. On the
/// side it was before if it still can; else where it covers the fewest
/// systems that matter. None when there's no room.
pub fn place(
    at: XY,
    aside: f32,
    size: XY,
    before: Option<Spot>,
    room: &Room,
) -> Option<(Spot, Area)> {
    let (w, h) = room.size;
    if size.0 > w || size.1 > h || !contains(((0.0, 0.0), room.size), at) {
        return None;
    }
    let find = |spot: Spot| {
        // Along its side, pushed back in by the window's edge.
        let along = |at: f32, size: f32, end: f32| {
            let from = match spot.1 {
                Along::Middle => at - size / 2.0,
                Along::After => at - aside,
                Along::Before => at + aside - size,
            };
            from.clamp(0.0, end - size)
        };
        let corner = match spot.0 {
            Side::Right => (at.0 + aside, along(at.1, size.1, h)),
            Side::Left => (at.0 - aside - size.0, along(at.1, size.1, h)),
            Side::Below => (along(at.0, size.0, w), at.1 + aside),
            Side::Above => (along(at.0, size.0, w), at.1 - aside - size.1),
        };
        let area = (corner, (corner.0 + size.0, corner.1 + size.1));
        let inside = corner.0 >= 0.0 && corner.1 >= 0.0 && area.1 .0 <= w && area.1 .1 <= h;
        let free = inside && !room.taken.iter().any(|&t| overlaps(area, t));
        free.then_some((spot, area))
    };
    if let Some(found) = before.and_then(find) {
        return Some(found);
    }
    let covered =
        |(_, area): &(Spot, Area)| room.systems.iter().filter(|&&s| contains(*area, s)).count();
    // Where it's read the easiest first: level with its system.
    [
        (Side::Right, Along::After),
        (Side::Left, Along::After),
        (Side::Below, Along::Middle),
        (Side::Above, Along::Middle),
        (Side::Right, Along::Before),
        (Side::Left, Along::Before),
        (Side::Above, Along::After),
        (Side::Above, Along::Before),
        (Side::Below, Along::After),
        (Side::Below, Along::Before),
    ]
    .into_iter()
    .filter_map(find)
    .min_by_key(covered)
}

/// Whether the pointer is on its way from the system at `at` to its
/// popup, or back: in the funnel from `reach` around the system to the
/// whole side of the popup that faces it.
pub fn on_the_way(pointer: XY, at: XY, popup: Area, reach: f32) -> bool {
    let (a, b) = popup;
    let nearest = (at.0.clamp(a.0, b.0), at.1.clamp(a.1, b.1));
    // Along the way to it, and across.
    let turn = |p: XY| if nearest.0 == at.0 { (p.1, p.0) } else { p };
    let ((px, py), (x, y), (end, _)) = (turn(pointer), turn(at), turn(nearest));
    let (low, high) = (turn(a).1, turn(b).1);
    if end == x {
        return false;
    }
    let gone = (px - x) / (end - x);
    let back = -reach / (end - x).abs();
    let funnel = |side: f32| y + (side - y) * gone.max(0.0);
    (back..=1.0).contains(&gone) && py >= funnel(low) - reach && py <= funnel(high) + reach
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;
    use crate::pilots::stats::{Cynos, Tag};
    use std::collections::HashMap;

    const MOST: Most = Most {
        pilots: 3,
        ships: 2,
        lost: 1,
    };

    fn said(time: i64, found: Found) -> Dated {
        Dated {
            time,
            found,
            cleared: None,
        }
    }

    fn pilot(id: u64) -> Found {
        Found::Pilot {
            id,
            name: format!("Pilot {id}"),
        }
    }

    fn with_danger(danger: u32) -> Stats {
        Stats {
            danger: Some(danger),
            ..Default::default()
        }
    }

    fn cyno(count: u32) -> Stats {
        Stats {
            danger: Some(5),
            cynos: Cynos {
                all: count,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_row_for_each_thing_said() {
        let ship = |name| types().ship(name).unwrap().id;
        let (sabre, loki) = (ship("Sabre"), ship("Loki"));
        let found = [
            said(10, pilot(1)),
            said(
                12,
                Found::Ship {
                    ship: sabre,
                    count: 2,
                },
            ),
            said(
                12,
                Found::Ship {
                    ship: loki,
                    count: 1,
                },
            ),
            said(14, Found::GateCamp),
            said(11, Found::Bubbles),
            said(13, Found::NoVisual),
            said(9, Found::Others(4)),
            said(
                8,
                Found::Kill {
                    id: 77,
                    lost: loki,
                    victim: None,
                },
            ),
        ];
        let popup = Popup::new(&found, MOST, types(), |_| None);
        assert_eq!((popup.time, popup.count, popup.clear), (14, 5, false));
        let rows: Vec<(i64, &What)> = popup.rows.iter().map(|r| (r.time, &r.what)).collect();
        assert_eq!(
            rows,
            [
                (14, &What::Alert(vec!["Gate camp", "Bubbles"])),
                (
                    10,
                    &What::Pilot {
                        id: 1,
                        name: "Pilot 1".into()
                    }
                ),
                (9, &What::MorePilots(4)),
                // The bigger first.
                (
                    12,
                    &What::Ship {
                        ship: loki,
                        count: 1
                    }
                ),
                (
                    12,
                    &What::Ship {
                        ship: sabre,
                        count: 2
                    }
                ),
                (13, &What::Said("No visual")),
                (
                    8,
                    &What::Lost {
                        kill: 77,
                        ship: loki,
                        victim: None
                    }
                ),
            ]
        );
    }

    #[test]
    fn the_worst_pilots_first() {
        let stats: HashMap<u64, Stats> = [
            (1, with_danger(3)),
            (2, with_danger(90)),
            (4, cyno(1)),
            (5, with_danger(60)),
        ]
        .into();
        let found: Vec<Dated> = (1..=8).map(|id| said(id as i64, pilot(id))).collect();
        let popup = Popup::new(&found, MOST, types(), |id| stats.get(&id));
        assert_eq!(popup.shown().collect::<Vec<_>>(), [4, 2, 5]);
        assert_eq!(popup.rows[3].what, What::MorePilots(5));
        assert_eq!(popup.rows[3].time, 8);
        // The harmless one after those nobody knows.
        assert_eq!(popup.pilots, [4, 2, 5, 8, 7, 6, 3, 1]);
        let (mark, how_many) = worst(&popup.pilots, |id| stats.get(&id)).unwrap();
        assert_eq!((mark.tag, how_many), (Tag::Cyno, 1));
        assert_eq!(worst(&popup.pilots, |_| None), None);
        // One more than there's room for is shown, not counted.
        let popup = Popup::new(&found[..4], MOST, types(), |_| None);
        assert_eq!(popup.shown().count(), 4);
        assert_eq!(popup.rows.len(), 4);
    }

    #[test]
    fn clear_is_not_empty() {
        let mut gone = said(10, pilot(1));
        gone.cleared = Some(30);
        let popup = Popup::new(&[gone.clone()], MOST, types(), |_| None);
        assert_eq!((popup.time, popup.clear, popup.count), (30, true, 0));
        assert!(popup.rows.is_empty() && popup.pilots.is_empty());
        // Clear of them, but not of what's there since.
        let popup = Popup::new(&[gone, said(40, Found::Ess)], MOST, types(), |_| None);
        assert_eq!((popup.time, popup.clear, popup.rows.len()), (40, false, 1));
    }

    #[test]
    fn it_fades_before_it_goes() {
        assert_eq!([-3, 0, NEW - FADES].map(left), [1.0; 3]);
        let last: Vec<f32> = (NEW - FADES..NEW).map(left).collect();
        assert!(last.is_sorted_by(|a, b| a > b) && last[9] > FADED);
        assert_eq!([NEW, NEW + 900].map(left), [0.0; 2]);
        for age in 0..NEW {
            let next = age + steps_in(age);
            assert!(left(next) < left(age) && left(next - 1) == left(age));
        }
    }

    #[test]
    fn popups_keep_out_of_the_way() {
        let size = (300.0, 200.0);
        let window = (1000.0, 800.0);
        let room = |taken, systems| Room {
            size: window,
            taken,
            systems,
        };
        let free = room(&[], &[]);
        let put = |at, before, room: &Room| place(at, 20.0, size, before, room);
        let (side, area) = put((500.0, 400.0), None, &free).unwrap();
        let level = (Side::Right, Along::After);
        assert_eq!((side, area.0), (level, (520.0, 380.0)));
        // By the edges: still inside, never over the system.
        for x in [1.0, 150.0, 500.0, 850.0, 999.0] {
            for y in [1.0, 100.0, 400.0, 700.0, 799.0] {
                let (_, (a, b)) = put((x, y), None, &free).unwrap();
                assert!(a.0 >= 0.0 && a.1 >= 0.0 && b.0 <= window.0 && b.1 <= window.1);
                assert!(!contains((a, b), (x, y)));
            }
        }
        // Never over another popup.
        let all = [((0.0, 0.0), window)];
        let taken = [area];
        let (_, other) = put((510.0, 420.0), None, &room(&taken, &[])).unwrap();
        assert!(!overlaps(area, other));
        assert_eq!(put((5.0, 5.0), None, &room(&all, &[])), None);
        // Over as few systems that matter as it can.
        let systems = [(600.0, 450.0)];
        let crowded = room(&[], &systems);
        let (side, _) = put((500.0, 400.0), None, &crowded).unwrap();
        assert_eq!(side, (Side::Left, Along::After));
        // But where it was, if it was there.
        let (side, _) = put((500.0, 400.0), Some(level), &crowded).unwrap();
        assert_eq!(side, level);
        // Past what's in the way, along its side.
        let taken = [
            ((560.0, 390.0), (580.0, 410.0)),
            ((300.0, 390.0), (480.0, 410.0)),
            ((400.0, 500.0), (600.0, 510.0)),
            ((360.0, 300.0), (380.0, 310.0)),
        ];
        let (side, _) = put((500.0, 400.0), None, &room(&taken, &[])).unwrap();
        assert_eq!(side, (Side::Above, Along::After));
        // Out of sight, or in too small a window.
        assert_eq!(put((-5.0, 400.0), None, &free), None);
        assert_eq!(place((5.0, 5.0), 20.0, (1001.0, 10.0), None, &free), None);
    }

    #[test]
    fn the_pointer_can_reach_it() {
        let popup = ((520.0, 380.0), (820.0, 580.0));
        let way = |pointer| on_the_way(pointer, (500.0, 400.0), popup, 12.0);
        assert!(way((500.0, 400.0)) && way((510.0, 402.0)) && way((490.0, 410.0)));
        // Straight to its far corner.
        assert!(way((515.0, 500.0)));
        assert!(!way((480.0, 400.0)) && !way((500.0, 450.0)) && !way((700.0, 395.0)));
        // To one above or below.
        let popup = ((350.0, 420.0), (650.0, 620.0));
        let way = |pointer| on_the_way(pointer, (500.0, 400.0), popup, 12.0);
        assert!(way((500.0, 410.0)) && way((560.0, 415.0)) && !way((560.0, 400.0)));
    }
}
