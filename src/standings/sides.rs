//! Who of those found somewhere is with my characters, and whose the ships
//! are. Whoever isn't known counts as hostile, and so does a ship nobody
//! said whose it is.

use super::{Flag, Standing, Standings};
use crate::intel::state::Found;
use std::collections::BTreeMap;

/// How many there are, by side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Crowd {
    pub hostiles: u32,
    pub friends: u32,
    /// There's more to look out for: a camp, bubbles, a friend's loss.
    pub alarm: bool,
}

/// Whose the ships of one type are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Whose {
    /// How many are friends'.
    pub friends: u32,
    /// Friends are there, and nobody said whose some of these are.
    pub unsaid: bool,
    /// What those are who fly them: of the friends, if they all are, or of
    /// the others, if they're all known.
    pub standing: Option<Standing>,
}

impl Standings {
    pub fn crowd<'a>(&self, there: impl Iterator<Item = &'a Found> + Clone) -> Crowd {
        let (mut pilots, mut ships, mut friends) = (0, 0, 0);
        let mut alarm = false;
        // Two may have told of the same type.
        let mut types: BTreeMap<u32, u32> = BTreeMap::new();
        for found in there.clone() {
            match found {
                Found::Pilot { id, .. } if self.is_friend(*id) => friends += 1,
                Found::Pilot { .. } => pilots += 1,
                Found::Others(n) => pilots += n,
                Found::Ship { ship, count } => {
                    *types.entry(*ship).or_default() += (*count).max(1);
                }
                Found::Kill { victim, .. } => {
                    alarm |= victim.as_ref().is_some_and(|(id, _)| self.is_friend(*id));
                }
                Found::Gate { .. } | Found::NoVisual => {}
                _ => alarm = true,
            }
        }
        for (ship, count) in types {
            ships += count - self.whose(there.clone(), ship, count).friends;
        }
        Crowd {
            // The same ones, told twice.
            hostiles: pilots.max(ships),
            friends,
            alarm,
        }
    }

    /// Whose the `count` ships of this type are.
    pub fn whose<'a>(
        &self,
        there: impl Iterator<Item = &'a Found>,
        ship: u32,
        count: u32,
    ) -> Whose {
        let (mut friends, mut others) = (Vec::new(), Vec::new());
        let (mut unknown, mut any_friend) = (0, false);
        for found in there {
            let Found::Pilot { id, .. } = found else {
                continue;
            };
            any_friend |= self.is_friend(*id);
            if found.flown() != Some(ship) {
                continue;
            }
            match self.of(*id) {
                Some(s) if s.flag.is_friend() => friends.push(s),
                Some(s) => others.push(s),
                None => unknown += 1,
            }
        }
        let said = others.len() as u32 + unknown;
        let theirs = (friends.len() as u32).min(count);
        let unsaid = (count - theirs).saturating_sub(said);
        let one = |all: Vec<Standing>| all.into_iter().min_by_key(|s| s.flag.rank());
        Whose {
            friends: theirs,
            unsaid: any_friend && unsaid > 0,
            standing: match theirs > 0 && theirs == count {
                true => one(friends),
                false => one(others).filter(|_| unknown == 0 && unsaid == 0),
            },
        }
    }

    /// Only friends are there, and nothing else to look out for.
    pub fn only_friends<'a>(&self, there: impl Iterator<Item = &'a Found> + Clone) -> bool {
        self.crowd(there).is_friends()
    }

    /// Those `found` without the friends and their ships, but for what `asked`
    /// is for.
    pub fn without_friends(&self, found: &[Found], asked: impl Fn(&Found) -> bool) -> Vec<Found> {
        let each = found.iter().filter_map(|f| match f {
            Found::Pilot { id, .. } if self.is_friend(*id) && !asked(f) => None,
            Found::Ship { ship, count } => {
                let count = (*count).max(1);
                let count = count - self.whose(found.iter(), *ship, count).friends;
                let ship = *ship;
                (count > 0).then_some(Found::Ship { ship, count })
            }
            _ => Some(f.clone()),
        });
        each.collect()
    }
}

impl Crowd {
    /// Only friends, and nothing else to look out for.
    pub fn is_friends(&self) -> bool {
        self.friends > 0 && self.hostiles == 0 && !self.alarm
    }

    /// "Only friends", "3 hostiles"; nothing when nobody's there, or only
    /// friends with something to look out for: that's to be said then.
    pub fn said(&self) -> Option<String> {
        match (self.hostiles, self.friends) {
            (0, _) => self.is_friends().then(|| "Only friends".into()),
            (1, _) => Some("1 hostile".into()),
            (n, _) => Some(format!("{n} hostiles")),
        }
    }

    /// "2 friendly".
    pub fn friendly(&self) -> Option<String> {
        (self.friends > 0).then(|| format!("{} friendly", self.friends))
    }
}

/// What a standing is, in words: "Good standing, from your alliance's
/// contacts".
pub fn words(standing: Standing) -> String {
    use super::Book;
    let what = match standing.flag {
        Flag::Mine => "One of your characters",
        Flag::Corporation => "In your corporation",
        Flag::Alliance => "In your alliance",
        Flag::Excellent => "Excellent standing",
        Flag::Good => "Good standing",
        Flag::Neutral => "No standing",
        Flag::Bad => "Bad standing",
        Flag::Terrible => "Terrible standing",
    };
    match standing.from {
        None => what.to_string(),
        Some(Book::Character) => format!("{what}, from your contacts"),
        Some(Book::Corporation) => format!("{what}, from your corporation's contacts"),
        Some(Book::Alliance) => format!("{what}, from your alliance's contacts"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standings::tests::{ana_and, FOE, FRIEND, STRANGER};

    const SABRE: u32 = 22456;
    const LOKI: u32 = 29990;

    fn pilot(id: u64, ship: Option<u32>) -> Found {
        let name = format!("Pilot {id}");
        Found::Pilot { id, name, ship }
    }

    fn ships(ship: u32, count: u32) -> Found {
        Found::Ship { ship, count }
    }

    fn counted(found: &[Found]) -> (u32, u32) {
        let crowd = ana_and().crowd(found.iter());
        (crowd.hostiles, crowd.friends)
    }

    #[test]
    fn counts_each_side() {
        let (friend, foe, stranger) =
            (pilot(FRIEND, None), pilot(FOE, None), pilot(STRANGER, None));
        assert_eq!(counted(&[friend.clone(), foe, stranger]), (2, 1));
        // Those nobody named are nobody's friends.
        assert_eq!(counted(&[friend.clone(), Found::Others(5)]), (5, 1));
        // Nor is a ship, unless it's said to be.
        assert_eq!(counted(&[friend, ships(SABRE, 2)]), (2, 1));
        let flies = pilot(FRIEND, Some(SABRE));
        assert_eq!(counted(&[flies.clone(), ships(SABRE, 2)]), (1, 1));
        assert_eq!(counted(&[flies, ships(SABRE, 1)]), (0, 1));
        assert_eq!(counted(&[]), (0, 0));
    }

    #[test]
    fn knows_whose_a_ship_is() {
        let who = ana_and();
        let found = [
            pilot(FRIEND, Some(SABRE)),
            pilot(FOE, Some(SABRE)),
            pilot(STRANGER, Some(LOKI)),
        ];
        let whose = |ship, count| who.whose(found.iter(), ship, count);
        let sabres = whose(SABRE, 3);
        assert_eq!((sabres.friends, sabres.unsaid), (1, true));
        assert_eq!(sabres.standing, None, "of one, nobody said");
        assert_eq!(whose(SABRE, 2).standing, who.of(FOE));
        let only = who.whose(found[..1].iter(), SABRE, 1);
        assert_eq!((only.friends, only.standing), (1, who.of(FRIEND)));
        let loki = whose(LOKI, 1);
        assert_eq!((loki.unsaid, loki.standing), (false, None), "theirs");
    }

    #[test]
    fn only_friends_is_said_when_nothing_else_is_there() {
        let who = ana_and();
        let friend = || vec![pilot(FRIEND, Some(SABRE)), ships(SABRE, 1)];
        let only = |found: &[Found]| who.only_friends(found.iter());
        assert!(only(&friend()) && !only(&[]));
        for more in [
            Found::Others(1),
            Found::Bubbles,
            Found::GateCamp,
            pilot(STRANGER, None),
            ships(LOKI, 1),
            Found::Kill {
                id: 1,
                lost: LOKI,
                victim: Some((FRIEND, "Tess".into())),
            },
        ] {
            let found = [friend(), vec![more]].concat();
            assert!(!only(&found));
            assert_ne!(
                who.crowd(found.iter()).said().as_deref(),
                Some("Only friends")
            );
        }
    }

    #[test]
    fn leaves_friends_out() {
        let who = ana_and();
        let found = [
            pilot(FRIEND, Some(SABRE)),
            pilot(FOE, None),
            ships(SABRE, 3),
            Found::Bubbles,
        ];
        let left = who.without_friends(&found, |_| false);
        assert_eq!(left, [pilot(FOE, None), ships(SABRE, 2), Found::Bubbles]);
        let left = who.without_friends(&found, |f| *f == found[0]);
        assert_eq!(left[0], found[0], "asked for by name");
    }
}
