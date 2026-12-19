//! What's known of each system, from what's reported, after Rift: a new
//! report of a system replaces the last one, a pilot seen elsewhere has
//! moved, one killed is gone, and an answer is read with its question.

use super::kills::Kill;
use super::read::{Keyword, Kind, Question, Token};
use std::collections::BTreeMap;

/// How long after a question another message may answer it, without
/// saying whose.
const ANSWER_WITHIN: i64 = 15;
/// The messages before one, in its channel, that it may follow on from.
const CONTEXT: usize = 10;
const CONTEXT_WITHIN: i64 = 300;

/// A message of an intel channel, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Unix time.
    pub time: i64,
    pub channel: String,
    pub author: String,
    pub tokens: Vec<Token>,
    /// By itself, without what was said before.
    pub sense: Sense,
}

impl Report {
    pub fn new(time: i64, channel: String, author: String, tokens: Vec<Token>) -> Self {
        Report {
            time,
            channel,
            author,
            sense: Sense::of(&tokens),
            tokens,
        }
    }
}

/// Something in a system. Systems are indices in the universe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Pilot {
        id: u64,
        name: String,
        /// What they fly, when that's known. It's also among the ships.
        ship: Option<u32>,
    },
    /// So many pilots nobody named.
    Others(u32),
    Ship {
        ship: u32,
        count: u32,
    },
    /// They're at the gate, or Ansiblex, to this system.
    Gate {
        to: usize,
        ansiblex: bool,
    },
    NoVisual,
    Wormhole,
    Spike,
    Ess,
    Skyhook,
    GateCamp,
    CombatProbes,
    Bubbles,
    /// Something was lost there.
    Kill {
        /// zKillboard's, for its page.
        id: u64,
        /// Its type.
        lost: u32,
        /// Their ID and name.
        victim: Option<(u64, String)>,
    },
}

impl Found {
    /// Goes where the pilots go.
    pub fn with_pilots(&self) -> bool {
        use Found::*;
        matches!(
            self,
            Pilot { .. } | Others(_) | Ship { .. } | Gate { .. } | NoVisual
        )
    }

    /// Gone once the system is clear.
    pub fn clearable(&self) -> bool {
        self.with_pilots() || matches!(self, Found::Spike | Found::GateCamp)
    }

    fn is_pilot(&self) -> bool {
        matches!(self, Found::Pilot { .. })
    }

    /// What this pilot flies, if it's one and that's known.
    pub fn flown(&self) -> Option<u32> {
        match self {
            Found::Pilot { ship, .. } => *ship,
            _ => None,
        }
    }

    fn is_ship(&self) -> bool {
        matches!(self, Found::Ship { .. })
    }

    /// The same thing, maybe in another number.
    fn same(&self, other: &Found) -> bool {
        match (self, other) {
            (Found::Pilot { id: a, .. }, Found::Pilot { id: b, .. }) => a == b,
            (Found::Ship { ship: a, .. }, Found::Ship { ship: b, .. }) => a == b,
            (Found::Kill { id: a, .. }, Found::Kill { id: b, .. }) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

/// What a message means.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sense {
    pub systems: Vec<usize>,
    pub found: Vec<Found>,
    /// The names of those killed.
    pub kills: Vec<String>,
    pub questions: Vec<Question>,
    pub moved_to: Option<usize>,
    pub clear: bool,
}

impl Sense {
    pub fn of(tokens: &[Token]) -> Sense {
        let mut sense = Sense::default();
        let mut others = 0;
        let mut all = 0;
        for Token { text, kind } in tokens {
            let Some(kind) = kind else { continue };
            let found = match kind {
                Kind::System(i) => {
                    sense.systems.push(*i);
                    continue;
                }
                Kind::Pilot(id) => Found::Pilot {
                    id: *id,
                    name: text.clone(),
                    ship: None,
                },
                Kind::Ship { ship, count } => Found::Ship {
                    ship: *ship,
                    count: *count,
                },
                Kind::Count { count, more } => {
                    *(if *more { &mut others } else { &mut all }) = *count;
                    continue;
                }
                Kind::Gate { to, ansiblex } => Found::Gate {
                    to: *to,
                    ansiblex: *ansiblex,
                },
                Kind::Movement { to } => {
                    sense.moved_to = Some(*to);
                    continue;
                }
                Kind::Question(question) => {
                    sense.questions.push(*question);
                    continue;
                }
                Kind::Kill { victim, .. } => {
                    sense.kills.push(victim.clone());
                    continue;
                }
                Kind::Url => continue,
                Kind::Keyword(Keyword::Clear) => {
                    sense.clear = true;
                    continue;
                }
                Kind::Keyword(Keyword::NoVisual) => Found::NoVisual,
                Kind::Keyword(Keyword::Wormhole) => Found::Wormhole,
                Kind::Keyword(Keyword::Spike) => Found::Spike,
                Kind::Keyword(Keyword::Ess) => Found::Ess,
                Kind::Keyword(Keyword::Skyhook) => Found::Skyhook,
                Kind::Keyword(Keyword::GateCamp) => Found::GateCamp,
                Kind::Keyword(Keyword::CombatProbes) => Found::CombatProbes,
                Kind::Keyword(Keyword::Bubbles) => Found::Bubbles,
            };
            sense.found.push(found);
        }
        let named = sense.found.iter().filter(|f| f.is_pilot()).count() as u32;
        let others = others.max(u32::saturating_sub(all, named));
        if others > 0 {
            sense.found.push(Found::Others(others));
        }
        // "Ana (Sabre)": with words between, it may be what she ran into.
        let says = |t: &&Token| t.kind.is_some() || t.text.contains(char::is_alphanumeric);
        let said: Vec<&Token> = tokens.iter().filter(says).collect();
        let side_by_side = said.windows(2).any(|two| {
            let kinds = (&two[0].kind, &two[1].kind);
            matches!(
                kinds,
                (Some(Kind::Pilot(_)), Some(Kind::Ship { .. }))
                    | (Some(Kind::Ship { .. }), Some(Kind::Pilot(_)))
            )
        });
        if side_by_side {
            pair(&mut sense.found);
        }
        sense
    }

    fn answers(&self, question: &Sense) -> bool {
        let same_systems = self.systems.is_empty()
            || question.systems.is_empty()
            || (self.systems.iter().all(|s| question.systems.contains(s))
                && question.systems.iter().all(|s| self.systems.contains(s)));
        let any = |f: fn(&Found) -> bool| self.found.iter().any(f);
        same_systems
            && question.questions.iter().any(|q| match q {
                Question::Location => any(|f| {
                    use Found::*;
                    matches!(f, Gate { .. } | Wormhole | Ess | Skyhook | NoVisual)
                }),
                Question::Ships => any(Found::is_ship),
                Question::Number => any(|f| {
                    matches!(f, Found::Others(_))
                        || matches!(f, Found::Ship { count, .. } if *count > 1)
                }),
                Question::Status => true,
            })
    }

    /// This, said after `before`: neither of the `authors` is the intel.
    fn after(&self, before: &Sense, authors: &[&str]) -> Sense {
        let is_author =
            |f: &Found| matches!(f, Found::Pilot { name, .. } if authors.contains(&name.as_str()));
        let mut merged = before.clone();
        merged
            .found
            .retain(|f| !is_author(f) && *f != Found::NoVisual);
        for found in self.found.iter().filter(|f| !is_author(f)) {
            let replaces = matches!(found, Found::Others(_) | Found::Ship { .. });
            if replaces {
                merged.found.retain(|f| !f.same(found));
            }
            match merged.found.iter_mut().find(|f| f.same(found)) {
                Some(Found::Pilot { ship, .. }) => *ship = found.flown().or(*ship),
                Some(there) if there == found => {}
                _ => merged.found.push(found.clone()),
            }
        }
        for &system in &self.systems {
            if !merged.systems.contains(&system) {
                merged.systems.push(system);
            }
        }
        for victim in &self.kills {
            if !merged.kills.contains(victim) {
                merged.kills.push(victim.clone());
            }
        }
        if before.questions.contains(&Question::Ships) {
            pair(&mut merged.found);
        }
        merged.questions = self.questions.clone();
        merged.moved_to = self.moved_to.or(before.moved_to);
        merged.clear = self.clear;
        merged
    }
}

/// With one pilot named, one ship and nobody else, it's theirs.
fn pair(found: &mut [Found]) {
    let mut pilots = found.iter().filter(|f| f.is_pilot());
    let one_pilot = pilots.next().is_some() && pilots.next().is_none();
    let mut ships = found.iter().filter_map(|f| match f {
        Found::Ship { ship, count } => Some((*ship, *count)),
        _ => None,
    });
    let Some((theirs, 0..=1)) = ships.next() else {
        return;
    };
    let others = found.iter().any(|f| matches!(f, Found::Others(_)));
    if !one_pilot || ships.next().is_some() || others {
        return;
    }
    for found in found {
        if let Found::Pilot { ship, .. } = found {
            *ship = Some(theirs);
        }
    }
}

/// Something in a system, and when that was said.
#[derive(Debug, Clone, PartialEq)]
pub struct Dated {
    pub time: i64,
    pub found: Found,
    /// When the system was said to be clear of it.
    pub cleared: Option<i64>,
}

/// What's known of each system, by its index in the universe.
pub type Known = BTreeMap<usize, Vec<Dated>>;

/// How many pilots there are, as far as known, and what's as bad as
/// more of them.
pub fn danger(known: &[Dated]) -> u32 {
    let there = || known.iter().filter(|d| d.cleared.is_none());
    let (mut pilots, mut ships, mut more) = (0, 0, 0);
    for dated in there() {
        match dated.found {
            Found::Pilot { .. } => pilots += 1,
            Found::Others(n) => pilots += n,
            Found::Ship { count, .. } => ships += count,
            Found::GateCamp => more += 3,
            Found::Spike => more += 10,
            _ => {}
        }
    }
    pilots.max(ships) + more
}

/// Add what was seen in a system to what's `known` of it; with `replace`,
/// whoever was said to be there before isn't any more.
pub fn merge(known: &mut Vec<Dated>, time: i64, replace: bool, found: &[Found]) {
    let who = |f: &Found| f.is_pilot() || f.is_ship() || matches!(f, Found::Others(_));
    if replace && found.iter().any(who) {
        known.retain(|d| !d.found.with_pilots());
    }
    for found in found {
        let mut found = found.clone();
        let last = known.iter().position(|d| d.found.same(&found));
        let last = last.map(|i| known.remove(i).found);
        // They're still in what they flew, if nobody says otherwise.
        if let (Found::Pilot { ship, .. }, Some(last)) = (&mut found, last) {
            *ship = ship.or(last.flown());
        }
        known.push(Dated {
            time,
            found,
            cleared: None,
        });
    }
}

/// Take one ship of this type away from what's `known` of a system.
fn take_ship(known: &mut Vec<Dated>, ship: u32) -> Option<Dated> {
    let is = |f: &Found| matches!(f, Found::Ship { ship: s, .. } if *s == ship);
    let i = known.iter().position(|d| is(&d.found))?;
    let mut one = known[i].clone();
    match (&mut known[i].found, &mut one.found) {
        (Found::Ship { count: left, .. }, Found::Ship { count, .. }) if *left > 1 => {
            *left -= 1;
            *count = 1;
        }
        _ => _ = known.remove(i),
    }
    Some(one)
}

#[derive(Debug, Default)]
pub struct State {
    known: Known,
}

impl State {
    /// Take in a report. `before` are the reports already taken in, the
    /// oldest first. Returns what it means, what was asked before it
    /// included, and the system it's about.
    pub fn report(&mut self, report: &Report, before: &[Report]) -> (Sense, Option<usize>) {
        let context: Vec<&Report> = before
            .iter()
            .rev()
            .filter(|r| r.channel == report.channel)
            .take(CONTEXT)
            .take_while(|r| report.time - r.time < CONTEXT_WITHIN)
            .collect();
        let sense = in_context(report, &context);
        let system = sense.systems.first().copied();
        let about = system.or_else(|| last_seen(&sense, &context));
        if let (Some(at), true) = (about, sense.questions.is_empty()) {
            self.update(report.time, at, system.is_some(), &sense);
        }
        for dated in self.known.values_mut() {
            dated.retain(
                |d| !matches!(&d.found, Found::Pilot { name, .. } if sense.kills.contains(name)),
            );
        }
        self.tidy();
        (sense, about)
    }

    /// Take in a kill: the attackers are there, and who was lost isn't
    /// any more. It's a minute or two old when it's known, so what was
    /// said since then counts more.
    pub fn kill(&mut self, kill: &Kill) {
        let Kill { time, system, .. } = *kill;
        if let Some(victim) = &kill.victim {
            let killed = |d: &Dated| {
                d.time <= time && matches!(d.found, Found::Pilot { id, .. } if id == victim.id)
            };
            for known in self.known.values_mut() {
                known.retain(|d| !killed(d));
            }
        }
        let attackers = kill.attackers.iter().map(|p| Found::Pilot {
            id: p.id,
            name: p.name.clone(),
            ship: p.ship,
        });
        let seen_since = |f: &Found| {
            let mut all = self.known.values().flatten();
            all.any(|d| d.time > time && d.found.same(f))
        };
        let mut found: Vec<Found> = attackers.filter(|f| !seen_since(f)).collect();
        let here = self.known.get(&system);
        let mut here = here.into_iter().flatten();
        let changed = here.any(|d| {
            d.cleared.is_some_and(|cleared| cleared > time)
                || (d.time > time && (d.found.is_pilot() || d.found.is_ship()))
        });
        if changed {
            found.clear();
        } else if !found.is_empty() {
            let ships = (kill.ships.iter()).map(|&(ship, count)| Found::Ship { ship, count });
            found.extend(ships);
        }
        let pilots = found.clone();
        found.push(Found::Kill {
            id: kill.id,
            lost: kill.lost,
            victim: kill.victim.as_ref().map(|p| (p.id, p.name.clone())),
        });
        self.add(time, system, false, &found);
        self.leave_others(system, &pilots);
        self.tidy();
    }

    fn update(&mut self, time: i64, at: usize, named: bool, sense: &Sense) {
        if let Some(to) = sense.moved_to {
            let moved: Vec<Found> =
                (sense.found.iter().filter(|f| f.with_pilots()).cloned()).collect();
            if let Some(known) = self.known.get_mut(&at) {
                let moved = |f: &Found| moved.iter().any(|m| m == f || f.is_pilot() && m.same(f));
                known.retain(|d| !moved(&d.found));
            }
            self.add(time, to, true, &moved);
            self.leave_others(to, &moved);
            return;
        }
        let mut found = sense.found.clone();
        if sense.clear {
            for dated in self.known.entry(at).or_default() {
                if dated.found.clearable() {
                    dated.cleared.get_or_insert(time);
                }
            }
            found.retain(|f| !f.clearable());
        }
        self.add(time, at, named, &found);
        self.leave_others(at, &found);
    }

    fn add(&mut self, time: i64, at: usize, replace: bool, found: &[Found]) {
        merge(self.known.entry(at).or_default(), time, replace, found);
    }

    /// The pilots `found` in `to` have left every other system, each in
    /// what they fly. If they were all of those there, they took the other
    /// ships seen there along.
    fn leave_others(&mut self, to: usize, found: &[Found]) {
        let moved = |d: &Dated| d.found.is_pilot() && found.iter().any(|f| f.same(&d.found));
        let mut ships: Vec<Dated> = Vec::new();
        let mut flown: Vec<(Found, Dated)> = Vec::new();
        for (_, known) in self.known.iter_mut().filter(|(at, _)| **at != to) {
            let pilots = known.iter().filter(|d| d.found.is_pilot()).count();
            let gone: Vec<Found> = known
                .extract_if(.., |d| moved(d))
                .map(|d| d.found)
                .collect();
            let left = gone.len();
            for pilot in gone {
                if let Some(ship) = pilot.flown().and_then(|s| take_ship(known, s)) {
                    flown.push((pilot, ship));
                }
            }
            let there = known.iter().filter(|d| d.found.is_ship()).count();
            if left > 0 && left == pilots && there <= pilots {
                ships.extend(known.extract_if(.., |d| d.found.is_ship()));
            }
        }
        let known = self.known.entry(to).or_default();
        for (pilot, theirs) in flown {
            let there = known.iter_mut().find(|d| d.found.same(&pilot));
            // They may be in another now.
            if let Some(Found::Pilot {
                ship: ship @ None, ..
            }) = there.map(|d| &mut d.found)
            {
                *ship = pilot.flown();
                ships.push(theirs);
            }
        }
        for ship in ships {
            if !known.iter().any(|d| d.found.same(&ship.found)) {
                known.push(ship);
            }
        }
    }

    /// "No visual" means nothing with nobody there, nor a gate alone.
    fn tidy(&mut self) {
        for known in self.known.values_mut() {
            let there =
                |f: fn(&Found) -> bool| known.iter().any(|d| d.cleared.is_none() && f(&d.found));
            let pilots = there(|f| matches!(f, Found::Pilot { .. } | Found::Others(_)));
            let only_gate = !there(|f| !matches!(f, Found::Gate { .. } | Found::NoVisual));
            known.retain(|d| {
                d.cleared.is_some()
                    || match d.found {
                        Found::NoVisual => pilots,
                        Found::Gate { .. } => !only_gate,
                        _ => true,
                    }
            });
        }
        self.known.retain(|_, known| !known.is_empty());
    }

    /// Forget what was said before `since` (Unix time).
    pub fn forget(&mut self, since: i64) {
        for known in self.known.values_mut() {
            known.retain(|d| d.time >= since);
        }
        self.known.retain(|_, known| !known.is_empty());
    }

    pub fn known(&self) -> &Known {
        &self.known
    }
}

/// What a report means after those before it (the last one first): an
/// answer has its question's system and pilots too.
fn in_context(report: &Report, context: &[&Report]) -> Sense {
    // Naming someone who wrote before may be answering them.
    let asked_by = |sense: &Sense| {
        let named = |r: &&&Report| {
            (sense.found.iter())
                .any(|f| matches!(f, Found::Pilot { name, .. } if *name == r.author))
        };
        context.iter().find(named).copied()
    };
    let just_asked = || {
        let asked = |r: &&&Report| !r.sense.questions.is_empty();
        let recent = |r: &&Report| report.time - r.time <= ANSWER_WITHIN;
        context.iter().find(asked).copied().filter(recent)
    };
    let question = asked_by(&report.sense)
        .filter(|q| report.sense.answers(&q.sense))
        .or_else(|| just_asked().filter(|q| report.sense.answers(&q.sense)));
    let Some(question) = question else {
        return report.sense.clone();
    };
    let mut authors: Vec<&str> = context.iter().map(|r| r.author.as_str()).collect();
    authors.push(&report.author);
    let answer = report.sense.after(&question.sense, &authors);
    match asked_by(&question.sense) {
        Some(first) => answer.after(&first.sense, &authors),
        None => answer,
    }
}

/// Where the pilots of a message that names no system were last said to
/// be.
fn last_seen(sense: &Sense, context: &[&Report]) -> Option<usize> {
    let pilots: Vec<&Found> = sense.found.iter().filter(|f| f.is_pilot()).collect();
    let all_in = |r: &&&Report| (pilots.iter()).all(|p| r.sense.found.iter().any(|f| f.same(p)));
    if pilots.is_empty() {
        return None;
    }
    let reports = context.iter().filter(all_in);
    reports
        .filter_map(|r| r.sense.systems.last().copied())
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::{Activity, Pilot};
    use crate::eve_data::{types, universe};
    use crate::intel::read;

    /// Reports, one a minute unless it says otherwise, in one channel.
    #[derive(Default)]
    struct Chat {
        reports: Vec<Report>,
        state: State,
    }

    impl Chat {
        fn say(&mut self, time: i64, author: &str, text: &str) -> (Sense, Option<usize>) {
            let pilots = ["Ana", "Bob", "Cyd", "Scout", "Asker"];
            let names = pilots.iter().enumerate().map(|(i, name)| {
                let pilot = Pilot {
                    id: i as u64,
                    name: name.to_string(),
                    activity: Activity::Active,
                };
                (name.to_string(), Some(pilot))
            });
            let tokens = read::read(text, &[], &names.collect());
            let report = Report::new(time, "intel".into(), author.into(), tokens);
            let result = self.state.report(&report, &self.reports);
            self.reports.push(report);
            result
        }

        /// What's in a system, in words.
        fn at(&self, system: &str) -> String {
            let known = self.state.known().get(&universe().find(system).unwrap());
            let show = |d: &Dated| {
                let found = match &d.found {
                    Found::Pilot { name, .. } => name.clone(),
                    Found::Others(n) => format!("+{n}"),
                    Found::Ship { ship, count } => {
                        format!("{count} {}", types().get(*ship).unwrap().name)
                    }
                    Found::Gate { to, .. } => format!("gate {}", universe().systems[*to].name),
                    other => format!("{other:?}"),
                };
                format!(
                    "{found}{}",
                    if d.cleared.is_some() {
                        " (cleared)"
                    } else {
                        ""
                    }
                )
            };
            known.map_or(String::new(), |k| {
                k.iter().map(show).collect::<Vec<_>>().join(", ")
            })
        }
    }

    #[test]
    fn a_new_report_replaces_the_last() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre bubbles");
        assert_eq!(chat.at("HED-GP"), "Ana, 1 Sabre, Bubbles");
        chat.say(60, "Scout", "HED-GP  Bob  +2 nv");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob, NoVisual, +2");
        // 4 in all, with Bob.
        chat.say(120, "Scout", "HED-GP  Bob  4 neuts");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob, +3");
        let known = chat.state.known().values().next().unwrap();
        assert_eq!(danger(known), 4);
    }

    #[test]
    fn pilots_move_with_their_ships() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre");
        chat.say(60, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("HED-GP"), "");
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        // With somebody left behind, the ship could be theirs.
        chat.say(120, "Scout", "SV5-8N  Ana  Bob  Sabre");
        chat.say(180, "Scout", "HED-GP  Ana");
        assert_eq!(chat.at("SV5-8N"), "Bob, 1 Sabre");
        assert_eq!(chat.at("HED-GP"), "Ana");
        // No system named: the one they were in.
        chat.say(200, "Scout", "Ana jumped SV5-8N");
        assert_eq!(chat.at("HED-GP"), "");
        assert_eq!(chat.at("SV5-8N"), "Ana");
    }

    #[test]
    fn knows_who_flies_what() {
        let mut chat = Chat::default();
        let flown = |chat: &Chat, at: &str| -> Vec<String> {
            let known = chat.state.known().get(&universe().find(at).unwrap());
            let ship = |d: &Dated| Some(types().get(d.found.flown()?)?.name.clone());
            known.into_iter().flatten().filter_map(ship).collect()
        };
        chat.say(0, "Scout", "HED-GP  Ana  Sabre");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
        // Said again without it: she's still in it.
        chat.say(10, "Scout", "Ana bubbles");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
        // She takes hers along, and nobody else's.
        let sabre = types().ship("Sabre").unwrap().id;
        let bob = Found::Pilot {
            id: 99,
            name: "Bob Two".into(),
            ship: None,
        };
        let two = Found::Ship {
            ship: sabre,
            count: 2,
        };
        let hed = universe().find("HED-GP").unwrap();
        chat.state.add(20, hed, false, &[bob, two]);
        chat.say(30, "Scout", "SV5-8N  Ana");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Bob Two, 1 Sabre");
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        assert_eq!(flown(&chat, "SV5-8N"), ["Sabre"]);
        // In another one, the last isn't there any more.
        chat.say(40, "Scout", "HED-GP  Ana  Loki");
        assert_eq!(flown(&chat, "HED-GP"), ["Loki"]);
        assert_eq!(chat.at("SV5-8N"), "");
        assert_eq!(chat.at("HED-GP"), "Bubbles, Ana, 1 Loki");

        // It could be anybody's.
        for said in [
            "Ana  Bob  Sabre",
            "Ana  Sabre  +1",
            "Ana  Sabre  Loki",
            "Ana tackled by a Sabre",
        ] {
            let mut chat = Chat::default();
            chat.say(0, "Scout", &format!("HED-GP  {said}"));
            assert!(flown(&chat, "HED-GP").is_empty(), "{said}");
        }
        // Asked for, and answered.
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana");
        chat.say(10, "Asker", "Ana  shiptype?");
        chat.say(20, "Scout", "sabre");
        assert_eq!(flown(&chat, "HED-GP"), ["Sabre"]);
    }

    #[test]
    fn clear_and_killed() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  Ana  Sabre gate camp wh");
        chat.say(60, "Scout", "HED-GP clr");
        assert_eq!(
            chat.at("HED-GP"),
            "Ana (cleared), 1 Sabre (cleared), GateCamp (cleared), Wormhole"
        );
        assert_eq!(danger(chat.state.known().values().next().unwrap()), 0);
        chat.say(120, "Scout", "HED-GP  Ana  Bob");
        chat.say(130, "Scout", "Kill: Ana (Sabre)");
        assert_eq!(chat.at("HED-GP"), "GateCamp (cleared), Wormhole, Bob");
    }

    #[test]
    fn answers_follow_questions() {
        let mut chat = Chat::default();
        chat.say(0, "Asker", "HED-GP  status?");
        assert_eq!(chat.at("HED-GP"), "", "a question isn't intel");
        chat.say(10, "Scout", "clr");
        chat.say(20, "Scout", "SV5-8N  Ana");
        chat.say(30, "Asker", "Ana  shiptype?");
        let (sense, system) = chat.say(40, "Scout", "sabre");
        assert!(sense.found.iter().any(Found::is_ship));
        assert_eq!(system, universe().find("SV5-8N"));
        assert_eq!(chat.at("SV5-8N"), "Ana, 1 Sabre");
        // Too late to be an answer.
        chat.say(50, "Asker", "HED-GP  shiptype?");
        assert_eq!(chat.say(90, "Scout", "loki").1, None);
        // But not if it says whose question it is.
        assert_eq!(
            chat.say(100, "Scout", "Asker  loki").1,
            universe().find("HED-GP")
        );
        assert_eq!(chat.at("HED-GP"), "1 Loki");
    }

    #[test]
    fn kills_are_intel() {
        let pilot = super::super::kills::Pilot::made_up;
        let at = |system| universe().find(system).unwrap();
        let (sabre, loki) = (
            types().ship("Sabre").unwrap().id,
            types().ship("Loki").unwrap().id,
        );
        let mut kill = Kill {
            id: 7,
            time: 100,
            system: at("HED-GP"),
            lost: loki,
            victim: Some(pilot(2, "Cyd")),
            attackers: vec![pilot(0, "Ana"), pilot(1, "Bob")],
            ships: vec![(sabre, 2)],
        };
        // Bob's isn't known, as if it were a capsule.
        kill.attackers[0].ship = Some(sabre);
        let lost = format!("Kill {{ id: 7, lost: {loki}, victim: Some((2, \"Cyd\")) }}");

        let mut chat = Chat::default();
        chat.say(50, "Scout", "SV5-8N  Ana  Cyd");
        chat.state.kill(&kill);
        assert_eq!(chat.at("SV5-8N"), "");
        assert_eq!(chat.at("HED-GP"), format!("Ana, Bob, 2 Sabre, {lost}"));
        let known = &chat.state.known()[&at("HED-GP")];
        assert_eq!(known[0].found.flown(), Some(sabre));
        // Nothing new the second time.
        chat.state.kill(&kill);
        assert_eq!(chat.at("HED-GP"), format!("Ana, Bob, 2 Sabre, {lost}"));

        // It's heard of late: who was seen since is where they were seen.
        let mut chat = Chat::default();
        chat.say(120, "Scout", "SV5-8N  Ana  Cyd");
        chat.state.kill(&kill);
        assert_eq!(chat.at("SV5-8N"), "Ana, Cyd");
        assert_eq!(chat.at("HED-GP"), format!("Bob, 2 Sabre, {lost}"));

        // And gone if it's clear since.
        let mut chat = Chat::default();
        chat.say(50, "Scout", "HED-GP  Ana");
        chat.say(120, "Scout", "HED-GP  clr");
        chat.state.kill(&kill);
        assert_eq!(chat.at("HED-GP"), format!("Ana (cleared), {lost}"));
    }

    #[test]
    fn forgets() {
        let mut chat = Chat::default();
        chat.say(0, "Scout", "HED-GP  wh");
        chat.say(60, "Scout", "HED-GP  Ana");
        chat.state.forget(30);
        assert_eq!(chat.at("HED-GP"), "Ana");
        chat.state.forget(90);
        assert!(chat.state.known().is_empty());
    }
}
