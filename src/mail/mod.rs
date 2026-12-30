//! The mail of the player's characters. It's only read: nothing here sends,
//! deletes or marks any.
//!
//! It's private, and a stranger may have written it. All of it stays in
//! memory, and none of it goes in a log, an error or a window's title. What
//! holds it has no `Debug`, for it not to end up in a message by accident.
//!
//! Everything here waits for the network: call it from a worker thread. ESI
//! counts these questions with those for the character's contacts
//! (`char-social`), of which it allows 600 tokens in 15 minutes. Friends and
//! hostiles mustn't wait for mail: ask for the headers once in [`EVERY`], and
//! for anything only if the character's [`Budget`] has room for it.

pub mod load;
#[cfg(test)]
mod tests;
pub mod text;

use crate::eve_login::{Logins, Problem, Use};
use crate::eve_notifications::message::unix_time;
use serde::Deserialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How often to ask a character's headers. ESI has new ones every 30 s.
pub const EVERY: Duration = Duration::from_secs(5 * 60);
/// So much of ESI's 600 tokens is for mail.
const ALLOWED: u32 = 150;
const WINDOW: Duration = Duration::from_secs(15 * 60);
/// What a question costs at most: that's a refusal, an answer is 2.
const COST: u32 = 5;

/// What was asked as one character lately.
#[derive(Default)]
pub struct Budget(VecDeque<Instant>);

impl Budget {
    /// Whether there's room for one more question, which is counted then.
    pub fn take(&mut self, now: Instant) -> bool {
        self.0.retain(|at| now.duration_since(*at) < WINDOW);
        let has_room = (self.0.len() as u32 + 1) * COST <= ALLOWED;
        if has_room {
            self.0.push_back(now);
        }
        has_room
    }
}

/// Whom a mail is to.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Recipient {
    #[serde(rename = "recipient_id")]
    pub id: u64,
    #[serde(rename = "recipient_type")]
    pub is: To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    Character,
    Corporation,
    Alliance,
    MailingList,
    #[serde(other)]
    Unknown,
}

/// A mail without its text. ESI promises none of it, but for the ID nothing
/// can be done without.
#[derive(Clone, Deserialize)]
pub struct Header {
    #[serde(rename = "mail_id")]
    pub id: u64,
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub subject: String,
    #[serde(default, rename = "timestamp")]
    at: String,
    /// In the game. Not said: it isn't.
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub recipients: Vec<Recipient>,
}

impl Header {
    /// When it was sent, in Unix time.
    pub fn time(&self) -> Option<i64> {
        unix_time(&self.at)
    }
}

/// A mailing list the character is on.
#[derive(Clone, Deserialize)]
pub struct List {
    #[serde(rename = "mailing_list_id")]
    pub id: u64,
    pub name: String,
}

/// The newest first, 50 at most.
pub fn ask(logins: &Logins, character: u64) -> Result<Vec<Header>, Problem> {
    let path = format!("characters/{character}/mail");
    let all: Vec<serde_json::Value> = logins.get(character, Use::Mail, &path)?;
    // One that's odd doesn't spoil the others.
    let read = all.into_iter().filter_map(|m| Header::deserialize(m).ok());
    Ok(read.collect())
}

/// The text of one, with EVE's markup in it. None: it's gone.
pub fn text(logins: &Logins, character: u64, mail: u64) -> Result<Option<String>, Problem> {
    #[derive(Deserialize)]
    struct Mail {
        #[serde(default)]
        body: String,
    }
    let path = format!("characters/{character}/mail/{mail}");
    let mail: Option<Mail> = logins.find(character, Use::Mail, &path)?;
    Ok(mail.map(|m| m.body))
}

pub fn lists(logins: &Logins, character: u64) -> Result<Vec<List>, Problem> {
    let path = format!("characters/{character}/mail/lists");
    logins.get(character, Use::Mail, &path)
}

/// Forget what EVE answered, which the client keeps beside what's shown.
pub fn forget_answers(logins: &Logins) {
    logins.api().forget_paths(|path| {
        let mut parts = path.split('/');
        parts.next() == Some("characters") && parts.nth(1) == Some("mail")
    });
}
