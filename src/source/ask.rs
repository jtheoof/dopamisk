//! Asking a website's address for JSON, as `docs/mining-sources.md` says, and
//! why there's no answer.

use crate::eve_api::careful_client;
use crate::eve_login::Token;
use reqwest::header::{ETAG, IF_NONE_MATCH, RETRY_AFTER};
use reqwest::{StatusCode, Url};
use std::io::Read;
use std::time::{Duration, Instant};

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
    /// JSON, but not in the format, which is for this.
    NotOurs(&'static str),
    Newer,
    /// All that's in it is wrong, of these.
    Unreadable(&'static str),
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
            Trouble::NotOurs(what) => {
                return write!(f, "The answer isn't in Dopamisk's format for {what}.")
            }
            Trouble::Newer => "The answer is in a newer format. Update Dopamisk.",
            Trouble::Unreadable(what) => {
                return write!(f, "None of the {what} in the answer can be read.")
            }
        })
    }
}

/// A format's name, which is the field with its version, that version, and
/// what it's for.
pub struct Format {
    pub field: &'static str,
    pub version: u64,
    pub what: &'static str,
}

impl Format {
    /// The JSON in `text`, if it's in this format.
    pub fn open(&self, text: &str) -> Result<serde_json::Value, Trouble> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|_| Trouble::NotJson)?;
        match value.get(self.field).and_then(|v| v.as_u64()) {
            Some(version) if version > self.version => Err(Trouble::Newer),
            Some(version) if version == self.version => Ok(value),
            _ => Err(Trouble::NotOurs(self.what)),
        }
    }
}

/// What an address answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// None if it's the same as before.
    pub text: Option<String>,
    pub etag: Option<String>,
}

/// An answer that isn't over by then never will be.
const PATIENCE: Duration = Duration::from_secs(20);

/// All of it, or what came until there's more than `longest`.
fn read_all(mut from: impl Read, longest: u64, patience: Duration) -> Result<String, Trouble> {
    let until = Instant::now() + patience;
    let (mut all, mut some) = (Vec::new(), [0; 8192]);
    loop {
        let n = match from.read(&mut some) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => 0,
            Err(_) => return Err(Trouble::NoAnswer),
        };
        all.extend_from_slice(&some[..n]);
        if all.len() as u64 > longest {
            return Err(Trouble::TooLong);
        }
        if Instant::now() > until {
            return Err(Trouble::NoAnswer);
        }
    }
    String::from_utf8(all).map_err(|_| Trouble::NotJson)
}

/// Why it didn't, and how long it wants to be left alone, in seconds, if it
/// says.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub trouble: Trouble,
    pub wait: Option<i64>,
}

/// Ask `address`, showing it `key`, for at most `longest` bytes. The address
/// is HTTPS, and the key goes nowhere else. Not for the UI thread.
pub fn ask(
    address: &Url,
    key: Option<&Token>,
    etag: Option<&str>,
    longest: u64,
) -> Result<Answer, Failed> {
    let failed = |trouble| Failed {
        trouble,
        wait: None,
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
        return Err(Failed {
            trouble,
            wait: header(RETRY_AFTER).and_then(|w| w.trim().parse().ok()),
        });
    }
    let etag = header(ETAG);
    let text = read_all(answer, longest, PATIENCE).map_err(failed)?;
    Ok(Answer {
        text: Some(text),
        etag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::net::TcpListener;

    const LONGEST: u64 = 1 << 16;

    #[test]
    fn tells_a_format_by_its_field() {
        let format = Format {
            field: "dopamisk_test",
            version: 1,
            what: "tests",
        };
        assert_eq!(format.open("<html>"), Err(Trouble::NotJson));
        for other in [
            "[]",
            r#"{"x":1}"#,
            r#"{"dopamisk_test":"1"}"#,
            r#"{"dopamisk_test":0}"#,
        ] {
            assert_eq!(
                format.open(other),
                Err(Trouble::NotOurs("tests")),
                "{other}"
            );
        }
        assert_eq!(format.open(r#"{"dopamisk_test":2}"#), Err(Trouble::Newer));
        assert!(format.open(r#"{"dopamisk_test":1}"#).is_ok());
    }

    #[test]
    fn one_that_never_ends_is_given_up() {
        struct Drip;
        impl Read for Drip {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(5));
                to[0] = b' ';
                Ok(1)
            }
        }
        let patience = Duration::from_millis(50);
        assert_eq!(read_all(Drip, LONGEST, patience), Err(Trouble::NoAnswer));
        assert_eq!(read_all(Drip, 3, patience), Err(Trouble::TooLong));
        assert_eq!(read_all(&b"[]"[..], 2, patience), Ok("[]".into()));
        assert_eq!(read_all(&[0xff][..], 2, patience), Err(Trouble::NotJson));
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
        let got = ask(&url, Some(&key), Some("\"v0\""), LONGEST).unwrap();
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
        assert_eq!(ask(&url, None, Some("\"v1\""), LONGEST).unwrap().text, None);
    }

    #[test]
    fn says_why_there_is_no_answer() {
        let failed = |status: &str, headers: &str, body: &str| {
            let (url, _asked) = site(answer(status, headers, body));
            ask(&url, None, None, LONGEST).unwrap_err()
        };
        assert_eq!(failed("401 Unauthorized", "", "").trouble, Trouble::Key);
        assert_eq!(failed("404 Not Found", "", "").trouble, Trouble::Says(404));
        // It isn't followed.
        let moved = failed("302 Found", "Location: http://127.0.0.1:1/\r\n", "");
        assert_eq!(moved.trouble, Trouble::Moved);
        let busy = failed("429 Too Many Requests", "Retry-After: 900\r\n", "");
        assert_eq!((busy.trouble, busy.wait), (Trouble::Says(429), Some(900)));
        assert_eq!(failed("503 Busy", "", "").wait, None);
        let long = "x".repeat(LONGEST as usize + 1);
        assert_eq!(failed("200 OK", "", &long).trouble, Trouble::TooLong);
        let nobody = Url::parse("http://127.0.0.1:1/").unwrap();
        assert_eq!(
            ask(&nobody, None, None, LONGEST).unwrap_err().trouble,
            Trouble::NoAnswer
        );
    }
}
