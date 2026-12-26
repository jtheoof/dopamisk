//! Made-up things to show a tab and the colours with, and what the overview
//! does with them.

use super::{Exception, Filter, Look};

pub struct Sample {
    pub distance: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    /// EVE's group of what it is.
    group: i128,
    pub corporation: &'static str,
    pub alliance: &'static str,
    /// All that's true of its pilot. None without one.
    states: &'static [i128],
}

const fn ship(
    distance: &'static str,
    name: &'static str,
    (kind, group): (&'static str, i128),
    (corporation, alliance): (&'static str, &'static str),
    states: &'static [i128],
) -> Sample {
    Sample {
        distance,
        name,
        kind,
        group,
        corporation,
        alliance,
        states,
    }
}

const NOBODY: (&str, &str) = ("", "");

pub const SAMPLES: [Sample; 9] = [
    // In my fleet, corporation and alliance.
    ship(
        "12 km",
        "Mira Testpilot",
        ("Guardian", 832),
        ("[MOCK]", "[SAMPL]"),
        &[11, 12, 14],
    ),
    // At war with me.
    ship(
        "18 km",
        "Oskar Example",
        ("Sabre", 541),
        ("[RIVAL]", "[WARS]"),
        &[13, 48],
    ),
    ship(
        "24 km",
        "Bram Sample",
        ("Hulk", 543),
        ("[MOCK]", "[SAMPL]"),
        &[12, 14],
    ),
    // A suspect.
    ship(
        "31 km",
        "Nils Placeholder",
        ("Rifter", 25),
        ("[ODDS]", ""),
        &[50, 48],
    ),
    // With good, no and bad standing.
    ship(
        "46 km",
        "Edda Mockup",
        ("Drake", 419),
        ("[PALS]", ""),
        &[16],
    ),
    ship(
        "58 km",
        "Tove Nobody",
        ("Caracal", 26),
        ("[GREY]", ""),
        &[48],
    ),
    ship(
        "71 km",
        "Finn Invented",
        ("Loki", 963),
        ("[FOES]", ""),
        &[18],
    ),
    ship("84 km", "Veldspar", ("Veldspar", 462), NOBODY, &[]),
    ship("1.2 AU", "HED-GP", ("Stargate", 10), NOBODY, &[]),
];

impl Sample {
    /// Whether a tab with this filter lists it.
    pub fn is_shown(&self, filter: &Filter) -> bool {
        let has = |e| {
            let is = |s| filter.exceptions.get(s) == Some(&e);
            self.states.iter().any(is)
        };
        has(Exception::Always) || (!has(Exception::Never) && filter.groups.contains(&self.group))
    }

    pub fn has(&self, state: i128) -> bool {
        self.states.contains(&state)
    }

    /// The tag or the background it gets.
    pub fn look<'a>(&self, looks: &'a [Look]) -> Option<&'a Look> {
        let is = |l: &&Look| l.on && self.states.contains(&l.state);
        looks.iter().find(is)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn they_are_of_the_groups_they_say() {
        for sample in &SAMPLES[..7] {
            let ship = types().ship(sample.kind).unwrap();
            assert_eq!(i128::from(ship.group), sample.group, "{}", sample.kind);
        }
    }

    #[test]
    fn a_filter_and_its_exceptions_say_what_is_shown() {
        let shown = |groups: &[i128], exceptions: &[(i128, Exception)]| {
            let filter = Filter {
                name: "Mine".into(),
                was: None,
                groups: groups.iter().copied().collect::<BTreeSet<_>>(),
                exceptions: exceptions.iter().copied().collect::<BTreeMap<_, _>>(),
            };
            let shown = SAMPLES.iter().filter(|s| s.is_shown(&filter));
            shown.map(|s| s.kind).collect::<Vec<_>>()
        };
        assert_eq!(shown(&[10, 25], &[]), ["Rifter", "Stargate"]);
        assert_eq!(shown(&[25, 26], &[(50, Exception::Never)]), ["Caracal"]);
        assert_eq!(shown(&[], &[(12, Exception::Always)]), ["Guardian", "Hulk"]);
        // Always wins.
        let both = [(12, Exception::Never), (11, Exception::Always)];
        assert_eq!(shown(&[832, 543], &both), ["Guardian"]);
    }

    #[test]
    fn the_first_that_is_on_counts() {
        let look = |state, on| Look {
            state,
            on,
            color: [0.0; 3],
            blinks: false,
        };
        let looks = [look(11, false), look(14, true), look(12, true)];
        let its = |i: usize| SAMPLES[i].look(&looks).map(|l| l.state);
        assert_eq!((its(0), its(1)), (Some(14), None));
    }
}
