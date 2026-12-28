//! What's said of a notification, and whom it names: a name with a page of its
//! own is a link wherever there's room for one.

use std::fmt;
use std::ops::{Deref, Range};

use crate::notifications::tidy;
use crate::pilots::Page;

use super::message::LONGEST;

/// A few words, with where in them the names are that have a page.
/// `Debug` says nothing of them.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Words {
    text: String,
    names: Vec<(Range<usize>, Page)>,
}

impl fmt::Debug for Words {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} bytes of a notification", self.text.len())
    }
}

impl Words {
    /// A name, and its page if it has one. None if nothing is left of it.
    pub fn named(name: &str, page: Option<Page>) -> Option<Words> {
        let text = tidy(name, LONGEST);
        let names = page.map(|page| (0..text.len(), page));
        let names = names.into_iter().collect();
        (!text.is_empty()).then_some(Words { text, names })
    }

    /// Those that aren't empty, with `between` in between.
    pub fn join<W: Into<Words>>(all: impl IntoIterator<Item = W>, between: &str) -> Words {
        let mut joined = Words::default();
        for words in all.into_iter().map(Into::into).filter(|w| !w.is_empty()) {
            if !joined.is_empty() {
                joined.text.push_str(between);
            }
            joined.add(words);
        }
        joined
    }

    /// "From Tess Arkin", for a `label` of "From".
    pub fn after(self, label: &str) -> Words {
        let mut said = Words::from(format!("{label} "));
        said.add(self);
        said
    }

    pub fn add(&mut self, words: impl Into<Words>) {
        let (words, start) = (words.into(), self.text.len());
        self.text.push_str(&words.text);
        let names = words.names.into_iter();
        let moved = names.map(|(at, page)| (at.start + start..at.end + start, page));
        self.names.extend(moved);
    }

    /// Without what nobody would write, and not longer than `most`. What has
    /// a name with a page in it was put together of such.
    pub fn tidied(self, most: usize) -> Option<Words> {
        let words = match self.names.is_empty() {
            true => tidy(&self.text, most).into(),
            false => self,
        };
        (!words.is_empty()).then_some(words)
    }

    /// The names that have a page.
    pub fn names(&self) -> impl Iterator<Item = (&str, Page)> {
        let names = self.names.iter();
        names.map(|(at, page)| (&self.text[at.clone()], *page))
    }

    /// All of it, in parts: the names, and what's between them.
    pub fn parts(&self) -> Vec<(&str, Option<Page>)> {
        let (mut parts, mut done) = (Vec::new(), 0);
        for (at, page) in &self.names {
            parts.push((&self.text[done..at.start], None));
            parts.push((&self.text[at.clone()], Some(*page)));
            done = at.end;
        }
        parts.push((&self.text[done..], None));
        parts.retain(|(text, _)| !text.is_empty());
        parts
    }
}

impl From<String> for Words {
    fn from(text: String) -> Words {
        let names = Vec::new();
        Words { text, names }
    }
}

impl From<&str> for Words {
    fn from(text: &str) -> Words {
        text.to_string().into()
    }
}

impl Deref for Words {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Words {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialEq<&str> for Words {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_where_they_are() {
        let raiders = Words::named("Example Raiders", Some(Page::Corporation(98_000_002)));
        let corp = Words::named("Exämple Corp", Some(Page::Corporation(98_000_001)));
        let war = Words::join([raiders.unwrap(), corp.unwrap()], " against ");
        let said = Words::join([war.after("War:"), "".into(), "Today".into()], " · ");
        assert_eq!(said, "War: Example Raiders against Exämple Corp · Today");
        let names: Vec<&str> = said.names().map(|(name, _)| name).collect();
        assert_eq!(names, ["Example Raiders", "Exämple Corp"]);
        let parts: Vec<&str> = said.parts().iter().map(|(text, _)| *text).collect();
        let wanted = [
            "War: ",
            "Example Raiders",
            " against ",
            "Exämple Corp",
            " · Today",
        ];
        assert_eq!(parts, wanted);
        assert_eq!(Words::named(" \u{202e}", Some(Page::Pilot(1))), None);
    }
}
