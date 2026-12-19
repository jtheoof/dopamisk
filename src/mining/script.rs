//! The userscript that sends a page's tables to Dopamisk, made for one page
//! and with a key of its own. It's run by an extension of the user's browser
//! such as Violentmonkey, which keeps the key from the page.

use super::listen::{LONGEST_BODY, PORT};
use reqwest::Url;

const SCRIPT: &str = include_str!("script.js");

/// The script for the page at `address`.
pub fn script(id: &str, name: &str, address: &Url, key: &str) -> String {
    // It's in a comment, which more than a line break can end: U+2028 does.
    let plain = |c: &char| c.is_alphanumeric() || " -_.,'()&".contains(*c);
    let name: String = name.chars().filter(plain).take(60).collect();
    let mut page = address.clone();
    page.set_query(None);
    page.set_fragment(None);
    // As a pattern: a star would stand for anything.
    let pattern = page.as_str().replace('*', "%2A");
    let matches = format!(
        "// @match        {pattern}\n\
         // @match        {pattern}?*"
    );
    let js = |text: &str| serde_json::to_string(text).unwrap_or_default();
    let send_to = format!("http://127.0.0.1:{PORT}/mining/{id}");
    // Some room for what's around the tables.
    let size = (LONGEST_BODY - 1024).to_string();
    let fill = [
        ("{matches}", matches),
        ("{page}", js(page.as_str())),
        ("{send_to}", js(&send_to)),
        ("{key}", js(key)),
        ("{size}", size),
        // Last, or what's in it could be one of the others.
        ("{name}", name),
    ];
    fill.iter()
        .fold(SCRIPT.to_string(), |script, (place, text)| {
            script.replacen(place, text, 1)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str, address: &str) -> String {
        script("a1", name, &Url::parse(address).unwrap(), "KEY")
    }

    #[test]
    fn for_its_page_only() {
        let script = made("Timers", "https://mining.example/timers?region=1#top");
        let matches = script.lines().filter(|l| l.starts_with("// @match"));
        let matches: Vec<&str> = matches.map(|l| &l[17..]).collect();
        let page = "https://mining.example/timers";
        assert_eq!(matches, [page.to_string(), format!("{page}?*")]);
        assert!(script.contains("PAGE = \"https://mining.example/timers\";"));
        assert!(script.contains("SEND_TO = \"http://127.0.0.1:17866/mining/a1\";"));
        assert!(script.contains("KEY = \"KEY\";"));
        // Nothing left to fill in.
        let left = [
            "{matches}",
            "{page}",
            "{send_to}",
            "{key}",
            "{size}",
            "{name}",
        ];
        assert!(left.iter().all(|l| !script.contains(l)));
        let star = made("x", "https://a.example/*");
        assert!(star.contains("// @match        https://a.example/%2A\n"));
    }

    #[test]
    fn a_name_stays_in_its_line() {
        let script = made(
            "A\n// @match *://*/*\u{2028}f()//\u{2029}\u{85}\u{202E} {key} // ==/UserScript==",
            "https://mining.example/",
        );
        let first = "// @name         Dopamisk: A match f() key UserScript";
        let name = script.lines().nth(1).unwrap();
        assert_eq!(
            name.split_whitespace().collect::<Vec<_>>().join(" "),
            first.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        assert!(!script.contains(['\u{2028}', '\u{2029}', '\u{85}', '\u{202E}']));
        assert_eq!(script.matches("==/UserScript==").count(), 1);
        assert_eq!(script.matches("\"KEY\"").count(), 1);
        assert_eq!(
            script
                .lines()
                .filter(|l| l.starts_with("// @match"))
                .count(),
            2
        );
    }

    /// It has no business with any of these.
    #[test]
    fn never_reads_who_is_logged_in_nor_does_anything() {
        for word in [
            "cookie",
            "localStorage",
            "sessionStorage",
            ".click(",
            "submit(",
            "fetch(",
            "eval(",
        ] {
            assert!(!SCRIPT.contains(word), "{word}");
        }
    }
}
