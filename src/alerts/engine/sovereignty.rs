//! What sovereignty timers set off. Something changes with each answer of
//! EVE's, while "before the start" only takes the clock: it also comes for
//! a timer that was there when Dopamisk started.
//!
//! A rule's pause is for the same sort of news about the same timer, and
//! several new ones are one notification.

use super::{from, Alert, Engine, Rest};
use crate::alerts::rules::{Area, Cause, Rule, Sovereignty, TimerEvent, When};
use crate::eve_data;
use crate::notifications::{Nearest, Notification, Origin};
use crate::sovereignty::book::Change;
use crate::sovereignty::timer::{left, nodes, Timer, Told};
use std::collections::HashMap;

/// For how long a rule about some alliances waits for a defender's name, in
/// seconds.
const WAITS: i64 = 10 * 60;
/// As many are named in one that's about several.
const NAMED: usize = 3;

/// What's known besides the timers themselves.
#[derive(Debug, Clone, Copy)]
pub struct Around<'a> {
    /// Of alliances, by their IDs.
    pub names: &'a HashMap<u64, String>,
    /// The regions the map has open, by name.
    pub on_the_map: &'a [String],
}

impl Around<'_> {
    fn defender(&self, timer: &Timer) -> Option<String> {
        self.names.get(&timer.defender?).cloned()
    }

    /// Whether its defender may have a name that isn't known yet.
    fn waits(&self, timer: &Timer) -> bool {
        (timer.defender).is_some_and(|id| !self.names.contains_key(&id))
    }
}

type Place = Option<(u32, (Option<String>, Nearest))>;

impl Engine {
    /// The timers there are `now`, and what changed since the last time.
    pub fn contested(
        &mut self,
        changes: &[Change],
        timers: &[Timer],
        around: Around,
        now: i64,
    ) -> Vec<Alert> {
        let asks = |r: &&Rule| matches!(r.when, When::Sovereignty(_));
        let rules: Vec<Rule> = self.rules.iter().filter(asks).cloned().collect();
        // By the start, not by what's there: the timers are gone for a moment
        // after the computer slept.
        (self.warned).retain(|(rule, _, start)| rules.contains(rule) && *start > now);
        let late = self.named_now(changes, &rules, around, now);
        if rules.is_empty() {
            return Vec::new();
        }
        // With whether the other rules heard of it before.
        let of = |event: TimerEvent| -> Vec<(Timer, bool)> {
            if event == TimerEvent::BeforeStart {
                return timers.iter().map(|t| (t.clone(), false)).collect();
            }
            let all = changes.iter().map(|change| (change, false));
            let all = all.chain(late.iter().map(|change| (change, true)));
            all.filter(|(change, _)| sort_of(change) == event)
                .map(|(change, late)| (change.timer().clone(), late))
                .collect()
        };
        let mut alerts = Vec::new();
        // The one that matters most is first: its sound is played.
        for event in [
            TimerEvent::NearlyDecided,
            TimerEvent::BeforeStart,
            TimerEvent::New,
            TimerEvent::Over,
        ] {
            let mut hits: Vec<(Timer, Place, Vec<Rule>)> = Vec::new();
            for (timer, late) in of(event) {
                let hit = rules
                    .iter()
                    .filter(|r| !late || asks_whose(r))
                    .filter(|r| self.is_due(r, event, &timer, now))
                    .filter_map(|r| {
                        let When::Sovereignty(asks) = &r.when else {
                            return None;
                        };
                        Some((r.clone(), self.reaches(asks, &timer, around)?))
                    });
                let (rules, places): (Vec<Rule>, Vec<Place>) = hit.unzip();
                if rules.is_empty() {
                    continue;
                }
                for rule in &rules {
                    self.told_of_timer(rule, event, &timer, now);
                }
                let nearest = places.into_iter().flatten().min_by_key(|(jumps, _)| *jumps);
                hits.push((timer, nearest, rules));
            }
            if hits.is_empty() {
                continue;
            }
            // Several at once are one alert.
            let mut all: Vec<&Rule> = Vec::new();
            for rule in hits.iter().flat_map(|(.., rules)| rules) {
                if !all.contains(&rule) {
                    all.push(rule);
                }
            }
            let about = hits.iter().map(|(t, place, _)| (t, place));
            let note = note(event, &about.collect::<Vec<_>>(), around, now);
            // They're few: none is left out for what else goes on, nor
            // anything else for them.
            let tokens = self.tokens;
            alerts.extend(self.alert(&all, &[Cause::Sovereignty(event)], note, now));
            self.tokens = tokens;
        }
        // One sound for all of them.
        let mut sounds = alerts.iter_mut().filter_map(|a| a.sound.take());
        let sound = sounds.by_ref().next();
        sounds.for_each(drop);
        if let Some(first) = alerts.first_mut() {
            first.sound = sound;
        }
        alerts.retain(Alert::does_something);
        alerts
    }

    /// What changed before, now that the defender's name is there. What has
    /// none yet waits, if a rule asks for it.
    fn named_now(
        &mut self,
        changes: &[Change],
        rules: &[Rule],
        around: Around,
        now: i64,
    ) -> Vec<Change> {
        let waiting = std::mem::take(&mut self.unnamed);
        if !rules.iter().any(asks_whose) {
            return Vec::new();
        }
        let waiting = waiting.into_iter();
        let waiting = waiting.filter(|(_, since)| (0..WAITS).contains(&(now - since)));
        let (waiting, named): (Vec<_>, Vec<_>) =
            waiting.partition(|(change, _)| around.waits(change.timer()));
        self.unnamed = waiting;
        let new = changes.iter().filter(|change| around.waits(change.timer()));
        self.unnamed.extend(new.map(|change| (change.clone(), now)));
        named.into_iter().map(|(change, _)| change).collect()
    }

    /// Whether any rule would alert for `timer` where it is: it's looked at
    /// more often while its fight runs.
    pub fn watches(&self, timer: &Timer, around: Around) -> bool {
        self.rules.iter().any(|r| match &r.when {
            When::Sovereignty(asks) => self.reaches(asks, timer, around).is_some(),
            _ => false,
        })
    }

    /// Whether `rule` asks for `event`, and hasn't just said it.
    fn is_due(&self, rule: &Rule, event: TimerEvent, timer: &Timer, now: i64) -> bool {
        let When::Sovereignty(asks) = &rule.when else {
            return false;
        };
        if !asks.of.contains(&event) {
            return false;
        }
        if event == TimerEvent::BeforeStart {
            let soon = timer.start - now <= i64::from(asks.minutes()) * 60;
            let told = |(r, id, start): &(Rule, u64, i64)| {
                (r, *id, *start) == (rule, timer.id, timer.start)
            };
            return soon && !timer.is_running(now) && !self.warned.iter().any(told);
        }
        !self.rests(rule, None, &Some(sort(event, timer)), now)
    }

    fn told_of_timer(&mut self, rule: &Rule, event: TimerEvent, timer: &Timer, now: i64) {
        if event == TimerEvent::BeforeStart {
            self.warned.push((rule.clone(), timer.id, timer.start));
            return;
        }
        self.rest(Rest {
            rule: rule.clone(),
            character: None,
            event: Some(sort(event, timer)),
            at: now,
            system: None,
        });
    }

    /// Whether `timer` is where a rule asks, and of whom. If so, how far it
    /// is from the one it's near to, or else from the nearest character.
    fn reaches(&self, asks: &Sovereignty, timer: &Timer, around: Around) -> Option<Place> {
        if !asks.alliances.is_empty() {
            let defender = around.defender(timer)?;
            let is_it = |name: &String| name.trim().eq_ignore_ascii_case(&defender);
            if !asks.alliances.iter().any(is_it) {
                return None;
            }
        }
        let universe = eve_data::universe();
        let region = universe.region(universe.systems[timer.system].region);
        let is_in = |names: &[String]| {
            let is_it = |name: &String| {
                region.is_some_and(|region| name.trim().eq_ignore_ascii_case(&region.name))
            };
            names.iter().any(is_it)
        };
        let is_there = match asks.area {
            Area::Near => {
                let near = asks.as_intel();
                let place = near.place(timer.system, &self.positions, &self.docked)?;
                return Some(Some(place));
            }
            Area::Regions => is_in(&asks.regions),
            Area::OnTheMap => is_in(around.on_the_map),
            Area::Anywhere => true,
        };
        is_there.then(|| self.nearest_to(timer.system))
    }

    /// The nearest of my characters, however far.
    fn nearest_to(&self, system: usize) -> Place {
        let jumps = eve_data::universe().jumps([system], u32::MAX);
        let near = self.positions.iter();
        let near = near.filter_map(|(name, at)| Some((*jumps.get(at)?, name, *at)));
        let (jumps, name, at) = near.min()?;
        let nearest = Nearest {
            name: name.clone(),
            system: at,
            character: true,
        };
        Some((jumps, (Some(from(name, jumps)), nearest)))
    }
}

fn sort_of(change: &Change) -> TimerEvent {
    match change {
        Change::New(_) => TimerEvent::New,
        Change::NearlyDecided(_) => TimerEvent::NearlyDecided,
        Change::Over(_) => TimerEvent::Over,
    }
}

/// Whether a rule is for the timers of some alliances only.
fn asks_whose(rule: &Rule) -> bool {
    matches!(&rule.when, When::Sovereignty(asks) if !asks.alliances.is_empty())
}

/// For a rule's pause.
fn sort(event: TimerEvent, timer: &Timer) -> (String, u64) {
    (format!("timer: {}", event.label()), timer.id)
}

fn note(event: TimerEvent, about: &[(&Timer, &Place)], around: Around, now: i64) -> Notification {
    let systems = &eve_data::universe().systems;
    let told = |timers| Some(Told { event, timers });
    let name = |t: &Timer| systems[t.system].name.as_str();
    if let [(timer, place)] = about {
        let whose = around.defender(timer);
        let words = words(event, timer, whose.as_deref(), now);
        let (place, nearest) = match place {
            Some((_, (words, nearest))) => (words.clone(), Some(nearest.clone())),
            None => (None, None),
        };
        return Notification {
            title: title(event, timer, now),
            place,
            nearest,
            system: Some(systems[timer.system].id),
            facts: [("Defender", whose), ("Start", Some(starts(timer, now)))]
                .into_iter()
                .filter_map(|(what, known)| Some((what, known?)))
                .collect(),
            contested: told(vec![(*timer).clone()]),
            ..Notification::new(now, Origin::Sovereignty, words)
        };
    }
    let mut timers: Vec<&Timer> = about.iter().map(|(t, _)| *t).collect();
    timers.sort_by_key(|t| t.start);
    let each = timers.iter().take(NAMED);
    let each = each.map(|t| match stands(event, t, now) {
        said if said.is_empty() => name(t).to_string(),
        said => format!("{} {said}", name(t)),
    });
    let mut text = each.collect::<Vec<_>>().join(", ");
    if timers.len() > NAMED {
        text += &format!(" and {} more", timers.len() - NAMED);
    }
    let nearest = about
        .iter()
        .filter_map(|(t, place)| Some((*t, place.as_ref()?)));
    let nearest = nearest.min_by_key(|(_, (jumps, _))| *jumps);
    Notification {
        title: match event {
            TimerEvent::New => format!("{} new sovereignty timers", timers.len()),
            TimerEvent::BeforeStart => format!("{} sovereignty fights start soon", timers.len()),
            TimerEvent::NearlyDecided => {
                format!("{} sovereignty fights nearly decided", timers.len())
            }
            TimerEvent::Over => format!("{} sovereignty fights over", timers.len()),
        },
        place: nearest.map(|(t, (_, (words, _)))| match words {
            Some(words) => format!("{}: {words}", name(t)),
            None => name(t).to_string(),
        }),
        contested: told(timers.into_iter().cloned().collect()),
        ..Notification::new(now, Origin::Sovereignty, text)
    }
}

/// How one of several is, after its system: "in 1d 2h", "running", or the
/// score it had when it was told. Empty: EVE didn't say.
pub fn stands(event: TimerEvent, timer: &Timer, now: i64) -> String {
    match event {
        TimerEvent::NearlyDecided | TimerEvent::Over => (timer.score)
            .map(|score| format!("defender {score}%"))
            .unwrap_or_default(),
        _ if timer.is_running(now) => "running".into(),
        _ => format!("in {}", left(timer.start - now)),
    }
}

/// What `rule` looks like once it goes off: made up.
pub fn example(rule: &Rule, now: i64) -> Notification {
    let event = match &rule.when {
        When::Sovereignty(asks) => TimerEvent::ALL.into_iter().find(|e| asks.of.contains(e)),
        _ => None,
    };
    let event = event.unwrap_or(TimerEvent::New);
    let (start, score) = match event {
        TimerEvent::New => (26 * 3600, 60),
        TimerEvent::BeforeStart => (30 * 60, 60),
        TimerEvent::NearlyDecided => (-3600, 11),
        TimerEvent::Over => (-3600, 4),
    };
    let timer = Timer {
        id: 0,
        system: eve_data::universe().find("HED-GP").unwrap_or_default(),
        start: now + start,
        defender: Some(0),
        score: Some(score),
    };
    let around = Around {
        names: &HashMap::from([(0, "Example Alliance".to_string())]),
        on_the_map: &[],
    };
    let note = note(event, &[(&timer, &None)], around, now);
    let title = format!("Example: {}", note.title);
    Notification { title, ..note }
}

fn title(event: TimerEvent, timer: &Timer, now: i64) -> String {
    match event {
        TimerEvent::New => "New sovereignty timer".into(),
        TimerEvent::BeforeStart => {
            format!("Sovereignty fight starts in {}", left(timer.start - now))
        }
        TimerEvent::NearlyDecided => "Sovereignty fight nearly decided".into(),
        TimerEvent::Over => "Sovereignty fight over".into(),
    }
}

/// "20:10 EVE time", with its date if that's another day.
pub fn starts(timer: &Timer, now: i64) -> String {
    use crate::clock::{day, LocalTime};
    let at = LocalTime::from_secs(timer.start);
    let clock = format!("{:02}:{:02} EVE time", at.hour, at.minute);
    match day(timer.start) == day(now) {
        true => clock,
        false => format!("{} {clock}", day(timer.start)),
    }
}

/// Never who won or who attacks: EVE doesn't tell.
fn words(event: TimerEvent, timer: &Timer, whose: Option<&str>, now: i64) -> String {
    let whose = |does: &str| whose.map(|name| format!("{name} {does}."));
    let parts = match event {
        TimerEvent::New => {
            let (at, left) = (starts(timer, now), left(timer.start - now));
            let starts = match timer.is_running(now) {
                true => format!("Running since {at}."),
                false => format!("Starts {at}, in {left}."),
            };
            [Some(starts), whose("defends")]
        }
        TimerEvent::BeforeStart => [
            Some(format!("Starts {}.", starts(timer, now))),
            whose("defends"),
        ],
        TimerEvent::NearlyDecided => {
            let stands = timer
                .score_at(now)
                .zip(timer.needs(now))
                .map(|(score, needs)| {
                    format!(
                        "Defender {score}%, needs {}. Attackers {}%, need {}.",
                        nodes(needs.defender),
                        100 - score,
                        nodes(needs.attackers)
                    )
                });
            [stands, whose("defends")]
        }
        TimerEvent::Over => {
            let last = timer.score_at(now);
            let last = last.map(|score| format!("Last seen: defender {score}%."));
            [last, whose("defended")]
        }
    };
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{AlertSettings, BuiltIn, Near, Sound};
    use TimerEvent::{BeforeStart, NearlyDecided, New, Over};

    /// 2027-01-01 18:00 EVE time.
    const NOW: i64 = 1_798_826_400;
    const MINUTE: i64 = 60;

    fn timer(id: u64, system: &str, start: i64, score: u32) -> Timer {
        Timer {
            id,
            system: eve_data::universe().find(system).unwrap(),
            start: NOW + start,
            defender: Some(99_000_001),
            score: Some(score),
        }
    }

    fn rule(asks: Sovereignty) -> Rule {
        Rule::new(When::Sovereignty(asks), BuiltIn::Rise)
    }

    fn near(of: &[TimerEvent]) -> Sovereignty {
        Sovereignty {
            of: of.to_vec(),
            ..Sovereignty::default()
        }
    }

    struct Game {
        engine: Engine,
        names: HashMap<u64, String>,
        on_the_map: Vec<String>,
    }

    impl Game {
        fn new(rules: Vec<Rule>) -> Game {
            let mut engine = Engine::new(NOW - 10);
            engine.set_rules(&AlertSettings {
                rules,
                ..Default::default()
            });
            let hed = eve_data::universe().find("HED-GP").unwrap();
            engine.positions = vec![("Ana Prime".into(), hed)];
            Game {
                engine,
                names: HashMap::from([(99_000_001, "Example Alliance".to_string())]),
                on_the_map: Vec::new(),
            }
        }

        fn at(&mut self, now: i64, changes: &[Change], timers: &[Timer]) -> Vec<Alert> {
            let around = Around {
                names: &self.names,
                on_the_map: &self.on_the_map,
            };
            self.engine.contested(changes, timers, around, now)
        }
    }

    #[test]
    fn several_new_ones_are_one_notification() {
        let mut game = Game::new(vec![rule(near(&[New]))]);
        let day = 24 * 3600;
        let all = [
            timer(1, "WD-VTV", day + 2 * 3600 + 600, 60),
            timer(2, "36N-HZ", day + 7 * 3600, 60),
            timer(3, "V-3YG7", day + 9 * 3600, 60),
            timer(4, "SV5-8N", day + 10 * 3600, 60),
            timer(5, "Jita", day, 60),
        ];
        let one = game.at(NOW, &[Change::New(all[0].clone())], &all);
        let [one] = &one[..] else { panic!("{one:?}") };
        assert_eq!(one.note.title, "New sovereignty timer");
        assert_eq!(one.note.place.as_deref(), Some("2 jumps from Ana Prime"));
        assert_eq!(
            one.note.text,
            "Starts 2027-01-02 20:10 EVE time, in 1d 2h. Example Alliance defends."
        );
        assert!(one.popup && one.sound.is_some());
        let told = one.note.contested.as_ref().unwrap();
        assert_eq!(told.timers, [all[0].clone()]);
        // Jita's is too far.
        let mut game = Game::new(vec![rule(near(&[New]))]);
        let changes: Vec<Change> = all.iter().cloned().map(Change::New).collect();
        let many = game.at(NOW, &changes, &all);
        let [many] = &many[..] else {
            panic!("{many:?}")
        };
        assert_eq!(many.note.title, "4 new sovereignty timers");
        assert_eq!(
            many.note.text,
            "WD-VTV in 1d 2h, 36N-HZ in 1d 7h, V-3YG7 in 1d 9h and 1 more"
        );
        let told = many.note.contested.as_ref().unwrap();
        assert!(many.note.system.is_none() && told.timers.len() == 4);
    }

    #[test]
    fn the_start_is_told_once_also_of_those_from_before() {
        let asks = rule(near(&[BeforeStart]));
        let mut game = Game::new(vec![asks.clone()]);
        // Nothing changed: it was there.
        let mut one = timer(1, "WD-VTV", 40 * MINUTE, 60);
        let all = [one.clone(), timer(2, "WD-VTV", -MINUTE, 60)];
        assert!(game.at(NOW, &[], &all).is_empty());
        let told = game.at(NOW + 10 * MINUTE + 20, &[], &all);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].note.title, "Sovereignty fight starts in 30m");
        assert_eq!(
            told[0].note.text,
            "Starts 18:40 EVE time. Example Alliance defends."
        );
        for minute in 11..50 {
            assert!(game.at(NOW + minute * MINUTE, &[], &all).is_empty());
        }
        // After a while without an answer, or the computer slept.
        let mut again = Game::new(vec![asks.clone()]);
        let soon = [timer(1, "WD-VTV", 20 * MINUTE, 60)];
        assert_eq!(again.at(NOW, &[], &soon).len(), 1);
        assert!(again.at(NOW + MINUTE, &[], &[]).is_empty());
        assert!(again.at(NOW + 2 * MINUTE, &[], &soon).is_empty());
        // It was moved.
        one.start += 3600;
        let later = std::slice::from_ref(&one);
        assert!(game.at(NOW + 50 * MINUTE, &[], later).is_empty());
        assert_eq!(game.at(NOW + 75 * MINUTE, &[], later).len(), 1);
        // Two at once are one notification.
        let mut game = Game::new(vec![asks]);
        let both = [
            timer(1, "WD-VTV", 20 * MINUTE, 60),
            timer(2, "36N-HZ", 25 * MINUTE, 60),
        ];
        let told = game.at(NOW, &[], &both);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].note.title, "2 sovereignty fights start soon");
    }

    #[test]
    fn says_how_it_stands_and_never_who_won() {
        let asks = rule(near(&[NearlyDecided, Over]));
        let mut game = Game::new(vec![asks]);
        let close = timer(1, "WD-VTV", -3600, 11);
        let all = [close.clone()];
        let told = game.at(NOW, &[Change::NearlyDecided(close.clone())], &all);
        assert_eq!(told[0].note.title, "Sovereignty fight nearly decided");
        assert_eq!(
            told[0].note.text,
            "Defender 11%, needs 13 command nodes. Attackers 89%, need 2 command nodes. \
             Example Alliance defends."
        );
        // It goes back and forth: not again within the rule's pause.
        let again = [Change::NearlyDecided(close.clone())];
        assert!(game.at(NOW + 5 * MINUTE, &again, &all).is_empty());
        assert_eq!(game.at(NOW + 11 * MINUTE, &again, &all).len(), 1);
        let over = game.at(NOW + 12 * MINUTE, &[Change::Over(close)], &[]);
        assert_eq!(over[0].note.title, "Sovereignty fight over");
        assert_eq!(
            over[0].note.text,
            "Last seen: defender 11%. Example Alliance defended."
        );
        // Several at once are one.
        let all = [timer(4, "WD-VTV", -3600, 11), timer(5, "36N-HZ", -60, 92)];
        for (change, title) in [
            (
                Change::NearlyDecided as fn(Timer) -> Change,
                "2 sovereignty fights nearly decided",
            ),
            (Change::Over, "2 sovereignty fights over"),
        ] {
            let changes: Vec<Change> = all.iter().cloned().map(change).collect();
            let both = game.at(NOW, &changes, &all);
            assert_eq!(both.len(), 1);
            assert_eq!(both[0].note.title, title);
            let text = "WD-VTV defender 11%, 36N-HZ defender 92%";
            assert_eq!(both[0].note.text, text);
        }
        // Nothing of it was asked for.
        let new = timer(3, "WD-VTV", 600, 60);
        assert!(game.at(NOW, &[Change::New(new.clone())], &[new]).is_empty());
    }

    #[test]
    fn where_and_whose() {
        let hits = |asks: Sovereignty, system: &str| {
            let mut game = Game::new(vec![rule(asks)]);
            game.on_the_map = vec!["Providence".into()];
            let new = timer(1, system, 3600, 60);
            !(game.at(NOW, &[Change::New(new.clone())], &[new])).is_empty()
        };
        let system = Sovereignty {
            near: Near::System("WD-VTV".into()),
            to: 0,
            ..near(&[New])
        };
        assert!(hits(system.clone(), "WD-VTV") && !hits(system, "HED-GP"));
        let regions = Sovereignty {
            area: Area::Regions,
            regions: vec!["Querious".into(), "catch".into()],
            ..near(&[New])
        };
        assert!(hits(regions.clone(), "GE-8JV") && !hits(regions, "D-GTMI"));
        let on_the_map = Sovereignty {
            area: Area::OnTheMap,
            ..near(&[New])
        };
        assert!(hits(on_the_map.clone(), "D-GTMI") && !hits(on_the_map, "GE-8JV"));
        let of = |name: &str| Sovereignty {
            area: Area::Anywhere,
            alliances: vec![name.into()],
            ..near(&[New])
        };
        assert!(hits(of("example alliance"), "Jita") && !hits(of("Sample Coalition"), "Jita"));
    }

    #[test]
    fn a_rule_about_some_alliances_waits_for_the_name() {
        let whose = |names: &[&str]| Sovereignty {
            alliances: names.iter().map(|n| n.to_string()).collect(),
            ..near(&[New, Over])
        };
        let rules = || vec![rule(whose(&["Example Alliance"])), rule(whose(&[]))];
        let fight = timer(1, "WD-VTV", -60, 25);
        let over = [Change::Over(fight.clone())];
        let named = |game: &mut Game, name: &str| {
            game.names.insert(99_000_001, name.into());
        };
        let mut game = Game::new(rules());
        game.names.clear();
        // The other rule doesn't wait, and isn't told twice.
        assert_eq!(game.at(NOW, &over, &[]).len(), 1);
        assert!(game.at(NOW + MINUTE, &[], &[]).is_empty());
        named(&mut game, "Example Alliance");
        let told = game.at(NOW + 11 * MINUTE - 90, &[], &[]);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].note.title, "Sovereignty fight over");
        assert!(game.at(NOW + 11 * MINUTE, &[], &[]).is_empty());
        // Somebody else's.
        let mut game = Game::new(vec![rules().remove(0)]);
        game.names.clear();
        assert!(game.at(NOW, &over, &[]).is_empty());
        named(&mut game, "Sample Coalition");
        assert!(game.at(NOW + MINUTE, &[], &[]).is_empty());
        // Too late.
        let mut game = Game::new(vec![rules().remove(0)]);
        game.names.clear();
        assert!(game.at(NOW, &over, &[]).is_empty());
        named(&mut game, "Example Alliance");
        assert!(game.at(NOW + WAITS, &[], &[]).is_empty());
    }

    #[test]
    fn a_fight_is_watched_where_an_alert_is() {
        let game = Game::new(vec![rule(near(&[Over]))]);
        let around = Around {
            names: &HashMap::new(),
            on_the_map: &[],
        };
        let watched = |system| game.engine.watches(&timer(1, system, -60, 60), around);
        assert!(watched("WD-VTV") && !watched("Jita"));
    }

    #[test]
    fn a_sentence_and_the_file() {
        let asks = near(&TimerEvent::ALL);
        let all = rule(asks.clone());
        assert_eq!(
            all.when.sentence(),
            "When a sovereignty timer within 10 jumps of your characters is new, starts in 30 \
             minutes, is nearly decided or is over"
        );
        let some = Sovereignty {
            area: Area::Regions,
            regions: vec!["Catch".into(), "Providence".into()],
            alliances: vec!["Example Alliance".into()],
            ..near(&[BeforeStart])
        };
        assert_eq!(
            When::Sovereignty(some.clone()).sentence(),
            "When a sovereignty timer of Example Alliance in Catch or Providence starts in 30 \
             minutes"
        );
        for asks in [asks, some] {
            let rule = rule(asks);
            let text = toml::to_string(&rule).unwrap();
            assert_eq!(toml::from_str::<Rule>(&text).unwrap(), rule, "{text}");
        }
        assert!(When::Sovereignty(near(&[])).problem().is_some());
        let nowhere = Sovereignty {
            area: Area::Regions,
            ..near(&[New])
        };
        assert_eq!(
            When::Sovereignty(nowhere).problem(),
            Some("Choose a region.")
        );
        // Each event may have a sound of its own.
        let sound = Some(Sound::BuiltIn(BuiltIn::Warning));
        let mut all = all;
        all.set_cues(&[
            (Cause::Sovereignty(NearlyDecided), sound.clone(), None),
            (Cause::Sovereignty(Over), None, None),
        ]);
        assert_eq!(
            all.sound_of(Cause::Sovereignty(NearlyDecided)),
            sound.as_ref()
        );
        assert_eq!(all.sound_of(Cause::Sovereignty(Over)), None);
        for event in TimerEvent::ALL {
            let note = example(&rule(near(&[event])), NOW);
            assert!(note.title.starts_with("Example: "), "{}", note.title);
        }
    }
}
