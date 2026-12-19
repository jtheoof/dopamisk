//! Which flags are hostile by their colour, in each client: EVE colours
//! Local after the overview of the account that runs it.
//!
//! [`Rule`] is for one overview, [`Overviews`] knows which is whose.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::detect::{coloured, hostile_hue};
use crate::eve_settings::accounts::Accounts;
use crate::eve_settings::layout::Layout;
use crate::eve_settings::overview::{Colortags, Colour, State};

/// What's behind a flag, about: the window, with space showing through.
const BEHIND: [f32; 3] = [20.0, 22.0, 23.0];
/// How strongly the client draws a flag that doesn't blink.
const STRENGTH: f32 = 0.75;
/// Two colours this close, in degrees as seen from [`BEHIND`], can't be told
/// apart: one is the other, but dimmer, as one that blinks is. Those EVE has
/// to pick from are 14 and more apart, but for its two turquoises.
const SAME: f32 = 7.0;

/// How to tell a hostile flag.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Rule {
    /// By its hue. It's right for EVE's own colours, and for all that have
    /// hostiles in warm ones or turquoise and friends in the others.
    #[default]
    Usual,
    /// By the colours of an overview that has them otherwise.
    Own {
        hostile: Vec<Colour>,
        others: Vec<Colour>,
    },
}

impl Rule {
    pub fn of(tags: &Colortags, hostile: impl Fn(State) -> bool) -> Rule {
        let seen = || {
            let on = tags.iter().filter(|t| t.on);
            on.filter_map(|t| Some((hostile(t.state), t.colour, hue(t.colour)?)))
        };
        if seen().all(|(hostile, _, hue)| hostile == hostile_hue(hue)) {
            return Rule::Usual;
        }
        Rule::own(seen().map(|(hostile, colour, _)| (hostile, colour)))
    }

    fn own(flags: impl Iterator<Item = (bool, Colour)>) -> Rule {
        let (hostile, others): (Vec<_>, Vec<_>) = flags.partition(|(hostile, _)| *hostile);
        let colours = |flags: Vec<(bool, Colour)>| flags.into_iter().map(|(_, c)| c).collect();
        Rule::Own {
            hostile: colours(hostile),
            others: colours(others),
        }
    }

    /// Whether a flag is hostile that has this hue and, about, this colour.
    /// If it may as well be another's, it is: better one too many.
    pub fn is_hostile(&self, hue: f32, colour: impl FnOnce() -> Colour) -> bool {
        match self {
            Rule::Usual => hostile_hue(hue),
            Rule::Own { hostile, others } => {
                let colour = colour();
                let nearest = |to: &[Colour]| {
                    let far = to.iter().map(|c| apart(colour, *c));
                    far.fold(f32::INFINITY, f32::min)
                };
                let hostile = nearest(hostile);
                hostile.is_finite() && hostile <= nearest(others) + SAME
            }
        }
    }
}

/// The hue of a flag of this colour, as the client draws it. None: it can't
/// be found in a picture, as it's grey or too dark.
fn hue(colour: Colour) -> Option<f32> {
    let [r, g, b] = drawn(colour, STRENGTH);
    coloured(r, g, b)
}

fn drawn(colour: Colour, strength: f32) -> Colour {
    let channel = |i: usize| f32::from(colour[i]) * strength + BEHIND[i] * (1.0 - strength);
    [0, 1, 2].map(|i| channel(i).round() as u8)
}

/// How far two colours are apart, however strongly they're drawn: the angle
/// between them as seen from what's behind, in degrees.
fn apart(a: Colour, b: Colour) -> f32 {
    let from = |c: Colour| [0, 1, 2].map(|i| f32::from(c[i]) - BEHIND[i]);
    let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let (a, b) = (from(a), from(b));
    let long = (dot(a, a) * dot(b, b)).sqrt().max(1.0);
    (dot(a, b) / long).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The overviews of all accounts, and whose each is. Reads EVE's settings:
/// not for the UI thread.
pub struct Overviews {
    layout: Layout,
    accounts_path: PathBuf,
    accounts: (Option<SystemTime>, Accounts),
    /// By the accounts' files.
    rules: HashMap<PathBuf, (Option<SystemTime>, Option<Rule>)>,
}

impl Overviews {
    pub fn new(layout: Layout) -> Overviews {
        Overviews::at(layout, Accounts::path())
    }

    fn at(layout: Layout, accounts_path: PathBuf) -> Overviews {
        let mut overviews = Overviews {
            layout,
            accounts_path,
            accounts: Default::default(),
            rules: HashMap::new(),
        };
        overviews.refresh();
        overviews
    }

    /// Read again what has changed.
    pub fn refresh(&mut self) {
        let stamp = modified(&self.accounts_path);
        if stamp != self.accounts.0 {
            let accounts = Accounts::load_from(&self.accounts_path).unwrap_or_default();
            self.accounts = (stamp, accounts);
        }
        let mut before = std::mem::take(&mut self.rules);
        for (_, file) in self.layout.files("core_user_") {
            let stamp = modified(&file);
            let known = before.remove(&file).filter(|(at, _)| *at == stamp);
            let known = known.unwrap_or_else(|| (stamp, read(&file)));
            self.rules.insert(file, known);
        }
    }

    /// The rule for a character's client. If it isn't known which account
    /// it's on, it's the one all have, or the usual one.
    pub fn rule(&self, character: &str) -> Rule {
        let own = self.accounts.1.of(character).and_then(|a| {
            let dir = self.layout.profile_dir(a.profile_name());
            let file = dir.join(format!("core_user_{}.dat", a.id));
            self.rules.get(&self.layout.existing(&file)?)?.1.clone()
        });
        own.unwrap_or_else(|| {
            let mut all = self.rules.values().filter_map(|(_, rule)| rule.as_ref());
            match all.next() {
                Some(first) if all.all(|r| r == first) => first.clone(),
                _ => Rule::Usual,
            }
        })
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn read(file: &Path) -> Option<Rule> {
    let tags = Colortags::read(&std::fs::read(file).ok()?).ok()?;
    Some(Rule::of(&tags, State::is_hostile))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::eve_settings::marshal::test_util::{overview_file, rgba};
    use crate::eve_settings::overview::YELLOW;

    const RED: Colour = [191, 0, 0];
    const GREEN: Colour = [26, 153, 26];
    const BLUE: Colour = [51, 128, 255];
    const DARK_BLUE: Colour = [0, 38, 153];
    const PURPLE: Colour = [153, 38, 230];
    const INDIGO: Colour = [77, 0, 128];
    const ORANGE: Colour = [255, 89, 0];
    const TURQUOISE: Colour = [0, 161, 145];
    const DARK_TURQUOISE: Colour = [0, 87, 84];

    /// The same overview as [`Rule::Usual`], but told by its colours.
    pub fn usual_by_its_colours() -> Rule {
        let tags = Colortags::default();
        let flags = tags.iter().filter(|t| hue(t.colour).is_some());
        let flags = flags.map(|t| (t.state.is_hostile(), t.colour));
        Rule::own(flags.chain([(true, YELLOW)]))
    }

    fn own(hostile: &[Colour], others: &[Colour]) -> Rule {
        let hostile = hostile.iter().map(|c| (true, *c));
        Rule::own(hostile.chain(others.iter().map(|c| (false, *c))))
    }

    fn tells(rule: &Rule, colour: Colour, strength: f32) -> bool {
        let seen = drawn(colour, strength);
        let hue = coloured(seen[0], seen[1], seen[2]);
        rule.is_hostile(hue.expect("seen"), || seen)
    }

    /// Steady, and in the dim half of a blink.
    const STRENGTHS: [f32; 4] = [0.75, 0.65, 0.55, 0.48];

    #[test]
    fn the_usual_colours_keep_the_usual_rule() {
        let yellow = |c: Colour| rgba(c.map(|c| f64::from(c) / 255.0));
        let on: Vec<i32> = (9..=21).chain(44..=68).collect();
        for data in [
            overview_file(None, vec![]),
            overview_file(Some(&on), vec![(48, yellow(YELLOW)), (17, yellow(YELLOW))]),
            // Black and off.
            overview_file(Some(&[9, 11, 12, 13]), vec![(48, yellow([0; 3]))]),
        ] {
            let tags = Colortags::read(&data).unwrap();
            assert_eq!(Rule::of(&tags, State::is_hostile), Rule::Usual);
        }
        // Told by its colours, it comes to the same.
        let by_colour = usual_by_its_colours();
        for tag in Colortags::default().iter() {
            if hue(tag.colour).is_none() {
                continue;
            }
            for strength in STRENGTHS {
                let [a, b] = [&Rule::Usual, &by_colour].map(|r| tells(r, tag.colour, strength));
                assert_eq!(a, b, "{:?} at {strength}", tag.state);
                assert_eq!(a, tag.state.is_hostile(), "{:?}", tag.state);
            }
        }
    }

    #[test]
    fn tells_colours_that_are_the_other_way_round() {
        let rule = own(&[GREEN, BLUE, PURPLE], &[RED, YELLOW, DARK_BLUE, INDIGO]);
        for strength in STRENGTHS {
            for colour in [GREEN, BLUE, PURPLE] {
                assert!(tells(&rule, colour, strength), "{colour:?} at {strength}");
            }
            for colour in [RED, YELLOW, DARK_BLUE, INDIGO] {
                assert!(!tells(&rule, colour, strength), "{colour:?} at {strength}");
            }
        }
        let rule = own(&[RED, YELLOW], &[ORANGE]);
        for strength in STRENGTHS {
            let told = [RED, ORANGE, YELLOW].map(|c| tells(&rule, c, strength));
            assert_eq!(told, [true, false, true], "at {strength}");
        }
    }

    #[test]
    fn what_is_on_both_sides_is_hostile() {
        let rule = own(&[GREEN, TURQUOISE], &[GREEN, DARK_TURQUOISE, BLUE]);
        assert!(tells(&rule, GREEN, 0.75));
        // A turquoise that blinks looks like the dark one.
        assert!(tells(&rule, TURQUOISE, 0.48));
        assert!(!tells(&rule, BLUE, 0.75));
        // Without any hostile flag, none is.
        assert!(!tells(&own(&[], &[GREEN]), GREEN, 0.75));
        assert!(!tells(&own(&[], &[]), RED, 0.75));
    }

    #[test]
    fn each_client_has_its_own_account_s_rule() {
        let dir = crate::test_dir::TestDir::new();
        let eve = dir.join("settings_Default");
        std::fs::create_dir_all(&eve).unwrap();
        let accounts = dir.join("eve_accounts.toml");
        let write = |id: u64, terrible: Colour| {
            let colour = rgba(terrible.map(|c| f64::from(c) / 255.0));
            let data = overview_file(None, vec![(19, colour)]);
            let file = eve.join(format!("core_user_{id}.dat"));
            std::fs::write(&file, data).unwrap();
            // However fast this is, the file has another time.
            let time = SystemTime::now() + std::time::Duration::from_secs(id + terrible[0] as u64);
            let file = std::fs::File::options().write(true).open(file).unwrap();
            file.set_modified(time).unwrap();
        };
        let layout = Layout {
            root: dir.to_path_buf(),
            logs: dir.join("logs"),
        };
        write(1, GREEN);
        write(2, RED);
        let mut all = Overviews::at(layout, accounts.clone());
        let is_own = |all: &Overviews, name| all.rule(name) != Rule::Usual;
        // Not known, and they differ.
        assert!(!is_own(&all, "Ana Prime"));

        let mut known = Accounts::default();
        for (id, name) in [(1, "Ana Prime"), (2, "Bors Prime")] {
            known.add(id);
            known.assign(id, name);
        }
        known.save_to(&accounts).unwrap();
        all.refresh();
        assert!(is_own(&all, "Ana Prime"));
        assert!(!is_own(&all, "Bors Prime"));
        assert!(!is_own(&all, "Cara Prime"));

        // Changed in the game: now all have the same.
        write(2, GREEN);
        all.refresh();
        assert!(is_own(&all, "Bors Prime"));
        assert!(is_own(&all, "Cara Prime"));
    }
}
