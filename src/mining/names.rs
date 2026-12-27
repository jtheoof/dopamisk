//! What a mining session is called: a text with parts in braces, that the
//! player can change, as the name of a bookmark in EVE.
//!
//! A part that isn't known goes, and what sets it apart with it:
//! "{system} - {id} - {site}" is "HED-GP - Veldspar Deposit" without an ID.

use std::ops::Range;

pub const USUAL: &str = "{system} - {id} - {site}";
/// In characters. EVE's bookmarks have no longer names either.
pub const LONGEST: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    System,
    Id,
    Site,
    Time,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::System, Part::Id, Part::Site, Part::Time];

    /// As it's written.
    pub fn braced(self) -> &'static str {
        match self {
            Part::System => "{system}",
            Part::Id => "{id}",
            Part::Site => "{site}",
            Part::Time => "{time}",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Part::System => "The system",
            Part::Id => "The site's ID, as ABC-123. Known once you copy the Probe Scanner there.",
            Part::Site => "The site's name, as Large Veldspar Deposit",
            Part::Time => "When the session began, in EVE time",
        }
    }
}

/// What's known of a session.
#[derive(Debug, Clone, Copy, Default)]
pub struct Known<'a> {
    pub system: Option<&'a str>,
    pub id: Option<&'a str>,
    pub site: Option<&'a str>,
    pub time: Option<&'a str>,
}

impl<'a> Known<'a> {
    fn of(&self, part: Part) -> Option<&'a str> {
        match part {
            Part::System => self.system,
            Part::Id => self.id,
            Part::Site => self.site,
            Part::Time => self.time,
        }
    }
}

/// A name, and where in it the site's is: that's cut where there's no room.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Title {
    pub text: String,
    pub cut: Option<Range<usize>>,
}

impl Title {
    pub fn plain(text: impl Into<String>) -> Self {
        Title {
            text: text.into(),
            cut: None,
        }
    }
}

enum Piece<'a> {
    Text(&'a str),
    Part(Part),
}

/// Braces around anything else are text.
fn pieces(form: &str) -> Vec<Piece<'_>> {
    let (mut pieces, mut text, mut at) = (Vec::new(), 0, 0);
    while at < form.len() {
        let rest = &form[at..];
        let part = Part::ALL.into_iter().find(|p| rest.starts_with(p.braced()));
        let Some(part) = part else {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        if text < at {
            pieces.push(Piece::Text(&form[text..at]));
        }
        pieces.push(Piece::Part(part));
        at += part.braced().len();
        text = at;
    }
    if text < form.len() {
        pieces.push(Piece::Text(&form[text..]));
    }
    pieces
}

/// What's between two parts once the one between `left` and `right` is gone.
fn joined(left: &str, right: &str) -> String {
    const AROUND: [(char, char); 4] = [('(', ')'), ('[', ']'), ('<', '>'), ('"', '"')];
    let around = AROUND.into_iter().find_map(|(open, close)| {
        let left = left.strip_suffix(open)?;
        Some((left, right.strip_prefix(close)?))
    });
    let (left, right) = around.unwrap_or((left, right));
    match () {
        () if !left.trim().is_empty() => left.into(),
        () if !right.trim().is_empty() => right.into(),
        () if left.is_empty() => right.into(),
        () => left.into(),
    }
}

/// `form` with what's known. None if that's not enough to tell the session
/// from others: it names the site, and nothing is known of that.
pub fn fill(form: &str, known: Known) -> Option<Title> {
    let pieces = pieces(form);
    let of_site = |p: &Piece| match p {
        Piece::Part(part @ (Part::Id | Part::Site)) => Some(known.of(*part).is_some()),
        _ => None,
    };
    let sites: Vec<bool> = pieces.iter().filter_map(of_site).collect();
    if !sites.is_empty() && !sites.contains(&true) {
        return None;
    }
    let mut title = Title::default();
    // Before the first part, and since the last known one.
    let (mut lead, mut between) = (String::new(), String::new());
    let (mut any, mut gone) = (false, false);
    let mut first = true;
    for piece in &pieces {
        match piece {
            Piece::Text(text) if first => lead = text.to_string(),
            Piece::Text(text) if gone => between = joined(&between, text),
            Piece::Text(text) => between = text.to_string(),
            Piece::Part(part) => {
                first = false;
                let Some(says) = known.of(*part) else {
                    gone = true;
                    continue;
                };
                if any {
                    title.text += &between;
                } else {
                    title.text += &lead;
                    // What's around it stays whole.
                    let open = between
                        .chars()
                        .last()
                        .filter(|c| gone && "([<".contains(*c));
                    title.text.extend(open);
                }
                (any, gone) = (true, false);
                between.clear();
                let start = title.text.len();
                title.text += says;
                if *part == Part::Site {
                    title.cut.get_or_insert(start..title.text.len());
                }
            }
        }
    }
    if first {
        // Without any part.
        title.text = lead;
    } else if any && !gone {
        title.text += &between;
    } else if any {
        let close = between.chars().next().filter(|c| ")]>".contains(*c));
        title.text.extend(close);
    }
    let cut = tidy(&title.text);
    let is_same = cut == title.text;
    title.cut = title.cut.filter(|_| is_same);
    title.text = cut;
    (!title.text.is_empty()).then_some(title)
}

/// A name or a form as it's kept: on one line, and not too long.
pub fn tidy(text: &str) -> String {
    let text = text.replace(['\n', '\r', '\t'], " ");
    let text = text.chars().filter(|c| !c.is_control());
    let text: String = text.take(LONGEST).collect();
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Known = Known {
        system: Some("HED-GP"),
        id: Some("ABC-123"),
        site: Some("Large Veldspar Deposit"),
        time: Some("18:04"),
    };

    fn says(form: &str, known: Known) -> String {
        fill(form, known).map_or("-".into(), |t| t.text)
    }

    #[test]
    fn a_part_goes_with_what_sets_it_apart() {
        let no_id = Known { id: None, ..ALL };
        let no_site = Known { site: None, ..ALL };
        let no_system = Known {
            system: None,
            ..ALL
        };
        for (form, all, id, site, system) in [
            (
                USUAL,
                "HED-GP - ABC-123 - Large Veldspar Deposit",
                "HED-GP - Large Veldspar Deposit",
                "HED-GP - ABC-123",
                "ABC-123 - Large Veldspar Deposit",
            ),
            (
                "{system} ({id}) {site}",
                "HED-GP (ABC-123) Large Veldspar Deposit",
                "HED-GP Large Veldspar Deposit",
                "HED-GP (ABC-123)",
                "(ABC-123) Large Veldspar Deposit",
            ),
            (
                "Ore: {site} [{id}]",
                "Ore: Large Veldspar Deposit [ABC-123]",
                "Ore: Large Veldspar Deposit",
                "Ore: [ABC-123]",
                "Ore: Large Veldspar Deposit [ABC-123]",
            ),
            (
                "{system}: {id} {site}!",
                "HED-GP: ABC-123 Large Veldspar Deposit!",
                "HED-GP: Large Veldspar Deposit!",
                "HED-GP: ABC-123",
                "ABC-123 Large Veldspar Deposit!",
            ),
        ] {
            let got = [ALL, no_id, no_site, no_system].map(|k| says(form, k));
            assert_eq!(got, [all, id, site, system], "{form}");
        }
    }

    #[test]
    fn without_its_site_it_has_no_name() {
        let none = Known {
            id: None,
            site: None,
            ..ALL
        };
        assert_eq!(says(USUAL, none), "-");
        // Unless it isn't about the site.
        assert_eq!(says("{system} {time}", none), "HED-GP 18:04");
        assert_eq!(says("Friday", none), "Friday");
        assert_eq!(says("", none), "-");
        assert_eq!(says("{system}", Known::default()), "-");
    }

    #[test]
    fn other_braces_are_text() {
        assert_eq!(says("{sites} {{id}} é{", ALL), "{sites} {ABC-123} é{");
    }

    #[test]
    fn the_sites_name_is_where_it_is_cut() {
        let title = fill(USUAL, ALL).unwrap();
        assert_eq!(&title.text[title.cut.unwrap()], "Large Veldspar Deposit");
        let title = fill("{site} é {id}", ALL).unwrap();
        assert_eq!(title.cut, Some(0..22));
        assert_eq!(fill("{id}", ALL).unwrap().cut, None);
    }

    #[test]
    fn it_is_no_longer_than_a_bookmark() {
        let long = "é".repeat(150);
        assert_eq!(tidy(&long).chars().count(), LONGEST);
        assert_eq!(tidy(" Friday\n\u{7}Op "), "Friday Op");
        let known = Known {
            site: Some(&long),
            ..ALL
        };
        let title = fill(USUAL, known).unwrap();
        assert_eq!((title.text.chars().count(), title.cut), (LONGEST, None));
    }
}
