//! Where intel comes from.

use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// An intel channel, by its name.
    Channel(Arc<str>),
    ZKillboard,
}

impl Source {
    pub fn channel(name: &str) -> Self {
        Source::Channel(name.into())
    }
}

/// Who said something, and when they last did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub by: Source,
    /// Unix time.
    pub time: i64,
}

impl Mention {
    pub fn new(by: Source, time: i64) -> Self {
        Mention { by, time }
    }

    /// Add this to the mentions of the same thing, one for each source.
    pub fn add_to(&self, mentions: &mut Vec<Mention>) {
        match mentions.iter_mut().find(|m| m.by == self.by) {
            Some(before) => before.time = before.time.max(self.time),
            None => mentions.push(self.clone()),
        }
    }
}
