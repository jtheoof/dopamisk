//! Where the script in the user's browser sends a page's tables: a web
//! server on this computer only, open while there's a page to hear from.
//!
//! Any web page can try to send something here, so it takes only what comes
//! with the key of a source, which only that source's script has, and gives
//! nothing away: every refusal is the same, and no web page may read an
//! answer. What it takes are cells of tables, as text, which are then looked
//! up among the game's names ([`super::columns`]).

use super::table::Table;
use crate::intel::positions::now;
use anyhow::{Context as _, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine as _;
use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom as _, SystemRandom};
use serde::Deserialize;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The one after the login's.
pub const PORT: u16 = 17866;

/// How long a request may take to come.
const REQUEST: Duration = Duration::from_secs(5);
/// How long who was refused may take to leave.
const LINGER: Duration = Duration::from_millis(500);
const LONGEST_HEAD: usize = 16 * 1024;
pub const LONGEST_BODY: usize = 512 * 1024;
/// Requests at the same time.
const AT_ONCE: usize = 8;
/// The most tables a page sends.
const TABLES: usize = 20;
/// How old what a script sends can be: it goes on trying for a while.
const OLDEST: i64 = 3600;

/// A source that may send, and what it has to show for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub id: String,
    /// See [`SourceSettings::script`](super::settings::SourceSettings).
    pub hash: String,
    /// Of its page: "https://mining.example".
    pub origin: String,
}

/// What a script sent.
#[derive(Debug, PartialEq)]
pub struct Sent {
    /// The source's ID.
    pub source: String,
    pub tables: Vec<Table>,
    /// When the page said so, Unix time.
    pub heard: i64,
}

#[derive(Deserialize)]
struct Body {
    tables: Vec<Vec<Vec<String>>>,
    /// In seconds.
    #[serde(default)]
    age: u32,
}

/// A new key for a script, and what's kept of it.
pub fn new_key() -> Result<(String, String)> {
    let mut bytes = [0; 32];
    let random = SystemRandom::new().fill(&mut bytes);
    random.ok().context("no random numbers")?;
    let key = BASE64.encode(bytes);
    let hash = hash(&key);
    Ok((key, hash))
}

fn hash(key: &str) -> String {
    let digest = digest(&SHA256, key.as_bytes());
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The server. It ends with this.
pub struct Listener {
    doors: Arc<Mutex<Vec<Door>>>,
    /// Closed, it wakes the thread, which then ends.
    _wake: UnixStream,
    #[cfg(test)]
    port: u16,
}

impl Listener {
    /// Call `tell` with what the scripts of `doors` send.
    pub fn open(
        port: u16,
        doors: Vec<Door>,
        tell: impl Fn(Sent) + Send + Sync + 'static,
    ) -> std::io::Result<Listener> {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        server.set_nonblocking(true)?;
        let port = server.local_addr()?.port();
        let (wake, woken) = UnixStream::pair()?;
        let doors = Arc::new(Mutex::new(doors));
        let house = Arc::new(House {
            doors: doors.clone(),
            port,
            tell: Box::new(tell),
            open: AtomicUsize::new(0),
        });
        std::thread::Builder::new()
            .name("mining pages".into())
            .spawn(move || run(&server, &woken, &house))?;
        Ok(Listener {
            doors,
            _wake: wake,
            #[cfg(test)]
            port,
        })
    }

    pub fn set_doors(&self, doors: Vec<Door>) {
        *self.doors.lock().unwrap_or_else(PoisonError::into_inner) = doors;
    }

    #[cfg(test)]
    fn port(&self) -> u16 {
        self.port
    }
}

struct House {
    doors: Arc<Mutex<Vec<Door>>>,
    port: u16,
    tell: Box<dyn Fn(Sent) + Send + Sync>,
    open: AtomicUsize,
}

fn run(server: &TcpListener, woken: &UnixStream, house: &Arc<House>) {
    loop {
        let mut fds = [
            PollFd::new(woken.as_fd(), PollFlags::POLLIN),
            PollFd::new(server.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut fds, PollTimeout::NONE) {
            Ok(_) | Err(nix::errno::Errno::EINTR) => {}
            Err(_) => return,
        }
        if fds[0].any().unwrap_or(true) {
            return;
        }
        let Ok((stream, from)) = server.accept() else {
            // Out of files, maybe: not again at once.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        if !from.ip().is_loopback() || house.open.load(Ordering::SeqCst) >= AT_ONCE {
            continue;
        }
        house.open.fetch_add(1, Ordering::SeqCst);
        // One that's slow doesn't keep the others waiting.
        let served = house.clone();
        let thread = std::thread::Builder::new().spawn(move || {
            serve(stream, &served);
            served.open.fetch_sub(1, Ordering::SeqCst);
        });
        if thread.is_err() {
            house.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn serve(mut stream: TcpStream, house: &House) {
    let sent = take(&mut stream, house);
    let status = match sent {
        Some(_) => "204 No Content",
        None => "403 Forbidden",
    };
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n"
    );
    let _ = stream.write_all(answer.as_bytes());
    match sent {
        Some(sent) => (house.tell)(sent),
        // Closed with something unread, the answer would be lost.
        None => {
            let _ = stream.shutdown(Shutdown::Write);
            let end = Instant::now() + LINGER;
            let mut rest = Vec::new();
            while rest.len() < LONGEST_HEAD && more(&mut stream, &mut rest, end).is_some() {}
        }
    }
}

/// What was sent, if all of it is in order. Its body isn't read before its
/// key was.
fn take(stream: &mut TcpStream, house: &House) -> Option<Sent> {
    let end = Instant::now() + REQUEST;
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(REQUEST)).ok()?;
    let mut bytes = Vec::new();
    let head = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if bytes.len() > LONGEST_HEAD {
            return None;
        }
        more(stream, &mut bytes, end)?;
    };
    let (source, length) = {
        let doors = house.doors.lock().unwrap_or_else(PoisonError::into_inner);
        let head = std::str::from_utf8(&bytes[..head]).ok()?;
        admitted(head, &doors, house.port)?
    };
    let body = head + 4;
    while bytes.len() < body + length {
        more(stream, &mut bytes, end)?;
    }
    let body: Body = serde_json::from_slice(&bytes[body..body + length]).ok()?;
    let tables = body.tables.into_iter().take(TABLES).filter_map(Table::of);
    Some(Sent {
        source,
        tables: tables.collect(),
        heard: now() - i64::from(body.age).min(OLDEST),
    })
}

fn more(stream: &mut TcpStream, bytes: &mut Vec<u8>, end: Instant) -> Option<()> {
    let left = end.checked_duration_since(Instant::now())?;
    // Zero would be for ever.
    let left = left.max(Duration::from_millis(1));
    stream.set_read_timeout(Some(left)).ok()?;
    let mut part = [0; 16 * 1024];
    let n = stream.read(&mut part).ok().filter(|&n| n > 0)?;
    bytes.extend_from_slice(&part[..n]);
    Some(())
}

/// Whose request it is, and how long its body is, if it's a script's.
fn admitted(head: &str, doors: &[Door], port: u16) -> Option<(String, usize)> {
    let mut lines = head.split("\r\n");
    let id = lines.next()?.strip_prefix("POST /mining/")?;
    let id = id.strip_suffix(" HTTP/1.1")?;
    let headers: Vec<(&str, &str)> = lines
        .map(|l| l.split_once(':').map(|(n, v)| (n, v.trim())))
        .collect::<Option<_>>()?;
    // Once, or it's none.
    let only = |name: &str| {
        let mut values = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
        let value = values.next()?.1;
        values.next().is_none().then_some(value)
    };
    let has = |name: &str| headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
    // Not a web page that gave this computer a name of its own.
    if only("host")? != format!("127.0.0.1:{port}") {
        return None;
    }
    // What a web page can't send elsewhere without asking first, which
    // nobody answers here.
    let kind = only("content-type")?.split(';').next()?;
    if !kind.eq_ignore_ascii_case("application/json") || has("transfer-encoding") {
        return None;
    }
    let length: usize = only("content-length")?.parse().ok()?;
    if length > LONGEST_BODY {
        return None;
    }
    // Its time doesn't tell whether there's such a source.
    let given = hash(only("x-dopamisk-key")?);
    let mut door = None;
    for d in doors {
        if same(&d.hash, &given) && d.id == id {
            door = Some(d);
        }
    }
    let door = door?;
    let extension = ["moz-extension://", "chrome-extension://"];
    let origin = has("origin").then(|| only("origin").unwrap_or_default());
    let known =
        origin.is_none_or(|o| o == door.origin || extension.iter().any(|e| o.starts_with(e)));
    known.then(|| (door.id.clone(), length))
}

/// Whether both are the same, in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    let pairs = a.bytes().zip(b.bytes());
    let differ = pairs.fold(0, |all, (a, b)| all | (a ^ b));
    a.len() == b.len() && std::hint::black_box(differ) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const BODY: &str = r#"{"tables":[[["Jita","Veldspar Deposit"]]],"age":60}"#;

    fn house() -> (Listener, mpsc::Receiver<Sent>, String) {
        let (key, hash) = new_key().unwrap();
        let door = Door {
            id: "a1".into(),
            hash,
            origin: "https://mining.example".into(),
        };
        let (send, sent) = mpsc::channel();
        let send = Mutex::new(send);
        let listener = Listener::open(0, vec![door], move |s| {
            let _ = send.lock().unwrap().send(s);
        });
        (listener.unwrap(), sent, key)
    }

    /// The status of the answer, "" if there's none.
    fn ask(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(REQUEST * 2)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(!answer.to_lowercase().contains("access-control"));
        answer.lines().next().unwrap_or_default().to_string()
    }

    fn request(port: u16, key: &str) -> String {
        format!(
            "POST /mining/a1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\nX-Dopamisk-Key: {key}\r\n\
             Content-Length: {}\r\n\r\n{BODY}",
            BODY.len()
        )
    }

    #[test]
    fn takes_tables_with_the_key() {
        let (listener, sent, key) = house();
        let request = request(listener.port(), &key);
        assert_eq!(ask(listener.port(), &request), "HTTP/1.1 204 No Content");
        let got = sent.recv_timeout(REQUEST).unwrap();
        assert_eq!((got.source.as_str(), got.tables.len()), ("a1", 1));
        assert_eq!(got.tables[0].rows[0], ["Jita", "Veldspar Deposit"]);
        assert!((59..=70).contains(&(now() - got.heard)));
        // From an extension, or its own page.
        for origin in [
            "moz-extension://x",
            "chrome-extension://x",
            "https://mining.example",
        ] {
            let with = request.replacen("\r\n\r\n", &format!("\r\nOrigin: {origin}\r\n\r\n"), 1);
            assert!(ask(listener.port(), &with).contains("204"), "{origin}");
        }
    }

    #[test]
    fn refuses_anything_else_alike() {
        let (listener, sent, key) = house();
        let port = listener.port();
        let good = request(port, &key);
        let with = |line: &str| good.replacen("\r\n\r\n", &format!("\r\n{line}\r\n\r\n"), 1);
        let (other, _) = new_key().unwrap();
        let length = format!("Content-Length: {}", BODY.len());
        for bad in [
            good.replace("POST", "GET"),
            good.replace("POST", "OPTIONS"),
            good.replace("/mining/a1", "/mining/b2"),
            good.replace("/mining/a1", "/mining/a1?x"),
            good.replace("/mining/a1", "/"),
            request(port, &other),
            request(port, ""),
            good.replace("X-Dopamisk-Key", "X-Other"),
            // A name that leads here, or another port.
            good.replace("Host: 127.0.0.1", "Host: mining.example"),
            good.replace("Host: 127.0.0.1", "Host: localhost"),
            good.replace(&format!("127.0.0.1:{port}"), "127.0.0.1"),
            with("Host: 127.0.0.1"),
            with("Origin: https://other.example"),
            with("Origin: null"),
            with("Origin: https://mining.example.evil.example"),
            with("Transfer-Encoding: chunked"),
            good.replace("application/json", "text/plain"),
            good.replace(&length, "Content-Length: 9999999"),
            good.replace(&length, "Content-Length: -1"),
            good.replace(&length, "X: 1"),
            good.replace("tables", "babies"),
            "nonsense\r\n\r\n".to_string(),
        ] {
            assert_eq!(ask(port, &bad), "HTTP/1.1 403 Forbidden", "{bad}");
        }
        assert!(sent.try_recv().is_err());
    }

    #[test]
    fn closed_to_a_source_that_is_paused_and_gone_when_dropped() {
        let (listener, _sent, key) = house();
        let port = listener.port();
        listener.set_doors(Vec::new());
        assert!(ask(port, &request(port, &key)).contains("403"));
        drop(listener);
        let gone = |_| {
            std::thread::sleep(Duration::from_millis(20));
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err()
        };
        assert!((0..100).any(gone));
    }

    #[test]
    fn a_taken_port_is_an_error() {
        let (listener, ..) = house();
        let again = Listener::open(listener.port(), Vec::new(), |_| {});
        let kind = again.err().map(|e| e.kind());
        assert_eq!(kind, Some(std::io::ErrorKind::AddrInUse));
    }

    #[test]
    fn slow_and_many_dont_keep_it_busy_for_ever() {
        let (listener, sent, key) = house();
        let port = listener.port();
        let idle = || TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let held: Vec<TcpStream> = (0..AT_ONCE + 4).map(|_| idle()).collect();
        drop(held);
        let good = request(port, &key);
        let taken = |_| {
            std::thread::sleep(Duration::from_millis(20));
            ask(port, &good).contains("204")
        };
        assert!((0..100).any(taken));
        assert!(sent.recv_timeout(REQUEST).is_ok());
    }
}
