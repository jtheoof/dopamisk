//! Sites from a website that tells them as JSON, in the small format of
//! `docs/mining-sources.md`.

use super::book::{tidy_name, Back, Report, State};
use super::time::instant;
use crate::eve_api::careful_client;
use crate::eve_data::sites::Kind;
use crate::eve_data::{sites, universe};
use crate::eve_login::Token;
use reqwest::header::{ETAG, IF_NONE_MATCH, RETRY_AFTER};
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use std::io::Read as _;

/// It isn't asked more often, in seconds, whatever it says.
pub const EVERY: i64 = 5 * 60;
/// Nor does it say for how long not to ask: a day at most.
const LONGEST_WAIT: i64 = 24 * 3600;
const LONGEST: u64 = 1 << 20;
/// The version of the format.
const VERSION: u32 = 1;

#[derive(Deserialize)]
struct File {
    dopamisk_mining: u32,
    sites: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum System {
    Id(u32),
    Name(String),
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Status {
    Available,
    Mined,
}

#[derive(Deserialize)]
struct Entry {
    system: System,
    site: String,
    /// For a site the game doesn't have.
    kind: Option<Kind>,
    status: Option<Status>,
    back: Option<String>,
    respawn_minutes: Option<u32>,
    seen: Option<String>,
}

/// Why there's nothing from an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoAnswer,
    /// It asks for a key, or for another.
    Key,
    /// With its status.
    Says(u16),
    /// To somewhere else, where the key mustn't go.
    Moved,
    TooLong,
    NotJson,
    /// JSON, but not in the format.
    NotOurs,
    Newer,
    /// Everything in it is wrong.
    NoSites,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Trouble::NoAnswer => "The address didn't answer.",
            Trouble::Key => "The address doesn't accept the key.",
            Trouble::Says(404) => "There's nothing at this address (404).",
            Trouble::Says(status) => return write!(f, "The address answered with error {status}."),
            Trouble::Moved => "The address leads to another one. Set up that one instead.",
            Trouble::TooLong => "The answer is too long.",
            Trouble::NotJson => "The answer isn't JSON. Is it the address of a page?",
            Trouble::NotOurs => "The answer isn't in Dopamisk's format for mining sites.",
            Trouble::Newer => "The answer is in a newer format. Update Dopamisk.",
            Trouble::NoSites => "None of the sites in the answer can be read.",
        })
    }
}

/// What an address told.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub reports: Vec<Report>,
    /// Sites that couldn't be read.
    pub unread: usize,
}

/// What `text` tells, read at `now`.
pub fn read(text: &str, now: i64) -> Result<Told, Trouble> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| Trouble::NotJson)?;
    let version = value.get("dopamisk_mining").and_then(|v| v.as_u64());
    if version.is_some_and(|v| v > VERSION.into()) {
        return Err(Trouble::Newer);
    }
    let file: File = serde_json::from_value(value).map_err(|_| Trouble::NotOurs)?;
    if file.dopamisk_mining != VERSION {
        return Err(Trouble::NotOurs);
    }
    let all = file.sites.len();
    let read = |entry| report(serde_json::from_value(entry).ok()?, now);
    let reports: Vec<Report> = file.sites.into_iter().filter_map(read).collect();
    if reports.is_empty() && all > 0 {
        return Err(Trouble::NoSites);
    }
    Ok(Told {
        unread: all - reports.len(),
        reports,
    })
}

fn report(entry: Entry, now: i64) -> Option<Report> {
    let data = universe();
    let system = match entry.system {
        System::Id(id) => data.systems.iter().find(|s| s.id == id)?.id,
        System::Name(name) => data.systems[data.find(&name)?].id,
    };
    let site = tidy_name(&entry.site);
    let (name, kind) = match (sites().find(&site), entry.kind) {
        (Some(named), kind) => (named.name, kind.unwrap_or(named.kind)),
        (None, Some(kind)) if !site.trim().is_empty() => (site, kind),
        _ => return None,
    };
    // One that can't be read isn't as good as none.
    let time = |text: Option<String>| match text {
        Some(text) => instant(&text).map(Some),
        None => Some(None),
    };
    let heard = time(entry.seen)?.unwrap_or(now).min(now);
    let back = time(entry.back)?;
    let respawn = entry.respawn_minutes.map(|m| i64::from(m) * 60);
    let state = match (entry.status, back) {
        (Some(Status::Available), _) => State::Available,
        (_, Some(back)) => State::Mined(Back::At(back)),
        (Some(Status::Mined), None) => State::Mined(Back::by(heard, respawn)),
        (None, None) => State::There,
    };
    Some(Report {
        system,
        name,
        kind,
        state,
        respawn,
        heard,
    })
}

/// What an address answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// None if it's the same as before.
    pub text: Option<String>,
    pub etag: Option<String>,
}

/// Why it didn't, and how long it wants to be left alone, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub trouble: Trouble,
    pub wait: i64,
}

/// Ask `address`, showing it `key`. The address is HTTPS, and the key goes
/// nowhere else. Not for the UI thread.
pub fn ask(address: &Url, key: Option<&Token>, etag: Option<&str>) -> Result<Answer, Failed> {
    let failed = |trouble| Failed {
        trouble,
        wait: EVERY,
    };
    let mut request = careful_client().get(address.clone());
    if let Some(key) = key {
        request = request.bearer_auth(key.reveal());
    }
    if let Some(etag) = etag {
        request = request.header(IF_NONE_MATCH, etag);
    }
    let answer = request.send().map_err(|_| failed(Trouble::NoAnswer))?;
    let status = answer.status();
    let header = |name| {
        let value = answer.headers().get(name)?.to_str().ok()?;
        (value.len() < 300).then(|| value.to_string())
    };
    if status == StatusCode::NOT_MODIFIED && etag.is_some() {
        return Ok(Answer {
            text: None,
            etag: etag.map(String::from),
        });
    }
    if !status.is_success() {
        let trouble = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Trouble::Key,
            s if s.is_redirection() => Trouble::Moved,
            s => Trouble::Says(s.as_u16()),
        };
        let wait = header(RETRY_AFTER).and_then(|w| w.trim().parse().ok());
        return Err(Failed {
            trouble,
            wait: wait.unwrap_or(EVERY).clamp(EVERY, LONGEST_WAIT),
        });
    }
    let etag = header(ETAG);
    let mut text = String::new();
    let read = answer.take(LONGEST + 1).read_to_string(&mut text);
    match read {
        Ok(_) if text.len() as u64 > LONGEST => Err(failed(Trouble::TooLong)),
        Ok(_) => Ok(Answer {
            text: Some(text),
            etag,
        }),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(failed(Trouble::NotJson)),
        Err(_) => Err(failed(Trouble::NoAnswer)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::net::TcpListener;

    const NOW: i64 = 1_797_600_000; // 2026-12-18
    /// The one in the documentation.
    const EXAMPLE: &str = include_str!("../../docs/mining-sources.example.json");

    #[test]
    fn the_example() {
        let told = read(EXAMPLE, NOW).unwrap();
        assert_eq!(told.unread, 0);
        let states: Vec<State> = told.reports.iter().map(|r| r.state).collect();
        let at = State::Mined(Back::At(1_797_654_060));
        assert_eq!(states, [at, State::Available, State::There]);
        let first = &told.reports[0];
        assert_eq!((first.respawn, first.kind), (Some(36_000), Kind::Ore));
        assert!(first.heard < NOW);
        assert_eq!(told.reports[2].kind, Kind::Gas);
    }

    fn entry(entry: &str) -> Result<Told, Trouble> {
        read(
            &format!(r#"{{"dopamisk_mining":1,"sites":[{entry}]}}"#),
            NOW,
        )
    }

    #[test]
    fn what_is_left_out() {
        let site = r#""system":"Jita","site":"Veldspar Deposit""#;
        let state = |more: &str| entry(&format!("{{{site}{more}}}")).unwrap().reports[0].state;
        assert_eq!(state(""), State::There);
        let unknown = State::Mined(Back::Unknown);
        assert_eq!(state(r#","status":"mined""#), unknown);
        let by = State::Mined(Back::By(NOW + 3600));
        assert_eq!(state(r#","status":"mined","respawn_minutes":60"#), by);
        // Not from the future.
        let seen = format!(r#"{{{site},"seen":"2030-01-01T00:00:00Z"}}"#);
        assert_eq!(entry(&seen).unwrap().reports[0].heard, NOW);
    }

    #[test]
    fn a_bad_site_is_left_out_and_counted() {
        let good = r#"{"system":30000142,"site":"Veldspar Deposit"}"#;
        for bad in [
            r#"{"system":"Nowhere","site":"Veldspar Deposit"}"#,
            r#"{"system":"Jita","site":"Bob"}"#,
            r#"{"system":"Jita","site":"Veldspar Deposit","status":"maybe"}"#,
            r#"{"system":"Jita","site":"Veldspar Deposit","back":"soon"}"#,
            "7",
        ] {
            let told = entry(&format!("{good},{bad}")).unwrap();
            assert_eq!((told.reports.len(), told.unread), (1, 1), "{bad}");
            assert_eq!(entry(bad), Err(Trouble::NoSites));
        }
        assert_eq!(entry("").unwrap().reports, []);
    }

    #[test]
    fn says_why_it_cannot_be_read() {
        assert_eq!(read("<html>", NOW), Err(Trouble::NotJson));
        assert_eq!(read("[]", NOW), Err(Trouble::NotOurs));
        assert_eq!(read(r#"{"sites":[]}"#, NOW), Err(Trouble::NotOurs));
        let newer = r#"{"dopamisk_mining":2,"places":[]}"#;
        assert_eq!(read(newer, NOW), Err(Trouble::Newer));
    }

    /// A site that gives `answer`, and what it was asked.
    fn site(answer: String) -> (Url, std::thread::JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/timers", server.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = [0; 4096];
            let n = stream.read(&mut request).unwrap();
            let _ = stream.write_all(answer.as_bytes());
            String::from_utf8_lossy(&request[..n]).to_lowercase()
        });
        (Url::parse(&address).unwrap(), asked)
    }

    fn answer(status: &str, headers: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}")
    }

    #[test]
    fn asks_with_the_key_and_what_it_has() {
        let (url, asked) = site(answer("200 OK", "ETag: \"v1\"\r\n", "{}"));
        let key = Token::new("made-up".into());
        let got = ask(&url, Some(&key), Some("\"v0\"")).unwrap();
        assert_eq!(got.text.as_deref(), Some("{}"));
        assert_eq!(got.etag.as_deref(), Some("\"v1\""));
        let asked = asked.join().unwrap();
        for line in [
            "authorization: bearer made-up",
            "if-none-match: \"v0\"",
            "user-agent: dopamisk\r",
        ] {
            assert!(asked.contains(line), "{asked}");
        }
        let (url, _asked) = site(answer("304 Not Modified", "", ""));
        assert_eq!(ask(&url, None, Some("\"v1\"")).unwrap().text, None);
    }

    #[test]
    fn says_why_there_is_no_answer() {
        let failed = |status: &str, headers: &str, body: &str| {
            let (url, _asked) = site(answer(status, headers, body));
            ask(&url, None, None).unwrap_err()
        };
        assert_eq!(failed("401 Unauthorized", "", "").trouble, Trouble::Key);
        assert_eq!(failed("404 Not Found", "", "").trouble, Trouble::Says(404));
        // It isn't followed.
        let moved = failed("302 Found", "Location: http://127.0.0.1:1/\r\n", "");
        assert_eq!(moved.trouble, Trouble::Moved);
        let busy = failed("429 Too Many Requests", "Retry-After: 900\r\n", "");
        assert_eq!((busy.trouble, busy.wait), (Trouble::Says(429), 900));
        assert_eq!(failed("503 Busy", "Retry-After: 1\r\n", "").wait, EVERY);
        let long = "x".repeat(LONGEST as usize + 1);
        assert_eq!(failed("200 OK", "", &long).trouble, Trouble::TooLong);
        let nobody = Url::parse("http://127.0.0.1:1/").unwrap();
        assert_eq!(
            ask(&nobody, None, None).unwrap_err().trouble,
            Trouble::NoAnswer
        );
    }
}
