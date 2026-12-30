//! Reads the text of a mail, which has EVE's markup in it. A stranger wrote
//! it: nothing in it is run, and what isn't known is left out. Sizes and
//! colours are the window's own.

use reqwest::Url;

use crate::notifications::tidy;
use crate::pilots::Page;

/// The game allows 8,000 characters, markup and all.
const LONGEST: usize = 20_000;
const LINES: usize = 1000;
/// The longest address of a website.
const LONGEST_URL: usize = 2000;
/// The longest text of a link, and of all of them, in characters: where each
/// is drawn has to be found. What's longer is only text.
const LONGEST_LINK: usize = 300;
const LONGEST_LINKS: usize = 4000;
/// So much of an address is shown in a menu.
const SHOWN: usize = 48;

/// Where a link leads.
#[derive(Clone, PartialEq, Eq)]
pub enum Goal {
    Page(Page),
    /// The whole address, as a browser is given it.
    Website(String),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Part {
    pub text: String,
    pub bold: bool,
    pub goal: Option<Goal>,
}

/// It has no `Debug`: it's private.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Text {
    /// Each in parts. An empty one parts two paragraphs.
    pub lines: Vec<Vec<Part>>,
}

impl Text {
    /// All of it, without the links.
    pub fn plain(&self) -> String {
        let line = |line: &Vec<Part>| line.iter().map(|p| p.text.as_str()).collect::<String>();
        let lines: Vec<String> = self.lines.iter().map(line).collect();
        lines.join("\n")
    }

    /// Each place a link leads to once, with what it's called.
    pub fn goals(&self) -> Vec<(&str, &Goal)> {
        let mut goals: Vec<(&str, &Goal)> = Vec::new();
        for part in self.lines.iter().flatten() {
            if let Some(goal) = &part.goal {
                if !goals.iter().any(|(_, there)| *there == goal) {
                    goals.push((part.text.trim(), goal));
                }
            }
        }
        goals
    }
}

/// Characters, by the numbers of their types.
fn is_pilot(kind: u32) -> bool {
    matches!(kind, 1373..=1386 | 34574)
}

/// Where `href` leads, if anywhere from here.
fn goal(href: &str) -> Option<Goal> {
    if let Some(shown) = href.strip_prefix("showinfo:") {
        let (kind, id) = shown.split_once("//")?;
        let (kind, id) = (kind.parse::<u32>().ok()?, id.parse::<u64>().ok()?);
        let page = match kind {
            2 => Page::Corporation(id),
            5 => Page::System(u32::try_from(id).ok()?),
            16159 => Page::Alliance(id),
            kind if is_pilot(kind) => Page::Pilot(id),
            _ => return None,
        };
        if let Page::System(id) = page {
            crate::eve_data::universe().with_id(id)?;
        }
        return Some(Goal::Page(page));
    }
    website(href).map(|url| Goal::Website(url.into()))
}

/// Only what a browser is for, and nothing that looks like another address
/// than it is, such as "https://eve.com@example.com".
fn website(href: &str) -> Option<Url> {
    let url = Url::parse(href.trim()).ok()?;
    let fits = matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= LONGEST_URL;
    fits.then_some(url)
}

/// A website by its address: "example.com/fits". All of its name is there,
/// or else the end of it, which is what counts.
pub fn address(url: &str) -> String {
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.trim_end_matches('/');
    let host = url.split(['/', '?', '#']).next().unwrap_or_default();
    // It's all ASCII: that's how a browser is given it.
    let letters: Vec<char> = url.chars().collect();
    let host = host.chars().count();
    if host > SHOWN {
        let end: String = letters[host + 1 - SHOWN..host].iter().collect();
        return format!("…{end}");
    }
    if letters.len() <= SHOWN {
        return url.into();
    }
    let start: String = letters[..host.max(SHOWN - 1)].iter().collect();
    format!("{start}…")
}

/// What stands for a character that markup needs: `&lt;`.
fn unescaped(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end <= 10);
        let one = end.and_then(|end| {
            let name = &rest[1..end];
            let number = || {
                let digits = name.strip_prefix('#')?;
                let code = match digits.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => digits.parse().ok()?,
                };
                char::from_u32(code)
            };
            let one = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => number()?,
            };
            Some((one, end + 1))
        });
        let (one, length) = one.unwrap_or(('&', 1));
        out.push(one);
        rest = &rest[length..];
    }
    out + rest
}

/// `tidy`, with the blanks at its ends: it's a part of a line.
fn part(text: &str) -> String {
    let clean = tidy(text, LONGEST);
    if clean.is_empty() {
        return if text.contains(char::is_whitespace) {
            " ".into()
        } else {
            clean
        };
    }
    let before = if text.starts_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    let after = if text.ends_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    format!("{before}{clean}{after}")
}

#[derive(Default)]
struct Reader {
    text: Text,
    line: Vec<Part>,
    bold: usize,
    goal: Option<Goal>,
    /// Where the link that's read began, in `line`.
    linked: usize,
}

impl Reader {
    fn say(&mut self, text: &str) {
        for (i, line) in unescaped(text).split('\n').enumerate() {
            if i > 0 {
                self.end_line();
            }
            let text = part(line);
            if text.is_empty() {
                continue;
            }
            let (bold, goal) = (self.bold > 0, self.goal.clone());
            match self.line.last_mut() {
                Some(last) if (last.bold, &last.goal) == (bold, &goal) => last.text += &text,
                _ => self.line.push(Part { text, bold, goal }),
            }
        }
    }

    fn end_line(&mut self) {
        self.text.lines.push(std::mem::take(&mut self.line));
        self.linked = 0;
    }

    /// A website whose address isn't what the link says is named after it.
    fn end_link(&mut self) {
        if let Some(Goal::Website(url)) = self.goal.take() {
            let host = Url::parse(&url).ok();
            let host = host.and_then(|url| Some(url.host_str()?.to_string()));
            let from = self.linked.min(self.line.len());
            let said = self.line[from..].iter().map(|p| p.text.as_str());
            let said = said.collect::<String>().trim().to_lowercase();
            let start = ["https://", "http://"].into_iter();
            let at = start.fold(said.as_str(), |at, s| at.strip_prefix(s).unwrap_or(at));
            // Also of one that says another's.
            let is_said = |host: &String| {
                let rest = at.strip_prefix(host.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            if let Some(host) = host.filter(|host| !is_said(host)) {
                self.say(&format!(" ({host})"));
            }
        }
    }

    fn tag(&mut self, tag: &str) {
        let (closes, tag) = match tag.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tag),
        };
        let name = tag.split([' ', '=', '/']).next().unwrap_or_default();
        match (name.to_ascii_lowercase().as_str(), closes) {
            ("br", _) => self.end_line(),
            ("p" | "div", true) => self.end_line(),
            ("b" | "strong", false) => self.bold += 1,
            ("b" | "strong", true) => self.bold = self.bold.saturating_sub(1),
            ("a", true) => self.end_link(),
            ("a", false) => {
                self.end_link();
                self.linked = self.line.len();
                self.goal = href(tag).and_then(|href| goal(&unescaped(href)));
            }
            _ => {}
        }
    }
}

/// `a href="this"`, quoted or not.
fn href(tag: &str) -> Option<&str> {
    let at = tag.to_ascii_lowercase().find("href=")?;
    let href = tag.get(at + 5..)?.trim();
    for quote in ['"', '\''] {
        if let Some(quoted) = href.strip_prefix(quote) {
            return Some(quoted.split(quote).next().unwrap_or(quoted));
        }
    }
    href.split(' ').next()
}

pub fn read(said: &str) -> Text {
    let end = said
        .char_indices()
        .nth(LONGEST)
        .map_or(said.len(), |(i, _)| i);
    let said = &said[..end];
    // Some come as Python writes them down.
    let said = said
        .strip_prefix("u'")
        .and_then(|s| s.strip_suffix('\''))
        .unwrap_or(said);
    let (mut reader, mut rest) = (Reader::default(), said);
    while let Some(at) = rest.find('<') {
        // Only what a tag begins with: "<3" is none.
        let is_tag = rest[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest[at..].find('>').filter(|_| is_tag) {
            Some(end) => {
                reader.say(&rest[..at]);
                reader.tag(&rest[at + 1..at + end]);
                rest = &rest[at + end + 1..];
            }
            None => {
                reader.say(&rest[..=at]);
                rest = &rest[at + 1..];
            }
        }
    }
    reader.say(rest);
    reader.end_link();
    reader.end_line();
    let mut lines = reader.text.lines;
    let blank = |line: &Vec<Part>| line.iter().all(|p| p.text.trim().is_empty());
    for line in &mut lines {
        if blank(line) {
            line.clear();
        }
    }
    // Never more than one between two, nor any around them.
    lines.dedup_by(|b, a| a.is_empty() && b.is_empty());
    if lines.first().is_some_and(Vec::is_empty) {
        lines.remove(0);
    }
    if lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    lines.truncate(LINES);
    let mut linked = 0;
    for part in lines.iter_mut().flatten().filter(|p| p.goal.is_some()) {
        let length = part.text.chars().count();
        linked += length;
        if length > LONGEST_LINK || linked > LONGEST_LINKS {
            part.goal = None;
        }
    }
    Text { lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn website(url: &str) -> Option<Goal> {
        Some(Goal::Website(url.into()))
    }

    #[test]
    fn markup_is_read() {
        let text = read(
            "<font size=\"12\" color=\"#bfffffff\">Hello &lt;all&gt;,<br><br><br>we fly the \
             <b>Caracal</b> in <a href=\"showinfo:5//30001161\">HED-GP</a> &amp; \
             <loc><a href=\"showinfo:1377//90000002\">Tess Mockup</a></loc> leads.\
             <br>I <3 it, 1 < 2</font><br><br>",
        );
        assert_eq!(
            text.plain(),
            "Hello <all>,\n\nwe fly the Caracal in HED-GP & Tess Mockup leads.\nI <3 it, 1 < 2"
        );
        let bold: Vec<&str> = (text.lines.iter().flatten())
            .filter(|p| p.bold)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(bold, ["Caracal"]);
        let goals = text.goals();
        assert!(goals[0] == ("HED-GP", &Goal::Page(Page::System(30_001_161))));
        assert!(goals[1] == ("Tess Mockup", &Goal::Page(Page::Pilot(90_000_002))));
        assert_eq!(read("u'It\u{202e}s <i>so</i>'").plain(), "Its so");
        assert!(read("").lines.is_empty() && read("<br> <br>").lines.is_empty());
    }

    #[test]
    fn only_what_leads_somewhere_is_a_link() {
        for (href, leads) in [
            (
                "https://example.com/a?b=1&amp;c=2",
                website("https://example.com/a?b=1&c=2"),
            ),
            (
                "showinfo:2//98000001",
                Some(Goal::Page(Page::Corporation(98_000_001))),
            ),
            (
                "showinfo:16159//99000001",
                Some(Goal::Page(Page::Alliance(99_000_001))),
            ),
            ("showinfo:5//1", None),
            ("showinfo:587", None),
            ("fitting:587:2046;1::", None),
            ("joinChannel:player_1", None),
            ("file:///etc/passwd", None),
            ("javascript:alert(1)", None),
            ("https://eve.example@example.com/", None),
            ("https://", None),
            ("", None),
        ] {
            let text = read(&format!("<a href=\"{href}\">here</a>"));
            assert!(text.lines[0][0].goal == leads, "{href}");
        }
        let unquoted = read("<a href=https://example.com/>example.com</a>");
        assert!(unquoted.lines[0][0].goal == website("https://example.com/"));
    }

    /// What a link says may be a lie.
    #[test]
    fn a_website_is_named_unless_the_link_says_it() {
        let of =
            |said: &str| read(&format!("<a href=\"https://example.com/x\">{said}</a>.")).plain();
        assert_eq!(of("the notes"), "the notes (example.com).");
        assert_eq!(
            of("https://other.example/x"),
            "https://other.example/x (example.com)."
        );
        assert_eq!(
            of("example.com.other.example"),
            "example.com.other.example (example.com)."
        );
        assert_eq!(of("https://example.com/x"), "https://example.com/x.");
        assert_eq!(of("example.com"), "example.com.");
        // Letters that look like others.
        let odd = read("<a href=\"https://ex\u{430}mple.com/\">ex\u{430}mple.com</a>").plain();
        assert!(odd.contains("(xn--"), "{odd}");
    }

    #[test]
    fn an_address_shows_whose_it_is() {
        assert_eq!(address("https://example.com/"), "example.com");
        assert_eq!(
            address("http://example.com/fits?a=1"),
            "example.com/fits?a=1"
        );
        let long = address(&format!("https://example.com/{}", "a".repeat(90)));
        assert!(long.starts_with("example.com/aaa") && long.ends_with("a…"));
        assert_eq!(long.chars().count(), SHOWN);
        let odd = address(&format!("https://{}.example.com/x", "eve.".repeat(20)));
        assert!(
            odd.starts_with('…') && odd.ends_with(".example.com"),
            "{odd}"
        );
        assert_eq!(odd.chars().count(), SHOWN);
    }

    #[test]
    fn only_so_much_is_a_link() {
        let of = |length: usize, times: usize| {
            let link = format!(
                "<a href=\"showinfo:5//30001161\">{}</a>, ",
                "a".repeat(length)
            );
            let text = read(&link.repeat(times));
            let parts = text.lines.iter().flatten();
            parts.filter(|p| p.goal.is_some()).count()
        };
        assert_eq!((of(300, 1), of(301, 1)), (1, 0));
        assert_eq!(of(200, 30), 20);
    }

    #[test]
    fn a_text_that_never_ends_is_cut() {
        assert!(read(&"<br>a".repeat(9000)).lines.len() <= LINES);
        assert!(read(&"é".repeat(90_000)).plain().chars().count() <= LONGEST);
        assert_eq!(
            read("<a href=\"https://example.com/").plain(),
            "<a href=\"https://example.com/"
        );
    }
}
