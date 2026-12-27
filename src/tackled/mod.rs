//! One of my characters is scrambled or disrupted: who is, by whom, and what
//! to do. It's from the game log, which names who holds them as the player's
//! overview does. What ship they fly themselves isn't in it: see [`ships`].
//!
//! It's an alert that's there from the start, and what a rule can't do: its
//! card stays for as long as they're held, and says what became of it.
//!
//! - `held`: what's known of it later, over a d-scan and with the intel.
//! - `message`: what's copied, for the user to paste.
//! - `settings`: `[alerts.tackled]`.
//! - `ships`: what my characters fly.
//!
//! A rat's is a quieter one, and closes by itself. In the log a player comes
//! with the ship and brackets of the overview, a rat as its bare name. So a
//! rat is only what's called exactly as one of EVE's NPCs, with nothing
//! around it, by an overview that has shown more of others: a pilot may have
//! such a name. Anything else is a player: better one warning too many.

pub mod held;
pub mod message;
pub mod settings;
pub mod ships;

use held::Held;
pub use settings::Tackled;

use std::collections::HashMap;

use crate::eve_data::types;
use crate::notifications::tidy;

/// Seconds without another attempt until the next one is a new tackle, and
/// warned of again. They come with each cycle of the module, every few
/// seconds.
const APART: i64 = 60;
/// Seconds that one stays after that, in case it isn't over: the log doesn't
/// say.
const QUIET_FOR: i64 = 120;
/// Seconds until one who got away, or whom a rat holds, isn't shown any more.
const SHORT: i64 = 10;
/// How long after somebody was caught what they fly may still come, in
/// seconds: later they may be in a pod.
const LEARNED: i64 = 90;
/// Seconds until it's known elsewhere, too, to which system somebody jumped.
const ARRIVES: i64 = 10;
/// How long after the last attempt a tackle matters to anybody, in seconds.
pub const LATELY: i64 = 3600;
/// How far the time of a line in the log may be off, either way: the game's
/// and the computer's clock aren't the same.
const CLOCKS: i64 = 600;
/// The longest ticker of a corporation or alliance.
const TICKER: usize = 5;
/// The longest a name is shown and copied: pilots' have at most 37
/// characters, and not all that isn't one is known.
const NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ship {
    pub id: u32,
    pub name: String,
}

impl Ship {
    pub fn named(name: &str) -> Option<Ship> {
        let ship = types().ship(name)?;
        Some(Ship {
            id: ship.id,
            name: ship.name.clone(),
        })
    }
}

/// Who holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    /// The pilot, or what the log says if that can't be told.
    pub name: String,
    pub ship: Option<Ship>,
    /// Of their corporation and alliance, if the overview has them.
    pub tickers: Vec<String>,
    pub is_rat: bool,
}

impl Holder {
    /// From "Sabre [CORP] [ALLI] [Rook Dane]": what's in it, and in which
    /// order, is up to the player's overview. A rat is a name alone, but that
    /// tells it from a pilot only if the overview `shows_more` of those.
    pub fn read(text: &str, shows_more: bool) -> Holder {
        // Strangers chose their names: nothing in them turns the rest around.
        let parts = text.split(['[', ']']).map(|part| tidy(part, NAME));
        let parts: Vec<String> = parts.filter(|p| !p.is_empty()).collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let ship = parts.iter().position(|p| Ship::named(p).is_some());
        let is_ticker = |p: &str| p.chars().count() <= TICKER && p == p.to_uppercase();
        let others = parts.iter().enumerate().filter(|(i, _)| Some(*i) != ship);
        let names: Vec<&str> = others.map(|(_, p)| *p).collect();
        // The longest ticker looks like a short name in capitals.
        let name = names.iter().rposition(|p| !is_ticker(p));
        let name = name.or(names.len().checked_sub(1));
        let tickers = names.iter().enumerate();
        let tickers = tickers.filter(|(i, p)| Some(*i) != name && is_ticker(p));
        Holder {
            tickers: tickers.map(|(_, p)| p.to_string()).collect(),
            name: name.map_or_else(|| tidy(text, NAME), |i| names[i].to_string()),
            is_rat: shows_more && ship.is_none() && types().is_npc(text.trim()),
            ship: ship.and_then(|i| Ship::named(parts[i])),
        }
    }

    /// Whether an overview that calls somebody `text` shows more of them than
    /// their name.
    pub fn shows_more(text: &str) -> bool {
        let is_npc = types().is_npc(text.trim());
        !is_npc && (text.contains('[') || Ship::named(text.trim()).is_some())
    }

    /// "[WOLF] [HOWL]".
    pub fn bracketed(&self) -> Option<String> {
        let all: Vec<String> = self.tickers.iter().map(|t| format!("[{t}]")).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }
}

/// One of my characters, held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tackle {
    pub pilot: String,
    /// My ship as they were caught, if that's known.
    pub ship: Option<Ship>,
    /// Where that was.
    pub system: Option<String>,
    pub since: i64,
    pub last: i64,
    /// In the order they came.
    pub by: Vec<Holder>,
    /// To which system since the last attempt, and when.
    pub jumped: Option<(String, i64)>,
    closed: bool,
}

/// What there's to show of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Held,
    /// No attempt for a while: maybe it's over.
    Quiet,
    /// They jumped.
    Away,
    /// Only a rat holds them.
    Rat,
}

impl Tackle {
    /// Only rats hold them.
    pub fn is_by_rats(&self) -> bool {
        self.by.iter().all(|h| h.is_rat)
    }

    /// As far as one can tell: the log doesn't say when it ends.
    pub fn is_held(&self, now: i64) -> bool {
        self.jumped.is_none() && now - self.last <= APART
    }

    /// What its card is, for as long as there's one.
    pub fn stage(&self, now: i64) -> Option<Stage> {
        let is_new = |at: i64| now - at < SHORT;
        let lasts = |at: i64| at - self.last <= APART + QUIET_FOR;
        let stage = match &self.jumped {
            _ if self.closed => return None,
            _ if self.is_by_rats() => (Stage::Rat, is_new(self.since) && self.jumped.is_none()),
            Some((_, at)) => (Stage::Away, is_new(*at) && lasts(*at)),
            None if self.is_held(now) => (Stage::Held, true),
            None => (Stage::Quiet, lasts(now)),
        };
        stage.1.then_some(stage.0)
    }

    /// The one to name: a player matters more than a rat, and says most with
    /// a ship.
    pub fn holder(&self) -> &Holder {
        let mut by = self.by.iter();
        let holder = by.clone().find(|h| h.ship.is_some());
        let holder = holder.or_else(|| by.find(|h| !h.is_rat));
        holder.unwrap_or(&self.by[0])
    }

    /// Made up, but for the name: the first of the user's own. `with_ship`:
    /// EVE says what they fly.
    pub fn sample(mine: &[String], with_ship: bool, now: i64) -> Tackle {
        Tackle {
            pilot: mine.first().map_or("Mia Hart", |n| n).into(),
            ship: Ship::named("Porpoise").filter(|_| with_ship),
            system: Some("HED-GP".into()),
            since: now,
            last: now,
            by: vec![Holder::read("Sabre [WOLF] [HOWL] [Rook Dane]", true)],
            jumped: None,
            closed: false,
        }
    }
}

/// What a card says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub held: Held,
    pub stage: Stage,
    /// The first of those held: with the ships and what to do.
    pub is_full: bool,
    /// There's a line under the names: for the ships, or where they got away
    /// to.
    pub has_line: bool,
    pub steps: Vec<String>,
    /// For how long, or how long ago.
    pub when: String,
    /// Their client has the focus: there's nothing to switch to.
    pub is_in_front: bool,
}

/// What a line of the log is news of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum New {
    /// A player holds them.
    Player,
    Rat,
}

/// Whether a line of the log of that `time` tells of now. A clock that's a
/// little off must not make a tackle silent, but a log may be read late.
pub fn is_news(time: i64, now: i64) -> bool {
    (now - time).abs() <= CLOCKS
}

/// All of them, in the order they were caught.
#[derive(Debug, Default)]
pub struct Tackles {
    all: Vec<Tackle>,
    /// Where each of my characters jumped to last, and when.
    jumps: HashMap<String, (String, i64)>,
}

impl Tackles {
    /// `pilot`, who's in `system`, is held by `who`. A rat's tackle is new
    /// again once a player joins, and one whose card was closed once another
    /// player does. After a jump it's always a new one.
    pub fn held(
        &mut self,
        pilot: &str,
        who: impl Into<Holder>,
        mut system: Option<String>,
        now: i64,
    ) -> Option<New> {
        let holder = who.into();
        self.forget(now);
        if let Some((to, at)) = self.jumps.get(pilot) {
            // Where they are may come later than the log.
            if system.is_none() || now - at <= ARRIVES {
                system = Some(to.clone());
            }
        }
        if let Some(tackle) = self.all.iter_mut().find(|t| t.pilot == pilot) {
            if tackle.jumped.is_none() && now - tackle.last <= APART {
                if tackle.system.is_none() {
                    tackle.system = system;
                }
                tackle.last = now;
                let joined = tackle.is_by_rats() && !holder.is_rat;
                let is_other = tackle.by.iter().all(|h| h.name != holder.name);
                let again = tackle.closed && is_other && !holder.is_rat;
                if !tackle.by.contains(&holder) {
                    tackle.by.push(holder);
                }
                if joined {
                    // Also if the rat's was closed.
                    (tackle.since, tackle.closed) = (now, false);
                }
                tackle.closed &= !again;
                return (joined || again).then_some(New::Player);
            }
        }
        self.all.retain(|t| t.pilot != pilot);
        let new = match holder.is_rat {
            true => New::Rat,
            false => New::Player,
        };
        self.all.push(Tackle {
            pilot: pilot.into(),
            ship: None,
            system,
            since: now,
            last: now,
            by: vec![holder],
            jumped: None,
            closed: false,
        });
        Some(new)
    }

    /// `pilot` jumped to `system`: whoever held them doesn't any more. Whether
    /// that's news: a player did, and their card is there.
    pub fn jumped(&mut self, pilot: &str, system: &str, now: i64) -> bool {
        self.forget(now);
        self.jumps.insert(pilot.into(), (system.to_string(), now));
        let mut is_news = false;
        for tackle in self.all.iter_mut().filter(|t| t.pilot == pilot) {
            is_news |= matches!(tackle.stage(now), Some(Stage::Held | Stage::Quiet));
            tackle.jumped.get_or_insert((system.to_string(), now));
        }
        is_news
    }

    fn forget(&mut self, now: i64) {
        self.all.retain(|t| now - t.last < LATELY);
    }

    /// What those who are held fly, as far as `ship` knows by now. Later they
    /// may be in another one, or in a pod.
    pub fn fly(&mut self, ship: impl Fn(&Tackle) -> Option<Ship>, now: i64) {
        let is_new = |t: &&mut Tackle| now - t.since <= LEARNED && t.is_held(now);
        for tackle in self.all.iter_mut().filter(is_new) {
            tackle.ship = ship(tackle).or(tackle.ship.take());
        }
    }

    /// Those a player holds, whether or not their card was closed.
    pub fn held_now(&self, now: i64) -> impl Iterator<Item = &Tackle> {
        self.by_players().filter(move |t| t.is_held(now))
    }

    /// Those a player held, the last one of each.
    pub fn by_players(&self) -> impl Iterator<Item = &Tackle> {
        self.all.iter().filter(|t| !t.is_by_rats())
    }

    /// The last one of `pilot`, if it's still known.
    pub fn of(&self, pilot: &str) -> Option<&Tackle> {
        self.all.iter().find(|t| t.pilot == pilot)
    }

    /// Those to show: who's held first, and else in the order they were
    /// caught, for the buttons not to become another's under the pointer.
    pub fn shown(&self, now: i64) -> Vec<(Stage, &Tackle)> {
        let shown = self.all.iter().filter_map(|t| Some((t.stage(now)?, t)));
        let mut shown: Vec<_> = shown.collect();
        shown.sort_by_key(|(stage, _)| *stage != Stage::Held);
        shown
    }

    /// Whether `pilot` is held by `who`: their card tells of the fight then.
    pub fn is_held_by(&self, pilot: &str, who: impl Into<Holder>, now: i64) -> bool {
        let who = who.into();
        let mut held = self.held_now(now).filter(|t| t.pilot == pilot);
        held.any(|t| t.by.iter().any(|h| h.name == who.name))
    }

    pub fn close(&mut self, pilot: &str) {
        for tackle in self.all.iter_mut().filter(|t| t.pilot == pilot) {
            tackle.closed = true;
        }
    }

    pub fn clear(&mut self) {
        *self = Tackles::default();
    }
}

/// As an overview says it that shows more of players than their name.
#[cfg(test)]
impl From<&str> for Holder {
    fn from(text: &str) -> Holder {
        Holder::read(text, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SABRE: &str = "Sabre [CORP] [Rook Dane]";
    const RAT: &str = "Dire Guristas Infiltrator";

    fn shown(tackles: &Tackles, now: i64) -> Vec<(Stage, &str)> {
        let shown = tackles.shown(now).into_iter();
        shown.map(|(stage, t)| (stage, t.pilot.as_str())).collect()
    }

    #[test]
    fn getting_away_from_a_player_is_news() {
        let away = |who: &str, close: bool, at: i64| {
            let mut tackles = Tackles::default();
            tackles.held("Mia", who, None, 100);
            if close {
                tackles.close("Mia");
            }
            let first = tackles.jumped("Mia", "HED-GP", at);
            assert!(!tackles.jumped("Mia", "SV5-8N", at + 1), "once");
            first
        };
        assert!(away(SABRE, false, 110) && away(SABRE, false, 200));
        assert!(!away(RAT, false, 105));
        // Whoever closed the card knows, and so long after it's no news.
        assert!(!away(SABRE, true, 110) && !away(SABRE, false, 900));
    }

    #[test]
    fn who_holds_them_by_any_overview() {
        for (text, name, ship, tickers) in [
            (
                "Sabre [CORP] [ALLI] [Rook Dane]",
                "Rook Dane",
                Some("Sabre"),
                Some("[CORP] [ALLI]"),
            ),
            (
                "Rook Dane [CORP] [Sabre]",
                "Rook Dane",
                Some("Sabre"),
                Some("[CORP]"),
            ),
            ("Rook Dane [CORP]", "Rook Dane", None, Some("[CORP]")),
            ("Sabre [CORP] [ROOK]", "ROOK", Some("Sabre"), Some("[CORP]")),
            ("Sabre", "Sabre", Some("Sabre"), None),
            (RAT, RAT, None, None),
        ] {
            let holder = Holder::from(text);
            assert_eq!(holder.name, name, "{text}");
            assert_eq!(holder.bracketed().as_deref(), tickers, "{text}");
            assert_eq!(holder.ship.map(|s| s.name).as_deref(), ship, "{text}");
        }
    }

    #[test]
    fn a_rat_is_only_what_is_surely_one() {
        for (text, is_rat) in [
            (RAT, true),
            ("Rook Dane", false),
            // A pilot who took a rat's name.
            ("Dire Guristas Infiltrator [CORP]", false),
            ("Sabre [CORP] [Dire Guristas Infiltrator]", false),
            ("Dire Guristas Infiltrators", false),
            // What the overview shows of a player may be the ship alone.
            ("Sabre", false),
            ("", false),
        ] {
            assert_eq!(Holder::from(text).is_rat, is_rat, "{text}");
            // Nor by an overview that may show no more of a pilot either.
            assert!(!Holder::read(text, false).is_rat, "{text}");
        }
        for (text, more) in [
            (RAT, false),
            ("Rook Dane", false),
            ("Rook Dane [CORP]", true),
            ("Sabre", true),
            // An NPC with brackets of its own.
            ("[AIR] Bowhead", false),
        ] {
            assert_eq!(Holder::shows_more(text), more, "{text}");
        }
    }

    #[test]
    fn a_name_can_not_turn_the_rest_around() {
        let holder = Holder::from("Sabre [\u{202e}CORP\u{200b}] [Rook\u{2066} Dane\u{7}]");
        assert_eq!(holder.name, "Rook Dane");
        assert_eq!(holder.tickers, ["CORP"]);
        // It isn't the rat it looks like.
        let twin = format!("{RAT}\u{200b}");
        assert!(!Holder::from(twin.as_str()).is_rat);
        let long = Holder::from("Rook ".repeat(80).as_str());
        assert!(long.name.chars().count() <= NAME, "{}", long.name);
    }

    #[test]
    fn caught_again_behind_the_gate_is_another() {
        let hed = || Some("HED-GP".to_string());
        // Where they are is still the old system a moment after a jump, and
        // known later.
        for (now, there) in [
            (105, "HED-GP"),
            (112, "HED-GP"),
            (125, "SV5-8N"),
            (400, "SV5-8N"),
        ] {
            let mut tackles = Tackles::default();
            tackles.held("Mia Hart", SABRE, hed(), 100);
            tackles.close("Mia Hart");
            tackles.jumped("Mia Hart", "SV5-8N", 103);
            // The same one followed.
            let new = tackles.held("Mia Hart", SABRE, Some(there.into()), now);
            assert_eq!(new, Some(New::Player), "{now}");
            assert_eq!(shown(&tackles, now), [(Stage::Held, "Mia Hart")]);
            let tackle = tackles.of("Mia Hart").unwrap();
            assert_eq!(tackle.since, now);
            assert_eq!(tackle.system.as_deref(), Some("SV5-8N"));
        }
        let mut tackles = Tackles::default();
        tackles.held("Mia Hart", RAT, None, 100);
        tackles.jumped("Mia Hart", "SV5-8N", 103);
        assert_eq!(tackles.held("Mia Hart", RAT, None, 105), Some(New::Rat));
    }

    #[test]
    fn caught_where_they_are_and_not_where_they_jumped_to_once() {
        let caught = |jumps: &[(&str, i64)], system: Option<&str>, now: i64| {
            let mut tackles = Tackles::default();
            tackles.held("Mia Hart", SABRE, Some("HED-GP".into()), 100);
            for (to, at) in jumps {
                tackles.jumped("Mia Hart", to, *at);
            }
            tackles.held("Mia Hart", SABRE, system.map(String::from), now);
            tackles.of("Mia Hart").unwrap().system.clone().unwrap()
        };
        let (there, back) = (("SV5-8N", 103), ("HED-GP", 300));
        // Back where they were caught first: by a gate, or in a way no log has.
        assert_eq!(caught(&[there, back], Some("HED-GP"), 420), "HED-GP");
        assert_eq!(caught(&[there, back], Some("SV5-8N"), 305), "HED-GP");
        assert_eq!(caught(&[there], Some("HED-GP"), 420), "HED-GP");
        // Nobody knows better.
        assert_eq!(caught(&[there, back], None, 420), "HED-GP");
        assert_eq!(caught(&[there], None, 420), "SV5-8N");
        // Long after, nothing is left of it.
        let mut tackles = Tackles::default();
        tackles.held("Mia Hart", SABRE, None, 100);
        tackles.jumped("Mia Hart", "SV5-8N", 100 + LATELY);
        assert_eq!(tackles.of("Mia Hart"), None);
    }

    #[test]
    fn no_clock_makes_a_tackle_silent() {
        for (time, news) in [(1_000, true), (400, true), (1_600, true), (399, false)] {
            assert_eq!(is_news(time, 1_000), news, "{time}");
        }
    }

    #[test]
    fn told_once_until_let_go() {
        let mut tackles = Tackles::default();
        let mut held = |now| tackles.held("Mia Hart", SABRE, None, now);
        assert_eq!(held(100), Some(New::Player));
        assert_eq!(held(105), None);
        assert_eq!(held(166), Some(New::Player), "another");
        assert_eq!(tackles.of("Mia Hart").unwrap().since, 166);
        tackles.close("Mia Hart");
        assert_eq!(tackles.held("Mia Hart", SABRE, None, 170), None);
        assert_eq!(shown(&tackles, 171), [], "still the same tackle");
        assert_eq!(tackles.held_now(171).count(), 1);
        // Nor does a rat bring it back, but another player does, once.
        assert_eq!(tackles.held("Mia Hart", RAT, None, 172), None);
        let other = "Stiletto [CORP] [Vic Roe]";
        let new = tackles.held("Mia Hart", other, None, 173);
        assert_eq!(new, Some(New::Player));
        assert_eq!(shown(&tackles, 173), [(Stage::Held, "Mia Hart")]);
        tackles.close("Mia Hart");
        assert_eq!(tackles.held("Mia Hart", other, None, 174), None);
        assert_eq!(tackles.held("Mia Hart", SABRE, None, 175), None);
        assert_eq!(shown(&tackles, 176), []);
        // A minute without any.
        let new = tackles.held("Mia Hart", SABRE, None, 236);
        assert_eq!(new, Some(New::Player));
    }

    #[test]
    fn it_turns_quiet_and_goes() {
        let mut tackles = Tackles::default();
        tackles.held("Mia Hart", SABRE, None, 100);
        let stage = |tackles: &Tackles, now| tackles.of("Mia Hart").unwrap().stage(now);
        assert_eq!(stage(&tackles, 160), Some(Stage::Held));
        assert_eq!(stage(&tackles, 161), Some(Stage::Quiet));
        assert_eq!(stage(&tackles, 280), Some(Stage::Quiet));
        assert_eq!(stage(&tackles, 281), None);
        tackles.jumped("Mia Hart", "SV5-8N", 170);
        assert_eq!(stage(&tackles, 179), Some(Stage::Away));
        assert_eq!(stage(&tackles, 180), None);
        // Long after, a jump isn't getting away.
        tackles.held("Mia Hart", SABRE, None, 300);
        tackles.jumped("Mia Hart", "SV5-8N", 900);
        assert_eq!(stage(&tackles, 901), None);
    }

    #[test]
    fn who_is_held_comes_first() {
        let mut tackles = Tackles::default();
        tackles.held("Mia Hart", SABRE, None, 100);
        tackles.held("Ben Holt", SABRE, None, 150);
        let [mia, ben] = ["Mia Hart", "Ben Holt"];
        let both = [(Stage::Held, mia), (Stage::Held, ben)];
        assert_eq!(shown(&tackles, 151), both, "the first stays first");
        let quiet = [(Stage::Held, ben), (Stage::Quiet, mia)];
        assert_eq!(shown(&tackles, 170), quiet);
        tackles.close(ben);
        assert_eq!(shown(&tackles, 170), [(Stage::Quiet, mia)]);
    }

    #[test]
    fn a_rats_goes_and_a_player_makes_it_full() {
        let mut tackles = Tackles::default();
        assert_eq!(tackles.held("Mia Hart", RAT, None, 100), Some(New::Rat));
        assert_eq!(shown(&tackles, 109), [(Stage::Rat, "Mia Hart")]);
        assert_eq!(shown(&tackles, 110), []);
        assert_eq!(tackles.held("Mia Hart", RAT, None, 115), None);
        assert_eq!(shown(&tackles, 115), [], "the same rat still");
        assert_eq!(tackles.by_players().count(), 0);
        let joined = tackles.held("Mia Hart", SABRE, None, 120);
        assert_eq!(joined, Some(New::Player));
        let tackle = tackles.of("Mia Hart").unwrap();
        assert_eq!(tackle.holder().name, "Rook Dane", "before the rat");
        assert_eq!((tackle.since, tackle.by.len()), (120, 2));
        assert_eq!(shown(&tackles, 170), [(Stage::Held, "Mia Hart")]);
    }

    #[test]
    fn a_ship_and_a_system_are_those_they_were_caught_in() {
        let mut tackles = Tackles::default();
        let system = |s: &str| Some(s.to_string());
        tackles.held("Mia Hart", SABRE, None, 100);
        tackles.held("Mia Hart", SABRE, system("HED-GP"), 105);
        tackles.fly(|_| Ship::named("Porpoise"), 106);
        tackles.fly(|_| None, 107);
        tackles.held("Mia Hart", SABRE, None, 160);
        tackles.fly(|_| Ship::named("Hulk"), 200);
        let tackle = tackles.of("Mia Hart").unwrap();
        assert_eq!(tackle.system, system("HED-GP"));
        assert_eq!(tackle.ship, Ship::named("Porpoise"));
    }

    #[test]
    fn a_fight_with_who_holds_them_is_no_news() {
        let mut tackles = Tackles::default();
        tackles.held("Mia Hart", SABRE, None, 100);
        assert!(tackles.is_held_by("Mia Hart", SABRE, 110));
        assert!(!tackles.is_held_by("Mia Hart", "Loki [CORP] [Ida Moss]", 110));
        assert!(!tackles.is_held_by("Ben Holt", SABRE, 110));
        assert!(!tackles.is_held_by("Mia Hart", SABRE, 170));
    }
}
