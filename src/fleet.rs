//! Which of my characters command in a fleet, for the mark on their previews
//! and in the client list: as EVE says of those logged in with it.
//!
//! EVE has something new once a minute at most, and answers a character who
//! isn't in a fleet with an error. So only those with a client are asked
//! about, once a minute in a fleet and less often outside one, and nobody
//! while there's no preview or list to mark.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config::LiveSettings;
use crate::eve_api::in_parallel;
use crate::eve_login::{Known, Logins, Problem, Use};
use crate::theme::Rgb;

/// How often it's looked at who is to be asked about.
const TICK: Duration = Duration::from_secs(2);
/// How often one in a fleet is asked about: a little over the minute that
/// EVE's last answer counts.
const IN_FLEET: Duration = Duration::from_secs(61);
/// The same of one who isn't in any, or whom EVE doesn't tell about.
const ELSE: Duration = Duration::from_secs(120);
/// How long what EVE last said counts while it doesn't answer.
const COUNTS: Duration = Duration::from_secs(5 * 60);
/// How often the keyring is tried while it doesn't say who's logged in.
const LOOK: Duration = Duration::from_secs(60);

/// What a character commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Squad,
    Wing,
    Fleet,
}

impl Role {
    /// How many chevrons its mark has.
    pub fn chevrons(self) -> usize {
        match self {
            Role::Squad => 1,
            Role::Wing => 2,
            Role::Fleet => 3,
        }
    }

    /// For those who don't see the mark.
    pub fn words(self) -> &'static str {
        match self {
            Role::Squad => "squad commander",
            Role::Wing => "wing commander",
            Role::Fleet => "fleet commander",
        }
    }
}

/// A character's mark, in the commanders' colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub role: Role,
    pub ink: Rgb,
}

/// Who commands, by name.
static ROLES: Mutex<BTreeMap<String, Role>> = Mutex::new(BTreeMap::new());

pub fn roles() -> BTreeMap<String, Role> {
    ROLES.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The mark of the character so called. `ink`: the commanders' colour, None
/// if they aren't marked.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn mark(name: &str, ink: Option<Rgb>) -> Option<Mark> {
    let ink = ink?;
    let roles = ROLES.lock().unwrap_or_else(PoisonError::into_inner);
    let role = *roles.get(name)?;
    Some(Mark { role, ink })
}

/// Where a character is, as far as fleets go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Outside,
    /// In a fleet: a member, if it has no role.
    In(Option<Role>),
}

/// What ESI says. The boss of a fleet (`fleet_boss_id`) isn't who commands it.
#[derive(Deserialize)]
struct Answer {
    role: String,
}

impl Answer {
    fn role(&self) -> Option<Role> {
        match self.role.as_str() {
            "fleet_commander" => Some(Role::Fleet),
            "wing_commander" => Some(Role::Wing),
            "squad_commander" => Some(Role::Squad),
            _ => None,
        }
    }
}

trait Eve: Sync {
    fn place(&self, character: u64) -> Result<Place, Problem>;
}

impl Eve for Logins {
    fn place(&self, character: u64) -> Result<Place, Problem> {
        let path = format!("characters/{character}/fleet");
        let answer: Option<Answer> = self.find(character, Use::Fleet, &path)?;
        Ok(answer.map_or(Place::Outside, |a| Place::In(a.role())))
    }
}

/// What's known of a character.
struct Heard {
    role: Option<Role>,
    /// When EVE last said.
    at: Instant,
    /// It isn't asked again before then.
    next: Instant,
}

#[derive(Default)]
struct Watch(HashMap<u64, Heard>);

impl Watch {
    /// Who commands of `running`, by ID and name, after asking about those
    /// it's time for.
    fn look(
        &mut self,
        eve: &impl Eve,
        running: &[(u64, String)],
        now: Instant,
    ) -> BTreeMap<String, Role> {
        let is_due = |id: &u64| self.0.get(id).is_none_or(|h| now >= h.next);
        let due: Vec<u64> = running.iter().map(|r| r.0).filter(is_due).collect();
        let began = Instant::now();
        let answers = in_parallel(&due, |id| eve.place(*id));
        // From when it answered: what it said counts from there.
        let now = now + began.elapsed();
        for (id, answer) in due.into_iter().zip(answers) {
            let last = self.0.get(&id).filter(|h| now < h.at + COUNTS);
            let (role, at, wait) = match (answer, last) {
                (Ok(Place::In(role)), _) => (role, now, IN_FLEET),
                (Err(Problem::NoAnswer), Some(last)) => (last.role, last.at, ELSE),
                (Ok(Place::Outside) | Err(_), _) => (None, now, ELSE),
            };
            let next = now + wait;
            self.0.insert(id, Heard { role, at, next });
        }
        let role = |id| self.0.get(id).and_then(|h| h.role);
        let commands = running
            .iter()
            .filter_map(|(id, n)| Some((n.clone(), role(id)?)));
        commands.collect()
    }
}

/// Those of `characters` whose login allows it, with their IDs.
fn able(known: &Known, characters: &[String]) -> Vec<(u64, String)> {
    let able = characters.iter().filter_map(|name| {
        let login = known.of(name).filter(|l| l.allows(Use::Fleet))?;
        Some((login.id, name.clone()))
    });
    able.collect()
}

/// Keep [`mark`] in step with EVE, as long as Dopamisk runs.
pub fn spawn(live: Arc<Mutex<LiveSettings>>) {
    std::thread::spawn(move || {
        let logins = Logins::shared();
        let mut watch = Watch::default();
        let mut looked: Option<Instant> = None;
        loop {
            let wanted = match live.lock() {
                Ok(l) if l.show_previews && l.commander_color.is_some() => l.running.clone(),
                _ => Vec::new(),
            };
            let mut found = BTreeMap::new();
            if !wanted.is_empty() {
                let mut known = logins.known();
                let is_read = matches!(known, Known::Read(_));
                if !is_read && looked.is_none_or(|at| at.elapsed() >= LOOK) {
                    looked = Some(Instant::now());
                    known = logins.look();
                }
                found = watch.look(logins, &able(&known, &wanted), Instant::now());
            }
            *ROLES.lock().unwrap_or_else(PoisonError::into_inner) = found;
            std::thread::sleep(TICK);
        }
    });
}

/// Who can be marked, as far as the logins go: for the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// All who are logged in, or it isn't known yet.
    All,
    /// All but these, of so many.
    Without(Vec<String>, usize),
    /// Nobody, as no login allows it.
    OldLogins,
    /// Nobody, as nobody is logged in.
    NoLogin,
    /// Nobody, as the logins can't be read.
    Trouble(Problem),
}

impl Reach {
    pub fn of(known: &Known) -> Reach {
        let logins = match known {
            Known::Unread => return Reach::All,
            Known::Trouble(problem) => return Reach::Trouble(problem.clone()),
            Known::Read(logins) => logins,
        };
        let without = logins.iter().filter(|l| !l.allows(Use::Fleet));
        let without: Vec<String> = without.map(|l| l.name.clone()).collect();
        match (logins.len(), without.len()) {
            (0, _) => Reach::NoLogin,
            (_, 0) => Reach::All,
            (all, some) if all == some => Reach::OldLogins,
            (all, _) => Reach::Without(without, all),
        }
    }

    /// Whether anybody can be marked.
    pub fn anybody(&self) -> bool {
        matches!(self, Reach::All | Reach::Without(..))
    }

    /// What's missing, in a line.
    pub fn says(&self) -> Option<String> {
        match self {
            Reach::All => None,
            Reach::Without(who, all) => {
                let need = if who.len() == 1 { "needs" } else { "need" };
                Some(format!(
                    "{} of {all} characters {need} a new login.",
                    who.len()
                ))
            }
            Reach::OldLogins => Some("Needs a new login with EVE.".into()),
            Reach::NoLogin => Some("Needs a login with EVE.".into()),
            Reach::Trouble(problem) => Some(problem.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_login::Login;

    #[derive(Default)]
    struct Made {
        says: Mutex<HashMap<u64, Result<Place, Problem>>>,
        asked: Mutex<Vec<u64>>,
    }

    impl Made {
        fn say(&self, id: u64, what: Result<Place, Problem>) {
            self.says.lock().unwrap().insert(id, what);
        }
        fn asked(&self) -> Vec<u64> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort_unstable();
            asked
        }
    }

    impl Eve for Made {
        fn place(&self, character: u64) -> Result<Place, Problem> {
            self.asked.lock().unwrap().push(character);
            self.says.lock().unwrap()[&character].clone()
        }
    }

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn reads_the_role_and_not_the_boss() {
        let role = |role: &str| {
            let text = format!(
                r#"{{"fleet_id": 1, "fleet_boss_id": 7, "role": "{role}", "squad_id": -1, "wing_id": -1}}"#
            );
            serde_json::from_str::<Answer>(&text).unwrap().role()
        };
        assert_eq!(role("fleet_commander"), Some(Role::Fleet));
        assert_eq!(role("wing_commander"), Some(Role::Wing));
        assert_eq!(role("squad_commander"), Some(Role::Squad));
        assert_eq!(role("squad_member"), None);
        assert_eq!(role("something_new"), None);
    }

    #[test]
    fn asks_once_a_minute_and_less_outside_a_fleet() {
        let (eve, mut watch, start) = (Made::default(), Watch::default(), Instant::now());
        let who = [(1, "Ana Prime".to_string()), (2, "Ben Sample".to_string())];
        eve.say(1, Ok(Place::In(Some(Role::Squad))));
        eve.say(2, Ok(Place::Outside));
        let ana = BTreeMap::from([("Ana Prime".to_string(), Role::Squad)]);
        assert_eq!(watch.look(&eve, &who, start), ana);
        assert_eq!(eve.asked(), [1, 2]);
        assert_eq!(watch.look(&eve, &who, after(start, 59)), ana);
        assert_eq!(eve.asked(), [0; 0]);
        watch.look(&eve, &who, after(start, 63));
        assert_eq!(eve.asked(), [1]);
        // Without a client there's nothing to mark, nor to ask.
        assert!(watch.look(&eve, &[], after(start, 300)).is_empty());
        assert_eq!(eve.asked(), [0; 0]);
        eve.say(1, Ok(Place::In(None)));
        assert!(watch.look(&eve, &who, after(start, 301)).is_empty());
        assert_eq!(eve.asked(), [1, 2]);
    }

    #[test]
    fn a_mark_outlives_a_short_silence_only() {
        let (eve, mut watch, start) = (Made::default(), Watch::default(), Instant::now());
        let who = [(1, "Ana Prime".to_string())];
        eve.say(1, Ok(Place::In(Some(Role::Fleet))));
        watch.look(&eve, &who, start);
        eve.say(1, Err(Problem::NoAnswer));
        assert_eq!(watch.look(&eve, &who, after(start, 70)).len(), 1);
        assert_eq!(watch.look(&eve, &who, after(start, 200)).len(), 1);
        assert!(watch.look(&eve, &who, after(start, 400)).is_empty());
        eve.say(1, Ok(Place::In(Some(Role::Fleet))));
        watch.look(&eve, &who, after(start, 600));
        // One it isn't told about any more is gone at once.
        eve.say(1, Err(Problem::Forbidden));
        assert!(watch.look(&eve, &who, after(start, 700)).is_empty());
    }

    #[test]
    fn says_who_needs_to_log_in_again() {
        let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
        let old = Login::made_up(2, "Ben Sample", &[Use::Docked]);
        let known = Known::Read(vec![ana.clone(), old]);
        let reach = Reach::of(&known);
        assert_eq!(reach, Reach::Without(vec!["Ben Sample".into()], 2));
        assert_eq!(
            reach.says().unwrap(),
            "1 of 2 characters needs a new login."
        );
        assert!(reach.anybody());
        let characters = ["Ana Prime", "Ben Sample", "Cid Solace"].map(String::from);
        assert_eq!(able(&known, &characters), [(1, "Ana Prime".to_string())]);
        assert_eq!(Reach::of(&Known::Read(vec![ana])), Reach::All);
        assert_eq!(Reach::of(&Known::Unread).says(), None);
        // Nobody can be marked: the setting is disabled.
        let old = Login::made_up(2, "Ben Sample", &[Use::Docked]);
        let mut gone = Login::made_up(3, "Cid Solace", &Use::ALL);
        gone.taken_back = true;
        let nobody = [
            (Known::Read(vec![old, gone]), Reach::OldLogins),
            (Known::Read(Vec::new()), Reach::NoLogin),
            (
                Known::Trouble(Problem::Locked),
                Reach::Trouble(Problem::Locked),
            ),
        ];
        for (known, reach) in nobody {
            assert_eq!(Reach::of(&known), reach);
            assert!(!reach.anybody() && reach.says().is_some());
        }
    }

    #[test]
    fn no_mark_without_a_colour() {
        ROLES
            .lock()
            .unwrap()
            .insert("Dee Marker".into(), Role::Wing);
        assert_eq!(mark("Dee Marker", None), None);
        let ink = (1, 2, 3);
        let role = Role::Wing;
        assert_eq!(mark("Dee Marker", Some(ink)), Some(Mark { role, ink }));
        assert_eq!(mark("Eve Nobody", Some(ink)), None);
    }
}
