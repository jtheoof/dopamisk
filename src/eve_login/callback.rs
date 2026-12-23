//! Where EVE sends the browser after a login: a web server on this computer
//! only, while a login waits. It takes one answer, the one with this
//! login's `state`. Anything else gets a page that says no, and changes
//! nothing: any web page can send requests here.

use super::{Problem, Token};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use ring::digest::{digest, SHA256};
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// EVE only sends to the address it was told when Dopamisk's application was
/// registered: it has to be this, to the letter.
pub const REDIRECT: &str = "http://localhost:17865/callback";
pub const PORT: u16 = 17865;

/// How often to look for a request, or for the user having cancelled.
const LOOK: Duration = Duration::from_millis(50);
/// How long a request may take to come.
const REQUEST: Duration = Duration::from_secs(5);
/// The longest request: EVE's is a few hundred bytes, and the browser's
/// headers.
const LONGEST: usize = 16 * 1024;
/// Requests at the same time. The browser may open one or two it doesn't
/// use.
const AT_ONCE: usize = 16;

pub struct Callback {
    listeners: Vec<TcpListener>,
    port: u16,
}

/// What EVE answered.
type Answer = Result<Token, Problem>;

impl Callback {
    /// Take the port, so that nothing else gets what EVE sends.
    pub fn open(port: u16) -> Result<Callback, Problem> {
        let taken = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => Problem::PortTaken,
            _ => Problem::NoServer(e.to_string()),
        };
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(taken)?;
        let port = first.local_addr().map_err(taken)?.port();
        let mut listeners = vec![first];
        // "localhost" may be this one. There may be no IPv6, too.
        match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
            Ok(second) => listeners.push(second),
            Err(e) if e.kind() == ErrorKind::AddrInUse => return Err(Problem::PortTaken),
            Err(_) => {}
        }
        for listener in &listeners {
            listener.set_nonblocking(true).map_err(taken)?;
        }
        Ok(Callback { listeners, port })
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The code EVE sends with `state`. Nothing listens any more after it.
    pub fn wait(self, state: &str, cancel: &AtomicBool, at_most: Duration) -> Answer {
        let end = Instant::now() + at_most;
        let (send, answers) = mpsc::channel();
        let expected = Arc::new(Expected {
            state: state.to_string(),
            port: self.port,
            taken: AtomicBool::new(false),
        });
        let open = Arc::new(AtomicUsize::new(0));
        loop {
            for listener in &self.listeners {
                // Not taken, rather than dropped: EVE's may be among them.
                if open.load(Ordering::SeqCst) >= AT_ONCE {
                    break;
                }
                let Ok((stream, from)) = listener.accept() else {
                    continue;
                };
                if !is_here(from) {
                    continue;
                }
                open.fetch_add(1, Ordering::SeqCst);
                // One that's slow doesn't keep the others waiting.
                let (expected, send, open) = (expected.clone(), send.clone(), open.clone());
                std::thread::spawn(move || {
                    if let Some(answer) = serve(stream, &expected) {
                        let _ = send.send(answer);
                    }
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(Problem::Cancelled);
            }
            if let Ok(answer) = answers.recv_timeout(LOOK) {
                return answer;
            }
            if Instant::now() >= end {
                return Err(Problem::TookTooLong);
            }
        }
    }
}

fn is_here(from: SocketAddr) -> bool {
    from.ip().is_loopback()
}

struct Expected {
    state: String,
    port: u16,
    /// The answer came: there's no second one.
    taken: AtomicBool,
}

/// What to say to a request. The words are all ours: none of the request's
/// are in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Done,
    Refused,
    NotThis,
}

/// The look of all three: everything it needs is in it.
const LOOK_OF_PAGES: &str = include_str!("page.html");
const LOGO: &str = include_str!("../../assets/icon.svg");

impl Page {
    /// The status, and the page. When it's `Done`, EVE has answered, but
    /// Dopamisk still checks and keeps the login: the page can't say that it
    /// went well.
    fn says(self) -> (&'static str, String) {
        let (status, title, says, more, small) = match self {
            Page::Done => (
                "200 OK",
                "Back to Dopamisk",
                "Your daily dose of ISK is ready.",
                "<p>Take one login per character. Side effects may include spreadsheets, extra \
                 alts and “just one more jump”.</p>\
                 <p class=\"do\">Go back to Dopamisk to see how the login went. You can close \
                 this page.</p>",
                "Not approved by CONCORD.",
            ),
            Page::Refused => (
                "200 OK",
                "Not logged in",
                "EVE didn’t log you in.",
                "<p class=\"do\">To try again, go back to Dopamisk and press Log In with EVE. \
                 You can close this page.</p>",
                "No dose taken, no side effects.",
            ),
            Page::NotThis => (
                "400 Bad Request",
                "Nothing here",
                "There’s no login here.",
                "<p class=\"do\">Dopamisk isn’t waiting for this page. To log in, press Log In \
                 with EVE in the Characters tab of its settings. You can close this page.</p>",
                "Only dispensed by Dopamisk.",
            ),
        };
        let page = LOOK_OF_PAGES
            .replace("{title}", title)
            .replace("{logo}", LOGO.trim())
            .replace("{says}", says)
            .replace("{more}", more)
            .replace("{small}", small);
        (status, page)
    }

    fn write(self) -> String {
        let (status, page) = self.says();
        // Only our own style, by its hash, and nothing else.
        let style = page.split_once("<style>").and_then(|(_, rest)| {
            let (style, _) = rest.split_once("</style>")?;
            Some(digest(&SHA256, style.as_bytes()))
        });
        let style = style.map(|s| BASE64.encode(s)).unwrap_or_default();
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'sha256-{style}'; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\r\n{page}",
            page.len()
        )
    }
}

/// Answer one request. Something if it's what the login waits for.
fn serve(mut stream: TcpStream, expected: &Expected) -> Option<Answer> {
    let request = read_head(&mut stream)?;
    let (page, answer) = match expected.understand(&request) {
        // Only the first one.
        Some(_) if expected.taken.swap(true, Ordering::SeqCst) => (Page::NotThis, None),
        Some(Ok(code)) => (Page::Done, Some(Ok(code))),
        Some(Err(problem)) => (Page::Refused, Some(Err(problem))),
        None => (Page::NotThis, None),
    };
    let _ = stream.write_all(page.write().as_bytes());
    let _ = stream.flush();
    answer
}

/// What EVE's answer starts with.
const START: &str = "GET /callback?";

/// The request's first line and headers, or what there is of them once it
/// can't be EVE's answer: a web page may open many and send no more. None if
/// it's too long, too slow or not text.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let end = Instant::now() + REQUEST;
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(REQUEST)).ok()?;
    let mut head = Vec::new();
    let mut part = [0; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = end.checked_duration_since(Instant::now())?;
        // Zero would be for ever.
        let left = left.max(Duration::from_millis(1));
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut part).ok()?;
        if n == 0 || head.len() + n > LONGEST {
            return None;
        }
        head.extend_from_slice(&part[..n]);
        if !head.iter().zip(START.as_bytes()).all(|(a, b)| a == b) {
            break;
        }
    }
    String::from_utf8(head).ok()
}

impl Expected {
    /// EVE's answer, if `request` is it.
    fn understand(&self, request: &str) -> Option<Answer> {
        let mut lines = request.split("\r\n");
        let first = lines.next().filter(|l| l.starts_with(START))?;
        let target = first.split(' ').nth(1)?;
        // Not a web page that gave this computer a name of its own.
        let host = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        })?;
        if host != format!("localhost:{}", self.port) {
            return None;
        }
        let url = reqwest::Url::parse(&format!("http://localhost{target}")).ok()?;
        // Once, or it's none.
        let only = |name: &str| {
            let mut values = url.query_pairs().filter(|(n, _)| n == name);
            let value = values.next()?.1.into_owned();
            values.next().is_none().then_some(value)
        };
        if !same(&only("state")?, &self.state) {
            return None;
        }
        if let Some(code) = only("code").filter(|c| !c.is_empty()) {
            return Some(Ok(Token::new(code)));
        }
        only("error").map(|_| Err(Problem::Refused))
    }
}

/// Whether both are the same, in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    let differ = a
        .bytes()
        .zip(b.bytes())
        .fold(0, |all, (a, b)| all | (a ^ b));
    a.len() == b.len() && std::hint::black_box(differ) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(target: &str, host: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nAccept: */*\r\nhOst: {host}\r\n\r\n")
    }

    fn expected() -> Expected {
        Expected {
            state: "right".into(),
            port: 17865,
            taken: AtomicBool::new(false),
        }
    }

    #[test]
    fn only_the_answer_with_the_right_state_is_one() {
        let here = "localhost:17865";
        let ask = |target: &str| expected().understand(&request(target, here));
        let code = ask("/callback?code=a%2Bb&state=right").unwrap().unwrap();
        assert_eq!(code.reveal(), "a+b");
        let refused = ask("/callback?error=access_denied&state=right").unwrap();
        assert_eq!(refused, Err(Problem::Refused));
        for target in [
            "/callback?code=a&state=wrong",
            "/callback?code=a&state=righ",
            "/callback?code=a&state=rightt",
            "/callback?code=a&state=",
            "/callback?code=a",
            "/callback?code=a&state=right&state=wrong",
            "/callback?code=a&code=b&state=right",
            "/callback?state=right",
            "/callback?code=&state=right",
            "/callback?error=access_denied&state=wrong",
            "/callback",
            "/other?code=a&state=right",
            "/",
        ] {
            assert_eq!(ask(target), None, "{target}");
        }
        let good = "/callback?code=a&state=right";
        for host in ["evil.example", "evil.example:17865", "localhost", ""] {
            assert_eq!(expected().understand(&request(good, host)), None, "{host}");
        }
        let post = request(good, here).replace("GET", "POST");
        assert_eq!(expected().understand(&post), None);
        assert_eq!(expected().understand(""), None);
    }

    fn get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let request = request(target, &format!("localhost:{port}"));
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_pages_load_nothing_and_run_nothing() {
        for page in [Page::Done, Page::Refused, Page::NotThis] {
            let answer = page.write();
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            assert!(head.contains(&format!("Content-Length: {}\r\n", body.len())));
            assert!(head.contains("default-src 'none'; style-src 'sha256-"));
            assert!(!head.contains("unsafe") && !head.contains("http:"));
            // The one address is the name of SVG, which isn't asked for.
            let body = body.replace(r#"xmlns="http://www.w3.org/2000/svg""#, "");
            assert!(body.contains("<svg"), "the logo is in it");
            // The logo's own gradients.
            let body = body.replace("url(#", "").to_lowercase();
            for bad in [
                "//",
                "url(",
                "src=",
                "href",
                "@import",
                "<script",
                "<link",
                "<img",
                "<iframe",
                "<form",
                "<base",
                "http-equiv",
                "style=",
                "javascript:",
                "data:",
                "{title}",
                "{logo}",
                "{says}",
                "{more}",
                "{small}",
            ] {
                assert!(!body.contains(bad), "{page:?}: {bad}");
            }
            let runs = |word: &str| word.starts_with("on") && word.contains('=');
            assert!(!body.split_whitespace().any(runs), "{page:?}");
        }
    }

    #[test]
    fn strangers_dont_end_the_wait_and_the_answer_does() {
        let callback = Callback::open(0).unwrap();
        let port = callback.port();
        let waits = std::thread::spawn(move || {
            callback.wait("right", &AtomicBool::new(false), Duration::from_secs(30))
        });
        // One the browser opens and doesn't use.
        let idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let no = get(port, "/callback?code=<b>bad</b>&state=<i>wrong</i>");
        assert!(no.starts_with("HTTP/1.1 400"), "{no}");
        assert!(!no.contains("bad") && !no.contains("wrong"), "{no}");
        let yes = get(port, "/callback?code=secret&state=right");
        assert!(yes.starts_with("HTTP/1.1 200"), "{yes}");
        assert!(!yes.contains("secret") && !yes.contains("right"), "{yes}");
        assert_eq!(waits.join().unwrap().unwrap().reveal(), "secret");
        drop(idle);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    #[test]
    fn many_that_say_nothing_of_use_dont_keep_the_answer_out() {
        let callback = Callback::open(0).unwrap();
        let port = callback.port();
        let waits = std::thread::spawn(move || {
            callback.wait("right", &AtomicBool::new(false), Duration::from_secs(30))
        });
        // As a browser starts HTTPS: it then waits for an answer.
        let many: Vec<TcpStream> = (0..3 * AT_ONCE)
            .map(|_| {
                let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                stream.write_all(b"\x16\x03\x01").unwrap();
                stream
            })
            .collect();
        let yes = get(port, "/callback?code=secret&state=right");
        assert!(yes.starts_with("HTTP/1.1 200"), "{yes}");
        assert_eq!(waits.join().unwrap().unwrap().reveal(), "secret");
        drop(many);
    }

    #[test]
    fn a_wait_is_cancelled_or_ends() {
        let callback = Callback::open(0).unwrap();
        let answer = callback.wait("s", &AtomicBool::new(true), Duration::from_secs(30));
        assert_eq!(answer, Err(Problem::Cancelled));
        let callback = Callback::open(0).unwrap();
        let answer = callback.wait("s", &AtomicBool::new(false), Duration::ZERO);
        assert_eq!(answer, Err(Problem::TookTooLong));
    }

    #[test]
    fn a_taken_port_is_said() {
        let first = Callback::open(0).unwrap();
        let second = Callback::open(first.port()).err();
        assert_eq!(second, Some(Problem::PortTaken));
    }
}
