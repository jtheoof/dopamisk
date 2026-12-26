//! The flags EVE puts before pilots in Local and in the overview: which
//! are switched on, in which order, and their colours.
//!
//! They're the overview's "colortags", of the whole account: group
//! `overview` of `core_user_<account id>.dat`, each a setting:
//!
//! - `flagOrder2`: every state, the first that's true of a pilot wins;
//! - `flagStates2`: those that are switched on;
//! - `stateColors`: (surface, state) -> red, green, blue and alpha from 0
//!   to 1, only where it's not EVE's own colour. The surface is
//!   `background`, for the rows, or entry 29 of EVE's string table, for
//!   the flag.
//!
//! EVE's own colours are in the client's code only, so they're here as well
//! ([`State::colour`]): measured in the client in November 2026.

use super::marshal::{self, Key, Node};

/// Where "flag" is in EVE's string table.
const FLAG: u8 = 29;

/// Red, green and blue, at full strength. The client draws a flag at 75%
/// of it, and at less while it blinks.
pub type Colour = [u8; 3];

// Those EVE has to pick from, but for black and a dark turquoise.
const RED: Colour = [191, 0, 0];
const ORANGE: Colour = [255, 89, 0];
pub const YELLOW: Colour = [255, 179, 0];
const GREEN: Colour = [26, 153, 26];
const BLUE: Colour = [51, 128, 255];
const DARK_BLUE: Colour = [0, 38, 153];
const PURPLE: Colour = [153, 38, 230];
const INDIGO: Colour = [77, 0, 128];
const TURQUOISE: Colour = [0, 161, 145];
const WHITE: Colour = [179, 179, 179];

/// What a pilot can be to the one who looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Fleet,
    Corporation,
    Alliance,
    ExcellentStanding,
    GoodStanding,
    Militia,
    WarAlly,
    AtWar,
    AtWarWithMilitia,
    TerribleStanding,
    BadStanding,
    /// A contact whose standing is set to neutral.
    NeutralStanding,
    /// No contact at all.
    NoStanding,
    Criminal,
    Suspect,
    LimitedEngagement,
    KillRight,
    RetributionTimer,
    SecurityBelowMinus5,
    SecurityBelow0,
    Agent,
    NonCapsuleerCorporation,
}

impl State {
    /// All of them, in the order of an overview nobody has changed.
    pub const ALL: [State; 22] = [
        State::AtWar,
        State::AtWarWithMilitia,
        State::LimitedEngagement,
        State::Fleet,
        State::Corporation,
        State::Alliance,
        State::ExcellentStanding,
        State::GoodStanding,
        State::Militia,
        State::SecurityBelowMinus5,
        State::Criminal,
        State::Suspect,
        State::KillRight,
        State::TerribleStanding,
        State::BadStanding,
        State::WarAlly,
        State::SecurityBelow0,
        State::NeutralStanding,
        State::NoStanding,
        State::Agent,
        State::NonCapsuleerCorporation,
        State::RetributionTimer,
    ];

    /// Its number in EVE's settings.
    pub fn id(self) -> i128 {
        match self {
            State::SecurityBelowMinus5 => 9,
            State::SecurityBelow0 => 10,
            State::Fleet => 11,
            State::Corporation => 12,
            State::AtWar => 13,
            State::Alliance => 14,
            State::ExcellentStanding => 15,
            State::GoodStanding => 16,
            State::NeutralStanding => 17,
            State::BadStanding => 18,
            State::TerribleStanding => 19,
            State::NonCapsuleerCorporation => 20,
            State::Agent => 21,
            State::AtWarWithMilitia => 44,
            State::Militia => 45,
            State::NoStanding => 48,
            State::WarAlly => 49,
            State::Suspect => 50,
            State::Criminal => 51,
            State::LimitedEngagement => 52,
            State::KillRight => 53,
            State::RetributionTimer => 68,
        }
    }

    fn of_id(id: i128) -> Option<State> {
        State::ALL.into_iter().find(|s| s.id() == id)
    }

    /// EVE's own colour for its flag. Neutral standing and the corporation
    /// of non-capsuleers have never been seen without one in the settings:
    /// white, as no standing has in the overview that EVE starts with.
    pub fn colour(self) -> Colour {
        match self {
            State::AtWar
            | State::SecurityBelowMinus5
            | State::TerribleStanding
            | State::Criminal => RED,
            State::AtWarWithMilitia | State::BadStanding | State::KillRight => ORANGE,
            State::Suspect | State::RetributionTimer | State::SecurityBelow0 => YELLOW,
            State::LimitedEngagement => TURQUOISE,
            State::Fleet => PURPLE,
            State::Corporation => GREEN,
            State::Alliance | State::ExcellentStanding | State::WarAlly => DARK_BLUE,
            State::GoodStanding | State::Agent => BLUE,
            State::Militia => INDIGO,
            State::NeutralStanding | State::NoStanding | State::NonCapsuleerCorporation => WHITE,
        }
    }

    /// Whether one counts as a hostile: everybody but friends, and agents.
    pub fn is_hostile(self) -> bool {
        !matches!(
            self,
            State::Fleet
                | State::Corporation
                | State::Alliance
                | State::ExcellentStanding
                | State::GoodStanding
                | State::Militia
                | State::WarAlly
                | State::Agent
                | State::NonCapsuleerCorporation
        )
    }

    /// Whether its flag is switched on in an overview nobody has changed.
    pub fn is_on(self) -> bool {
        self != State::RetributionTimer
    }
}

/// How one state's flag is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colortag {
    pub state: State,
    /// Without it, the next state that's true gives the flag.
    pub on: bool,
    pub colour: Colour,
}

/// An account's flags: every state, once. The first that's on and true of a
/// pilot gives their flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colortags(Vec<Colortag>);

impl Default for Colortags {
    /// An overview nobody has changed.
    fn default() -> Self {
        Colortags::new(&State::ALL, State::is_on, |_| None)
    }
}

impl Colortags {
    fn new(
        order: &[State],
        on: impl Fn(State) -> bool,
        colour: impl Fn(State) -> Option<Colour>,
    ) -> Self {
        let mut tags: Vec<Colortag> = Vec::with_capacity(State::ALL.len());
        // Those the order hasn't got come last.
        for &state in order.iter().chain(&State::ALL) {
            if tags.iter().all(|t| t.state != state) {
                tags.push(Colortag {
                    state,
                    on: on(state),
                    colour: colour(state).unwrap_or(state.colour()),
                });
            }
        }
        Colortags(tags)
    }

    /// Those in `core_user_<account id>.dat`. What isn't there is as EVE has
    /// it without.
    pub fn read(data: &[u8]) -> Result<Colortags, marshal::Error> {
        let root = marshal::load(data)?;
        let setting = |key: &str| Some(root.get("overview")?.get(key)?.value());
        let states = |key: &str| setting(key).and_then(states);
        let order = states("flagOrder2").unwrap_or(State::ALL.to_vec());
        let on = states("flagStates2");
        let colours = setting("stateColors").map(colours).unwrap_or_default();
        Ok(Colortags::new(
            &order,
            |state| on.as_ref().map_or(state.is_on(), |on| on.contains(&state)),
            |state| Some(colours.iter().find(|(s, _)| *s == state)?.1),
        ))
    }

    /// In EVE's order.
    pub fn iter(&self) -> impl Iterator<Item = &Colortag> {
        self.0.iter()
    }

    pub fn of(&self, state: State) -> &Colortag {
        let tag = self.0.iter().find(|t| t.state == state);
        tag.expect("every state is there")
    }
}

/// A list of states. Those newer than this are left out.
fn states(node: &Node) -> Option<Vec<State>> {
    let Node::Seq { items, .. } = node else {
        return None;
    };
    Some(items.iter().filter_map(state).collect())
}

fn state(node: &Node) -> Option<State> {
    match node.key()? {
        Key::Int(id) => State::of_id(*id),
        _ => None,
    }
}

/// The flags' colours out of `stateColors`.
fn colours(node: &Node) -> Vec<(State, Colour)> {
    let Node::Dict(items) = node else {
        return Vec::new();
    };
    let flag = |(key, value): &(Node, Node)| {
        let Node::Seq { items, .. } = key else {
            return None;
        };
        let [surface, of] = &items[..] else {
            return None;
        };
        let is_flag = surface.table() == Some(FLAG) || surface.key_str() == Some("flag");
        Some((state(of).filter(|_| is_flag)?, colour(value)?))
    };
    items.iter().filter_map(flag).collect()
}

fn colour(node: &Node) -> Option<Colour> {
    let Node::Seq { items, .. } = node else {
        return None;
    };
    let channel = |i: usize| {
        let value = items.get(i)?.number()?;
        Some((value.clamp(0.0, 1.0) * 255.0).round() as u8)
    };
    Some([channel(0)?, channel(1)?, channel(2)?])
}

#[cfg(test)]
mod tests {
    use super::marshal::test_util::{dict, f, flag, i, ids, rgba, s, seq, setting};
    use super::*;

    fn file(settings: Vec<(&str, Node)>) -> Vec<u8> {
        let settings = settings.into_iter().map(|(k, v)| (s(k), setting(v)));
        let overview = dict(settings.collect());
        marshal::dump(&dict(vec![
            (s("ui"), dict(vec![])),
            (s("overview"), overview),
        ]))
    }

    #[test]
    fn reads_the_order_the_switches_and_the_colours() {
        let data = file(vec![
            ("flagOrder2", ids(&[48, 11, 13])),
            ("flagStates2", ids(&[13, 48])),
            (
                "stateColors",
                dict(vec![
                    (seq(vec![flag(), i(48)]), rgba([1.0, 0.7, 0.0])),
                    (seq(vec![s("background"), i(13)]), rgba([0.0, 0.0, 0.0])),
                ]),
            ),
        ]);
        let tags = Colortags::read(&data).unwrap();
        let first: Vec<Colortag> = tags.iter().take(3).copied().collect();
        let tag = |state, on, colour| Colortag { state, on, colour };
        assert_eq!(
            first,
            [
                tag(State::NoStanding, true, YELLOW),
                tag(State::Fleet, false, PURPLE),
                // The row's colour isn't the flag's.
                tag(State::AtWar, true, RED),
            ]
        );
        // The rest is there, after them, and off.
        assert_eq!(tags.iter().count(), State::ALL.len());
        assert!(!tags.of(State::Suspect).on);
    }

    #[test]
    fn without_settings_it_is_as_eve_starts() {
        for data in [file(vec![]), marshal::dump(&dict(vec![]))] {
            assert_eq!(Colortags::read(&data).unwrap(), Colortags::default());
        }
        let tags = Colortags::default();
        assert!(tags.of(State::NoStanding).on);
        assert_eq!(tags.of(State::NoStanding).colour, WHITE);
        assert!(!tags.of(State::RetributionTimer).on);
        assert!(Colortags::read(b"not a settings file").is_err());
    }

    /// One setting is there without the others, or isn't what it should be.
    #[test]
    fn what_is_missing_or_odd_is_as_eve_starts() {
        let odd = dict(vec![
            (seq(vec![flag(), i(13)]), seq(vec![f(0.5)])),
            (seq(vec![flag()]), rgba([0.0, 0.0, 0.0])),
            (i(13), rgba([0.0, 0.0, 0.0])),
            // A state there isn't yet, and one as text.
            (seq(vec![flag(), i(200)]), rgba([0.0, 0.0, 0.0])),
            (
                seq(vec![s("flag"), i(50)]),
                seq(vec![i(1), i(0), i(0), i(1)]),
            ),
        ]);
        let data = file(vec![
            ("flagOrder2", i(3)),
            ("flagStates2", ids(&[200, 50])),
            ("stateColors", odd),
        ]);
        let tags = Colortags::read(&data).unwrap();
        let order: Vec<State> = tags.iter().map(|t| t.state).collect();
        assert_eq!(order, State::ALL);
        let on: Vec<State> = tags.iter().filter(|t| t.on).map(|t| t.state).collect();
        assert_eq!(on, [State::Suspect]);
        assert_eq!(tags.of(State::AtWar).colour, RED);
        assert_eq!(tags.of(State::Suspect).colour, [255, 0, 0]);
    }

    #[test]
    fn every_state_is_listed_once_with_its_own_number() {
        for state in State::ALL {
            assert_eq!(State::of_id(state.id()), Some(state));
        }
        assert_eq!(State::of_id(66), None);
    }
}
