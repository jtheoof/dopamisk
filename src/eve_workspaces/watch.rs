//! Listening to Hyprland and Sway. What they say happened only tells when to
//! look: the whole desktop is asked for each time, which takes them a few
//! milliseconds.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures::channel::mpsc::UnboundedSender;
use serde_json::Value;

use super::places::{Desktop, Places};
use super::Eve;
use crate::eve_monitor::is_client;
use crate::wayland_backends::{run_hyprctl, SwayManager};
use crate::window_manager::{detect_wayland_compositor, WaylandCompositor};

/// One switch says several things in a row: look once they're all said.
const SETTLE: Duration = Duration::from_millis(10);
/// How long after the desktop stopped answering to try again.
const RETRY: Duration = Duration::from_secs(5);

/// What Hyprland says when another workspace is shown, or a window is
/// somewhere else.
const HYPRLAND: [&str; 11] = [
    "workspace",
    "focusedmon",
    "activespecial",
    "moveworkspace",
    "renameworkspace",
    "destroyworkspace",
    "openwindow",
    "closewindow",
    "movewindow",
    "monitoradded",
    "monitorremoved",
];

/// Sway's messages begin with this, then the length and the kind.
const SWAY_MAGIC: &[u8] = b"i3-ipc";
const SWAY_HEADER: usize = 14;
const SWAY_SUBSCRIBE: u32 = 2;
const SWAY_WINDOW: u32 = 0x8000_0003;

/// Watch on a thread of its own, and send what's known each time that changes.
/// It ends once nobody listens, at the next thing that happens.
pub fn spawn(send: UnboundedSender<Eve>) {
    let watch = move || {
        let mut places = Places::default();
        let mut said = None;
        while !send.is_closed() {
            let mut tell = |eve: Eve| {
                if said.as_ref() != Some(&eve) {
                    said = Some(eve.clone());
                    let _ = send.unbounded_send(eve);
                }
                !send.is_closed()
            };
            let Err(e) = follow(&mut places, &mut tell) else {
                return;
            };
            // Once, however long it lasts.
            let news = said != Some(Eve::Unknown);
            if news {
                eprintln!("Dock: couldn't tell which workspaces have EVE: {e:#}");
                said = Some(Eve::Unknown);
                let _ = send.unbounded_send(Eve::Unknown);
            }
            std::thread::sleep(RETRY);
        }
    };
    let thread = std::thread::Builder::new().name("eve-workspaces".into());
    if let Err(e) = thread.spawn(watch) {
        eprintln!("Dock: couldn't watch the workspaces: {e}");
    }
}

/// Until `tell` says that nobody listens, or the desktop doesn't answer.
fn follow(places: &mut Places, tell: &mut dyn FnMut(Eve) -> bool) -> Result<()> {
    // Before the first look, not to miss what happens right after it.
    let mut events = Events::connect()?;
    loop {
        let eve = places.look(&ask()?, Instant::now());
        if !tell(eve) {
            return Ok(());
        }
        let left = |until: Instant| until.saturating_duration_since(Instant::now());
        // Until something matters, or a workspace no longer does.
        while !events.next(places.next().map(left))?.unwrap_or(true) {}
        let settled = Instant::now() + SETTLE;
        while left(settled) > Duration::ZERO && events.next(Some(left(settled)))?.is_some() {}
    }
}

fn ask() -> Result<Desktop> {
    if detect_wayland_compositor() == WaylandCompositor::Sway {
        return Ok(Desktop::of_sway(&SwayManager.get_tree()?, is_client));
    }
    let ask = |what: &str| -> Result<Vec<Value>> {
        let out = run_hyprctl(&[what.into(), "-j".into()])?;
        serde_json::from_slice(&out).context("parse hyprctl's answer")
    };
    Ok(Desktop::of_hyprland(
        &ask("monitors")?,
        &ask("clients")?,
        is_client,
    ))
}

/// What the desktop says as it happens.
struct Events {
    socket: UnixStream,
    /// Read, and not looked at yet.
    read: Vec<u8>,
    /// Takes the first one off: whether it matters. `None` while it's not whole.
    take: fn(&mut Vec<u8>) -> Result<Option<bool>>,
}

impl Events {
    fn connect() -> Result<Self> {
        let var = |name: &str| std::env::var_os(name).with_context(|| format!("no {name}"));
        let (socket, take): (_, fn(&mut Vec<u8>) -> _) = match detect_wayland_compositor() {
            WaylandCompositor::Sway => {
                let mut socket = UnixStream::connect(var("SWAYSOCK")?).context("reach Sway")?;
                let wanted = br#"["workspace","window","output"]"#;
                socket.write_all(&sway_message(SWAY_SUBSCRIBE, wanted))?;
                (socket, take_sway)
            }
            _ => {
                let path = Path::new(&var("XDG_RUNTIME_DIR")?)
                    .join("hypr")
                    .join(var("HYPRLAND_INSTANCE_SIGNATURE")?)
                    .join(".socket2.sock");
                let socket = UnixStream::connect(path).context("reach Hyprland")?;
                (socket, take_hyprland)
            }
        };
        Ok(Events {
            socket,
            read: Vec::new(),
            take,
        })
    }

    /// Wait for the next one: whether it matters. `None` if there's none in the
    /// time given.
    fn next(&mut self, within: Option<Duration>) -> Result<Option<bool>> {
        // Zero would be an error, not no time.
        let within = within.map(|t| t.max(Duration::from_millis(1)));
        self.socket.set_read_timeout(within)?;
        loop {
            if let Some(matters) = (self.take)(&mut self.read)? {
                return Ok(Some(matters));
            }
            let mut more = [0; 4096];
            match self.socket.read(&mut more) {
                Ok(0) => anyhow::bail!("the desktop hung up"),
                Ok(n) => self.read.extend_from_slice(&more[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) => return Err(e).context("listen to the desktop"),
            }
        }
    }
}

/// A line each: "workspace>>2".
fn take_hyprland(read: &mut Vec<u8>) -> Result<Option<bool>> {
    let Some(end) = read.iter().position(|b| *b == b'\n') else {
        return Ok(None);
    };
    let line: Vec<u8> = read.drain(..=end).collect();
    let line = String::from_utf8_lossy(&line);
    let name = line.split(">>").next().unwrap_or_default();
    Ok(Some(HYPRLAND.contains(&name)))
}

fn take_sway(read: &mut Vec<u8>) -> Result<Option<bool>> {
    if read.len() < SWAY_HEADER {
        return Ok(None);
    }
    anyhow::ensure!(read.starts_with(SWAY_MAGIC), "Sway said something else");
    let number = |at: usize| {
        let bytes = [read[at], read[at + 1], read[at + 2], read[at + 3]];
        u32::from_ne_bytes(bytes)
    };
    let (length, kind) = (number(6) as usize, number(10));
    if read.len() < SWAY_HEADER + length {
        return Ok(None);
    }
    let message: Vec<u8> = read.drain(..SWAY_HEADER + length).collect();
    let said: Value = serde_json::from_slice(&message[SWAY_HEADER..]).context("parse Sway")?;
    Ok(Some(match kind {
        SWAY_SUBSCRIBE => {
            anyhow::ensure!(said["success"] == true, "Sway doesn't say what happens");
            false
        }
        // Not each time a title or the focus changes.
        SWAY_WINDOW => matches!(said["change"].as_str(), Some("new" | "close" | "move")),
        _ => true,
    }))
}

fn sway_message(kind: u32, body: &[u8]) -> Vec<u8> {
    let length = body.len() as u32;
    [SWAY_MAGIC, &length.to_ne_bytes(), &kind.to_ne_bytes(), body].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_says_what_matters() {
        let mut read = b"activewindow>>eve,EVE\nworkspace>>2\nworkspacev2>>2,2\nopenwin".to_vec();
        let mut next = || take_hyprland(&mut read).unwrap();
        assert_eq!(
            [next(), next(), next()],
            [Some(false), Some(true), Some(false)]
        );
        assert_eq!(next(), None);
        read.extend_from_slice(b"dow>>1,2,a,b\n");
        assert_eq!(take_hyprland(&mut read).unwrap(), Some(true));
        assert!(read.is_empty());
    }

    #[test]
    fn sway_says_what_matters() {
        let mut read = sway_message(SWAY_SUBSCRIBE, br#"{"success": true}"#);
        read.extend(sway_message(SWAY_WINDOW, br#"{"change": "title"}"#));
        read.extend(sway_message(SWAY_WINDOW, br#"{"change": "move"}"#));
        read.extend(sway_message(0x8000_0000, br#"{"change": "focus"}"#));
        let last = read.split_off(read.len() - 3);
        let mut next = || take_sway(&mut read).unwrap();
        assert_eq!(
            [next(), next(), next()],
            [Some(false), Some(false), Some(true)]
        );
        assert_eq!(next(), None);
        read.extend(last);
        assert_eq!(take_sway(&mut read).unwrap(), Some(true));

        let mut refused = sway_message(SWAY_SUBSCRIBE, br#"{"success": false}"#);
        assert!(take_sway(&mut refused).is_err());
    }
}
