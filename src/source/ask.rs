//! Asking a website's address for JSON, as `docs/mining-sources.md` says, and
//! why there's no answer.

use super::address::here;
use super::renewed::renewed;
use crate::eve_api::{careful_client, careful_client_here};
use crate::eve_login::Token;
use reqwest::blocking::Client;
use reqwest::header::{HeaderValue, AGE, CACHE_CONTROL, COOKIE, ETAG, IF_NONE_MATCH, RETRY_AFTER};
use reqwest::{StatusCode, Url};
use std::io::Read;
use std::sync::OnceLock;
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
    /// A web page, not JSON.
    Page,
    /// JSON, but not in the format, which is for this.
    NotOurs(&'static str),
    /// JSON, but in none of the formats for this.
    Unknown(&'static str),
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
            Trouble::Page => "It answered with a page, not JSON.",
            Trouble::NotOurs(what) => {
                return write!(f, "The answer isn't in Dopamisk's format for {what}.")
            }
            Trouble::Unknown(what) => {
                return write!(f, "This address doesn't give {what} Dopamisk can read.")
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
        self.check(&value)?;
        Ok(value)
    }

    /// Whether `value` is in this format.
    pub fn check(&self, value: &serde_json::Value) -> Result<(), Trouble> {
        match value.get(self.field).and_then(|v| v.as_u64()) {
            Some(version) if version > self.version => Err(Trouble::Newer),
            Some(version) if version == self.version => Ok(()),
            _ => Err(Trouble::NotOurs(self.what)),
        }
    }
}

/// Whether a cookie's name and value can be sent as they are: nothing that
/// would end the header or add another cookie to it, nor a name that isn't
/// one.
pub fn cookie_fits(name: &str, value: &str) -> bool {
    let fine = |text: &str, also: &[char]| {
        !(text.chars()).any(|c| c.is_control() || c == ';' || also.contains(&c))
    };
    !name.is_empty() && fine(name, &['=', ' ', ',', '"']) && fine(value, &[])
}

/// What shows a website who asks: a key, or the value of one of its cookies.
#[derive(Debug, Clone, Copy)]
pub struct Secret<'a> {
    pub value: &'a Token,
    /// The cookie's name; none for a key.
    pub cookie: Option<&'a str>,
}

/// What an address answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// None if it's the same as before.
    pub text: Option<String>,
    pub etag: Option<String>,
    /// How long something on the way had kept it, in seconds, if it says so.
    pub age: i64,
    /// Another value for the cookie it was asked with, from now on.
    pub renewed: Option<Token>,
}

/// An answer that isn't over by then never will be.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);

/// All of it, or what came until there's more than `longest`.
pub(crate) fn read_all(
    mut from: impl Read,
    longest: u64,
    patience: Duration,
) -> Result<String, Trouble> {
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

/// Ask `address`, showing it `secret`, for at most `longest` bytes. The
/// address is HTTPS, or on this computer, and the secret goes nowhere else.
/// Not for the UI thread.
pub fn ask(
    address: &Url,
    secret: Option<Secret>,
    etag: Option<&str>,
    longest: u64,
) -> Result<Answer, Failed> {
    let failed = |trouble| Failed {
        trouble,
        wait: None,
    };
    // Kept, and so is its connection: some are asked every few seconds.
    static CLIENT: OnceLock<Client> = OnceLock::new();
    static HERE: OnceLock<Client> = OnceLock::new();
    let client = match address.scheme() == "http" && here(address) {
        true => HERE.get_or_init(careful_client_here),
        false => CLIENT.get_or_init(careful_client),
    };
    let mut request = client.get(address.clone());
    // A login goes over HTTPS: a port of this computer may be anybody's.
    // Plain HTTP only in a build to try a made-up one.
    let plain = address.scheme() != "https" && !cfg!(debug_assertions);
    if plain && secret.is_some() {
        return Err(failed(Trouble::Key));
    }
    request = match secret {
        None => request,
        Some(Secret {
            value,
            cookie: None,
        }) => request.bearer_auth(value.reveal()),
        Some(Secret {
            value,
            cookie: Some(name),
        }) => {
            if !cookie_fits(name, value.reveal()) {
                return Err(failed(Trouble::Key));
            }
            let cookie = format!("{name}={}", value.reveal());
            let mut cookie = HeaderValue::from_str(&cookie).map_err(|_| failed(Trouble::Key))?;
            cookie.set_sensitive(true);
            request.header(COOKIE, cookie)
        }
    };
    if let Some(etag) = etag {
        request = request.header(IF_NONE_MATCH, etag);
    }
    // Nothing on the way keeps what's said, nor who asked.
    request = request.header(CACHE_CONTROL, "no-store");
    let answer = request.send().map_err(|_| failed(Trouble::NoAnswer))?;
    let status = answer.status();
    let header = |name| {
        let value = answer.headers().get(name)?.to_str().ok()?;
        (value.len() < 300).then(|| value.to_string())
    };
    // As a browser does, but only for the cookie the user gave.
    let renewed = secret.and_then(|secret| {
        let new = renewed(answer.headers(), address, secret.cookie?)?;
        (new != *secret.value).then_some(new)
    });
    if status == StatusCode::NOT_MODIFIED && etag.is_some() {
        return Ok(Answer {
            text: None,
            etag: etag.map(String::from),
            age: 0,
            renewed,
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
    let age = header(AGE).and_then(|age| age.trim().parse().ok());
    let text = read_all(answer, longest, PATIENCE).map_err(failed)?;
    Ok(Answer {
        text: Some(text),
        etag,
        age: age.unwrap_or(0).clamp(0, 24 * 3600),
        renewed,
    })
}

#[cfg(test)]
pub(super) mod tests {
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
    pub fn site(answer: String) -> (Url, std::thread::JoinHandle<String>) {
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

    pub fn answer(status: &str, headers: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}")
    }

    #[test]
    fn asks_with_the_key_and_what_it_has() {
        let (url, asked) = site(answer("200 OK", "ETag: \"v1\"\r\n", "{}"));
        let key = Token::new("made-up".into());
        let key = Secret {
            value: &key,
            cookie: None,
        };
        let got = ask(&url, Some(key), Some("\"v0\""), LONGEST).unwrap();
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
    fn asks_with_a_cookie_instead() {
        let (url, asked) = site(answer("200 OK", "", "{}"));
        let value = Token::new("made-up".into());
        let cookie = Some("session");
        let got = ask(
            &url,
            Some(Secret {
                value: &value,
                cookie,
            }),
            None,
            LONGEST,
        );
        assert_eq!(got.unwrap().text.as_deref(), Some("{}"));
        let asked = asked.join().unwrap();
        assert!(asked.contains("cookie: session=made-up\r"), "{asked}");
        assert!(asked.contains("cache-control: no-store\r"), "{asked}");
        assert!(!asked.contains("authorization"), "{asked}");
        // Nothing that would end the line, or add another cookie, is sent:
        // it isn't even asked.
        let url: Url = "http://127.0.0.1:9/".parse().unwrap();
        for bad in ["a\r\nX-Other: b", "a; admin=1", "a\u{0}"] {
            let value = Token::new(bad.into());
            let secret = Secret {
                value: &value,
                cookie,
            };
            let got = ask(&url, Some(secret), None, LONGEST);
            assert_eq!(got.unwrap_err().trouble, Trouble::Key, "{bad:?}");
        }
        assert!(cookie_fits("session", "made-up.value_1=="));
        assert!(!cookie_fits("my session", "a") && !cookie_fits("", "a"));
        assert!(!cookie_fits("a=b", "a") && !cookie_fits("s", "a\tb"));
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
