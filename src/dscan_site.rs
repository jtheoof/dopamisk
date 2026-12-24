//! Scans on dscan.info, a website players share them on: `share` puts one
//! there, when the player asks for it.
//!
//! It has no API that's written down: what's sent is what its page's form
//! sends, and of what it answers only the scan's ID is taken, or why it
//! refuses.
//!
//! Everything here waits for the network: call it from a worker thread.

use crate::eve_api::{careful_client, fake_eve};
use crate::source::ask;
use reqwest::header::CONTENT_TYPE;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SITE: &str = "https://dscan.info";
/// The longest answer to a scan that's read, in bytes: it's a line.
const LONGEST_ANSWER: u64 = 1 << 16;
/// The most characters shown of why it refuses one.
const REASON: usize = 120;

/// A scan on dscan.info, by the ID in its address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    id: String,
}

impl Link {
    /// The scan on dscan.info with this ID, if it's one.
    fn with(id: &str) -> Option<Link> {
        is_id(id).then(|| Link { id: id.to_string() })
    }

    pub fn url(&self) -> String {
        format!("{SITE}/v/{}", self.id)
    }
}

/// They were 12 hexadecimal digits so far.
fn is_id(id: &str) -> bool {
    (8..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Why there's no link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoAnswer,
    Says(u16),
    /// It wants no such scan, and why, in its words.
    Refused(String),
    /// It answered, with no link to the scan.
    NoLink,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::NoAnswer => f.write_str("dscan.info didn't answer"),
            Trouble::Says(status) => write!(f, "dscan.info answered with error {status}"),
            Trouble::Refused(why) if why.is_empty() => f.write_str("dscan.info refused the scan"),
            Trouble::Refused(why) => write!(f, "dscan.info refused the scan: {why}"),
            Trouble::NoLink => f.write_str("dscan.info answered without a link"),
        }
    }
}

/// Put `text`, a scan as the game copies it, on dscan.info, where anyone with
/// the link can see it.
pub fn share(text: &str) -> Result<Link, Trouble> {
    share_on(fake_eve().as_deref().unwrap_or(SITE), text)
}

fn share_on(site: &str, text: &str) -> Result<Link, Trouble> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_secs());
    // Follows no redirect: the scan is for this website alone.
    let request = careful_client()
        .post(format!("{site}/?_={now}"))
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("X-Requested-With", "XMLHttpRequest");
    // As a browser sends the lines of a form, whatever was copied.
    let text = text.lines().collect::<Vec<_>>().join("\r\n");
    let answer = request.form(&[("paste", text)]).send();
    let answer = answer.map_err(|e| {
        eprintln!("Couldn't share a scan: {}", e.without_url());
        Trouble::NoAnswer
    })?;
    let status = answer.status();
    let text = if status.is_success() {
        match ask::read_all(answer, LONGEST_ANSWER, ask::PATIENCE) {
            Ok(text) => Some(text),
            Err(ask::Trouble::NoAnswer) => return Err(Trouble::NoAnswer),
            Err(_) => None,
        }
    } else {
        None
    };
    let (said, link) = match text.as_deref().map(answered) {
        Some(Ok(link)) => ("OK", Ok(link)),
        Some(Err(trouble @ Trouble::Refused(_))) => ("ERROR", Err(trouble)),
        Some(Err(trouble)) => ("something else", Err(trouble)),
        None if status.is_success() || status.is_redirection() => {
            ("something else", Err(Trouble::NoLink))
        }
        None => ("something else", Err(Trouble::Says(status.as_u16()))),
    };
    // Nothing says what it answers, so the first is for checking that. Without
    // the ID: whoever has it sees the scan.
    static SAID: AtomicBool = AtomicBool::new(false);
    if link.is_err() || !SAID.swap(true, Ordering::Relaxed) {
        let length = text.map(|t| t.len());
        eprintln!(
            "dscan.info answered a scan with {}, {length:?} bytes: {said}",
            status.as_u16()
        );
    }
    link
}

/// What it answers, as its page understands it: `OK;<id>` or
/// `ERROR;<message>`.
fn answered(text: &str) -> Result<Link, Trouble> {
    if let Some(id) = text.strip_prefix("OK;") {
        return Link::with(id).ok_or(Trouble::NoLink);
    }
    let why = text.strip_prefix("ERROR;").ok_or(Trouble::NoLink)?;
    Err(Trouble::Refused(plain(why)))
}

/// Words from outside, on one line and not too long, without what would turn
/// the text around or can't be seen.
fn plain(text: &str) -> String {
    let unseen = |c: &char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let seen: String = text
        .chars()
        .filter(|c| !unseen(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(REASON) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const ID: &str = "0123456789ab";

    /// A made-up dscan.info that gives one answer, and what it was asked.
    fn site(answer: String) -> (String, std::thread::JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let mut asked = Vec::new();
            let mut some = [0; 4096];
            loop {
                let n = to.read(&mut some).unwrap();
                asked.extend_from_slice(&some[..n]);
                let text = String::from_utf8_lossy(&asked).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let head = head.to_lowercase();
                let length = head.split("content-length: ").nth(1);
                let length = length.and_then(|l| l.lines().next()?.parse().ok());
                if n == 0 || body.len() >= length.unwrap_or(0) {
                    to.write_all(answer.as_bytes()).unwrap();
                    return text;
                }
            }
        });
        (address, asked)
    }

    fn answer(status: &str, headers: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}")
    }

    fn shared(status: &str, headers: &str, body: &str) -> Result<String, Trouble> {
        let (site, asked) = site(answer(status, headers, body));
        let link = share_on(&site, "587\tBob's Rifter\tRifter\t12 km");
        asked.join().unwrap();
        link.map(|l| l.url())
    }

    #[test]
    fn posts_the_form_and_nothing_else() {
        let (site, asked) = site(answer("200 OK", "", &format!("OK;{ID}")));
        let link = share_on(
            &site,
            "587\tA & B=c\tRifter\t12 km\n6\tJita - Star\tSun G5\t-\r\n7\tC\tRifter\t-\n",
        );
        assert_eq!(link.unwrap().url(), format!("https://dscan.info/v/{ID}"));
        let asked = asked.join().unwrap();
        let (head, body) = asked.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /?_="), "{head}");
        let head = head.to_lowercase();
        let kind = "content-type: application/x-www-form-urlencoded; charset=utf-8\r\n";
        assert!(head.contains(kind), "{head}");
        assert_eq!(head.matches("content-type").count(), 1);
        assert!(head.contains("x-requested-with: xmlhttprequest\r\n"));
        assert!(head.contains("user-agent: dopamisk\r\n"));
        assert!(!head.contains("cookie") && !head.contains("referer"));
        assert_eq!(
            body,
            "paste=587%09A+%26+B%3Dc%09Rifter%0912+km%0D%0A6%09Jita+-+Star%09Sun+G5%09-%0D%0A7%09C%09Rifter%09-"
        );
    }

    #[test]
    fn takes_the_id_of_the_scan_only() {
        let url = Ok(format!("https://dscan.info/v/{ID}"));
        assert_eq!(shared("200 OK", "", &format!("OK;{ID}")), url);
        for text in [
            "",
            "OK",
            "OK;",
            "OK;abc",
            "OK;../../login",
            "OK;0123456789ab?a=b",
            "OK;0123456789ab;ba9876543210",
            "OK;https://example.com/v/0123456789ab",
            "ok;0123456789ab",
            "<a href=\"/v/0123456789ab\">this</a>",
        ] {
            assert_eq!(shared("200 OK", "", text), Err(Trouble::NoLink), "{text}");
        }
        let long = "x".repeat(LONGEST_ANSWER as usize + 1);
        assert_eq!(shared("200 OK", "", &long), Err(Trouble::NoLink));
        let to = format!("Location: /v/{ID}\r\n");
        assert_eq!(shared("302 Found", &to, ""), Err(Trouble::NoLink));
        let busy = shared("503 Busy", "", &format!("OK;{ID}"));
        assert_eq!(busy, Err(Trouble::Says(503)));
        assert_eq!(share_on("http://127.0.0.1:1", "x"), Err(Trouble::NoAnswer));
    }

    #[test]
    fn says_why_a_scan_is_refused() {
        let refused = |text: &str| shared("200 OK", "", text).unwrap_err().to_string();
        assert_eq!(
            refused("ERROR;Not a scan; try again."),
            "dscan.info refused the scan: Not a scan; try again."
        );
        assert_eq!(refused("ERROR;"), "dscan.info refused the scan");
        // It's from outside: one line, short, nothing hidden.
        assert_eq!(
            refused("ERROR;<b>No</b>\r\n\u{202e}more\u{0}\u{200b} "),
            "dscan.info refused the scan: <b>No</b> more"
        );
        let long = plain(&"é".repeat(5000));
        assert_eq!(long.chars().count(), REASON + 1);
    }
}
