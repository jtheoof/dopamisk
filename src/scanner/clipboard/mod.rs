//! Watches the clipboard for scans copied in the game, and for sites to
//! mine (`crate::mining::copied`), and puts pictures on it, which gpui
//! can't on Wayland.
//!
//! What's copied may be anything, passwords included. The text is read on
//! a thread of its own, taken for one of these or dropped right there, and
//! never logged; what password managers mark as theirs isn't read at all.
//!
//! On Wayland this takes the data-control protocol, which lets a program
//! without the focus see the clipboard: KWin, Hyprland, sway and others
//! have it, GNOME doesn't. There, and on X11, the selection of the X
//! server does: EVE runs on it, through XWayland on Wayland.

mod wayland;
mod x11;

use super::parse::{self, Copied};
use super::probes;
use crate::intel::positions::now;
use crate::mining::copied as mining;
use anyhow::{anyhow, Result};
use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The longest text read: a d-scan of thousands of things fits.
const LONGEST: usize = 1 << 20;
/// A page takes more: a browser writes how each cell looks.
const LONGEST_HTML: usize = 4 << 20;
/// How long the program that has the text may take to hand it over.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long until it tries again after losing the clipboard, or not
/// finding a way to it: XWayland may start later, or anew.
const RETRY: Duration = Duration::from_secs(30);
/// On what password managers copy, for clipboard managers to leave alone.
const SECRET: &str = "x-kde-passwordManagerHint";
/// Text, best first.
const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
const PNG: &str = "image/png";
const HTML: &str = "text/html";

/// Something for the clipboard.
#[derive(Debug, Clone)]
pub enum Put {
    Png(Arc<[u8]>),
    Text(Arc<str>),
}

impl Put {
    fn bytes(&self) -> &[u8] {
        match self {
            Put::Png(png) => png,
            Put::Text(text) => text.as_bytes(),
        }
    }

    /// What it can be had as.
    fn kinds(&self) -> &'static [&'static str] {
        match self {
            Put::Png(_) => &[PNG],
            Put::Text(_) => &TEXT,
        }
    }
}

/// What was copied, if it's something to look for.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Scan(Copied),
    Mining(mining::Copied),
    /// The Probe Scanner's results. They may have sites to mine as well,
    /// which come on their own.
    Probes(Vec<probes::Found>),
}

/// What to look for. Nothing is read when it's none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Watched {
    pub pilots: bool,
    pub dscans: bool,
    /// Sites to mine, wherever they're copied.
    pub mining: bool,
    /// Survey scans.
    pub surveys: bool,
    /// What's in a mining hold.
    pub holds: bool,
    /// The Probe Scanner's results, for the wormholes: only if they're copied
    /// in the game, or it isn't known where they're from.
    pub probes: bool,
}

impl Watched {
    /// Whether what was copied should open by itself. Any two words on two
    /// lines could be pilots, so those count only if they were copied
    /// `in_game`; a d-scan can't be mistaken, and may come from a friend.
    fn wants(self, copied: &Copied, in_game: bool) -> bool {
        match copied {
            Copied::DScan(_) => self.dscans,
            Copied::Pilots(names) | Copied::Fleet { pilots: names, .. } => {
                self.pilots && names.len() > 1 && in_game
            }
        }
    }
}

/// What the clipboard held when asked.
#[derive(Debug, PartialEq)]
pub enum Pasted {
    Scan(Copied),
    OtherText,
    /// None that could be had.
    NoText,
}

/// A way to the clipboard.
trait Backend {
    /// Readable when there's something for `dispatch`.
    fn fd(&self) -> BorrowedFd<'_>;
    /// Handle what came. True: something else is on the clipboard, put
    /// there by another program.
    fn dispatch(&mut self) -> Result<bool>;
    /// The text on the clipboard, if it's text and no secret.
    fn read(&mut self) -> Option<String>;
    /// The same as a piece of a web page, if it was copied from one.
    fn read_html(&mut self) -> Option<String>;
    fn put(&mut self, what: Put) -> Result<()>;
}

enum Asked {
    Put {
        what: Put,
        done: mpsc::Sender<Result<()>>,
    },
    Paste(mpsc::Sender<Pasted>),
}

/// The thread that has the clipboard. It ends with this.
pub struct Clipboard {
    watched: Arc<Mutex<Watched>>,
    works: Arc<AtomicBool>,
    asking: Asking,
}

impl Clipboard {
    /// Call `found` with what's copied from now on, and the client it was
    /// copied in, which `in_game` tells.
    pub fn start(
        watched: Watched,
        in_game: impl Fn() -> Option<u32> + Send + 'static,
        found: impl Fn(Found, Option<u32>) + Send + 'static,
    ) -> Result<Clipboard> {
        let (wake, woken) = UnixStream::pair()?;
        woken.set_nonblocking(true)?;
        let (send, asked) = mpsc::channel();
        let watched = Arc::new(Mutex::new(watched));
        // Until it turns out otherwise.
        let works = Arc::new(AtomicBool::new(true));
        let watcher = Watcher {
            watched: watched.clone(),
            works: works.clone(),
            woken,
            asked,
            in_game: Box::new(in_game),
            found: Box::new(found),
        };
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || watcher.run())?;
        Ok(Clipboard {
            watched,
            works,
            asking: Asking {
                send,
                wake: Arc::new(wake),
            },
        })
    }

    pub fn watch(&self, watched: Watched) {
        *self.watched.lock().unwrap() = watched;
    }

    /// Whether there's a way to the clipboard.
    pub fn works(&self) -> bool {
        self.works.load(Ordering::Relaxed)
    }

    /// To ask for something from another thread.
    pub fn asking(&self) -> Asking {
        self.asking.clone()
    }
}

/// See [`Clipboard::asking`]. These wait for the answer: they aren't for
/// the UI thread.
#[derive(Clone)]
pub struct Asking {
    send: mpsc::Sender<Asked>,
    wake: Arc<UnixStream>,
}

impl Asking {
    /// Put something on the clipboard.
    pub fn put(&self, what: Put) -> Result<()> {
        let (done, answer) = mpsc::channel();
        let gone = || anyhow!("the clipboard can't be reached");
        self.ask(Asked::Put { what, done }).ok_or_else(gone)?;
        answer.recv().map_err(|_| gone())?
    }

    /// What's on the clipboard.
    pub fn paste(&self) -> Pasted {
        let (done, answer) = mpsc::channel();
        let asked = self.ask(Asked::Paste(done));
        asked
            .and_then(|()| answer.recv().ok())
            .unwrap_or(Pasted::NoText)
    }

    fn ask(&self, what: Asked) -> Option<()> {
        self.send.send(what).ok()?;
        (&*self.wake).write_all(&[0]).ok()
    }
}

struct Watcher {
    watched: Arc<Mutex<Watched>>,
    works: Arc<AtomicBool>,
    woken: UnixStream,
    asked: mpsc::Receiver<Asked>,
    in_game: Box<dyn Fn() -> Option<u32> + Send>,
    found: Box<dyn Fn(Found, Option<u32>) + Send>,
}

/// The [`Clipboard`] is gone: nobody's left to ask.
struct Gone;

impl Watcher {
    fn run(&self) {
        let mut told = false;
        loop {
            let problem = match open() {
                Ok(mut backend) => {
                    self.works.store(true, Ordering::Relaxed);
                    told = false;
                    match self.serve(backend.as_mut()) {
                        Ok(Gone) => return,
                        Err(e) => e,
                    }
                }
                Err(e) => e,
            };
            self.works.store(false, Ordering::Relaxed);
            if !told {
                eprintln!("Scanner: can't watch the clipboard: {problem:#}");
                told = true;
            }
            let again = Instant::now() + RETRY;
            while readable(self.woken.as_fd(), again) {
                if let Err(Gone) = self.answer(None) {
                    return;
                }
            }
        }
    }

    /// Until there's no need for it any more, or it fails.
    fn serve(&self, backend: &mut dyn Backend) -> Result<Gone> {
        loop {
            let (woken, came) = wait(&self.woken, backend.fd())?;
            // First what happened before it was asked for something. Until
            // there's nothing left, not once: while it waits for an answer,
            // a backend may take in events that `wait` then can't see.
            while (woken || came) && backend.dispatch()? {
                self.look(backend);
            }
            if woken {
                if let Err(Gone) = self.answer(Some(backend)) {
                    return Ok(Gone);
                }
                while backend.dispatch()? {
                    self.look(backend);
                }
            }
        }
    }

    /// Do what was asked, or say that it can't be done.
    fn answer(&self, mut backend: Option<&mut dyn Backend>) -> Result<(), Gone> {
        let mut bytes = [0; 64];
        if matches!((&self.woken).read(&mut bytes), Ok(0)) {
            return Err(Gone);
        }
        while let Ok(asked) = self.asked.try_recv() {
            match asked {
                Asked::Put { what, done } => {
                    let _ = done.send(match &mut backend {
                        Some(backend) => backend.put(what),
                        None => Err(anyhow!("the clipboard can't be reached")),
                    });
                }
                Asked::Paste(done) => {
                    let text = backend.as_mut().and_then(|b| b.read());
                    let _ = done.send(match text.as_deref().map(parse::read) {
                        Some(Some(copied)) => Pasted::Scan(copied),
                        Some(None) => Pasted::OtherText,
                        None => Pasted::NoText,
                    });
                }
            }
        }
        Ok(())
    }

    fn look(&self, backend: &mut dyn Backend) {
        let watched = *self.watched.lock().unwrap();
        if watched == Watched::default() {
            return;
        }
        // Anything else is dropped here.
        let Some(text) = backend.read() else {
            return;
        };
        if let Some(copied) = parse::read(&text) {
            let client = (self.in_game)();
            if watched.wants(&copied, client.is_some()) {
                (self.found)(Found::Scan(copied), client);
            }
            return;
        }
        if watched.probes {
            if let Some(found) = probes::read(&text) {
                if let Some(client) = (self.in_game)() {
                    (self.found)(Found::Probes(found), Some(client));
                }
            }
        }
        if watched.mining || watched.surveys || watched.holds {
            let html = || watched.mining.then(|| backend.read_html())?;
            let copied = mining::read(&text, html, now());
            let wanted = |c: &mining::Copied| match c {
                mining::Copied::Survey(_) => watched.surveys,
                mining::Copied::Hold(_) => watched.holds,
                _ => watched.mining,
            };
            if let Some(copied) = copied.filter(wanted) {
                (self.found)(Found::Mining(copied), (self.in_game)());
            }
        }
    }
}

fn open() -> Result<Box<dyn Backend>> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match wayland::open() {
            Ok(Some(backend)) => return Ok(backend),
            Ok(None) => {}
            Err(e) => eprintln!("Scanner: the clipboard on Wayland: {e:#}"),
        }
    }
    Ok(Box::new(x11::X11::open()?))
}

/// Wait for either to be readable, or closed.
fn wait(a: &UnixStream, b: BorrowedFd) -> Result<(bool, bool)> {
    let mut fds = [
        PollFd::new(a.as_fd(), PollFlags::POLLIN),
        PollFd::new(b, PollFlags::POLLIN),
    ];
    match poll(&mut fds, PollTimeout::NONE) {
        Ok(_) | Err(nix::errno::Errno::EINTR) => {}
        Err(e) => return Err(e.into()),
    }
    let ready = |fd: &PollFd| fd.any().unwrap_or(false);
    Ok((ready(&fds[0]), ready(&fds[1])))
}

/// Wait for `fd` to be readable until `end`.
fn readable(fd: BorrowedFd, end: Instant) -> bool {
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let timeout = PollTimeout::try_from(left.as_millis().max(1)).unwrap_or(PollTimeout::MAX);
        match poll(&mut [PollFd::new(fd, PollFlags::POLLIN)], timeout) {
            Ok(0) => return false,
            Ok(_) => return true,
            Err(nix::errno::Errno::EINTR) => {}
            Err(_) => return false,
        }
    }
}

/// All that comes through a pipe, unless it's too long or too slow.
fn read_pipe(mut pipe: impl Read + AsFd, longest: usize) -> Option<Vec<u8>> {
    let end = Instant::now() + PATIENCE;
    let mut text = Vec::new();
    let mut part = [0; 16 * 1024];
    loop {
        if !readable(pipe.as_fd(), end) {
            return None;
        }
        match pipe.read(&mut part) {
            Ok(0) => return Some(text),
            Ok(n) => text.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if text.len() > longest {
            return None;
        }
    }
}

/// The kind of text to ask for among those offered, spelled as it was;
/// none for what isn't text, or is a secret.
fn text_kind(offered: &[String]) -> Option<&str> {
    let find = |kind: &str| offered.iter().find(|o| o.eq_ignore_ascii_case(kind));
    if find(SECRET).is_some() {
        return None;
    }
    TEXT.into_iter().find_map(find).map(String::as_str)
}

fn html_kind(offered: &[String]) -> Option<&str> {
    text_kind(offered)?;
    let html = offered.iter().find(|o| o.eq_ignore_ascii_case(HTML));
    html.map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_text_that_is_no_secret() {
        let kind = |offered: &[&str]| {
            let offered: Vec<String> = offered.iter().map(|o| o.to_string()).collect();
            text_kind(&offered).map(str::to_string)
        };
        let is = |kind: &str| Some(kind.to_string());
        assert_eq!(kind(&["image/png", "text/plain"]), is("text/plain"));
        assert_eq!(kind(&["STRING", "TEXT", "UTF8_STRING"]), is("UTF8_STRING"));
        // Asked for as it's offered.
        let loud = "text/plain;charset=UTF-8";
        assert_eq!(kind(&["UTF8_STRING", loud]), is(loud));
        assert_eq!(kind(&["image/png"]), None);
        assert_eq!(kind(&["text/plain", SECRET]), None);
        let html = |offered: &[&str]| {
            let offered: Vec<String> = offered.iter().map(|o| o.to_string()).collect();
            html_kind(&offered).map(str::to_string)
        };
        assert_eq!(html(&["text/plain", HTML]), is(HTML));
        assert_eq!(html(&["text/plain"]), None);
        assert_eq!(html(&["text/plain", HTML, SECRET]), None);
    }

    #[test]
    fn pilots_only_from_the_game() {
        let both = Watched {
            pilots: true,
            dscans: true,
            mining: false,
            surveys: false,
            holds: false,
            probes: false,
        };
        let pilots = |n: usize| Copied::Pilots(vec!["Ana Prime".into(); n]);
        assert!(both.wants(&pilots(2), true));
        assert!(!both.wants(&pilots(2), false));
        assert!(!both.wants(&pilots(1), true));
        assert!(both.wants(&Copied::DScan(vec![]), false));
        let neither = Watched::default();
        assert!(!neither.wants(&pilots(2), true));
        assert!(!neither.wants(&Copied::DScan(vec![]), true));
    }

    /// A clipboard that holds a text, then another.
    struct Fake {
        wake: UnixStream,
        texts: Vec<&'static str>,
    }

    impl Backend for Fake {
        fn fd(&self) -> BorrowedFd<'_> {
            self.wake.as_fd()
        }
        fn dispatch(&mut self) -> Result<bool> {
            Ok(false)
        }
        fn read(&mut self) -> Option<String> {
            self.texts.pop().map(str::to_string)
        }
        fn read_html(&mut self) -> Option<String> {
            None
        }
        fn put(&mut self, _: Put) -> Result<()> {
            Err(anyhow!("no"))
        }
    }

    #[test]
    fn answers_until_nobody_asks() {
        let (wake, woken) = UnixStream::pair().unwrap();
        let (send, asked) = mpsc::channel();
        let watcher = Watcher {
            watched: Arc::default(),
            works: Arc::default(),
            woken,
            asked,
            in_game: Box::new(|| None),
            found: Box::new(|_, _| {}),
        };
        let asking = Asking {
            send,
            wake: Arc::new(wake),
        };
        let thread = std::thread::spawn(move || {
            let (wake, _other) = UnixStream::pair().unwrap();
            let texts = vec!["My diary, page 1!", "587\tRifter\tRifter\t-"];
            let served = watcher.serve(&mut Fake { wake, texts });
            assert!(matches!(served, Ok(Gone)));
        });
        assert!(matches!(asking.paste(), Pasted::Scan(Copied::DScan(_))));
        assert_eq!(asking.paste(), Pasted::OtherText);
        assert_eq!(asking.paste(), Pasted::NoText);
        assert!(asking.put(Put::Text("a".into())).is_err());
        drop(asking);
        thread.join().unwrap();
    }

    #[test]
    fn sites_only_if_asked_for_and_secrets_dropped() {
        const SITES: &str = "Jita\tVeldspar Deposit";
        let look = |text, mining, surveys| {
            let (_, woken) = UnixStream::pair().unwrap();
            let found: Arc<Mutex<Vec<Found>>> = Arc::default();
            let (tell, client) = (found.clone(), 7);
            let watched = Watched {
                pilots: true,
                dscans: true,
                mining,
                surveys,
                holds: false,
                probes: false,
            };
            let watcher = Watcher {
                watched: Arc::new(Mutex::new(watched)),
                works: Arc::default(),
                woken,
                asked: mpsc::channel().1,
                in_game: Box::new(move || Some(client)),
                found: Box::new(move |what, _| tell.lock().unwrap().push(what)),
            };
            let (wake, _other) = UnixStream::pair().unwrap();
            let texts = vec![text];
            watcher.look(&mut Fake { wake, texts });
            let found = found.lock().unwrap();
            found.first().cloned()
        };
        assert!(matches!(look(SITES, true, false), Some(Found::Mining(_))));
        assert_eq!(look(SITES, false, false), None);
        assert_eq!(look("correct horse\tbattery staple", true, false), None);
        const SURVEY: &str = "Veldspar\t9,000\t900 m3\t-\t21 km";
        assert!(matches!(
            look(SURVEY, false, true),
            Some(Found::Mining(mining::Copied::Survey(_)))
        ));
        assert_eq!(look(SURVEY, true, false), None);
        assert_eq!(look(SITES, false, true), None);
        let dscan = look("587\tRifter\tRifter\t-", true, false);
        assert!(matches!(dscan, Some(Found::Scan(Copied::DScan(_)))));
    }

    #[test]
    fn a_pipe_is_read_to_its_end() {
        let (read, mut write) = std::io::pipe().unwrap();
        write.write_all(b"one\ntwo").unwrap();
        drop(write);
        assert_eq!(read_pipe(read, LONGEST).as_deref(), Some(&b"one\ntwo"[..]));

        let (read, mut write) = std::io::pipe().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = write.write_all(&vec![b'a'; LONGEST + 1]);
        });
        assert_eq!(read_pipe(read, LONGEST), None, "too long");
        writer.join().unwrap();
    }
}
