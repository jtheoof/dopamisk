//! What a notification is: something to tell the player, wherever it's
//! from. No widgets here, and nothing about what made one: the alerts are
//! the first to.
//!
//! What's in one may be a stranger's (a chat message, a pilot's name): it's
//! made of plain text only, tidied by [`Notification::tidied`], and of
//! numbers, which are all that a link is made from.

pub mod card;
pub mod copied;
#[cfg(unix)]
pub mod sighted;

use crate::clock::{ago, LocalTime};
use crate::config::IntelKind;
use crate::eve_data;
use crate::eve_notifications::kinds::Group;
use crate::eve_notifications::message::Message;
use crate::eve_notifications::words::Words;
use crate::intel::source::Source;
use crate::intel::state::Found;
use crate::sovereignty::timer::Told;
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// The longest title, and the longest text on a card, in characters.
const LONGEST: usize = 240;
/// The longest text in the details. EVE's own chat stops well before it.
const LONGEST_TEXT: usize = 1000;
/// The most reasons given.
const REASONS: usize = 5;

/// Where it's from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    /// Said in an intel channel.
    Intel,
    /// Read on an intel website, whose name is the channel.
    Website,
    /// Seen on zKillboard.
    Kill,
    /// Said in any other chat.
    Chat,
    /// Happened to one of my characters.
    Game,
    /// Seen in Local, by its hostile flag.
    #[cfg_attr(not(unix), allow(dead_code))]
    Local,
    /// Seen on the overview.
    #[cfg_attr(not(unix), allow(dead_code))]
    Grid,
    /// EVE notified one of my characters of it.
    Eve,
    /// Of a sovereignty timer, from EVE's public API.
    Sovereignty,
    /// Dopamisk says something of itself.
    Dopamisk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    /// When it happened or was said, in Unix time.
    pub time: i64,
    pub origin: Origin,
    pub title: String,
    /// "2 jumps from Ana Prime", as it was then.
    pub place: Option<String>,
    /// Who or what that is, for the way there on its card.
    pub nearest: Option<Nearest>,
    /// What was said or happened, all of it.
    pub text: String,
    pub author: Option<String>,
    pub channel: Option<String>,
    /// The system it's about, by its EVE ID.
    pub system: Option<u32>,
    /// The kill it's about, by zKillboard's ID.
    pub kill: Option<u64>,
    /// What's there, for intel and kills: their cards draw it.
    pub found: Vec<Found>,
    /// Those of them the player chose by name or kind: they're why it came.
    pub asked: Vec<Found>,
    /// What the player asked to be told, a sentence each.
    pub because: Vec<String>,
    /// Which of my characters it happened to, or whose client it was seen in.
    pub own: Option<Own>,
    /// What EVE notified of, if it did: one, or several that are counted.
    #[serde(skip)]
    pub eve: Vec<Rc<Message>>,
    /// What's known of that, each with what it is in Title Case.
    #[serde(skip)]
    pub facts: Vec<(&'static str, String)>,
    /// Good news, such as a system that's clear again: it mustn't look like a
    /// threat.
    pub good: bool,
    /// An intel website to log in to again, by its source's ID: the card
    /// leads there.
    pub website: Option<String>,
    /// How many are on grid for all that's known, without the rats.
    pub on_grid: Option<u32>,
    /// What it says of sovereignty timers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contested: Option<Told>,
}

/// The nearest of my characters to what a notification is about, or the
/// system an alert asked about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nearest {
    pub name: String,
    /// Where they are, by its index.
    #[serde(with = "crate::eve_data::by_id")]
    pub system: usize,
    pub character: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub character: String,
    /// They may lose their ship.
    pub danger: bool,
}

impl Notification {
    /// A system is clear again.
    pub fn is_clear(&self) -> bool {
        self.good && matches!(self.origin, Origin::Intel | Origin::Website)
    }

    /// Who told of it.
    pub fn source(&self) -> Source {
        Source::Kind(match self.origin {
            Origin::Intel => match &self.channel {
                Some(channel) => return Source::channel(channel),
                None => IntelKind::OtherChats,
            },
            Origin::Website => {
                let name = self.channel.as_deref().unwrap_or_default();
                return Source::Website(name.into());
            }
            Origin::Chat => IntelKind::OtherChats,
            Origin::Eve => IntelKind::EveNotifications,
            Origin::Sovereignty => IntelKind::Sovereignty,
            Origin::Dopamisk => IntelKind::Dopamisk,
            Origin::Kill => IntelKind::ZKillboard,
            Origin::Game | Origin::Local | Origin::Grid => IntelKind::Threats,
        })
    }

    pub fn new(time: i64, origin: Origin, text: impl Into<String>) -> Self {
        Notification {
            time,
            origin,
            title: String::new(),
            place: None,
            nearest: None,
            text: text.into(),
            author: None,
            channel: None,
            system: None,
            kill: None,
            found: Vec::new(),
            asked: Vec::new(),
            because: Vec::new(),
            own: None,
            eve: Vec::new(),
            facts: Vec::new(),
            good: false,
            website: None,
            on_grid: None,
            contested: None,
        }
    }

    /// With every text on one line, not too long, and without characters
    /// that don't show.
    pub fn tidied(mut self) -> Self {
        for text in [&mut self.place, &mut self.author, &mut self.channel] {
            *text = text.as_ref().map(|t| tidy(t, LONGEST));
        }
        self.title = tidy(&self.title, LONGEST);
        self.text = tidy(&self.text, LONGEST_TEXT);
        for found in self.found.iter_mut().chain(&mut self.asked) {
            match found {
                Found::Pilot { name, .. } => *name = tidy(name, LONGEST),
                Found::Kill {
                    victim: Some((_, name)),
                    ..
                } => *name = tidy(name, LONGEST),
                _ => {}
            }
        }
        self.because.truncate(REASONS);
        for reason in &mut self.because {
            *reason = self::reason(reason);
        }
        self
    }

    /// What's under the title at first: where it is, then what was said.
    /// Before that, how old it is, if it's late by nature.
    pub fn lines(&self, now: i64) -> Vec<String> {
        let said = match (&self.author, self.origin) {
            // A chat message's author is in the title.
            (Some(author), Origin::Intel) => format!("{author}: {}", self.text),
            _ => self.text.clone(),
        };
        let said = (!said.is_empty()).then(|| tidy(&said, LONGEST));
        let age = match self.eve.len() {
            1 => Some(format!("{} ago", ago(now - self.time))),
            _ => None,
        };
        let place = match (age, self.place.clone()) {
            // It goes on: "8m ago, in Ana Prime's system".
            (Some(age), Some(mut place)) => {
                if let Some(first) = place.get_mut(..1) {
                    first.make_ascii_lowercase();
                }
                Some(format!("{age}, {place}"))
            }
            (age, place) => age.or(place),
        };
        place.into_iter().chain(said).collect()
    }

    /// The title and the lines as the desktop gets them. It may keep them, and
    /// another program sends them: nothing of a mail or a contract is in them.
    pub fn on_desktop(&self, now: i64) -> (String, String) {
        let title = match &self.eve[..] {
            [one] if one.group == Group::Mail => "New mail".into(),
            // "Contract accepted".
            [one] if one.group == Group::Contracts => one.short.clone(),
            _ => return (self.title.clone(), self.lines(now).join("\n")),
        };
        (title, "It's in Notifications.".into())
    }

    /// What was said or happened, for the details: without what
    /// [`Notification::details`] has in rows of their own.
    pub fn said(&self) -> String {
        match &self.eve[..] {
            [one] if !one.unread => Words::join(one.more.iter().cloned(), ". ").to_string(),
            _ => self.text.clone(),
        }
    }

    /// The rest of what's known, each with what it is in Title Case.
    pub fn details(&self, now: i64) -> Vec<(&'static str, String)> {
        let mut details = Vec::new();
        let said_by = self.author.clone().map(|a| ("Said By", a));
        details.extend(said_by);
        let channel = match self.origin {
            Origin::Website => "Intel Watcher",
            _ => "Channel",
        };
        details.extend(self.channel.clone().map(|c| (channel, c)));
        details.extend(self.facts.iter().cloned());
        let system = self.system.and_then(|id| {
            let universe = eve_data::universe();
            let system = universe.systems.iter().find(|s| s.id == id)?;
            let region = universe.region(system.region);
            Some(match region {
                Some(region) => format!("{}, {}", system.name, region.name),
                None => system.name.clone(),
            })
        });
        details.extend(system.map(|s| ("System", s)));
        let place = match self.origin {
            Origin::Local | Origin::Grid => "Seen",
            _ => "Distance",
        };
        details.extend(self.place.clone().map(|p| (place, p)));
        details.push(("When", self.when(now)));
        if let [one] = &self.eve[..] {
            let told = one.told_to();
            details.extend((!told.is_empty()).then_some(("Told To", told)));
        }
        let because = self.because.iter().cloned();
        let labels = ["Set Off By"].into_iter().chain(std::iter::repeat(""));
        details.extend(labels.zip(because));
        details
    }

    /// "3m ago, 10:01 EVE time", with its date once that's another day.
    fn when(&self, now: i64) -> String {
        let at = LocalTime::from_secs(self.time);
        let clock = format!("{:02}:{:02} EVE time", at.hour, at.minute);
        let today = LocalTime::from_secs(now);
        let date = |t: LocalTime| (t.year, t.month, t.day);
        let age = ago(now - self.time);
        if date(at) == date(today) {
            return format!("{age} ago, {clock}");
        }
        let (y, m, d) = date(at);
        format!("{age} ago, {y:04}-{m:02}-{d:02} {clock}")
    }
}

/// What the player asked for, as [`Notification::because`] has it.
pub fn reason(sentence: &str) -> String {
    tidy(sentence, LONGEST)
}

/// On one line, at most `longest` characters, without those that don't
/// show.
pub fn tidy(text: &str, longest: usize) -> String {
    let shows = |c: char| {
        // Those that turn the text around, or take no room.
        let hidden = matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        );
        !c.is_control() && !hidden
    };
    let clean: String = text
        .chars()
        .filter(|&c| c.is_whitespace() || shows(c))
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let clean = words.join(" ");
    match clean.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", clean[..end].trim_end()),
        None => clean,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-18 10:00 UTC.
    const TEN: i64 = 1_797_588_000;

    fn intel(text: &str) -> Notification {
        Notification {
            title: "Hostile in Jita".into(),
            place: Some("2 jumps from Mia".into()),
            author: Some("Scout".into()),
            channel: Some("test.intel".into()),
            system: Some(30_000_142),
            because: vec!["When any pilot is reported in Jita".into()],
            ..Notification::new(TEN, Origin::Intel, text)
        }
    }

    #[test]
    fn strangers_text_is_tidied() {
        assert_eq!(tidy(" a\nb\t c\u{202e}d\0 ", 9), "a b cd");
        let long = tidy(&"é".repeat(LONGEST + 5), LONGEST);
        assert_eq!(long.chars().count(), LONGEST + 1);
        assert!(long.ends_with('…'));
        assert_eq!(tidy("<b>&amp;", 99), "<b>&amp;");
        let mut all = intel(&"x".repeat(5000));
        all.author = Some("A\u{202e}na\n".into());
        all.because = vec!["y".repeat(5000); 50];
        let all = all.tidied();
        assert_eq!(all.text.chars().count(), LONGEST_TEXT + 1);
        assert_eq!(all.author.as_deref(), Some("Ana"));
        assert_eq!(all.because.len(), REASONS);
        assert_eq!(all.because[0].chars().count(), LONGEST + 1);
    }

    #[test]
    fn the_desktop_hears_nothing_of_a_mail_or_a_contract() {
        let of = |group| {
            let message = crate::eve_notifications::examples::of(group, TEN).unwrap();
            let note = Notification {
                title: message.title(),
                place: Some("In Ana Prime's system".into()),
                eve: vec![Rc::new(message)],
                ..Notification::new(TEN, Origin::Eve, "62,000,000 ISK")
            };
            note.on_desktop(TEN)
        };
        let says = |title: &str| (title.to_string(), "It's in Notifications.".to_string());
        assert_eq!(of(Group::Mail), says("New mail"));
        assert_eq!(of(Group::Contracts), says("Contract accepted"));
        assert!(of(Group::Attacked).1.contains("62,000,000 ISK"));
    }

    #[test]
    fn a_few_lines_and_then_the_details() {
        let long = format!("Jita {}", "+1 ".repeat(200));
        let said = intel(&long).tidied();
        let lines = said.lines(0);
        assert_eq!(lines[0], "2 jumps from Mia");
        assert!(lines[1].starts_with("Scout: Jita") && lines[1].ends_with('…'));
        assert_eq!(said.text, long.trim(), "all of it");
        let details = said.details(TEN + 180);
        let wanted = [
            ("Said By", "Scout"),
            ("Channel", "test.intel"),
            ("System", "Jita, The Forge"),
            ("Distance", "2 jumps from Mia"),
            ("When", "3m ago, 10:00 EVE time"),
            ("Set Off By", "When any pilot is reported in Jita"),
        ];
        assert_eq!(details.len(), wanted.len());
        for ((label, value), wanted) in details.iter().zip(wanted) {
            assert_eq!((*label, value.as_str()), wanted);
        }
    }

    #[test]
    fn only_what_is_known() {
        let plain = Notification::new(TEN, Origin::Game, "By a rat");
        assert_eq!(plain.lines(0), ["By a rat"]);
        let details = plain.details(TEN + 26 * 3600);
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].1, "26h 00m ago, 2026-12-18 10:00 EVE time");
        let mut chat = intel("hi");
        chat.origin = Origin::Chat;
        assert_eq!(chat.lines(0)[1], "hi", "the title says who");
        chat.system = Some(1);
        assert!(chat
            .details(TEN)
            .iter()
            .all(|(label, _)| *label != "System"));
    }
}
