//! Reds and neutrals among the hostiles an intel watcher tells of: by EVE's
//! flags once they're known, by what the website said until then, and
//! hostile when neither says.

use crate::intel::state::Found;
use crate::standings::{Flag, Standings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a pilot who isn't a friend is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// A bad or terrible standing.
    Red,
    Neutral,
}

impl Side {
    /// As a website says it: not what isn't one of these.
    pub fn said(word: &str) -> Option<Side> {
        let word = word.to_ascii_lowercase();
        let red = ["red", "bad", "terrible", "enemy"];
        match word.as_str() {
            w if red.contains(&w) => Some(Side::Red),
            "neut" | "neutral" | "none" => Some(Side::Neutral),
            _ => None,
        }
    }
}

/// By pilot ID.
pub type Sides = BTreeMap<u64, Side>;

/// What the pilots of `found` are: by EVE's flags when they're known, else
/// as the website `said`.
pub fn judged(found: &[Found], said: &Sides, who: &Standings) -> Sides {
    let side = |id: u64| match who.of(id).map(|s| s.flag) {
        Some(Flag::Bad | Flag::Terrible) => Some(Side::Red),
        Some(Flag::Neutral) => Some(Side::Neutral),
        // A friend doesn't count: nothing to say.
        Some(_) => None,
        None => said.get(&id).copied(),
    };
    (found.iter())
        .filter_map(|f| match f {
            Found::Pilot { id, .. } => Some((*id, side(*id)?)),
            _ => None,
        })
        .collect()
}

/// How many of each side are there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub red: u32,
    pub neutral: u32,
    /// Neither EVE nor the website said what they are.
    pub hostile: u32,
}

impl Count {
    /// Of the pilots of `found`, named or not.
    pub fn of(found: &[Found], sides: &Sides) -> Count {
        let mut count = Count::default();
        for found in found {
            let (side, n) = match found {
                Found::Pilot { id, .. } => (sides.get(id), 1),
                Found::Others(n) => (None, *n),
                _ => continue,
            };
            let of = match side {
                Some(Side::Red) => &mut count.red,
                Some(Side::Neutral) => &mut count.neutral,
                None => &mut count.hostile,
            };
            *of = of.saturating_add(n);
        }
        count
    }

    /// Whether some are known to be red or neutral.
    pub fn is_told(&self) -> bool {
        self.red > 0 || self.neutral > 0
    }

    /// For a title: "Red" or "Neutral" alone, else as [`Count::said`].
    pub fn title(&self) -> Option<String> {
        match (self.red, self.neutral, self.hostile) {
            (1, 0, 0) => Some("Red".into()),
            (0, 1, 0) => Some("Neutral".into()),
            _ => self.said(),
        }
    }

    /// "1 red, 2 neutrals, 1 other", "3 hostiles": nothing when nobody's
    /// there. All are hostiles: those neither EVE nor the website said
    /// anything of are the others, next to reds and neutrals.
    pub fn said(&self) -> Option<String> {
        let of = |n: u32, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let parts: Vec<String> = [
            of(self.red, "red", "reds"),
            of(self.neutral, "neutral", "neutrals"),
            match self.is_told() {
                true => of(self.hostile, "other", "others"),
                false => of(self.hostile, "hostile", "hostiles"),
            },
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standings::tests::{ana_and, FOE, FRIEND, STRANGER};

    fn pilot(id: u64) -> Found {
        let name = format!("Pilot {id}");
        Found::Pilot {
            id,
            name,
            ship: None,
        }
    }

    #[test]
    fn eve_says_first_then_the_website() {
        let who = ana_and();
        let unknown = 9_000_001;
        let found = [pilot(FOE), pilot(STRANGER), pilot(unknown), pilot(FRIEND)];
        let said = Sides::from([
            (FOE, Side::Neutral),
            (unknown, Side::Red),
            (FRIEND, Side::Red),
        ]);
        let sides = judged(&found, &said, &who);
        assert_eq!(sides.get(&FOE), Some(&Side::Red));
        assert_eq!(sides.get(&unknown), Some(&Side::Red));
        assert_eq!(sides.get(&FRIEND), None);
        // Without a word from either, hostile.
        assert_eq!(judged(&[pilot(unknown)], &Sides::new(), &who), Sides::new());
        assert_eq!(Side::said("NEUT"), Some(Side::Neutral));
        assert_eq!(Side::said("blue"), None);
    }

    #[test]
    fn says_how_many_of_each() {
        let sides = Sides::from([(1, Side::Red), (2, Side::Neutral), (3, Side::Neutral)]);
        let found = [pilot(1), pilot(2), pilot(3), Found::Others(4)];
        let count = Count::of(&found, &sides);
        assert_eq!(count.said().as_deref(), Some("1 red, 2 neutrals, 4 others"));
        let count = Count::of(&[pilot(1)], &sides);
        assert_eq!(
            (count.said().as_deref(), count.is_told()),
            (Some("1 red"), true)
        );
        assert_eq!(count.title().as_deref(), Some("Red"));
        let both = Count::of(&[pilot(1), pilot(2)], &sides);
        assert_eq!(both.title().as_deref(), Some("1 red, 1 neutral"));
        let count = Count::of(&[pilot(4), Found::Others(2)], &sides);
        assert_eq!(
            (count.said().as_deref(), count.is_told()),
            (Some("3 hostiles"), false)
        );
        assert_eq!(Count::default().said(), None);
    }
}
