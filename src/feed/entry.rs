//! An entry of the feed: one thing that happened, and how it's put into
//! words.

use crate::alerts::engine::hostiles;
use crate::alerts::rules::Sees;
use crate::config::IntelKind;
use crate::eve_data::{self, types::Types, universe::Universe};
use crate::eve_notifications::message as eve;
use crate::intel::source::Source;
use crate::intel::state::{Dated, Found};
use crate::intel::website::{judged, Count, Sides};
use crate::map::intel::{self, friendly};
use crate::notifications::{Notification, Origin};
use crate::standings::Standings;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// What it's about, for its icon, and to choose which are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Intel,
    /// Nobody said a word of it: it's from zKillboard.
    Kill,
    Chat,
    /// It happened to one of my characters.
    Own,
    /// EVE notified my characters of it.
    Eve,
    /// A sovereignty timer that an alert asked for.
    Sovereignty,
    /// Dopamisk saw somebody in my own client.
    Threat,
    /// Dopamisk says it of itself.
    Dopamisk,
    /// An intel watcher saw Local change.
    Watcher,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Tells it from the others, as long as Dopamisk runs.
    #[serde(skip)]
    pub id: u64,
    /// When it was last told of, Unix time.
    pub time: i64,
    /// When it was first.
    pub began: i64,
    /// Where, by its index in the universe.
    #[serde(with = "crate::eve_data::by_id::maybe")]
    pub system: Option<usize>,
    /// The alerts that ask for what was told here, in their sentences, and
    /// when the last of it was: whether they said so or were resting.
    pub alerts: Vec<String>,
    pub alerted: Option<i64>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum What {
    Intel(Intel),
    /// What an alert was for, if that isn't intel.
    Note(Box<Notification>),
    Threat(Box<Threat>),
    /// Never on disk: EVE tells of it again.
    #[serde(skip)]
    Eve(Rc<eve::Message>),
    Dopamisk {
        title: String,
        text: String,
        /// An intel website to log in to again, by its source's ID.
        website: Option<String>,
    },
    Watch(Box<Watched>),
}

/// What an intel watcher saw change in a system's Local: only what it said,
/// with the names looked up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watched {
    /// The watcher, by its name.
    pub watcher: String,
    /// Hostiles are there, some joined, it's clear again, or blind.
    pub change: Sees,
    /// The hostiles there now, and those of them who came, by name.
    pub there: Vec<Found>,
    pub came: Vec<Found>,
    /// How many came to those who were there, and how many left.
    pub joined: u32,
    pub left: u32,
    /// What the website says those pilots are, until EVE does.
    pub said: Sides,
}

impl Watched {
    fn said(&self, who: &Standings) -> Said {
        let rest = match self.change {
            Sees::Clear | Sees::Blind => Vec::new(),
            _ => names(self.in_order()),
        };
        let mut said = Said::new(self.first(who), rest);
        if self.is_hostile() {
            said.mood = Mood::Hostiles;
        }
        said
    }

    /// What changed, before who's there: "1 red, 3 neutrals in Local, 1
    /// joined:", or "1 left, 2 neutrals in Local:". Reds and neutrals by EVE's flags, or as the website said
    /// until EVE does; hostiles if neither said.
    pub fn first(&self, who: &Standings) -> String {
        let sides = judged(&self.there, &self.said, who);
        let there = Count::of(&self.there, &sides).said();
        let there = there.unwrap_or_else(|| "0 hostiles".into());
        // Who they are follows, if anybody's named.
        let colon = if self.is_named() { ":" } else { "" };
        let left = match self.left {
            0 => String::new(),
            n => format!("{n} left, "),
        };
        match self.change {
            Sees::Clear => "No hostiles in Local any more".into(),
            Sees::Blind => {
                let minutes = crate::intel::website::BLIND / 60;
                format!("Not read for {minutes} minutes")
            }
            Sees::Joins => {
                format!("{left}{there} in Local, {} joined{colon}", self.joined)
            }
            Sees::Hostiles | Sees::AtLeast => format!("{left}{there} in Local{colon}"),
        }
    }

    /// Whether hostiles are there.
    pub fn is_hostile(&self) -> bool {
        let hostile = matches!(self.change, Sees::Hostiles | Sees::Joins | Sees::AtLeast);
        hostile && hostiles(&self.there) > 0
    }

    /// Who's there, those who just came first; nothing if none is named,
    /// as the count says it all.
    pub fn in_order(&self) -> impl Iterator<Item = &Found> {
        let named = self.is_named();
        let came = |f: &&Found| self.came.iter().any(|c| c == *f);
        let there = self.there.iter().filter(move |f| !came(f));
        self.came.iter().chain(there).filter(move |_| named)
    }

    fn is_named(&self) -> bool {
        self.there.iter().any(|f| matches!(f, Found::Pilot { .. }))
    }
}

/// Pilots by their names, with the ship they fly if it was said, and how
/// many others.
fn names<'a>(found: impl Iterator<Item = &'a Found>) -> Vec<String> {
    let types = eve_data::types();
    let mut others = 0;
    let mut names: Vec<String> = Vec::new();
    for found in found {
        match found {
            Found::Pilot { name, ship, .. } => {
                let ship = ship.and_then(|s| types.get(s)).map(|t| t.name.as_str());
                names.push(match ship {
                    Some(ship) => format!("{name} · {ship}"),
                    None => name.clone(),
                });
            }
            Found::Others(n) => others += n,
            _ => {}
        }
    }
    if others > 0 {
        names.push(format!("+{others}"));
    }
    names
}

/// What goes on in a system, however many tell of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Intel {
    /// The system was said to be clear, of what the entry before has.
    pub clear: bool,
    /// The last message about it. None while it's only known from kills.
    pub message: Option<Message>,
    pub(super) found: Vec<Dated>,
}

impl Intel {
    fn sources(&self) -> Vec<Source> {
        let mut all: Vec<Source> = Vec::new();
        let said = self.message.iter().map(|m| Source::channel(&m.channel));
        let mentions = self.found.iter().flat_map(|d| &d.mentions);
        for source in said.chain(mentions.map(|m| m.by.clone())) {
            if !all.contains(&source) {
                all.push(source);
            }
        }
        all
    }
}

/// Said by a stranger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub time: i64,
    pub author: String,
    pub channel: String,
    pub text: String,
}

/// Who was seen in my own client, in Local or on the overview, when an
/// alert went off for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Threat {
    /// The alerts that went off for them, by their numbers, the last one
    /// last. They begin again with Dopamisk.
    #[serde(skip)]
    pub alerts: Vec<u64>,
    /// Who they are was found out for the last one.
    pub identified: bool,
    /// How many it told of, in words: "2 entries on Combat".
    pub counted: String,
    /// What its notification says by now, with who they are as far as it's
    /// known. Its `own` is whose client it was.
    pub note: Notification,
}

/// What an entry says.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// How many, or what there is when nobody said.
    pub first: String,
    /// How many are friendly, beside how many hostiles there are.
    pub friendly: Option<String>,
    /// The rest, what matters the most first.
    pub rest: Vec<String>,
    pub mood: Mood,
}

/// What its colour says as well.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Plain,
    /// How many hostiles there are.
    Hostiles,
    /// Nobody's there but friends.
    Friends,
    /// A friend lost something.
    Loss,
}

impl Said {
    fn new(first: impl Into<String>, rest: Vec<String>) -> Said {
        Said {
            first: first.into(),
            friendly: None,
            rest,
            mood: Mood::Plain,
        }
    }
}

/// How long an entry is listed, in seconds, and one of EVE's.
pub(super) const LASTS: i64 = 3600;
pub(super) const EVE_LASTS: i64 = 86_400;

impl Entry {
    /// Whether it's as old as it's listed for. What an alert asked for is
    /// listed for longer.
    pub fn is_old(&self, now: i64) -> bool {
        let lasts = match self.kind() {
            Kind::Eve => EVE_LASTS,
            _ => LASTS,
        };
        now - self.time >= lasts
    }

    pub fn kind(&self) -> Kind {
        match &self.what {
            What::Intel(i) if i.message.is_none() && !i.clear => Kind::Kill,
            What::Intel(_) => Kind::Intel,
            What::Note(note) => match note.origin {
                Origin::Intel | Origin::Website => Kind::Intel,
                Origin::Kill => Kind::Kill,
                Origin::Chat => Kind::Chat,
                Origin::Game => Kind::Own,
                Origin::Local | Origin::Grid => Kind::Threat,
                Origin::Eve => Kind::Eve,
                Origin::Sovereignty => Kind::Sovereignty,
                Origin::Dopamisk => Kind::Dopamisk,
            },
            What::Threat(_) => Kind::Threat,
            What::Eve(_) => Kind::Eve,
            What::Dopamisk { .. } => Kind::Dopamisk,
            What::Watch(_) => Kind::Watcher,
        }
    }

    /// A system was said to be clear.
    pub fn is_clear(&self) -> bool {
        matches!(&self.what, What::Intel(i) if i.clear)
    }

    /// Who told of it.
    pub fn sources(&self) -> Vec<Source> {
        let kind = match &self.what {
            What::Intel(intel) => return intel.sources(),
            What::Note(note) => return vec![note.source()],
            What::Watch(watched) => return vec![Source::website(&watched.watcher)],
            What::Threat(_) => IntelKind::Threats,
            What::Eve(_) => IntelKind::EveNotifications,
            What::Dopamisk { .. } => IntelKind::Dopamisk,
        };
        vec![Source::Kind(kind)]
    }

    /// The same, of what those who are `shown` told, if they told any.
    pub fn told_by(&self, shown: impl Fn(&Source) -> bool) -> Option<Entry> {
        let sources = self.sources();
        if !sources.iter().any(&shown) {
            return None;
        }
        let mut entry = self.clone();
        if let What::Intel(intel) = &mut entry.what {
            intel
                .found
                .retain(|d| d.mentions.iter().any(|m| shown(&m.by)));
            let hidden = |m: &mut Message| !shown(&Source::channel(&m.channel));
            intel.message.take_if(hidden);
        }
        Some(entry)
    }

    /// It puts one of my characters, or a structure, in danger.
    pub fn is_danger(&self, who: &Standings) -> bool {
        match &self.what {
            What::Note(note) => note.own.as_ref().is_some_and(|own| own.danger),
            What::Threat(_) => !self.only_friends(who),
            What::Eve(message) => message.danger,
            _ => false,
        }
    }

    /// Who and what it's about, also what's gone since.
    fn found(&self) -> Vec<&Found> {
        match &self.what {
            What::Intel(i) => i.found.iter().map(|d| &d.found).collect(),
            What::Threat(threat) => threat.note.found.iter().collect(),
            What::Watch(watched) => watched.there.iter().collect(),
            _ => Vec::new(),
        }
    }

    pub fn pilots(&self) -> impl Iterator<Item = u64> + '_ {
        self.found().into_iter().filter_map(|found| match found {
            Found::Pilot { id, .. } => Some(*id),
            _ => None,
        })
    }

    /// Only friends are there, and nothing happened to them: no news.
    pub fn only_friends(&self, who: &Standings) -> bool {
        match &self.what {
            What::Intel(i) => {
                let there = i.found.iter().filter(|d| d.cleared.is_none());
                who.only_friends(there.map(|d| &d.found))
            }
            What::Threat(threat) => who.only_friends(threat.note.found.iter()),
            _ => false,
        }
    }

    /// Where it is: the system, or what stands for one.
    pub fn place(&self, data: &Universe) -> String {
        match (&self.what, self.system) {
            (_, Some(system)) => data.systems[system].name.clone(),
            (What::Note(note), None) => {
                let own = note.own.as_ref().map(|own| own.character.clone());
                own.or_else(|| note.channel.clone()).unwrap_or_default()
            }
            (What::Threat(threat), None) => threat.character().to_string(),
            (What::Eve(message), None) => message.owner().unwrap_or("EVE").into(),
            (What::Dopamisk { .. }, None) => "Dopamisk".into(),
            (What::Intel(_) | What::Watch(_), None) => String::new(),
        }
    }

    pub fn said(&self, data: &Universe, types: &Types, who: &Standings) -> Said {
        match &self.what {
            What::Intel(i) if self.kind() == Kind::Kill => killed(&i.found, data, types, who),
            What::Intel(i) => {
                let (crowd, mut rest) = intel::Intel::summary(&i.found, data, types, who);
                let first = match (i.clear, crowd.said()) {
                    (true, _) => "Reported clear".into(),
                    (_, Some(count)) => count,
                    (_, None) if !rest.is_empty() => {
                        // A camp, before the friends seen there.
                        let other = |said: &String| !said.ends_with("(friendly)");
                        rest.remove(rest.iter().position(other).unwrap_or(0))
                    }
                    (_, None) => "Intel".into(),
                };
                let mut said = Said::new(first, rest);
                if !i.clear && crowd.hostiles > 0 {
                    said.mood = Mood::Hostiles;
                    said.friendly = crowd.friendly();
                } else if !i.clear && crowd.is_friends() {
                    said.mood = Mood::Friends;
                }
                said
            }
            What::Note(note) => noted(note, self.system.is_some()),
            What::Threat(threat) => threat.said(data, types, who),
            What::Eve(message) => Said::new(message.short.clone(), message.facts(who)),
            What::Dopamisk { title, text, .. } => Said::new(title, vec![text.clone()]),
            What::Watch(watched) => watched.said(who),
        }
    }

    /// All that's known of it, as a notification has it.
    pub fn details(&self, who: &Standings) -> Notification {
        let mut note = match &self.what {
            What::Intel(i) => {
                let there = i.found.iter().filter(|d| d.cleared.is_none());
                let found: Vec<Found> = there.map(|d| d.found.clone()).collect();
                let last = found.iter().rev().find_map(|f| match f {
                    Found::Kill { id, lost, victim } => Some((*id, *lost, victim)),
                    _ => None,
                });
                match &i.message {
                    Some(said) => Notification {
                        author: Some(said.author.clone()),
                        channel: Some(said.channel.clone()),
                        found,
                        ..Notification::new(self.time, Origin::Intel, said.text.clone())
                    },
                    None => {
                        let kill = last.map(|(id, ..)| id);
                        let text = last.map_or(String::new(), |(_, lost, victim)| {
                            let ship = eve_data::types().get(lost);
                            lost_by(
                                ship.map(|t| t.name.as_str()),
                                victim.as_ref().map(|v| v.1.as_str()),
                            )
                        });
                        Notification {
                            kill,
                            found,
                            ..Notification::new(self.time, Origin::Kill, text)
                        }
                    }
                }
            }
            What::Note(note) => (**note).clone(),
            What::Threat(threat) => threat.note.clone(),
            What::Eve(message) => Notification {
                eve: vec![message.clone()],
                facts: message.rows(who),
                ..Notification::new(self.time, Origin::Eve, message.words(who))
            },
            What::Dopamisk { text, .. } => {
                Notification::new(self.time, Origin::Dopamisk, text.clone())
            }
            What::Watch(watched) => {
                let said = watched.said(who);
                let text = [said.first.trim_end_matches(':').to_string()]
                    .into_iter()
                    .chain(said.rest)
                    .collect::<Vec<_>>()
                    .join(" ");
                Notification {
                    channel: Some(watched.watcher.clone()),
                    found: watched.there.clone(),
                    ..Notification::new(self.time, Origin::Website, text)
                }
            }
        };
        let systems = &eve_data::universe().systems;
        note.system = self.system.map(|s| systems[s].id);
        note.place = match &self.what {
            What::Threat(threat) => Some(threat.seen()),
            _ => None,
        };
        note.because.clone_from(&self.alerts);
        note.tidied()
    }
}

impl Threat {
    /// My character, whose client it was.
    fn character(&self) -> &str {
        let own = self.note.own.as_ref();
        own.map_or("", |own| own.character.as_str())
    }

    /// Where, and by whom.
    fn seen(&self) -> String {
        match self.note.origin {
            Origin::Local => format!("In Local, by {}", self.character()),
            _ => format!("On grid with {}", self.character()),
        }
    }

    fn said(&self, data: &Universe, types: &Types, who: &Standings) -> Said {
        let dated = |found: &Found| Dated::new(self.note.time, found.clone());
        let found: Vec<Dated> = self.note.found.iter().map(dated).collect();
        let (crowd, mut rest) = intel::Intel::summary(&found, data, types, who);
        rest.push(format!("Seen by {}'s client", self.character()));
        // Where they were seen is on the second line: the first has no room
        // for it where the Intel window is narrow.
        let (counted, tab) = match self.counted.split_once(" on ") {
            Some((counted, tab)) => (counted, Some(tab)),
            None => (self.counted.as_str(), None),
        };
        let place = match self.note.origin {
            Origin::Local => Some("In Local".to_string()),
            _ => tab.map(|tab| format!("On {tab}")),
        };
        rest.splice(0..0, place);
        // On the overview anything is counted, rats too: that stays as it was
        // told.
        let is_local = self.note.origin == Origin::Local;
        let friends = is_local && crowd.is_friends();
        let said = crowd.said().filter(|_| is_local);
        Said {
            friendly: crowd.friendly().filter(|_| !friends),
            mood: match is_local {
                true if friends => Mood::Friends,
                true => Mood::Hostiles,
                false => Mood::Plain,
            },
            ..Said::new(said.unwrap_or_else(|| counted.into()), rest)
        }
    }

    /// Both are of the same Local, or of the same character's overview.
    pub(super) fn is_where(&self, note: &Notification) -> bool {
        let one_local = note.origin == Origin::Local && note.system.is_some();
        (self.note.origin, self.note.system) == (note.origin, note.system)
            && (one_local || self.note.own == note.own)
    }

    /// Those `known` of an alert before are still there, as far as they're
    /// not more than were counted since, until it's read anew.
    pub(super) fn keep(&mut self, known: &Notification) {
        let note = &mut self.note;
        if note.origin != Origin::Local {
            if !known.found.is_empty() {
                note.found.clone_from(&known.found);
                note.text.clone_from(&known.text);
            }
            return;
        }
        let count = |f: &Found| match f {
            Found::Others(n) => *n,
            _ => u32::from(f.is_pilot()),
        };
        let all: u32 = note.found.iter().map(count).sum();
        let named = known.found.iter().filter(|f| f.is_pilot());
        let mut found: Vec<Found> = named.take(all as usize).cloned().collect();
        if found.is_empty() {
            return;
        }
        let names = found.iter().filter_map(|f| match f {
            Found::Pilot { name, .. } => Some(name.clone()),
            _ => None,
        });
        let others = all - found.len() as u32;
        let more = (others > 0).then(|| format!("{others} more"));
        note.text = names.chain(more).collect::<Vec<_>>().join(", ");
        if others > 0 {
            found.push(Found::Others(others));
        }
        note.found = found;
    }
}

/// "Loki of Ana Prime destroyed".
pub fn lost_by(ship: Option<&str>, victim: Option<&str>) -> String {
    let ship = ship.unwrap_or("Ship");
    match victim {
        Some(victim) => format!("{ship} of {victim} destroyed"),
        None => format!("{ship} destroyed"),
    }
}

/// What was lost, then those who did it.
fn killed(found: &[Dated], data: &Universe, types: &Types, who: &Standings) -> Said {
    let is_kill = |d: &&Dated| matches!(d.found, Found::Kill { .. });
    let lost = found.iter().filter_map(|d| match &d.found {
        Found::Kill { lost, victim, .. } => {
            let friend = victim.as_ref().is_some_and(|(id, _)| who.is_friend(*id));
            Some((friend, types.get(*lost).map_or("Ship", |t| t.name.as_str())))
        }
        _ => None,
    });
    let lost: Vec<(bool, &str)> = lost.collect();
    let others: Vec<Dated> = found.iter().filter(|d| !is_kill(d)).cloned().collect();
    let (_, rest) = intel::Intel::summary(&others, data, types, who);
    let losses = lost.iter().filter(|(friend, _)| *friend).count();
    let what = match (lost.len() - losses, losses) {
        (1, 0) => "Kill".into(),
        (0, 1) => "Loss".into(),
        (n, 0) => format!("{n} kills"),
        (0, n) => format!("{n} losses"),
        (kills, losses) => {
            let s = |n, one: &str, many: &str| if n == 1 { one.to_string() } else { many.into() };
            let kills = format!("{kills} {}", s(kills, "kill", "kills"));
            format!("{kills}, {losses} {}", s(losses, "loss", "losses"))
        }
    };
    let all_alike = losses == 0 || losses == lost.len();
    let names = lost
        .iter()
        .map(|&(friend, name)| friendly(name, friend && !all_alike));
    let first = format!("{what}: {}", names.collect::<Vec<_>>().join(", "));
    Said {
        mood: match losses {
            0 => Mood::Plain,
            _ => Mood::Loss,
        },
        ..Said::new(first, rest)
    }
}

/// A chat message, or what happened to my character, who's named below if
/// it's known where they are.
fn noted(note: &Notification, in_system: bool) -> Said {
    let Some(own) = &note.own else {
        return match &note.author {
            Some(author) => {
                let said = format!("“{}”", note.text);
                Said::new(format!("{author} said"), vec![said])
            }
            None => Said::new(note.title.clone(), vec![note.text.clone()]),
        };
    };
    // "Ana Prime is attacked" is said of whom it happened to already.
    let title = note.title.strip_prefix(own.character.as_str());
    let title = title.map_or(note.title.as_str(), |t| t.trim_start());
    let title = capital(title.strip_prefix("is ").unwrap_or(title));
    let rest = match in_system {
        false => vec![note.text.clone()],
        true => vec![own.character.clone(), small(&note.text)],
    };
    Said::new(title, rest)
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// Within a sentence, if it starts with a word that isn't a name.
fn small(text: &str) -> String {
    const WORDS: [&str; 4] = ["By ", "With ", "Too ", "Last "];
    match WORDS.iter().any(|word| text.starts_with(word)) {
        true => text[..1].to_lowercase() + &text[1..],
        false => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{types, universe};
    use crate::notifications::Own;

    fn entry(what: What, system: Option<usize>) -> Entry {
        Entry {
            id: 1,
            time: 100,
            began: 100,
            system,
            alerts: Vec::new(),
            alerted: None,
            what,
        }
    }

    /// Where, what and the rest, on two lines.
    fn lines(entry: &Entry) -> [String; 2] {
        let Said { first, rest, .. } = entry.said(universe(), types(), &Standings::default());
        let place = entry.place(universe());
        [format!("{place} {first}"), rest.join(", ")]
    }

    fn own(title: &str, text: &str) -> What {
        What::Note(Box::new(Notification {
            title: title.into(),
            own: Some(Own {
                character: "Mira Testpilot".into(),
                danger: true,
            }),
            ..Notification::new(100, Origin::Game, text)
        }))
    }

    #[test]
    fn says_what_happened_to_my_character() {
        let jita = universe().find("Jita");
        let hit = own("Mira Testpilot is warp scrambled", "By Jorin Vask");
        let there = entry(hit.clone(), jita);
        assert_eq!(
            lines(&there),
            ["Jita Warp scrambled", "Mira Testpilot, by Jorin Vask"]
        );
        assert!(there.is_danger(&Standings::default()) && there.kind() == Kind::Own);
        // Nobody knows where they are.
        let lost = entry(hit, None);
        assert_eq!(
            lines(&lost),
            ["Mira Testpilot Warp scrambled", "By Jorin Vask"]
        );
        // A name stays as it is.
        let mined = own(
            "Mira Testpilot depleted an asteroid",
            "Strip Miner I stopped",
        );
        assert_eq!(
            lines(&entry(mined, jita)),
            [
                "Jita Depleted an asteroid",
                "Mira Testpilot, Strip Miner I stopped"
            ]
        );
    }

    #[test]
    fn says_who_wrote_where() {
        let said = What::Note(Box::new(Notification {
            title: "Dallan Roe in Example Fleet".into(),
            author: Some("Dallan Roe".into()),
            channel: Some("Example Fleet".into()),
            ..Notification::new(100, Origin::Chat, "need two logi")
        }));
        let said = entry(said, None);
        assert_eq!(
            lines(&said),
            ["Example Fleet Dallan Roe said", "“need two logi”"]
        );
        assert_eq!(said.kind(), Kind::Chat);
    }

    #[test]
    fn says_who_was_seen() {
        use crate::standings::tests::{ana_and, FOE, FRIEND};
        let jita = universe().find("Jita");
        let pilot = |id, ship| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship,
        };
        let threat = |origin, counted: &str, found: Vec<Found>| {
            let note = Notification {
                found,
                own: Some(Own {
                    character: "Mira Testpilot".into(),
                    danger: true,
                }),
                ..Notification::new(100, origin, "")
            };
            let counted = counted.into();
            What::Threat(Box::new(Threat {
                alerts: vec![1],
                identified: false,
                counted,
                note,
            }))
        };
        let by = "Seen by Mira Testpilot's client";
        let three = threat(Origin::Local, "3 hostiles", vec![Found::Others(3)]);
        assert_eq!(
            lines(&entry(three.clone(), jita)),
            ["Jita 3 hostiles".into(), format!("In Local, {by}")]
        );
        // Nobody knows where they are.
        assert_eq!(
            lines(&entry(three.clone(), None))[0],
            "Mira Testpilot 3 hostiles"
        );
        let place = entry(three, None).details(&Standings::default()).place;
        assert_eq!(place.as_deref(), Some("In Local, by Mira Testpilot"));
        // On the overview they may be rats, which only its words say.
        let two = threat(Origin::Grid, "2 entries on Combat", vec![]);
        assert_eq!(
            lines(&entry(two, jita)),
            ["Jita 2 entries".into(), format!("On Combat, {by}")]
        );
        let sabre = types().ship("Sabre").unwrap().id;
        let found = vec![
            pilot(FOE, Some(sabre)),
            Found::Others(1),
            Found::Ship {
                ship: sabre,
                count: 1,
            },
        ];
        let known = entry(threat(Origin::Grid, "2 entries on Combat", found), jita);
        assert_eq!(lines(&known)[0], "Jita 2 entries");
        assert_eq!(
            lines(&known)[1],
            format!("On Combat, Sabre, Pilot 20 +1, {by}")
        );
        assert_eq!(known.pilots().collect::<Vec<_>>(), [FOE]);
        let place = known.details(&Standings::default()).place;
        assert_eq!(place.as_deref(), Some("On grid with Mira Testpilot"));
        let friend = vec![pilot(FRIEND, None)];
        let friend = entry(threat(Origin::Grid, "2 entries on Combat", friend), jita);
        let friend = friend.said(universe(), types(), &ana_and());
        assert_eq!(
            (&*friend.first, &*friend.rest[0]),
            ("2 entries", "On Combat")
        );
        assert_eq!(friend.friendly.as_deref(), Some("1 friendly"));
        // The game's flags may not know who's a friend.
        let local = |found| {
            let entry = entry(threat(Origin::Local, "2 hostiles", found), jita);
            let said = entry.said(universe(), types(), &ana_and());
            (said, entry.is_danger(&ana_and()))
        };
        let (both, danger) = local(vec![pilot(FRIEND, None), pilot(FOE, None)]);
        assert_eq!(both.first, "1 hostile");
        assert_eq!(both.friendly.as_deref(), Some("1 friendly"));
        assert_eq!(
            both.rest[..2],
            ["In Local", "Pilot 20, Pilot 10 (friendly)"]
        );
        assert!(both.mood == Mood::Hostiles && danger);
        let (friends, danger) = local(vec![pilot(FRIEND, None)]);
        assert_eq!(friends.first, "Only friends");
        assert!(friends.mood == Mood::Friends && friends.friendly.is_none() && !danger);
    }

    #[test]
    fn the_details_say_who_asked() {
        let mut clear = entry(
            What::Intel(Intel {
                clear: true,
                message: Some(Message {
                    time: 100,
                    author: "Scout\u{202e}".into(),
                    channel: "test.intel".into(),
                    text: "Jita  clr".into(),
                }),
                found: Vec::new(),
            }),
            universe().find("Jita"),
        );
        clear.alerts = vec!["When somebody's there".into()];
        let note = clear.details(&Standings::default());
        assert_eq!(note.text, "Jita clr");
        assert_eq!(note.author.as_deref(), Some("Scout"));
        assert_eq!(note.system, Some(30_000_142));
        assert_eq!(note.because, clear.alerts);
        assert!(clear.is_clear() && clear.kind() == Kind::Intel);
    }

    #[test]
    fn says_who_is_a_friend_and_who_lost() {
        use crate::standings::tests::{ana_and, FOE, FRIEND};
        let loki = types().ship("Loki").unwrap().id;
        let pilot = |id| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let kill = |id, victim| Found::Kill {
            id,
            lost: loki,
            victim: Some((victim, "Tess".into())),
        };
        let said = |message: bool, found: Vec<Found>| {
            let message = message.then(|| Message {
                time: 100,
                author: "Scout".into(),
                channel: "test.intel".into(),
                text: String::new(),
            });
            let found = found.into_iter().map(|found| Dated::new(100, found));
            let intel = Intel {
                clear: false,
                message,
                found: found.collect(),
            };
            let entry = entry(What::Intel(intel), universe().find("Jita"));
            let who = ana_and();
            let said = entry.said(universe(), types(), &who);
            (said, entry.only_friends(&who))
        };
        let (both, only) = said(true, vec![pilot(FRIEND), pilot(FOE)]);
        assert_eq!(both.first, "1 hostile");
        assert_eq!(both.friendly.as_deref(), Some("1 friendly"));
        assert_eq!(both.rest, ["Pilot 20, Pilot 10 (friendly)"]);
        assert!(both.mood == Mood::Hostiles && !only);
        let (friends, only) = said(true, vec![pilot(FRIEND)]);
        assert_eq!(friends.first, "Only friends");
        assert!(friends.mood == Mood::Friends && only);
        assert_eq!(friends.friendly, None, "said already");
        let (loss, only) = said(false, vec![kill(1, FRIEND), pilot(FOE)]);
        assert_eq!(loss.first, "Loss: Loki");
        assert!(loss.mood == Mood::Loss && !only);
        let (mixed, _) = said(false, vec![kill(1, FRIEND), kill(2, FOE)]);
        assert_eq!(mixed.first, "1 kill, 1 loss: Loki (friendly), Loki");
    }
}
