//! What a search field over a list finds (docs/design.md, Search in a
//! dropdown): the same in a dropdown, a submenu and a list of our own.

use std::ops::Range;

use gpui::{HighlightStyle, SharedString, StyledText, UnderlineStyle};

use crate::panel::theme::{color, size};
use crate::panel::tokens::Tokens;

/// A list with this many entries has a search field.
const SEARCHED_FROM: usize = 10;

/// When a dropdown's list has a search field.
#[derive(Clone, Copy)]
pub enum Searched {
    Never,
    /// From [`SEARCHED_FROM`] entries on.
    Long,
    Always,
}

impl Searched {
    /// Whether it has one with this many entries.
    pub fn with(self, entries: usize) -> bool {
        match self {
            Searched::Never => false,
            Searched::Long => is_long(entries),
            Searched::Always => true,
        }
    }
}

/// Whether a list with this many entries has a search field.
pub fn is_long(entries: usize) -> bool {
    entries >= SEARCHED_FROM
}

/// Whether `typed` has a word to look for. A lone "-" hasn't: the list stays
/// whole, with the same one lit as with nothing typed.
pub fn asks(typed: &str) -> bool {
    words(typed).next().is_some()
}

/// The words of `text`, and where.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let apart = |c: char| !c.is_alphanumeric();
    let words = text.split(apart).filter(|word| !word.is_empty());
    words.map(move |word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

/// How much of `word` is `typed`, in any case, if it starts with it.
fn starts(word: &str, typed: &str) -> Option<usize> {
    let mut letters = word.char_indices();
    for typed in typed.chars() {
        let (_, letter) = letters.next()?;
        if !letter.to_lowercase().eq(typed.to_lowercase()) {
            return None;
        }
    }
    Some(letters.next().map_or(word.len(), |(at, _)| at))
}

/// Where the words of `label` start with one of those typed.
pub fn matched(label: &str, typed: &str) -> Vec<Range<usize>> {
    let longest = |(at, word): (usize, &str)| {
        let found = words(typed).filter_map(|(_, typed)| starts(word, typed));
        found.max().map(|len| at..at + len)
    };
    words(label).filter_map(longest).collect()
}

/// Whether each word typed is the start of one in `says`.
pub fn finds(says: &[&str], typed: &str) -> bool {
    let found = |typed: &str| {
        let mut own = says.iter().flat_map(|says| words(says));
        own.any(|(_, word)| starts(word, typed).is_some())
    };
    words(typed).all(|(_, typed)| found(typed))
}

/// `label` with what was typed underlined in it.
pub fn marked(label: &SharedString, typed: &str, t: &Tokens) -> StyledText {
    let style = HighlightStyle {
        color: Some(color(t.found())),
        underline: Some(UnderlineStyle {
            thickness: size::LINE,
            ..Default::default()
        }),
        ..Default::default()
    };
    let found = matched(label, typed).into_iter();
    StyledText::new(label.clone()).with_highlights(found.map(|at| (at, style)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_has_a_search_and_some_always_do() {
        let with = |kind: Searched| [0, 9, 10].map(|entries| kind.with(entries));
        assert_eq!(with(Searched::Never), [false, false, false]);
        assert_eq!(with(Searched::Long), [false, false, true]);
        assert_eq!(with(Searched::Always), [true, true, true]);
    }

    #[test]
    fn what_matches_is_marked() {
        assert_eq!(
            matched("Ships Destroyed (Last Hour)", "des hour"),
            [6..9, 22..26]
        );
        assert_eq!(matched("Séance Élan (Élan)", "él"), [8..11, 15..18]);
        assert!(matched("NPC Kills", "rats").is_empty());
    }

    #[test]
    fn every_word_typed_has_to_be_there() {
        let says = ["Gate Watch", "Astrahus"];
        assert!(finds(&says, "astra GA"));
        assert!(finds(&says, ""));
        assert!(!finds(&says, "astra moon"));
        assert!(!finds(&says, "ate"));
        assert!(finds(&["1DQ1-A"], "1dq1-a"));
        assert!(asks("-a") && !asks(" - ") && !asks(""));
    }
}
