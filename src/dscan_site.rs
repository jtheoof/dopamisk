//! Scans on the websites players share them on, dscan.info and
//! adashboard.info: `share` puts one on the first, when the player asks for
//! it, and `read` tells which ships are in one that's linked.
//!
//! Neither has an API that's written down: what's sent is what dscan.info's
//! page sends, and of what it answers only the scan's ID is taken, or why it
//! refuses. What's in a scan comes from strangers: only ships there are count,
//! so many at most. Reading them is inspired by Rift.
//!
//! Everything here waits for the network: call it from a worker thread.

use crate::eve_api::{careful_client, fake_eve};
use crate::eve_data::types;
use crate::mining::html;
use crate::source::ask::{self, ask};
use reqwest::header::CONTENT_TYPE;
use reqwest::Url;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SITE: &str = "https://dscan.info";
/// The longest answer to a scan that's read, in bytes: it's a line.
const LONGEST_ANSWER: u64 = 1 << 16;
/// The most characters shown of why it refuses one.
const REASON: usize = 120;

/// The longest scan read, in bytes: dscan.info's are a few KB.
const LONGEST: u64 = 1 << 20;
/// Lines read of a scan, kinds of ship kept, and the most of one: more than
/// there ever were.
const LINES: usize = 1000;
const KINDS: usize = 60;
const SHIPS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Site {
    DscanInfo,
    Adashboard,
}

impl Site {
    pub const ALL: [Site; 2] = [Site::DscanInfo, Site::Adashboard];

    pub fn name(self) -> &'static str {
        match self {
            Site::DscanInfo => "dscan.info",
            Site::Adashboard => "adashboard.info",
        }
    }

    /// Where its scans are.
    fn path(self) -> &'static str {
        match self {
            Site::DscanInfo => "/v/",
            Site::Adashboard => "/intel/dscan/view/",
        }
    }
}

/// A scan on one of the websites, by the ID in its address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    pub site: Site,
    id: String,
}

impl Link {
    /// The scan a word of a chat message leads to. Only its ID is taken from
    /// it: the rest of the address is ours.
    pub fn said(word: &str) -> Option<Link> {
        let word = (word.strip_prefix("https://"))
            .or_else(|| word.strip_prefix("http://"))
            .unwrap_or(word);
        let word = word.strip_prefix("www.").unwrap_or(word);
        Site::ALL.into_iter().find_map(|site| {
            let rest = word.strip_prefix(site.name())?.strip_prefix(site.path())?;
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric());
            let (id, after) = rest.split_at(end.unwrap_or(rest.len()));
            // Punctuation, or more of the address: not more of the ID.
            let ends = !after.starts_with(['-', '_', '%', '~']);
            (ends && is_id(id)).then(|| Link {
                site,
                id: id.to_string(),
            })
        })
    }

    /// The scan on dscan.info with this ID, if it's one.
    fn with(id: &str) -> Option<Link> {
        is_id(id).then(|| Link {
            site: Site::DscanInfo,
            id: id.to_string(),
        })
    }

    pub fn url(&self) -> String {
        self.on(&format!("https://{}", self.site.name()))
    }

    fn on(&self, server: &str) -> String {
        format!("{server}{}{}", self.site.path(), self.id)
    }
}

/// dscan.info's were 12 hexadecimal digits so far, the other's 8 letters and
/// digits.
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

/// The ships in a scan somebody shared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Scan {
    /// Types and how many of each, the most first.
    pub ships: Vec<(u32, u32)>,
    /// How many more, of types there aren't, or that are too many.
    pub others: u32,
}

impl Scan {
    /// How many ships there are.
    pub fn all(&self) -> u32 {
        self.others + self.ships.iter().map(|(_, count)| count).sum::<u32>()
    }

    fn of(lines: impl Iterator<Item = (String, u64)>) -> Scan {
        let mut ships: BTreeMap<u32, u32> = BTreeMap::new();
        let mut others = 0;
        for (name, count) in lines.take(LINES) {
            let count = count.min(SHIPS) as u32;
            match types().ship(name.trim()) {
                Some(ship) => *ships.entry(ship.id).or_default() += count,
                None => others += count,
            }
        }
        let mut ships: Vec<(u32, u32)> = ships.into_iter().filter(|s| s.1 > 0).collect();
        ships.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
        let rest = ships.split_off(ships.len().min(KINDS));
        others += rest.iter().map(|(_, count)| count).sum::<u32>();
        Scan { ships, others }
    }
}

/// Which ships are in the scan `link` leads to.
pub fn read(link: &Link) -> Result<Scan, ask::Failed> {
    read_on(fake_eve(), link)
}

fn read_on(server: Option<String>, link: &Link) -> Result<Scan, ask::Failed> {
    let failed = |trouble| ask::Failed {
        trouble,
        wait: None,
    };
    let address = server.map_or_else(|| link.url(), |server| link.on(&server));
    let mut address = Url::parse(&address).map_err(|_| failed(ask::Trouble::NoAnswer))?;
    if link.site == Site::DscanInfo {
        address.set_query(Some("output=json"));
    }
    let answer = ask(&address, None, None, LONGEST)?;
    let text = answer.text.unwrap_or_default();
    match link.site {
        Site::DscanInfo => from_json(&text),
        Site::Adashboard => from_page(&text),
    }
    .ok_or(failed(ask::Trouble::Unreadable("ships")))
}

/// `{"ships": [{"count": 3, "name": "Sabre"}]}`. A list of pilots is there
/// without ships.
fn from_json(text: &str) -> Option<Scan> {
    let value: Value = serde_json::from_str(text).ok()?;
    let ships = value.get("ships")?.as_array()?;
    let line = |ship: &Value| {
        let name = ship.get("name")?.as_str()?;
        Some((name.to_string(), ship.get("count")?.as_u64()?))
    };
    Some(Scan::of(ships.iter().filter_map(line)))
}

/// The page's table under "All ships": a name and a number in each row.
fn from_page(page: &str) -> Option<Scan> {
    let (_, after) = page.split_once("All ships")?;
    let (table, _) = after.split_once("</table>")?;
    let table = html::tables(&format!("{table}</table>"))?.pop()?;
    let line = |row: Vec<String>| match &row[..] {
        [name, count] => Some((name.clone(), count.trim().parse().ok()?)),
        _ => None,
    };
    Some(Scan::of(table.rows.into_iter().filter_map(line)))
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

    #[test]
    fn a_link_in_a_message() {
        let url = |word: &str| Link::said(word).map(|l| l.url());
        let is = Some(format!("https://dscan.info/v/{ID}"));
        for word in [
            format!("https://dscan.info/v/{ID}"),
            format!("http://www.dscan.info/v/{ID}/"),
            format!("dscan.info/v/{ID},"),
            // Nothing else of it goes into the address.
            format!("https://dscan.info/v/{ID}?a=b#c"),
            format!("https://dscan.info/v/{ID}/../../x"),
        ] {
            assert_eq!(url(&word), is, "{word}");
        }
        let other = "https://adashboard.info/intel/dscan/view/aB3dE6gH";
        assert_eq!(url(other).as_deref(), Some(other));
        for word in [
            "https://dscan.info/",
            "https://dscan.info/v/",
            "https://dscan.info/v/abc",
            "https://dscan.info/v/../../../etc/passwd",
            "https://dscan.info/v/0123456789ab-cdef",
            "https://dscan.info/v/0123456789ab%2f",
            "https://dscan.info.example.com/v/0123456789ab",
            "https://example.com/dscan.info/v/0123456789ab",
            "https://user@dscan.info/v/0123456789ab",
            "https://dscan.info:8080/v/0123456789ab",
        ] {
            assert_eq!(url(word), None, "{word}");
        }
        assert_eq!(
            url(&format!("https://dscan.info/v/{}", "a".repeat(33))),
            None
        );
    }

    fn ship(name: &str) -> u32 {
        types().ship(name).unwrap().id
    }

    #[test]
    fn the_ships_of_a_scan() {
        let json = r#"{"ships":[{"count":2,"name":"Loki"},{"count":9,"name":"Sabre"},
            {"count":4,"name":"Nonesuch"},{"count":0,"name":"Drake"},{"name":"Drake"},7],"x":1}"#;
        let scan = Scan {
            ships: vec![(ship("Sabre"), 9), (ship("Loki"), 2)],
            others: 4,
        };
        assert_eq!(scan.all(), 15);
        let (server, asked) = site(answer("200 OK", "", json));
        let link = Link::said(&format!("https://dscan.info/v/{ID}")).unwrap();
        assert_eq!(read_on(Some(server), &link), Ok(scan.clone()));
        let asked = asked.join().unwrap();
        assert!(asked.starts_with(&format!("GET /v/{ID}?output=json HTTP")));

        let page = "<h3>By class</h3><table><tr><td>Cruisers</td><td>2</td></tr></table>
            <div><h3>All ships</h3><table><tr><th>Ship</th><th>Count</th></tr>
            <tr><td><a href='/x'>Sabre</a></td><td> 9 </td></tr><tr><td>Loki</td><td>2</td></tr>
            <tr><td>Nonesuch</td><td>4</td></tr></table><table></table>";
        assert_eq!(from_page(page), Some(scan));
        assert_eq!(from_page("<h3>All ships</h3>"), None);
        assert_eq!(from_page("<table></table>"), None);
    }

    #[test]
    fn strangers_scans_are_kept_small() {
        // A list of pilots, a page, an answer cut off.
        for text in ["{}", r#"{"ships":null}"#, "[]", "<html>", r#"{"ships":[{"#] {
            assert_eq!(from_json(text), None, "{text}");
        }
        let empty = from_json(r#"{"ships":[]}"#).unwrap();
        assert_eq!(empty.all(), 0);
        let line = format!(r#"{{"count":{},"name":"Sabre"}}"#, u64::MAX);
        let many = vec![line; 2 * LINES].join(",");
        let scan = from_json(&format!(r#"{{"ships":[{many}]}}"#)).unwrap();
        assert_eq!(scan.ships, [(ship("Sabre"), LINES as u32 * SHIPS as u32)]);
        let all = types().ships_from("");
        let kinds = all.iter().map(|t| (t.name.clone(), 1));
        let scan = Scan::of(kinds);
        assert_eq!(scan.ships.len(), KINDS);
        assert_eq!(scan.all() as usize, all.len());
    }
}
