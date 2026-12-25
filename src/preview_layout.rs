//! Where the previews are, and in which order Forward and Backward go
//! through them: plain sums, for the preview managers and for the canvas in
//! Settings alike.
//!
//! A [`Place`] is where one preview can be. Characters of one account that
//! were put at the same spot, or nearly, share it, a stack: EVE runs one of them at a
//! time, so there's never more than one preview there, whoever it's of.
//! Characters of different accounts never share a place, even at one spot.

use std::collections::HashMap;

use crate::eve_settings::accounts::Accounts;

/// The top left corner of a preview, on the desktop.
pub type Spot = (i32, i32);
pub type Spots = HashMap<String, Spot>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new((x, y): Spot, (w, h): (i32, i32)) -> Self {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Where a box of `size` at `at` goes to stay inside.
    pub fn keep(&self, at: Spot, size: (i32, i32)) -> Spot {
        (
            at.0.clamp(self.x, (self.right() - size.0).max(self.x)),
            at.1.clamp(self.y, (self.bottom() - size.1).max(self.y)),
        )
    }

    /// From one corner to the one across, whichever they are: a pixel at least.
    pub fn between(a: Spot, b: Spot) -> Rect {
        Rect {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs().max(1),
            h: (a.1 - b.1).abs().max(1),
        }
    }

    /// The smallest that has both inside.
    pub fn with(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Rect {
            x,
            y,
            w: self.right().max(other.right()) - x,
            h: self.bottom().max(other.bottom()) - y,
        }
    }
}

/// A monitor, as the previews' positions have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// Its connector's name, as "DP-1".
    pub name: String,
    pub rect: Rect,
}

/// The one a box is on: that has its middle, or else its corner, or else the
/// first.
pub fn monitor_of(monitors: &[Monitor], at: Spot, size: (i32, i32)) -> Option<&Monitor> {
    connected(monitors, at, size).or(monitors.first())
}

/// The same, but none for one that's on no monitor.
fn connected(monitors: &[Monitor], at: Spot, size: (i32, i32)) -> Option<&Monitor> {
    let on = |x, y| monitors.iter().find(move |m| m.rect.contains(x, y));
    on(at.0 + size.0 / 2, at.1 + size.1 / 2).or_else(|| on(at.0, at.1))
}

/// Previews of one account's characters this near each other are at one place:
/// placed by hand, one over the other, they're often a few pixels apart.
const CLOSE: i32 = 16;

fn is_close(a: Spot, b: Spot) -> bool {
    (a.0 - b.0).abs() <= CLOSE && (a.1 - b.1).abs() <= CLOSE
}

/// Where one preview can be, and whose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub who: Vec<String>,
    /// The account they're all in, if it's known.
    pub account: Option<u64>,
    pub at: Spot,
}

impl Place {
    pub fn has(&self, name: &str) -> bool {
        self.who.iter().any(|n| n == name)
    }
}

/// Where the preview of `name` goes: its own spot, or that of the first of its
/// account that has one.
pub fn spot_of(name: &str, spots: &Spots, accounts: &Accounts) -> Option<Spot> {
    let own = spots.get(name).copied();
    own.or_else(|| {
        let mates = &accounts.of(name)?.characters;
        mates.iter().find_map(|m| spots.get(m).copied())
    })
}

/// The places of `people`, in their order, and those who have none yet.
pub fn places(people: &[String], spots: &Spots, accounts: &Accounts) -> (Vec<Place>, Vec<String>) {
    let (mut places, mut without) = (Vec::<Place>::new(), Vec::new());
    for name in people {
        let Some(at) = spot_of(name, spots, accounts) else {
            without.push(name.clone());
            continue;
        };
        let account = accounts.of(name).map(|a| a.id);
        let shared =
            |p: &&mut Place| account.is_some() && p.account == account && is_close(p.at, at);
        match places.iter_mut().find(shared) {
            Some(place) => place.who.push(name.clone()),
            None => places.push(Place {
                who: vec![name.clone()],
                account,
                at,
            }),
        }
    }
    (places, without)
}

/// Put the preview of `name` at `to`, with those it shares its place with.
pub fn move_place(name: &str, to: Spot, spots: &mut Spots, accounts: &Accounts) {
    pin(name, spots, accounts);
    let from = spots.get(name).copied();
    let mates = accounts.of(name).map_or(&[][..], |a| &a.characters);
    for mate in mates {
        let at = spots.get(mate).copied();
        if at.zip(from).is_some_and(|(at, from)| is_close(at, from)) {
            spots.insert(mate.clone(), to);
        }
    }
    spots.insert(name.to_string(), to);
}

/// Give those of `name`'s account the spots they'd have anyway, so that none
/// follows another one that's moved.
pub fn pin(name: &str, spots: &mut Spots, accounts: &Accounts) {
    let mates = accounts.of(name).map_or(&[][..], |a| &a.characters);
    let now: Vec<_> = (mates.iter())
        .filter_map(|m| Some((m.clone(), spot_of(m, spots, accounts)?)))
        .collect();
    spots.extend(now);
}

/// Put all of `who` at `at`, and nobody else of their account.
pub fn put(who: &[String], at: Spot, spots: &mut Spots, accounts: &Accounts) {
    if let Some(first) = who.first() {
        pin(first, spots, accounts);
    }
    spots.extend(who.iter().map(|n| (n.clone(), at)));
}

/// Places that move as one, each as far from the others as it was.
#[derive(Debug, Clone)]
pub struct Group {
    parts: Vec<Part>,
    /// How big one preview is.
    one: (i32, i32),
    /// How big they are together.
    pub size: (i32, i32),
}

#[derive(Debug, Clone)]
struct Part {
    who: Vec<String>,
    /// From the group's corner to its own.
    off: Spot,
    /// The monitor it stays on, if it has to.
    on: Option<Rect>,
}

impl Group {
    /// Those at these spots, each with the monitor it stays on, and the
    /// corner of them all.
    pub fn new(parts: Vec<(Vec<String>, Spot, Option<Rect>)>, one: (i32, i32)) -> (Self, Spot) {
        let all = parts.iter().map(|(_, at, _)| Rect::new(*at, one));
        let all = (all.reduce(|a, b| a.with(&b))).unwrap_or(Rect::new((0, 0), one));
        let parts = parts.into_iter().map(|(who, at, on)| Part {
            who,
            off: (at.0 - all.x, at.1 - all.y),
            on,
        });
        let group = Group {
            parts: parts.collect(),
            one,
            size: (all.w, all.h),
        };
        (group, (all.x, all.y))
    }

    pub fn has(&self, name: &str) -> bool {
        self.parts.iter().any(|p| p.who.iter().any(|n| n == name))
    }

    /// Who's in the first place of it.
    pub fn first(&self) -> &[String] {
        self.parts.first().map_or(&[], |p| &p.who)
    }

    /// One of each place.
    pub fn names(&self) -> Vec<String> {
        let firsts = self.parts.iter().filter_map(|p| p.who.first());
        firsts.cloned().collect()
    }

    pub fn is_one(&self) -> bool {
        self.parts.len() == 1
    }

    /// Where its corner goes for each to stay on its monitor, or else in
    /// `room`, when it's moved to `to`.
    pub fn keep(&self, to: Spot, room: Rect) -> Spot {
        let (mut least, mut most) = ((i32::MIN, i32::MIN), (i32::MAX, i32::MAX));
        for Part { off, on, .. } in &self.parts {
            let on = on.unwrap_or(room);
            let far = (on.right() - self.one.0, on.bottom() - self.one.1);
            least = (least.0.max(on.x - off.0), least.1.max(on.y - off.1));
            most = (most.0.min(far.0 - off.0), most.1.min(far.1 - off.1));
        }
        (
            to.0.clamp(least.0, most.0.max(least.0)),
            to.1.clamp(least.1, most.1.max(least.1)),
        )
    }

    /// Put its corner at `at`.
    pub fn put(&self, at: Spot, spots: &mut Spots, accounts: &Accounts) {
        for Part { who, off, .. } in &self.parts {
            put(who, (at.0 + off.0, at.1 + off.1), spots, accounts);
        }
    }
}

/// Room for a preview of `size` on `monitor`: after the others of the first
/// row that has some, from the left, or else on top of what's there.
pub fn free_spot(monitor: Rect, size: (i32, i32), taken: &[Spot]) -> Spot {
    const EDGE: i32 = 64;
    let (w, h) = (size.0.max(1), size.1.max(1));
    let taken: Vec<Rect> = taken.iter().map(|at| Rect::new(*at, (w, h))).collect();
    let mut y = monitor.y + EDGE;
    while y + h <= monitor.bottom() {
        let mut x = monitor.x + EDGE;
        while x + w <= monitor.right() {
            let here = Rect { x, y, w, h };
            match taken
                .iter()
                .filter(|t| t.overlaps(&here))
                .max_by_key(|t| t.x)
            {
                None => return (x, y),
                Some(other) => x = other.right(),
            }
        }
        y += h;
    }
    monitor.keep((monitor.x + EDGE, monitor.y + EDGE), size)
}

/// `characters` in the order of their previews: row by row, each from left to
/// right. Previews whose tops are less than half of one apart are in a row.
/// Those who share a place are together, in the order they had. Those without
/// one are last.
pub fn by_layout(
    characters: &[String],
    height: i32,
    spots: &Spots,
    accounts: &Accounts,
) -> Vec<String> {
    let (mut places, without) = places(characters, spots, accounts);
    places.sort_by_key(|p| p.at.1);
    let mut rows: Vec<Vec<Place>> = Vec::new();
    for place in places {
        match rows.last_mut() {
            Some(row) if place.at.1 - row[0].at.1 < (height / 2).max(1) => row.push(place),
            _ => rows.push(vec![place]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|p| p.at.0);
    }
    let placed = rows.into_iter().flatten().flat_map(|p| p.who);
    placed.chain(without).collect()
}

/// Whether the cycle order of somebody who never chose follows the layout:
/// only where that's the order they have already.
pub fn follows_at_first(
    characters: &[String],
    height: i32,
    spots: &Spots,
    accounts: &Accounts,
) -> bool {
    let known = |n: &String| spot_of(n, spots, accounts).is_some();
    characters.len() < 2
        || (characters.iter().all(known)
            && turns(
                &by_layout(characters, height, spots, accounts),
                spots,
                accounts,
            ) == turns(characters, spots, accounts))
}

/// The places of `order`, by the first of each: where the others of a stack are
/// in it changes nothing, as only one of them runs.
fn turns(order: &[String], spots: &Spots, accounts: &Accounts) -> Vec<Spot> {
    places(order, spots, accounts)
        .0
        .iter()
        .map(|p| p.at)
        .collect()
}

/// The number of each place in the cycle order, from 1. None for one with
/// nobody in it.
pub fn numbers(order: &[String], places: &[Place]) -> Vec<Option<usize>> {
    let mut first: Vec<(usize, usize)> = (places.iter().enumerate())
        .filter_map(|(i, p)| Some((order.iter().position(|n| p.has(n))?, i)))
        .collect();
    first.sort_unstable();
    let mut numbers = vec![None; places.len()];
    for (number, (_, place)) in first.into_iter().enumerate() {
        numbers[place] = Some(number + 1);
    }
    numbers
}

/// `order` with those of `who` moved together to where `before` begins, or to
/// the end.
pub fn reorder(order: &[String], who: &[String], before: Option<&[String]>) -> Vec<String> {
    let (moved, mut rest): (Vec<_>, Vec<_>) = order.iter().cloned().partition(|n| who.contains(n));
    let at = before.and_then(|b| rest.iter().position(|n| b.contains(n)));
    let at = at.unwrap_or(rest.len());
    rest.splice(at..at, moved);
    rest
}

/// What a dragged box snapped to: a line down the canvas at `x`, one across
/// it at `y`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Guides {
    pub x: Option<i32>,
    pub y: Option<i32>,
}

/// `held`, one preview or a group, with its edges on the nearest ones of the
/// others and of the monitor, or its edges or its middle on the monitor's
/// middle, where they're within `near`.
pub fn snap(held: Rect, others: &[Rect], monitor: Rect, near: i32) -> (Spot, Guides) {
    let all = || others.iter().chain([&monitor]);
    let (x, down) = nearest(
        held.x,
        held.w,
        all().flat_map(|r| [r.x, r.right()]),
        monitor.x + monitor.w / 2,
        near,
    );
    let (y, across) = nearest(
        held.y,
        held.h,
        all().flat_map(|r| [r.y, r.bottom()]),
        monitor.y + monitor.h / 2,
        near,
    );
    ((x, y), Guides { x: down, y: across })
}

/// Along one side: where it goes, and the line it's on then.
fn nearest(
    from: i32,
    long: i32,
    edges: impl Iterator<Item = i32>,
    middle: i32,
    near: i32,
) -> (i32, Option<i32>) {
    let to_edges = edges.chain([middle]);
    let to_edges = to_edges.flat_map(|e| [(e, e), (e - long, e)]);
    // Its middle first, where both are as near.
    let best = [(middle - long / 2, middle)]
        .into_iter()
        .chain(to_edges)
        .filter(|(to, _)| (to - from).abs() <= near)
        .min_by_key(|(to, _)| (to - from).abs());
    best.map_or((from, None), |(to, line)| (to, Some(line)))
}

/// Where the previews go when their size changes: those side by side stay so,
/// and a strip that's at the right or the bottom of its monitor, too. Those on
/// a monitor that isn't connected stay where they are for when it is again.
pub fn resized(spots: &Spots, from: (i32, i32), to: (i32, i32), monitors: &[Monitor]) -> Spots {
    let there = |at: Spot| monitors.is_empty() || connected(monitors, at, from).is_some();
    let names: Vec<&String> = spots.keys().filter(|n| there(spots[*n])).collect();
    let rects: Vec<Rect> = names.iter().map(|n| Rect::new(spots[*n], from)).collect();
    let side = |r: &Rect, down: bool| {
        let on = monitor_of(monitors, (r.x, r.y), from).map(|m| m.rect);
        match down {
            false => (r.x, on.map(|m| (m.x, m.right()))),
            true => (r.y, on.map(|m| (m.y, m.bottom()))),
        }
    };
    let along = |down: bool| {
        let (old, new) = if down { (from.1, to.1) } else { (from.0, to.0) };
        let ends: Vec<_> = rects.iter().map(|r| side(r, down)).collect();
        // Beside each other: in line the other way.
        let beside = |a: &Rect, b: &Rect| match down {
            false => (a.y - b.y).abs() < from.1,
            true => (a.x - b.x).abs() < from.0,
        };
        let joined = |a: usize, b: usize| {
            let apart = (ends[a].0 - ends[b].0).abs();
            // Those nearly side by side are, and those nearly at one place.
            (apart <= CLOSE || (apart - old).abs() <= CLOSE) && beside(&rects[a], &rects[b])
        };
        let mut moved: Vec<Option<i32>> = vec![None; rects.len()];
        for start in 0..rects.len() {
            if moved[start].is_some() {
                continue;
            }
            // All that hang together, by steps.
            let mut chain = vec![start];
            let mut i = 0;
            while i < chain.len() {
                for other in 0..rects.len() {
                    if !chain.contains(&other) && joined(chain[i], other) {
                        chain.push(other);
                    }
                }
                i += 1;
            }
            let first = chain.iter().map(|c| ends[*c].0).min().unwrap_or(0);
            let last = chain.iter().map(|c| ends[*c].0).max().unwrap_or(0);
            let room = ends[start].1;
            let at_end =
                room.is_some_and(|(near, far)| (last + old - far).abs() <= CLOSE && first != near);
            for c in chain {
                // How many places from the end that stays, and what's over.
                let old = old.max(1);
                let steps = |far: i32| (far + old / 2).div_euclid(old);
                let at = ends[c].0;
                moved[c] = Some(match at_end {
                    true => {
                        let by = steps(last - at);
                        last + old - new - by * new - (last - at - by * old)
                    }
                    false => {
                        let by = steps(at - first);
                        first + by * new + (at - first - by * old)
                    }
                });
            }
        }
        moved
    };
    let (across, down) = (along(false), along(true));
    let mut now = spots.clone();
    now.extend((names.into_iter().enumerate()).map(|(i, name)| {
        let at = spots[name];
        let at = (across[i].unwrap_or(at.0), down[i].unwrap_or(at.1));
        let on = monitor_of(monitors, at, to);
        (name.clone(), on.map_or(at, |m| m.rect.keep(at, to)))
    }));
    now
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::accounts::Account;

    const SIZE: (i32, i32) = (480, 270);

    fn accounts() -> Accounts {
        let of = |id, names: &[&str]| Account {
            id,
            characters: names.iter().map(|n| n.to_string()).collect(),
            ..Account::default()
        };
        Accounts {
            list: vec![of(1, &["Ana", "Bram", "Gus"]), of(2, &["Cleo", "Dov"])],
        }
    }

    fn names(all: &[&str]) -> Vec<String> {
        all.iter().map(|n| n.to_string()).collect()
    }

    fn spots(all: &[(&str, Spot)]) -> Spots {
        all.iter().map(|(n, at)| (n.to_string(), *at)).collect()
    }

    fn screen() -> Rect {
        Rect::new((0, 0), (3840, 2160))
    }

    fn monitors() -> Vec<Monitor> {
        vec![Monitor {
            name: "DP-1".into(),
            rect: screen(),
        }]
    }

    #[test]
    fn alts_share_a_place_until_one_has_its_own() {
        let people = names(&["Ana", "Bram", "Gus", "Cleo", "Finn"]);
        let mut at = spots(&[("Ana", (0, 0)), ("Cleo", (0, 0))]);
        // Another account's at the same spot is a place of its own.
        let (found, without) = places(&people, &at, &accounts());
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].who, ["Ana", "Bram", "Gus"]);
        assert_eq!(found[1].who, ["Cleo"]);
        assert_eq!(without, ["Finn"]);
        at.insert("Bram".into(), (900, 0));
        let (found, _) = places(&people, &at, &accounts());
        assert_eq!(found[0].who, ["Ana", "Gus"]);
        assert_eq!(found[1].who, ["Bram"]);
    }

    #[test]
    fn alts_a_pixel_apart_are_a_stack() {
        let people = names(&["Ana", "Cleo", "Bram", "Gus"]);
        let mut at = spots(&[
            ("Bram", (867, 268)),
            ("Ana", (868, 268)),
            ("Gus", (867, 270)),
            ("Cleo", (1095, 268)),
        ]);
        let (found, _) = places(&people, &at, &accounts());
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].who, ["Ana", "Bram", "Gus"]);
        assert_eq!(
            by_layout(&people, 143, &at, &accounts()),
            ["Ana", "Bram", "Gus", "Cleo"]
        );
        // They stay beside the next one when the size changes.
        let now = resized(&at, (227, 143), (200, 143), &monitors());
        assert_eq!(now["Cleo"].0 - now["Bram"].0, 201);
        assert_eq!(now["Ana"].0 - now["Bram"].0, 1);
        // Moved, they're at one spot.
        move_place("Ana", (0, 0), &mut at, &accounts());
        assert_eq!((at["Bram"], at["Gus"]), ((0, 0), (0, 0)));
    }

    #[test]
    fn who_has_no_account_shares_nothing() {
        let at = spots(&[("Finn", (0, 0)), ("Hal", (0, 0))]);
        let (found, _) = places(&names(&["Finn", "Hal"]), &at, &accounts());
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn a_stack_moves_as_one_and_leaves_the_others() {
        let mut at = spots(&[("Ana", (0, 0)), ("Bram", (900, 0)), ("Cleo", (0, 0))]);
        move_place("Ana", (50, 60), &mut at, &accounts());
        assert_eq!(at["Ana"], (50, 60));
        // Gus had no spot, so it's with Ana.
        assert_eq!(at["Gus"], (50, 60));
        assert_eq!(at["Bram"], (900, 0));
        assert_eq!(at["Cleo"], (0, 0));
    }

    #[test]
    fn who_is_pulled_out_leaves_the_others_behind() {
        let mut at = spots(&[("Ana", (0, 0))]);
        pin("Ana", &mut at, &accounts());
        at.insert("Ana".into(), (900, 0));
        assert_eq!(spot_of("Bram", &at, &accounts()), Some((0, 0)));
    }

    #[test]
    fn order_goes_row_by_row() {
        let people = names(&["Finn", "Dov", "Ana", "Hal", "Bram"]);
        let at = spots(&[
            ("Ana", (500, 20)),
            ("Bram", (500, 20)),
            // A little lower than Ana, still its row.
            ("Dov", (0, 60)),
            ("Finn", (0, 400)),
        ]);
        let order = by_layout(&people, 270, &at, &accounts());
        assert_eq!(order, ["Dov", "Ana", "Bram", "Finn", "Hal"]);
    }

    #[test]
    fn a_strip_down_the_side_goes_from_top_to_bottom() {
        let at = spots(&[("Ana", (0, 540)), ("Cleo", (0, 0)), ("Finn", (0, 270))]);
        let order = by_layout(&names(&["Ana", "Cleo", "Finn"]), 270, &at, &accounts());
        assert_eq!(order, ["Cleo", "Finn", "Ana"]);
    }

    #[test]
    fn an_order_of_ones_own_stays() {
        let at = spots(&[("Ana", (0, 0)), ("Cleo", (480, 0))]);
        let follows = |order: &[&str], at| follows_at_first(&names(order), 270, at, &accounts());
        assert!(follows(&["Ana", "Cleo"], &at));
        assert!(!follows(&["Cleo", "Ana"], &at));
        // Bram is at Ana's place: it's the same order.
        assert!(follows(&["Ana", "Cleo", "Bram"], &at));
        // Nobody knows where Finn's will be.
        assert!(!follows(&["Ana", "Cleo", "Finn"], &at));
        assert!(follows(&[], &at));
    }

    #[test]
    fn a_stack_has_one_number() {
        let people = names(&["Cleo", "Ana", "Bram", "Finn"]);
        let at = spots(&[("Ana", (0, 0)), ("Cleo", (480, 0)), ("Finn", (960, 0))]);
        let (found, _) = places(&people, &at, &accounts());
        // Finn isn't in the order.
        let numbers = numbers(&names(&["Ana", "Cleo", "Bram"]), &found);
        assert_eq!(numbers, [Some(2), Some(1), None]);
    }

    #[test]
    fn reorder_moves_a_stack_together() {
        let order = names(&["Ana", "Cleo", "Bram", "Finn"]);
        let stack = names(&["Ana", "Bram"]);
        let moved = reorder(&order, &stack, Some(&names(&["Finn"])));
        assert_eq!(moved, ["Cleo", "Ana", "Bram", "Finn"]);
        assert_eq!(
            reorder(&order, &stack, None),
            ["Cleo", "Finn", "Ana", "Bram"]
        );
    }

    #[test]
    fn free_spots_are_side_by_side() {
        let first = free_spot(screen(), SIZE, &[]);
        assert_eq!(first, (64, 64));
        assert_eq!(free_spot(screen(), SIZE, &[first]), (544, 64));
        // Too small for even one: at least it's on it.
        let small = Rect::new((100, 100), (300, 200));
        assert_eq!(free_spot(small, SIZE, &[]), (100, 100));
    }

    #[test]
    fn snaps_to_the_nearest_edge_only_when_near() {
        let other = Rect::new((480, 0), SIZE);
        let held = Rect::new((950, 7), SIZE);
        let (at, guides) = snap(held, &[other], screen(), 12);
        assert_eq!(at, (960, 0));
        assert_eq!(
            guides,
            Guides {
                x: Some(960),
                y: Some(0)
            }
        );
        let far = Rect::new((1200, 500), SIZE);
        assert_eq!(
            snap(far, &[other], screen(), 12),
            ((1200, 500), Guides::default())
        );
        // Its right edge on the monitor's.
        let (at, guides) = snap(Rect::new((3355, 500), SIZE), &[], screen(), 12);
        assert_eq!((at, guides.x), ((3360, 500), Some(3840)));
    }

    #[test]
    fn snaps_to_the_middle_of_the_monitor() {
        let on = |x, y| {
            let (at, guides) = snap(Rect::new((x, y), SIZE), &[], screen(), 12);
            (at, guides.x, guides.y)
        };
        // Its own middle, both ways.
        let (x, y) = (1920 - 240, 1080 - 135);
        assert_eq!(on(x + 9, y - 9), ((x, y), Some(1920), Some(1080)));
        // Its left edge and its bottom one.
        assert_eq!(on(1915, 805), ((1920, 810), Some(1920), Some(1080)));
        // Its right edge.
        assert_eq!(on(1450, 500), ((1440, 500), Some(1920), None));
        // A group does by its box, not by what's in it.
        let group = Rect::new((1207, 300), (1440, 270));
        let (at, guides) = snap(group, &[], screen(), 12);
        assert_eq!((at, guides.x), ((1200, 300), Some(1920)));
    }

    /// Ana's stack, and Cleo right of it and lower.
    fn group(on: Option<Rect>) -> (Group, Spot) {
        let parts = vec![
            (names(&["Ana", "Bram"]), (100, 50), on),
            (names(&["Cleo"]), (700, 400), on),
        ];
        Group::new(parts, SIZE)
    }

    #[test]
    fn a_group_keeps_its_spacing() {
        let mut at = spots(&[
            ("Ana", (100, 50)),
            ("Bram", (103, 50)),
            ("Gus", (2000, 50)),
            ("Cleo", (700, 400)),
            ("Finn", (0, 0)),
        ]);
        let (group, corner) = group(None);
        assert_eq!((corner, group.size), ((100, 50), (1080, 620)));
        group.put((300, 60), &mut at, &accounts());
        assert_eq!((at["Ana"], at["Bram"]), ((300, 60), (300, 60)));
        assert_eq!(at["Cleo"], (900, 410));
        // Another of the account and somebody else stay.
        assert_eq!((at["Gus"], at["Finn"]), ((2000, 50), (0, 0)));
        // Dov had no spot of their own: with Cleo.
        assert_eq!(at["Dov"], (700, 400));
    }

    #[test]
    fn a_group_stops_as_one_at_the_edge() {
        let (group, _) = group(None);
        assert_eq!(group.keep((-40, 5000), screen()), (0, 2160 - 620));
        assert_eq!(group.keep((3000, 7), screen()), (3840 - 1080, 7));
    }

    #[test]
    fn a_group_over_two_monitors_stays_on_both() {
        let left = Rect::new((0, 0), (1920, 1080));
        let right = Rect::new((1920, 0), (1920, 1080));
        let parts = vec![
            (names(&["Ana"]), (1400, 0), Some(left)),
            (names(&["Cleo"]), (2000, 0), Some(right)),
        ];
        let (group, corner) = Group::new(parts, SIZE);
        let all = left.with(&right);
        assert_eq!(group.keep(corner, all), corner);
        // Ana's right edge stops it one way, Cleo's left one the other.
        assert_eq!(group.keep((3000, 0), all), (1440, 0));
        assert_eq!(group.keep((0, 0), all), (1320, 0));
    }

    #[test]
    fn a_box_goes_from_any_corner() {
        let there = Rect::new((10, 20), (30, 40));
        assert_eq!(Rect::between((40, 20), (10, 60)), there);
        assert_eq!(Rect::between((5, 5), (5, 5)), Rect::new((5, 5), (1, 1)));
    }

    #[test]
    fn a_strip_stays_one_when_the_size_changes() {
        let at = spots(&[("Ana", (720, 0)), ("Cleo", (1200, 0)), ("Finn", (1680, 0))]);
        let now = resized(&at, SIZE, (320, 180), &monitors());
        assert_eq!(now["Ana"], (720, 0));
        assert_eq!(now["Cleo"], (1040, 0));
        assert_eq!(now["Finn"], (1360, 0));
    }

    #[test]
    fn who_is_on_a_monitor_thats_gone_stays_there() {
        let gone = (-1900, 300);
        let at = spots(&[("Ana", (720, 0)), ("Cleo", (1200, 0)), ("Finn", gone)]);
        let now = resized(&at, SIZE, (320, 180), &monitors());
        assert_eq!((now["Ana"], now["Cleo"]), ((720, 0), (1040, 0)));
        assert_eq!(now["Finn"], gone);
    }

    #[test]
    fn a_strip_stays_at_the_far_edges() {
        let at = spots(&[("Ana", (3360, 1890)), ("Cleo", (2880, 1890))]);
        let now = resized(&at, SIZE, (320, 180), &monitors());
        assert_eq!(now["Ana"], (3520, 1980));
        assert_eq!(now["Cleo"], (3200, 1980));
        // And back, to where they were.
        assert_eq!(resized(&now, (320, 180), SIZE, &monitors()), at);
    }
}
