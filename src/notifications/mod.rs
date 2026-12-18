//! What a notification is: something to tell the player, wherever it's
//! from. No widgets here, and nothing about what made one: the alerts are
//! the first to, and EVE's own can come after them.
//!
//! What's in one may be a stranger's (a chat message, a pilot's name): it's
//! made of plain text only, tidied by [`Notification::tidied`], and of
//! numbers, which are all that a link is made from.

/// The longest title, and the longest text on a card, in characters.
const LONGEST: usize = 240;
/// The longest text in the details. EVE's own chat stops well before it.
const LONGEST_TEXT: usize = 1000;
/// The most reasons given.
const REASONS: usize = 5;

/// Where it's from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Said in an intel channel.
    Intel,
    /// Seen on zKillboard.
    Kill,
    /// Said in any other chat.
    Chat,
    /// Happened to one of my characters.
    Game,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// When it happened or was said, in Unix time.
    pub time: i64,
    pub origin: Origin,
    pub title: String,
    /// "2 jumps from Ana Prime", as it was then.
    pub place: Option<String>,
    /// What was said or happened, all of it.
    pub text: String,
    pub author: Option<String>,
    pub channel: Option<String>,
    /// The system it's about, by its EVE ID.
    pub system: Option<u32>,
    /// The kill it's about, by zKillboard's ID.
    pub kill: Option<u64>,
    /// What the player asked to be told, a sentence each.
    pub because: Vec<String>,
}

impl Notification {
    pub fn new(time: i64, origin: Origin, text: impl Into<String>) -> Self {
        Notification {
            time,
            origin,
            title: String::new(),
            place: None,
            text: text.into(),
            author: None,
            channel: None,
            system: None,
            kill: None,
            because: Vec::new(),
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
        self.because.truncate(REASONS);
        for reason in &mut self.because {
            *reason = tidy(reason, LONGEST);
        }
        self
    }

    /// What's under the title at first: where it is, then what was said.
    pub fn lines(&self) -> Vec<String> {
        let said = match (&self.author, self.origin) {
            // A chat message's author is in the title.
            (Some(author), Origin::Intel) => format!("{author}: {}", self.text),
            _ => self.text.clone(),
        };
        let said = (!said.is_empty()).then(|| tidy(&said, LONGEST));
        self.place.clone().into_iter().chain(said).collect()
    }
}

/// On one line, at most `longest` characters, without those that don't
/// show.
fn tidy(text: &str, longest: usize) -> String {
    let shows = |c: char| {
        // Those that turn the text around, or take no room.
        let hidden = matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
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
    fn a_few_lines() {
        let long = format!("Jita {}", "+1 ".repeat(200));
        let said = intel(&long).tidied();
        let lines = said.lines();
        assert_eq!(lines[0], "2 jumps from Mia");
        assert!(lines[1].starts_with("Scout: Jita") && lines[1].ends_with('…'));
        assert_eq!(said.text, long.trim(), "all of it");
    }
}
