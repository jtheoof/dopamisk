//! Where the popup by a system with intel goes, and the card of the one
//! picked, what links them to their system, and when a popup fades. What
//! they say is in `crate::intel::popup`, how they're drawn in
//! `panel::screens::map`.

/// For how long, in seconds, a popup that opened by itself fades before
/// it goes. It's all there again when it's pointed at.
const FADES: i64 = 10;
const FADED: f32 = 0.55;

/// How long one can be told to stay, in seconds.
pub const STAYS: [u32; 5] = [15, 30, 60, 120, 300];

/// How much of a popup that opened by itself is left to see, `age`
/// seconds after the last report: none once it has stayed its time.
pub fn left(age: i64, stays: i64) -> f32 {
    let left = stays - age;
    match left {
        ..=0 => 0.0,
        FADES.. => 1.0,
        _ => FADED + (1.0 - FADED) * left as f32 / FADES as f32,
    }
}

/// In how many seconds that's another answer.
pub fn steps_in(age: i64, stays: i64) -> i64 {
    (stays - FADES + 1 - age).max(1)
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
    /// It goes under its system rather than beside it.
    pub under: bool,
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
    let under = [Along::Middle, Along::After, Along::Before];
    let under = under.map(|along| (Side::Below, along));
    let under = under.into_iter().filter(|_| room.under);
    let spots = [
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
    ];
    under.chain(spots).filter_map(find).min_by_key(covered)
}

/// Where the system at `at` has to go for a card of `size` to have room by
/// it, and where the card is then: the nearest there is, or the nearest
/// where it covers no system that matters, as those go along. It's `reach`
/// from the edges and from what's taken. None if there's no room wherever
/// it goes.
pub fn make_room(
    at: XY,
    aside: f32,
    size: XY,
    reach: f32,
    room: &Room,
) -> Option<(XY, (Spot, Area))> {
    // By each edge, of the window and of what's taken: the system, or the
    // card and then the system. A pixel more, for what rounding takes.
    let along = |at: f32, size: f32, end: f32, edges: &dyn Fn(&Area) -> (f32, f32)| {
        let (mut before, mut after) = (vec![end], vec![0.0]);
        for area in room.taken {
            let (from, to) = edges(area);
            before.push(from);
            after.push(to);
        }
        let mut places = vec![at];
        for past in [reach, aside + size] {
            places.extend(before.iter().map(|edge| edge - past - 1.0));
            places.extend(after.iter().map(|edge| edge + past + 1.0));
        }
        places
    };
    let xs = along(at.0, size.0, room.size.0, &|(a, b)| (a.0, b.0));
    let ys = along(at.1, size.1, room.size.1, &|(a, b)| (a.1, b.1));
    let fits = |(x, y): XY| {
        let itself = ((x - reach, y - reach), (x + reach, y + reach));
        let inside = x >= reach && y >= reach;
        let inside = inside && x + reach <= room.size.0 && y + reach <= room.size.1;
        if !inside || room.taken.iter().any(|&t| overlaps(itself, t)) {
            return None;
        }
        let (dx, dy) = (x - at.0, y - at.1);
        let systems = room.systems.iter().map(|s| (s.0 + dx, s.1 + dy));
        let systems: Vec<XY> = systems.collect();
        let there = Room {
            systems: &systems,
            ..*room
        };
        let found = place((x, y), aside, size, None, &there)?;
        let covers = systems.iter().any(|&s| contains(found.1, s));
        Some((covers, dx.hypot(dy), (x, y), found))
    };
    let places = xs.iter().flat_map(|&x| ys.iter().map(move |&y| (x, y)));
    places
        .filter_map(fits)
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, at, found)| (at, found))
}

/// The line that links the system at `at`, from `half` off its middle, to
/// its popup or card: none if they touch.
pub fn leader(at: XY, half: f32, (a, b): Area) -> Option<(XY, XY)> {
    let to = (at.0.clamp(a.0, b.0), at.1.clamp(a.1, b.1));
    let (dx, dy) = (to.0 - at.0, to.1 - at.1);
    // The mark around a system is a square.
    let far = dx.abs().max(dy.abs());
    if far <= half {
        return None;
    }
    let part = half / far;
    Some(((at.0 + dx * part, at.1 + dy * part), to))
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

    #[test]
    fn it_fades_before_it_goes() {
        for stays in STAYS.map(i64::from) {
            let left = |age| super::left(age, stays);
            assert_eq!([-3, 0, stays - FADES].map(left), [1.0; 3]);
            let last: Vec<f32> = (stays - FADES..stays).map(left).collect();
            assert!(last.is_sorted_by(|a, b| a > b) && last[9] > FADED);
            assert_eq!([stays, stays + 900].map(left), [0.0; 2]);
            for age in 0..stays {
                let next = age + steps_in(age, stays);
                assert!(left(next) < left(age) && left(next - 1) == left(age));
            }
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
            under: false,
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
    fn the_map_moves_no_further_than_it_takes() {
        let (size, aside, reach) = ((300.0, 200.0), 20.0, 12.0);
        // A list at the right.
        let taken = [((700.0, 0.0), (1000.0, 800.0))];
        let room = Room {
            size: (1000.0, 800.0),
            taken: &taken,
            systems: &[],
            under: false,
        };
        let go = |at| make_room(at, aside, size, reach, &room).map(|(at, _)| at);
        // There's room already.
        assert_eq!(go((350.0, 400.0)), Some((350.0, 400.0)));
        // Under the list, and out of sight: only as far as past the edge.
        assert_eq!(go((800.0, 400.0)), Some((687.0, 400.0)));
        assert_eq!(go((-50.0, 900.0)), Some((13.0, 787.0)));
        for x in [-300.0, 5.0, 340.0, 699.0, 1300.0] {
            for y in [-300.0, 5.0, 400.0, 795.0, 1300.0] {
                let there = make_room((x, y), aside, size, reach, &room);
                let (at, (_, area)) = there.unwrap();
                assert!(!overlaps(area, taken[0]) && !contains(area, at));
                assert!(!contains(taken[0], at));
            }
        }
        // As wide as what's left: above or below its system.
        let wide = (690.0, 200.0);
        let (at, _) = make_room((350.0, 400.0), aside, wide, reach, &room).unwrap();
        assert_eq!(at, (350.0, 400.0));
        // Off the systems that matter, which go along: here only left of
        // its own, where there's no room yet.
        let systems = [
            (400.0, 300.0),
            (400.0, 450.0),
            (310.0, 300.0),
            (310.0, 500.0),
        ];
        let crowded = Room {
            systems: &systems,
            under: false,
            ..room
        };
        let (at, (spot, _)) = make_room((300.0, 400.0), aside, size, reach, &crowded).unwrap();
        assert_eq!((at, spot.0), ((321.0, 400.0), Side::Left));
        // Too big, wherever it goes.
        let big = (690.0, 790.0);
        assert_eq!(make_room((350.0, 400.0), aside, big, reach, &room), None);
    }

    #[test]
    fn a_line_links_it_to_its_system() {
        let right = ((520.0, 380.0), (820.0, 580.0));
        let line = |at| leader(at, 14.0, right);
        assert_eq!(line((490.0, 400.0)), Some(((504.0, 400.0), (520.0, 400.0))));
        assert_eq!(line((600.0, 350.0)), Some(((600.0, 364.0), (600.0, 380.0))));
        // Too near, or under it.
        assert_eq!(line((510.0, 400.0)), None);
        assert_eq!(line((600.0, 400.0)), None);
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
