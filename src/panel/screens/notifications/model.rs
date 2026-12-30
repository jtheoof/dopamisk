//! What the Notifications window lists: which of what EVE told, in which order,
//! and what goes together. Nothing here draws.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use crate::clock::{LocalTime, MONTHS};
use crate::config::NotificationSettings;
use crate::eve_data;
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::message::{signed, Message};
use crate::eve_notifications::words::Words;
use crate::mail::load::Reading;
use crate::pilots::pictures::Picture;
use crate::pilots::Page;

/// An attack that EVE gives no time for is over so long after the last it told
/// of it, in seconds.
const QUIET: i64 = 3600;
/// What's told so long after an attack was over is another attack.
const APART: i64 = 86_400;
/// So many that say the same are one row.
const LEAST: usize = 3;
/// Structures handed to the same corporation so soon after one another, in
/// seconds, are one batch.
const BATCH: i64 = 3600;
/// As many of them are shown at first, once it's open.
const SOME: usize = 3;

/// What the player asks for.
pub struct Asked<'a> {
    pub own: &'a NotificationSettings,
    /// In lowercase.
    pub term: &'a str,
    pub now: i64,
    /// The groups that are open, and whether with all that's in them.
    pub open: &'a HashMap<u64, bool>,
    /// The mail that's open, by its message's ID.
    pub reading: Option<(u64, Reading)>,
}

/// The rows that say the same, as one. `Debug` says nothing of whom they name.
#[derive(Clone, PartialEq)]
pub struct Similar {
    pub key: u64,
    /// The newest.
    pub first: Rc<Message>,
    pub count: usize,
    /// When the oldest was.
    pub since: i64,
    /// What each says, or all of them together.
    pub says: Option<Words>,
    /// All who were told of one.
    pub to: Vec<(u64, String)>,
    pub open: bool,
    /// Their IDs, to tell whether one is new.
    pub ids: Vec<u64>,
    /// They're structures handed to this corporation, each with its own name.
    pub given_to: Option<Words>,
    /// What it's about, if that's the same for all.
    pub picture: Option<Picture>,
}

impl fmt::Debug for Similar {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} notifications like {:?}", self.count, self.first)
    }
}

/// An attack that goes on.
#[derive(Debug, Clone, PartialEq)]
pub struct Attack {
    pub key: u64,
    /// The one that says until when, or else the last.
    pub first: Rc<Message>,
    /// What else was told of it, the newest first.
    pub others: Vec<Rc<Message>>,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// The attacks that go on.
    UnderAttack,
    /// A day, by how many there were since 1970.
    Day(i64),
    Attack(Attack),
    One(Rc<Message>),
    /// What the mail above it says.
    Text(Rc<Message>, Reading),
    Similar(Similar),
    /// One of those above it.
    Of {
        message: Rc<Message>,
        /// It says something else than those beside it may.
        titled: bool,
        /// What tells it from them, instead of all that's known of it.
        says: Option<Words>,
    },
    /// So many more of them, which a press shows.
    More {
        group: u64,
        count: usize,
    },
}

impl Attack {
    /// "attacked twice before": how often EVE told of it other than that.
    pub fn before(&self) -> Option<String> {
        let times = match self.others.len() {
            0 => return None,
            1 => "once".to_string(),
            2 => "twice".to_string(),
            n => format!("{n} times"),
        };
        // The one with the timer isn't always the last.
        let is_before = self.others[0].time <= self.first.time;
        Some(match is_before {
            true => format!("attacked {times} before"),
            false => format!("told of {times} more"),
        })
    }
}

impl Line {
    /// Tells it from the others, whatever it says now.
    pub fn key(&self) -> usize {
        let kind: (u8, u64) = match self {
            Line::UnderAttack => (0, 0),
            Line::Day(day) => (1, *day as u64),
            Line::One(message) => (2, message.id),
            Line::Similar(similar) => (3, similar.key),
            Line::Of { message, .. } => (4, message.id),
            Line::More { group, .. } => (5, *group),
            Line::Attack(attack) => (6, attack.key),
            Line::Text(message, _) => (7, message.id),
        };
        hash(&kind) as usize
    }

    /// Those it shows.
    pub fn messages(&self) -> Vec<&Message> {
        match self {
            Line::One(message) | Line::Of { message, .. } => vec![message],
            Line::Similar(similar) => vec![&similar.first],
            Line::Attack(attack) => {
                let others = attack.others.iter().map(|m| &**m);
                std::iter::once(&*attack.first).chain(others).collect()
            }
            _ => Vec::new(),
        }
    }

    /// What it's about, as EVE draws it.
    pub fn about(&self) -> Option<Picture> {
        match self {
            Line::One(message) => message.picture,
            Line::Similar(similar) => similar.picture,
            Line::Attack(attack) => attack.first.picture,
            _ => None,
        }
    }

    /// Whom it was told.
    pub fn to(&self) -> &[(u64, String)] {
        match self {
            Line::One(message) | Line::Of { message, .. } => &message.to,
            Line::Similar(similar) => &similar.to,
            Line::Attack(attack) => &attack.first.to,
            _ => &[],
        }
    }
}

#[derive(Default)]
pub struct Listed {
    pub lines: Vec<Line>,
    /// How many notifications are in them, and how many there are.
    pub shown: usize,
    pub all: usize,
    /// How many there are of each type, by its group and what it's called, and
    /// for each character, whether they're listed or not.
    pub kinds: HashMap<(Group, String), usize>,
    pub characters: HashMap<u64, usize>,
}

fn hash(of: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// What makes two of them say the same, whatever the time and the amount.
fn sameness(message: &Message) -> u64 {
    // Each contract is another, but some say the same.
    if message.group == Group::Contracts {
        return hash(&(
            (&message.kind, &message.what, &message.contents),
            (message.system, &message.more),
        ));
    }
    // Whichever structure it is, and wherever.
    if let Some(owner) = &message.new_owner {
        return hash(&(&message.kind, &**owner));
    }
    hash(&(
        (&message.kind, &message.short, message.about),
        (&message.what, &message.name, message.system),
    ))
}

/// Those that are one row, with what tells it from the others.
fn groups<'a>(messages: impl Iterator<Item = &'a Rc<Message>>) -> Vec<(u64, Vec<&'a Rc<Message>>)> {
    let mut same: HashMap<u64, Vec<&Rc<Message>>> = HashMap::new();
    // No mail stands for another.
    for message in messages.filter(|m| m.group != Group::Mail) {
        same.entry(sameness(message)).or_default().push(message);
    }
    let mut groups = Vec::new();
    for (key, all) in same {
        if all[0].new_owner.is_none() {
            groups.push((key, all));
            continue;
        }
        for batch in all.chunk_by(|newer, older| newer.time - older.time <= BATCH) {
            // The oldest stays when there are more.
            let oldest = batch[batch.len() - 1].id;
            groups.push((hash(&(key, oldest)), batch.to_vec()));
        }
    }
    groups.retain(|(_, all)| all.len() >= LEAST);
    groups
}

/// What an attack is on.
fn target(message: &Message) -> u64 {
    match message.about {
        Some(about) => hash(&about),
        None => hash(&(&message.what, message.system)),
    }
}

/// When the attack that `message` tells of is over, unless there's more.
fn ends(message: &Message) -> i64 {
    let timer = message.timer.as_ref().map(|t| t.at);
    timer.unwrap_or(message.time + QUIET)
}

fn is_the_end(message: &Message) -> bool {
    message.kind.contains("Destroyed")
}

/// The attacks that go on, one for each structure, with all that was told of
/// it. Of `messages`, the newest first.
pub fn attacks(messages: &[Rc<Message>], now: i64) -> Vec<Attack> {
    let mut each: Vec<(u64, Vec<&Rc<Message>>)> = Vec::new();
    for message in messages.iter().filter(|m| m.danger) {
        let target = target(message);
        match each.iter_mut().find(|(of, _)| *of == target) {
            Some((_, told)) => told.push(message),
            None => each.push((target, vec![message])),
        }
    }
    let attack = |(target, told): (u64, Vec<&Rc<Message>>)| {
        // Back to where another attack was over, or another structure.
        let ended = |two: &[&Rc<Message>]| is_the_end(two[1]) || ends(two[1]) + APART < two[0].time;
        let count = told
            .windows(2)
            .position(ended)
            .map_or(told.len(), |i| i + 1);
        let told = &told[..count];
        // Once it's destroyed, what was before that is of no matter.
        let until = told.iter().copied().rev().max_by_key(|m| ends(m))?;
        let first = if is_the_end(told[0]) { told[0] } else { until };
        let others = told.iter().filter(|m| m.id != first.id);
        (now < ends(first)).then(|| Attack {
            key: hash(&("attack", target)),
            first: first.clone(),
            others: others.map(|m| (*m).clone()).collect(),
            open: false,
        })
    };
    each.into_iter().filter_map(attack).collect()
}

/// Whether it has what's searched for.
fn has(message: &Message, term: &str) -> bool {
    if term.is_empty() {
        return true;
    }
    let by = message.by.as_ref().map(|by| by.name.to_string());
    let region = message.system.and_then(|system| {
        let universe = eve_data::universe();
        universe.region(universe.systems[system].region)
    });
    let words = [Some(message.title()), message.name.clone(), by];
    let words = words.into_iter().flatten();
    let words = words.chain(region.map(|r| r.name.clone()));
    let words = words.chain(message.more.iter().map(Words::to_string));
    let mut words = words.chain(message.to.iter().map(|(_, name)| name.clone()));
    words.any(|words| words.to_lowercase().contains(term))
}

fn day(time: i64) -> i64 {
    time.div_euclid(86_400)
}

/// "23 December", with its year if it's another.
fn date(day: i64, now: i64) -> String {
    let (at, now) = (
        LocalTime::from_secs(day * 86_400),
        LocalTime::from_secs(now),
    );
    let month = MONTHS[(at.month - 1).clamp(0, 11) as usize];
    match at.year == now.year {
        true => format!("{} {month}", at.day),
        false => format!("{} {month} {}", at.day, at.year),
    }
}

/// "Today", in EVE time.
pub fn day_words(day: i64, now: i64) -> String {
    match self::day(now) - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => date(day, now),
    }
}

/// "Since 23 December".
pub fn since_words(time: i64, now: i64) -> String {
    match self::day(now) - day(time) {
        0 => "Today".into(),
        1 => "Since yesterday".into(),
        _ => format!("Since {}", date(day(time), now)),
    }
}

/// "1d 4h", "4h 12m" or "3m": how long until `secs` are over.
pub fn left(secs: i64) -> String {
    // Not "0m" for the last one.
    let minutes = (secs + 59).div_euclid(60).max(1);
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

/// What so many of the same say: how much each, or all together.
fn says(all: &[&Rc<Message>]) -> Option<Words> {
    let changes: Option<Vec<i32>> = all.iter().map(|m| m.change).collect();
    if let Some(changes) = changes {
        let first = changes[0];
        let says = match changes.iter().all(|c| *c == first) {
            true => format!("{} each", signed(first)),
            false => format!("{} in all", signed(changes.iter().sum())),
        };
        return Some(says.into());
    }
    let more = &all[0].more;
    let same = !more.is_empty() && all.iter().all(|m| m.more == *more);
    let mut said = same.then(|| Words::join(more.iter().cloned(), " · "))?;
    if all[0].group == Group::Contracts {
        said.add(" each");
    }
    Some(said)
}

/// What all the structures of a batch have in common.
struct Shared {
    what: Option<Words>,
    picture: Option<Picture>,
    more: Vec<Words>,
}

impl Shared {
    fn of(all: &[&Rc<Message>]) -> Shared {
        let (first, rest) = (all[0], &all[1..]);
        let in_all = |more: &&Words| rest.iter().all(|m| m.more.contains(more));
        let what = first.what.clone();
        let picture = first.picture;
        Shared {
            what: what.filter(|_| rest.iter().all(|m| m.what == first.what)),
            picture: picture.filter(|_| rest.iter().all(|m| m.picture == first.picture)),
            more: first.more.iter().filter(in_all).cloned().collect(),
        }
    }

    /// Without to whom: that's beside what happened.
    fn words(&self) -> Option<Words> {
        let more = self.more.iter().filter(|more| !more.starts_with("To "));
        let words = Words::join(self.what.iter().chain(more).cloned(), " · ");
        (!words.is_empty()).then_some(words)
    }

    /// What tells `message` from the others: "Example Drill in GE-8JV".
    fn apart(&self, message: &Message) -> Words {
        let what = message.what.clone();
        let named = message.name.clone().map(Words::from);
        let named = named.or_else(|| what.clone());
        let mut thing = named.unwrap_or_else(|| "A structure".into());
        let system = message.system_id().map(Page::System);
        let system = system.and_then(|page| Words::named(message.system_name()?, Some(page)));
        if let Some(system) = system {
            thing.add(system.after(" in"));
        }
        let what = what.filter(|_| self.what.is_none() && message.name.is_some());
        let more = message.more.iter().filter(|more| !self.more.contains(more));
        let words = [thing].into_iter().chain(what).chain(more.cloned());
        Words::join(words, " · ")
    }
}

/// Those under a row that's open, or the first of them.
fn below<'a>(
    key: u64,
    all: impl ExactSizeIterator<Item = &'a Rc<Message>>,
    titled: bool,
    asked: &Asked,
) -> Vec<Line> {
    let count = all.len();
    let shown = match asked.open.get(&key) {
        None => 0,
        // One more takes no more room than to say so.
        Some(false) if count > SOME + 1 => SOME,
        Some(_) => count,
    };
    let line = |message: &Rc<Message>| Line::Of {
        message: message.clone(),
        titled,
        says: None,
    };
    let mut lines: Vec<Line> = all.take(shown).map(line).collect();
    if (1..count).contains(&shown) {
        let count = count - shown;
        lines.push(Line::More { group: key, count });
    }
    lines
}

/// The group that `all` are, with those of it that are shown.
fn similar(key: u64, all: &[&Rc<Message>], asked: &Asked) -> Vec<Line> {
    let mut to: Vec<(u64, String)> = Vec::new();
    for told in all.iter().flat_map(|m| &m.to) {
        if !to.contains(told) {
            to.push(told.clone());
        }
    }
    let given_to = all[0].new_owner.clone();
    let shared = Shared::of(all);
    let mut lines = vec![Line::Similar(Similar {
        key,
        first: all[0].clone(),
        count: all.len(),
        since: all[all.len() - 1].time,
        says: match given_to {
            Some(_) => shared.words(),
            None => says(all),
        },
        to,
        open: asked.open.contains_key(&key),
        ids: all.iter().map(|m| m.id).collect(),
        picture: shared.picture,
        given_to: given_to.clone(),
    })];
    lines.extend(below(key, all.iter().copied(), false, asked));
    if given_to.is_some() {
        for line in &mut lines {
            if let Line::Of { message, says, .. } = line {
                *says = Some(shared.apart(message));
            }
        }
    }
    lines
}

/// What the window lists of `all`, the newest first.
pub fn list(all: &[Rc<Message>], asked: &Asked) -> Listed {
    let mut listed = Listed {
        all: all.len(),
        ..Listed::default()
    };
    for message in all {
        let kind = (message.group, kind_words(message));
        *listed.kinds.entry(kind).or_default() += 1;
        for (id, _) in &message.to {
            *listed.characters.entry(*id).or_default() += 1;
        }
    }
    let is_shown = |m: &&Rc<Message>| {
        asked.own.lists(m.group, &m.kind) && asked.own.lists_whose(&m.to) && has(m, asked.term)
    };
    let shown: Vec<Rc<Message>> = all.iter().filter(is_shown).cloned().collect();
    listed.shown = shown.len();

    let attacks = attacks(&shown, asked.now);
    let told = attacks
        .iter()
        .flat_map(|a| a.others.iter().chain([&a.first]));
    let on_top: HashSet<u64> = told.map(|m| m.id).collect();
    let rest = || shown.iter().filter(|m| !on_top.contains(&m.id));
    let same = match asked.own.grouped {
        true => groups(rest()),
        false => Vec::new(),
    };
    // By the ID of each that's in one.
    let same: HashMap<u64, &(u64, Vec<&Rc<Message>>)> = same
        .iter()
        .flat_map(|group| group.1.iter().map(move |m| (m.id, group)))
        .collect();

    // What each band has, the newest first.
    let mut bands: Vec<(Line, Vec<Vec<Line>>)> = Vec::new();
    if !attacks.is_empty() {
        let attacks = attacks.into_iter().map(|mut attack| {
            attack.open = !attack.others.is_empty() && asked.open.contains_key(&attack.key);
            let others = below(attack.key, attack.others.iter(), true, asked);
            let mut lines = vec![Line::Attack(attack)];
            lines.extend(others);
            lines
        });
        bands.push((Line::UnderAttack, attacks.collect()));
    }
    let mut last = None;
    for message in rest() {
        let lines = match same.get(&message.id) {
            // They're where the newest of them is.
            Some((_, all)) if all[0].id != message.id => continue,
            Some((key, all)) => similar(*key, all, asked),
            None => {
                let open = asked.reading.as_ref().filter(|(of, _)| *of == message.id);
                let text = open.map(|(_, r)| Line::Text(message.clone(), r.clone()));
                std::iter::once(Line::One(message.clone()))
                    .chain(text)
                    .collect()
            }
        };
        let day = day(message.time);
        if last != Some(day) {
            last = Some(day);
            bands.push((Line::Day(day), Vec::new()));
        }
        if let Some((_, band)) = bands.last_mut() {
            band.push(lines);
        }
    }
    if asked.own.newest_last {
        bands.reverse();
        bands.iter_mut().for_each(|(_, band)| band.reverse());
    }
    for (band, lines) in bands {
        listed.lines.push(band);
        listed.lines.extend(lines.into_iter().flatten());
    }
    listed
}

/// What its type is called: as the player picks it.
fn kind_words(message: &Message) -> String {
    let known = crate::eve_notifications::kinds::find(&message.kind);
    known.map_or_else(|| message.short.clone(), |k| k.short.to_string())
}

/// How many of them are new, of those that are listed.
pub fn count_new(
    all: &[Rc<Message>],
    own: &NotificationSettings,
    is_new: impl Fn(&Message) -> bool,
) -> usize {
    let listed = |m: &&Rc<Message>| own.lists(m.group, &m.kind) && own.lists_whose(&m.to);
    all.iter().filter(listed).filter(|m| is_new(m)).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_notifications::examples;

    /// 2026-12-19 20:20 EVE time.
    const NOW: i64 = 1_797_711_600;

    fn told(id: u64, kind: &str, about: u64, ago: i64) -> Message {
        let group = crate::eve_notifications::kinds::find(kind).unwrap().group;
        let mut message = examples::of(group, NOW - ago).unwrap();
        (message.id, message.kind, message.about) = (id, kind.into(), Some(about));
        message.danger = group == Group::Attacked;
        message.to = vec![(1, "Ana Prime".into())];
        message
    }

    fn standing(id: u64, change: i32, ago: i64) -> Message {
        let mut message = told(id, "NPCStandingsLost", 500_003, ago);
        message.short = "Standings decreased".into();
        message.what = Some("Example Empire".into());
        (message.change, message.more) = (Some(change), vec![signed(change).into()]);
        message
    }

    fn all(messages: Vec<Message>) -> Vec<Rc<Message>> {
        let mut all: Vec<Rc<Message>> = messages.into_iter().map(Rc::new).collect();
        all.sort_by_key(|m| std::cmp::Reverse(m.time));
        all
    }

    /// Each line in short: "attack", a day, an ID, "3 x", "- 5" or "+2".
    fn lines(messages: &[Rc<Message>], own: &NotificationSettings, term: &str) -> Vec<String> {
        lines_open(messages, own, term, &HashMap::new())
    }

    fn lines_open(
        messages: &[Rc<Message>],
        own: &NotificationSettings,
        term: &str,
        open: &HashMap<u64, bool>,
    ) -> Vec<String> {
        let now = NOW;
        let listed = list(
            messages,
            &Asked {
                own,
                term,
                now,
                open,
                reading: None,
            },
        );
        let line = |line: &Line| match line {
            Line::UnderAttack => "attack".into(),
            Line::Day(day) => day_words(*day, NOW),
            Line::One(message) => message.id.to_string(),
            Line::Text(message, _) => format!("text of {}", message.id),
            Line::Attack(a) => a.first.id.to_string(),
            Line::Similar(s) => format!("{} x", s.count),
            Line::Of { message, .. } => format!("- {}", message.id),
            Line::More { count, .. } => format!("+{count}"),
        };
        listed.lines.iter().map(line).collect()
    }

    fn timer(mut message: Message, after: i64) -> Message {
        message.timer = Some(crate::eve_notifications::message::Timer {
            what: "Attackable again",
            at: NOW + after,
        });
        message
    }

    #[test]
    fn days_with_the_newest_first_or_last() {
        let own = NotificationSettings::default();
        let day = 86_400;
        let some = all(vec![
            told(1, "WarDeclared", 1, 60),
            told(2, "CorpAppNewMsg", 2, 120),
            told(3, "WarDeclared", 3, day),
            told(4, "WarDeclared", 4, 8 * day),
        ]);
        let wanted = ["Today", "1", "2", "Yesterday", "3", "11 December", "4"];
        assert_eq!(lines(&some, &own, ""), wanted);
        let last = NotificationSettings {
            newest_last: true,
            ..own
        };
        let wanted = ["11 December", "4", "Yesterday", "3", "Today", "2", "1"];
        assert_eq!(lines(&some, &last, ""), wanted);
        assert_eq!(date(day_of("2025"), NOW), "31 December 2025");
    }

    fn day_of(_: &str) -> i64 {
        day(NOW) - 353
    }

    #[test]
    fn an_attack_is_on_top_until_it_is_over() {
        let own = NotificationSettings::default();
        let gone = |ago, after| timer(told(1, "StructureLostShields", 7, ago), after);
        // Until its timer ends, however old, with what else was told of it in it.
        let some = all(vec![
            told(3, "WarDeclared", 1, 10),
            told(2, "StructureUnderAttack", 7, 7300),
            gone(7200, 1000),
        ]);
        assert_eq!(lines(&some, &own, ""), ["attack", "1", "Today", "3"]);
        let ungrouped = NotificationSettings {
            grouped: false,
            ..NotificationSettings::default()
        };
        assert_eq!(lines(&some, &ungrouped, ""), lines(&some, &own, ""));
        let key = attacks(&some, NOW)[0].key;
        let open = lines_open(&some, &own, "", &HashMap::from([(key, false)]));
        assert_eq!(open, ["attack", "1", "- 2", "Today", "3"]);
        assert!(attacks(&all(vec![gone(7200, 0)]), NOW).is_empty());
        // Without a timer, an hour after the last.
        let hit = |id, ago| told(id, "StructureUnderAttack", 7, ago);
        let on_top = |messages| -> Vec<u64> {
            let attacks = attacks(&all(messages), NOW);
            attacks.iter().map(|a| a.first.id).collect()
        };
        assert_eq!(on_top(vec![hit(1, 5000), hit(2, 3599)]), [2]);
        assert!(on_top(vec![hit(1, 5000), hit(2, 3600)]).is_empty());
        // Two structures are two attacks.
        let other = told(3, "StructureUnderAttack", 8, 100);
        assert_eq!(on_top(vec![hit(2, 200), other]), [3, 2]);
        // Once it's destroyed its timer is of no matter.
        let end = |ago| told(9, "StructureDestroyed", 7, ago);
        assert_eq!(on_top(vec![gone(7200, 1000), end(100)]), [9]);
        assert!(on_top(vec![gone(9000, 1000), end(4000)]).is_empty());
        // Another by the same number is anchored, and attacked.
        assert_eq!(on_top(vec![end(4000), hit(10, 50)]), [10]);
        // Only what's of this attack is in its row.
        let others = |messages| -> Vec<u64> {
            let attacks = attacks(&all(messages), NOW);
            attacks[0].others.iter().map(|m| m.id).collect()
        };
        assert!(others(vec![end(4000), hit(10, 50)]).is_empty());
        assert_eq!(others(vec![end(100), hit(10, 200)]), [10]);
        let old = 10 * 86_400;
        assert_eq!(others(vec![hit(1, old), hit(2, 5000), hit(3, 50)]), [2]);
    }

    #[test]
    fn what_says_the_same_is_one_row() {
        let own = NotificationSettings::default();
        let day = 86_400;
        let mut some: Vec<Message> = (0..6)
            .map(|i| standing(10 + i, -21, 100 + i as i64 * day))
            .collect();
        some[5].to = vec![(2, "Mira Testpilot".into())];
        some.push(told(1, "WarDeclared", 1, 200));
        some.push(standing(30, 5, 300));
        some.last_mut().unwrap().short = "Standings increased".into();
        let some = all(some);
        let closed = lines(&some, &own, "");
        assert_eq!(closed, ["Today", "6 x", "1", "30"]);
        let asked = |open: &HashMap<u64, bool>| {
            let asked = Asked {
                own: &own,
                term: "",
                now: NOW,
                open,
                reading: None,
            };
            list(&some, &asked).lines
        };
        let Line::Similar(row) = asked(&HashMap::new())[1].clone() else {
            panic!("no group");
        };
        assert_eq!(row.says.as_deref(), Some("−0.021 each"));
        assert_eq!(since_words(row.since, NOW), "Since 14 December");
        assert_eq!((row.to.len(), row.ids.len()), (2, 6));
        // Opened, then with all of them.
        let open = |all| HashMap::from([(row.key, all)]);
        let wanted = ["Today", "6 x", "- 10", "- 11", "- 12", "+3", "1", "30"];
        assert_eq!(lines_open(&some, &own, "", &open(false)), wanted);
        assert_eq!(lines_open(&some, &own, "", &open(true)).len(), 10);
        // Two aren't many, and one may want them all.
        let two = all(vec![standing(1, -21, 1), standing(2, -21, 2)]);
        assert_eq!(lines(&two, &own, ""), ["Today", "1", "2"]);
        let each = NotificationSettings {
            grouped: false,
            ..own.clone()
        };
        assert_eq!(lines(&some, &each, "").len(), 8 + 6);
        // Amounts that differ add up.
        let three = [standing(1, -21, 1), standing(2, -4, 2), standing(3, -15, 3)];
        let three: Vec<Rc<Message>> = three.into_iter().map(Rc::new).collect();
        let three: Vec<&Rc<Message>> = three.iter().collect();
        assert_eq!(says(&three).as_deref(), Some("−0.04 in all"));
    }

    #[test]
    fn structures_handed_over_together_are_one_row() {
        let own = NotificationSettings::default();
        let given = |id: u64, to: &str, system: &str, ago: i64| {
            let mut message = told(id, "OwnershipTransferred", id, ago);
            message.name = Some(format!("Example Drill {id}"));
            message.what = Some("Athanor".into());
            message.system = eve_data::universe().find(system);
            message.new_owner = Some(to.into());
            message.more = vec![format!("To {to}").into(), "By Jorin Vask".into()];
            message
        };
        let (corp, raiders) = ("Example Corp", "Example Raiders");
        let some = vec![
            given(1, corp, "HED-GP", 60),
            standing(2, -21, 70),
            given(3, corp, "GE-8JV", 80),
            // Another corporation at the same time.
            given(4, raiders, "GE-8JV", 85),
            given(5, corp, "GE-8JV", 90),
            standing(6, -21, 95),
            given(7, raiders, "SV5-8N", 100),
            given(8, raiders, "HED-GP", 110),
            // Long before: another batch, and too few for a row.
            given(9, corp, "HED-GP", 3 * 3600),
            given(10, corp, "HED-GP", 3 * 3600 + 10),
        ];
        let messages = all(some.clone());
        let wanted = ["Today", "3 x", "2", "3 x", "6", "9", "10"];
        assert_eq!(lines(&messages, &own, ""), wanted);

        let row = |messages: &[Rc<Message>], open: &HashMap<u64, bool>| {
            let (term, now) = ("", NOW);
            let own = &own;
            let asked = Asked {
                own,
                term,
                now,
                open,
                reading: None,
            };
            list(messages, &asked).lines
        };
        let Line::Similar(batch) = row(&messages, &HashMap::new())[1].clone() else {
            panic!("no row of them");
        };
        assert_eq!(batch.given_to.as_deref(), Some(corp));
        assert_eq!(batch.says.as_deref(), Some("Athanor · By Jorin Vask"));
        let open = HashMap::from([(batch.key, false)]);
        let says = |line: &Line| match line {
            Line::Of { says, .. } => says.clone(),
            _ => None,
        };
        let each: Vec<Words> = row(&messages, &open).iter().filter_map(says).collect();
        let wanted = [
            "Example Drill 1 in HED-GP",
            "Example Drill 3 in GE-8JV",
            "Example Drill 5 in GE-8JV",
        ];
        assert_eq!(each, wanted);

        // One more of another type, and by somebody else: it stays open.
        let mut other = given(11, corp, "HED-GP", 30);
        other.what = Some("Astrahus".into());
        other.picture = Some(Picture::Item(35835));
        other.more[1] = "By Tess Arkin".into();
        let messages = all(some.into_iter().chain([other]).collect());
        let shown = row(&messages, &open);
        let Line::Similar(batch) = &shown[1] else {
            panic!("no row of them");
        };
        assert!(batch.open && batch.picture.is_none() && batch.says.is_none());
        let first = says(&shown[2]).unwrap();
        assert_eq!(
            first,
            "Example Drill 11 in HED-GP · Astrahus · By Tess Arkin"
        );
    }

    #[test]
    fn only_what_is_asked_for() {
        let mut own = NotificationSettings::default();
        let mut other = told(2, "InsurancePayoutMsg", 2, 20);
        other.to = vec![(2, "Mira Testpilot".into())];
        let some = all(vec![told(1, "WarDeclared", 1, 10), other]);
        assert_eq!(lines(&some, &own, "mira"), ["Today", "2"]);
        assert_eq!(lines(&some, &own, "example raiders"), ["Today", "1"]);
        assert!(lines(&some, &own, "nothing of it").is_empty());
        own.left_out = vec![Group::Wars];
        assert_eq!(lines(&some, &own, ""), ["Today", "2"]);
        assert_eq!(count_new(&some, &own, |_| true), 1);
        own.left_out.clear();
        own.left_out_types = vec!["InsurancePayoutMsg".into()];
        assert_eq!(lines(&some, &own, ""), ["Today", "1"]);
        own.left_out_types.clear();
        own.left_out_characters = vec![1];
        assert_eq!(lines(&some, &own, ""), ["Today", "2"]);
        // What isn't listed is counted for the filters all the same.
        let open = HashMap::new();
        let asked = Asked {
            own: &own,
            term: "",
            now: NOW,
            open: &open,
            reading: None,
        };
        let listed = list(&some, &asked);
        assert_eq!((listed.shown, listed.all), (1, 2));
        assert_eq!(listed.characters, HashMap::from([(1, 1), (2, 1)]));
        assert_eq!(listed.kinds[&(Group::Wars, "War declared".into())], 1);
    }

    #[test]
    fn how_long_it_takes_still() {
        let day = 86_400;
        for (secs, wanted) in [
            (day + 4 * 3600 + 59, "1d 4h"),
            (3 * 3600 + 120, "3h 2m"),
            (61, "2m"),
            (1, "1m"),
        ] {
            assert_eq!(left(secs), wanted);
        }
    }

    fn contract(id: u64, ago: i64) -> Message {
        let mut message = told(id, "ContractExpired", id, ago);
        (message.group, message.what) = (Group::Contracts, Some("Caracal".into()));
        message.more = vec!["14,000,000 ISK".into()];
        message
    }

    #[test]
    fn contracts_that_say_the_same_are_one_row_and_mails_never() {
        let own = NotificationSettings::default();
        let mail = |id| {
            let mut mail = told(id, "MailPersonal", 9, 60);
            (mail.group, mail.short) = (Group::Mail, "Hello".into());
            mail
        };
        let mut other = contract(4, 50);
        other.more = vec!["15,000,000 ISK".into()];
        let mut some: Vec<Message> = (1..4).map(|id| contract(id, id as i64)).collect();
        some.extend([other, mail(5), mail(6), mail(7)]);
        let some = all(some);
        assert_eq!(lines(&some, &own, ""), ["Today", "3 x", "4", "5", "6", "7"]);
        let same: Vec<&Rc<Message>> = some.iter().take(3).collect();
        assert_eq!(says(&same).unwrap(), "14,000,000 ISK each");
        assert_eq!(lines(&some, &own, "hello"), ["Today", "5", "6", "7"]);
    }

    #[test]
    fn a_mail_opens_under_its_row_whichever_is_first() {
        let mail = |id, ago| {
            let mut mail = told(id, "MailPersonal", id, ago);
            mail.group = Group::Mail;
            mail
        };
        let some = all(vec![mail(1, 60), mail(2, 120)]);
        for (newest_last, wanted) in [
            (false, ["Today", "1", "2", "text"]),
            (true, ["Today", "2", "text", "1"]),
        ] {
            let own = NotificationSettings {
                newest_last,
                ..NotificationSettings::default()
            };
            let asked = Asked {
                own: &own,
                term: "",
                now: NOW,
                open: &HashMap::new(),
                reading: Some((2, Reading::Gone)),
            };
            let listed = list(&some, &asked);
            let line = |line: &Line| match line {
                Line::One(m) => m.id.to_string(),
                Line::Text(..) => "text".into(),
                _ => "Today".into(),
            };
            let lines: Vec<String> = listed.lines.iter().map(line).collect();
            assert_eq!(lines, wanted);
        }
    }
}
