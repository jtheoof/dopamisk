//! What the tackled alert puts on the clipboard, in the user's own words:
//! a text with names in braces, `{ship}`, for what's known. The user pastes
//! it; Dopamisk sends nothing.

use crate::dscan_site::{Link, Site};

/// One line of plain text: links don't seem to work in the game's chat once
/// they're pasted.
pub const FLEET: &str = "TACKLED: {ship} ({pilot}) in {system}, held by {tackler} ({tackler ship})";
pub const DISCORD: &str = "**TACKLED: {ship} ({pilot})**\nSystem: **{system}**\n\
                           Held by: {tackler} ({tackler ship}) {tickers}\nD-Scan: {dscan}";

/// What's known. Names come from the game's logs: strangers chose some.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    pub pilot: Option<String>,
    /// My ship, if EVE says it.
    pub ship: Option<String>,
    pub system: Option<String>,
    pub tackler: Option<String>,
    pub tackler_ship: Option<String>,
    /// "[WOLF] [HOWL]".
    pub tickers: Option<String>,
    /// A link the user made by a click.
    pub dscan: Option<String>,
    /// It isn't going on any more: "last held 4m ago". It's always said,
    /// for nobody to fly to an old call.
    pub late: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Fleet,
    Discord,
}

impl Known {
    /// The outer None: not a name for anything.
    fn get(&self, name: &str) -> Option<Option<&str>> {
        let value = match name {
            "pilot" => &self.pilot,
            "ship" => &self.ship,
            "system" => &self.system,
            "tackler" => &self.tackler,
            "tackler ship" => &self.tackler_ship,
            "tickers" => &self.tickers,
            "dscan" => &self.dscan,
            _ => return None,
        };
        Some(value.as_deref().filter(|v| !v.trim().is_empty()))
    }
}

/// `template` with what's known in it. A line whose names are all unknown
/// goes. In the others an unknown one goes with the lowercase words before
/// it, "held by", and the parentheses around it; if it had something in
/// parentheses after it, that takes its place.
pub fn fill(template: &str, known: &Known, to: To) -> String {
    let lines = template
        .lines()
        .filter_map(|line| fill_line(line, known, to));
    let mut lines: Vec<String> = lines.collect();
    let late = known.late.as_deref().filter(|_| !lines.is_empty());
    lines.extend(late.map(|late| format!("({})", said(late, to))));
    match to {
        To::Fleet => lines.join(" "),
        To::Discord => lines.join("\n"),
    }
}

fn fill_line(line: &str, known: &Known, to: To) -> Option<String> {
    let mut out = String::new();
    let mut rest = line;
    let (mut any, mut found) = (false, false);
    // An unknown name was there, and what's in parentheses is in its place.
    let mut unwrap = false;
    while let Some(start) = rest.find('{') {
        let name = rest[start + 1..].split('}').next().unwrap_or_default();
        let Some(value) = known.get(name) else {
            // Braces of the user's own.
            out.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
            unwrap = false;
            continue;
        };
        any = true;
        let before = &rest[..start];
        let after = &rest[start + name.len() + 2..];
        let in_parentheses = before.ends_with('(') && after.starts_with(')');
        let instead = unwrap && in_parentheses && before.trim() == "(";
        match value {
            Some(value) => {
                let value = match name == "dscan" && is_ours(value) {
                    true => value.to_string(),
                    false => said(value, to),
                };
                found = true;
                if instead {
                    out.push_str(&value);
                    rest = &after[1..];
                } else {
                    out.push_str(before);
                    out.push_str(&value);
                    rest = after;
                }
                unwrap = false;
            }
            None if in_parentheses => {
                out.push_str(before[..before.len() - 1].trim_end());
                rest = &after[1..];
            }
            None => {
                out.push_str(before);
                let mut kept = without_words(&out);
                if after.starts_with([',', '.']) {
                    kept = kept.trim_end();
                }
                out.truncate(kept.len());
                rest = after;
                unwrap = true;
            }
        }
    }
    if any && !found {
        return None;
    }
    out.push_str(rest);
    let out = out.trim_end().trim_end_matches(',').trim_end();
    Some(out.to_string())
}

/// `text` without the lowercase words at its end: "TACKLED: Drake, held by "
/// is "TACKLED: Drake, ".
fn without_words(text: &str) -> &str {
    let mut text = text;
    loop {
        let end = text.trim_end();
        let word = end.rfind(char::is_whitespace).map_or(0, |at| at + 1);
        let is_word = |w: &str| !w.is_empty() && w.chars().all(char::is_lowercase);
        if !is_word(&end[word..]) {
            return text;
        }
        text = &text[..word];
    }
}

/// A link to a d-scan as it's made here: the one thing that stays a link.
fn is_ours(link: &str) -> bool {
    let read = Link::said(link);
    read.is_some_and(|l| l.site == Site::DscanInfo && l.url() == link)
}

/// A name as it's written there. None may be a link, and in Discord none may
/// ping anybody or change how the rest looks.
fn said(value: &str, to: To) -> String {
    let value: String = value.chars().filter(|c| !c.is_control()).collect();
    if to == To::Fleet {
        // The game shows what has no width as a box.
        return value.replace("://", ": //");
    }
    // Nothing to see, and no link any more.
    let value = value.replace("://", ":\u{200b}//");
    let mut out = String::new();
    let mut before = None;
    let mut rest = value.chars().peekable();
    while let Some(c) = rest.next() {
        if "\\*_~`|>#[]<".contains(c) {
            out.push('\\');
        }
        out.push(c);
        // "discord.gg/abc" is a link without any "://".
        let is_in_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let joins =
            matches!(c, '.' | '/') && is_in_word(before) && is_in_word(rest.peek().copied());
        if c == '@' || joins {
            // Nothing to see, and no mention or link any more.
            out.push('\u{200b}');
        }
        before = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Known {
        let some = |s: &str| Some(s.to_string());
        Known {
            pilot: some("Mia Hart"),
            ship: some("Porpoise"),
            system: some("HED-GP"),
            tackler: some("Rook Dane"),
            tackler_ship: some("Sabre"),
            tickers: some("[WOLF] [HOWL]"),
            dscan: some("https://dscan.info/v/0123456789ab"),
            late: None,
        }
    }

    #[test]
    fn all_is_known() {
        assert_eq!(
            fill(FLEET, &all(), To::Fleet),
            "TACKLED: Porpoise (Mia Hart) in HED-GP, held by Rook Dane (Sabre)"
        );
        assert_eq!(
            fill(DISCORD, &all(), To::Discord),
            "**TACKLED: Porpoise (Mia Hart)**\nSystem: **HED-GP**\nHeld by: Rook Dane (Sabre) \\[WOLF\\] \\[HOWL\\]\n\
             D-Scan: https://dscan.info/v/0123456789ab"
        );
    }

    #[test]
    fn what_is_not_known_goes() {
        let less = |forget: fn(&mut Known)| {
            let mut known = all();
            forget(&mut known);
            known
        };
        for (known, fleet) in [
            (
                less(|k| k.ship = None),
                "TACKLED: Mia Hart in HED-GP, held by Rook Dane (Sabre)",
            ),
            (
                less(|k| k.tackler_ship = None),
                "TACKLED: Porpoise (Mia Hart) in HED-GP, held by Rook Dane",
            ),
            (
                less(|k| k.system = None),
                "TACKLED: Porpoise (Mia Hart), held by Rook Dane (Sabre)",
            ),
            (
                less(|k| (k.tackler, k.tackler_ship) = (None, None)),
                "TACKLED: Porpoise (Mia Hart) in HED-GP",
            ),
        ] {
            assert_eq!(fill(FLEET, &known, To::Fleet), fleet);
        }
        let known = Known {
            pilot: Some("Mia Hart".into()),
            ..Known::default()
        };
        assert_eq!(fill(FLEET, &known, To::Fleet), "TACKLED: Mia Hart");
        assert_eq!(fill(DISCORD, &known, To::Discord), "**TACKLED: Mia Hart**");
    }

    #[test]
    fn an_old_call_says_so() {
        let mut known = all();
        known.late = Some("last held 4m ago".into());
        let text = fill("{pilot} in {system}", &known, To::Fleet);
        assert_eq!(text, "Mia Hart in HED-GP (last held 4m ago)");
        let text = fill("{pilot}\n{system}", &known, To::Discord);
        assert_eq!(text, "Mia Hart\nHED-GP\n(last held 4m ago)");
        assert_eq!(fill("", &known, To::Fleet), "");
    }

    #[test]
    fn a_name_can_not_ping_or_format() {
        let mut known = all();
        known.tackler = Some("@everyone *Rook*\n".into());
        let text = fill("{tackler}", &known, To::Discord);
        assert_eq!(text, "@\u{200b}everyone \\*Rook\\*");
        // What the user wrote stays.
        assert_eq!(fill("@here {pilot}", &known, To::Discord), "@here Mia Hart");
    }

    #[test]
    fn no_name_is_a_link() {
        let fields = "{pilot}|{ship}|{system}|{tackler}|{tackler ship}|{tickers}|{dscan}";
        for bad in [
            "https://evil.example @everyone",
            "Rook https://evil.example",
            "http://evil.example",
            // Even one to a scan is a link only where that belongs.
            "https://dscan.info/v/0123456789ab @here",
        ] {
            let some = || Some(bad.to_string());
            let known = Known {
                pilot: some(),
                ship: some(),
                system: some(),
                tackler: some(),
                tackler_ship: some(),
                tickers: some(),
                dscan: some(),
                late: some(),
            };
            for to in [To::Fleet, To::Discord] {
                let text = fill(fields, &known, to);
                assert!(!text.contains("://"), "{text}");
            }
            let text = fill(fields, &known, To::Discord);
            assert!(!text.contains("@e") && !text.contains("@h"), "{text}");
        }
        let known = Known {
            tackler: Some("discord.gg/abc St. Rook 1.5".into()),
            ..Known::default()
        };
        let text = fill("{tackler}", &known, To::Discord);
        assert_eq!(text, "discord.\u{200b}gg/\u{200b}abc St. Rook 1.\u{200b}5");
        // Nor is the link we made one in the place of a name.
        let link = "https://dscan.info/v/0123456789ab";
        let known = Known {
            ship: Some(link.into()),
            dscan: Some(link.into()),
            ..Known::default()
        };
        assert_eq!(fill("{dscan}", &known, To::Discord), link);
        assert!(!fill("{ship}", &known, To::Discord).contains("://"));
    }

    #[test]
    fn the_users_own_text() {
        assert_eq!(fill("help {me} {", &all(), To::Fleet), "help {me} {");
        assert_eq!(fill("a\n{pilot}", &all(), To::Fleet), "a Mia Hart");
        assert_eq!(fill("", &all(), To::Fleet), "");
    }
}
