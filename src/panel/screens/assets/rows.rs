//! Which rows the list has, in which order: the places, and what's in those
//! that are open. And what they say in numbers.

use std::collections::{HashMap, HashSet};

use crate::assets::load::{Choices, Sort};
use crate::assets::tree::{Found, Place, Tree};
use crate::scanner::thousands;

/// Something that opens, the same from one list to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Place(u64),
    Thing(u64),
    /// The band over the hidden places.
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// An index in [`Found::places`].
    Place(usize),
    /// An index in [`Tree::things`], and how deep it is in others.
    Thing { thing: usize, depth: usize },
    /// How many places are hidden.
    Hidden(usize),
}

/// What the user opened and closed.
#[derive(Debug, Default)]
pub struct Opened {
    open: HashSet<Key>,
    /// Closed although the search opened it.
    closed: HashSet<Key>,
}

impl Opened {
    /// `by_itself`: whether it's open without the user saying so.
    pub fn is(&self, key: Key, by_itself: bool) -> bool {
        if by_itself {
            !self.closed.contains(&key)
        } else {
            self.open.contains(&key)
        }
    }

    pub fn set(&mut self, key: Key, open: bool) {
        if open {
            self.closed.remove(&key);
            self.open.insert(key);
        } else {
            self.open.remove(&key);
            self.closed.insert(key);
        }
    }

    /// Another search opens what it finds.
    pub fn forget_closed(&mut self) {
        self.closed.clear();
    }

    pub fn close_all(&mut self, all: impl Iterator<Item = Key>) {
        self.open.clear();
        self.closed.extend(all);
    }
}

pub struct Rows<'a> {
    pub tree: &'a Tree,
    pub found: &'a Found,
    pub choices: &'a Choices,
    pub opened: &'a Opened,
    /// From where the user counts, by system.
    pub jumps: &'a HashMap<usize, u32>,
}

impl Rows<'_> {
    pub fn all(&self) -> Vec<Row> {
        let place = |i: &usize| &self.tree.places[self.found.places[*i].0];
        let (hidden, mut shown): (Vec<usize>, Vec<usize>) = (0..self.found.places.len())
            .partition(|i| self.choices.hidden.contains(&place(i).id()));
        shown.sort_by_cached_key(|i| {
            let pinned = self.choices.pinned.contains(&place(i).id());
            (!pinned, self.order(*i))
        });
        let mut rows = Vec::new();
        for i in shown {
            self.add_place(i, &mut rows);
        }
        if !hidden.is_empty() {
            rows.push(Row::Hidden(hidden.len()));
            // Never opened by a search: they're hidden. Their number says
            // that there's more.
            if self.opened.is(Key::Hidden, false) {
                let mut hidden = hidden;
                hidden.sort_by_cached_key(|i| self.order(*i));
                for i in hidden {
                    self.add_place(i, &mut rows);
                }
            }
        }
        rows
    }

    /// What a place is sorted by: those that aren't anywhere are last.
    fn order(&self, i: usize) -> (bool, u64, String) {
        let (index, sum) = &self.found.places[i];
        let place = &self.tree.places[*index];
        let by = match self.choices.sort {
            Sort::Distance => distance(place, self.jumps).map_or(u64::MAX, u64::from),
            Sort::Name => 0,
            // The most first.
            Sort::Items => u64::MAX - sum.items as u64,
            Sort::Value => u64::MAX - sum.value as u64,
        };
        (place.system.is_none(), by, place.name.to_lowercase())
    }

    pub fn place_is_open(&self, place: &Place) -> bool {
        self.opened.is(Key::Place(place.id()), self.found.searched)
    }

    /// None if there's nothing in it to show.
    pub fn thing_is_open(&self, thing: usize) -> Option<bool> {
        let t = &self.tree.things[thing];
        let inside = t.inside.iter().any(|i| self.found.shown[*i]);
        inside.then(|| self.opened.is(Key::Thing(t.id), self.found.opened[thing]))
    }

    fn add_place(&self, i: usize, rows: &mut Vec<Row>) {
        rows.push(Row::Place(i));
        let place = &self.tree.places[self.found.places[i].0];
        if self.place_is_open(place) {
            self.add_things(&place.inside, 0, rows);
        }
    }

    fn add_things(&self, things: &[usize], depth: usize, rows: &mut Vec<Row>) {
        for &thing in things.iter().filter(|i| self.found.shown[**i]) {
            rows.push(Row::Thing { thing, depth });
            if self.thing_is_open(thing) == Some(true) {
                self.add_things(&self.tree.things[thing].inside, depth + 1, rows);
            }
        }
    }

    pub fn key(&self, row: Row) -> Key {
        match row {
            Row::Place(i) => Key::Place(self.tree.places[self.found.places[i].0].id()),
            Row::Thing { thing, .. } => Key::Thing(self.tree.things[thing].id),
            Row::Hidden(_) => Key::Hidden,
        }
    }
}

pub fn distance(place: &Place, jumps: &HashMap<usize, u32>) -> Option<u32> {
    place.system.and_then(|s| jumps.get(&s).copied())
}

/// "1 Item", "3 Items".
pub fn count(n: usize, one: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{} {one}{s}", thousands(n as u64))
}

/// "3,832.80 m³".
pub fn volume(m3: f64) -> String {
    let cents = (m3 * 100.).round() as u64;
    format!("{}.{:02} m³", thousands(cents / 100), cents % 100)
}

/// "1,746,128 ISK". It's an estimate: no cents.
pub fn isk(value: f64) -> String {
    match value {
        v if v > 0. && v < 1. => "< 1 ISK".into(),
        v => format!("{} ISK", thousands(v.round() as u64)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::load::Spot;
    use crate::assets::tree::Sum;
    use std::collections::BTreeSet;

    /// Places in the systems 0, 1, 2..., each with some things, and one in no
    /// system.
    fn tree() -> (Tree, Found) {
        let names = ["Delta", "Alpha", "Charlie", "Bravo"];
        let places = names.iter().enumerate().map(|(i, name)| {
            let spot = Spot::Station(i as u64 + 1);
            Place::made_up(spot, name, Some(i).filter(|i| *i < 3), vec![])
        });
        let tree = Tree {
            places: places.collect(),
            ..Tree::default()
        };
        let sum = |(i, items): (usize, &usize)| {
            let value = 100. * (i + 1) as f64;
            let sum = Sum {
                items: *items,
                volume: 0.,
                value,
            };
            (i, sum)
        };
        let found = Found {
            places: [5, 1, 9, 2].iter().enumerate().map(sum).collect(),
            ..Found::default()
        };
        (tree, found)
    }

    fn order(choices: &Choices, jumps: &HashMap<usize, u32>, opened: &Opened) -> Vec<String> {
        let (tree, found) = tree();
        let rows = Rows {
            tree: &tree,
            found: &found,
            choices,
            opened,
            jumps,
        };
        let name = |row: &Row| match row {
            Row::Place(i) => tree.places[found.places[*i].0].name.clone(),
            Row::Hidden(n) => format!("hidden {n}"),
            Row::Thing { .. } => "a thing".into(),
        };
        rows.all().iter().map(name).collect()
    }

    #[test]
    fn places_in_the_order_asked_for() {
        // Nobody knows the way to the second.
        let jumps = HashMap::from([(0, 7), (2, 3)]);
        let by = |sort| {
            let choices = Choices {
                sort,
                ..Choices::default()
            };
            order(&choices, &jumps, &Opened::default())
        };
        assert_eq!(by(Sort::Distance), ["Charlie", "Delta", "Alpha", "Bravo"]);
        assert_eq!(by(Sort::Name), ["Alpha", "Charlie", "Delta", "Bravo"]);
        assert_eq!(by(Sort::Items), ["Charlie", "Delta", "Alpha", "Bravo"]);
        assert_eq!(by(Sort::Value), ["Charlie", "Alpha", "Delta", "Bravo"]);
    }

    #[test]
    fn pinned_ones_first_and_hidden_ones_under_their_band() {
        let mut choices = Choices {
            sort: Sort::Name,
            pinned: BTreeSet::from([4]),
            hidden: BTreeSet::from([2, 3]),
            ..Choices::default()
        };
        let jumps = HashMap::new();
        let mut opened = Opened::default();
        let shown = order(&choices, &jumps, &opened);
        assert_eq!(shown, ["Bravo", "Delta", "hidden 2"]);
        opened.set(Key::Hidden, true);
        let shown = order(&choices, &jumps, &opened);
        assert_eq!(shown, ["Bravo", "Delta", "hidden 2", "Alpha", "Charlie"]);
        choices.hidden.clear();
        assert_eq!(order(&choices, &jumps, &opened).len(), 4);
    }

    #[test]
    fn what_a_search_opens_can_be_closed() {
        let mut opened = Opened::default();
        let key = Key::Thing(1);
        assert!(opened.is(key, true) && !opened.is(key, false));
        opened.set(key, false);
        assert!(!opened.is(key, true));
        opened.forget_closed();
        assert!(opened.is(key, true));
        opened.set(key, true);
        assert!(opened.is(key, false));
        opened.close_all([key].into_iter());
        assert!(!opened.is(key, true) && !opened.is(key, false));
    }

    #[test]
    fn numbers_as_in_the_game() {
        assert_eq!(count(1, "Item"), "1 Item");
        assert_eq!(count(1234, "Place"), "1,234 Places");
        assert_eq!(volume(3832.8), "3,832.80 m³");
        assert_eq!(volume(0.005), "0.01 m³");
        assert_eq!(isk(1_746_127.86), "1,746,128 ISK");
        assert_eq!((isk(0.4).as_str(), isk(0.).as_str()), ("< 1 ISK", "0 ISK"));
    }
}
