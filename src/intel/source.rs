//! Where intel comes from.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::config::{IntelKind, IntelWindow};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Source {
    /// An intel channel, by its name.
    Channel(Arc<str>),
    Kind(IntelKind),
    /// A website that watches systems, by its name.
    Website(Arc<str>),
}

impl Source {
    pub const ZKILLBOARD: Source = Source::Kind(IntelKind::ZKillboard);

    pub fn channel(name: &str) -> Self {
        Source::Channel(name.into())
    }

    pub fn website(name: &str) -> Self {
        Source::Website(name.into())
    }

    pub fn name(&self) -> &str {
        match self {
            Source::Channel(name) | Source::Website(name) => name,
            Source::Kind(IntelKind::OtherChats) => "Other Chats",
            Source::Kind(IntelKind::ZKillboard) => "zKillboard",
            Source::Kind(IntelKind::Threats) => "Threats",
            Source::Kind(IntelKind::EveNotifications) => "Structures Attacked",
            Source::Kind(IntelKind::Sovereignty) => "Sovereignty Timers",
            Source::Kind(IntelKind::Dopamisk) => "Dopamisk",
            Source::Kind(IntelKind::OwnFinds) => "Scans and Jumps",
        }
    }

    /// Whether a window shows what it says.
    pub fn is_shown(&self, window: &IntelWindow) -> bool {
        match self {
            Source::Channel(name) => !window.left_out_channels.iter().any(|c| **c == **name),
            Source::Kind(kind) => !window.left_out.contains(kind),
            Source::Website(name) => !window.left_out_websites.iter().any(|w| **w == **name),
        }
    }

    /// Have a window show what it says, or not.
    pub fn show(&self, window: &mut IntelWindow, on: bool) {
        if self.is_shown(window) == on {
            return;
        }
        match (self, on) {
            (Source::Channel(name), true) => window.left_out_channels.retain(|c| **c != **name),
            (Source::Channel(name), false) => window.left_out_channels.push(name.to_string()),
            (Source::Kind(kind), true) => window.left_out.retain(|k| k != kind),
            (Source::Kind(kind), false) => window.left_out.push(*kind),
            (Source::Website(name), true) => window.left_out_websites.retain(|w| **w != **name),
            (Source::Website(name), false) => window.left_out_websites.push(name.to_string()),
        }
    }
}

/// Who said something, and when they last did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_a_source_until_it_is_left_out() {
        let mut window = IntelWindow::default();
        let all = [
            Source::channel("test.intel"),
            Source::ZKILLBOARD,
            Source::website("Lookout"),
        ];
        for source in all.clone() {
            assert!(source.is_shown(&window));
            source.show(&mut window, false);
            source.show(&mut window, false);
            assert!(!source.is_shown(&window));
            assert!(Source::channel("other.intel").is_shown(&window));
        }
        assert_eq!(window.left_out_channels, ["test.intel"]);
        assert_eq!(window.left_out, [IntelKind::ZKillboard]);
        assert_eq!(window.left_out_websites, ["Lookout"]);
        assert!(Source::website("Other Watch").is_shown(&window));
        for source in all {
            source.show(&mut window, true);
        }
        assert_eq!(window, IntelWindow::default());
    }
}
