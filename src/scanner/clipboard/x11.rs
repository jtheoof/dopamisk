//! The clipboard of the X server, told of changes by XFIXES.

use super::{html_kind, readable, text_kind, Backend, Put, LONGEST, LONGEST_HTML, PATIENCE};
use anyhow::{bail, Context, Result};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::time::Instant;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, GetAtomNameReply, PropMode,
    Property, SelectionNotifyEvent, SelectionRequestEvent, Timestamp, Window, WindowClass,
    SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

// DOPAMISK_CLIPBOARD is where the text asked for is put, on our window.
x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        INCR,
        PNG: b"image/png",
        UTF8_STRING,
        TEXT_UTF8: b"text/plain;charset=utf-8",
        TEXT_PLAIN: b"text/plain",
        DOPAMISK_CLIPBOARD,
    }
}

/// More kinds of one text than any program offers.
const MOST_KINDS: usize = 256;

pub struct X11 {
    conn: RustConnection,
    root: Window,
    /// Told of changes, and the owner of what we copy.
    window: Window,
    atoms: Atoms,
    /// Since when the clipboard's is the text to ask for.
    since: Timestamp,
    changed: bool,
    copied: Option<Put>,
}

fn make_window(conn: &RustConnection, root: Window) -> Result<Window> {
    let window = conn.generate_id()?;
    conn.create_window(
        0,
        window,
        root,
        -1,
        -1,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    Ok(window)
}

impl X11 {
    pub fn open() -> Result<X11> {
        let (conn, screen) = x11rb::connect(None).context("connect to the X server")?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        conn.xfixes_query_version(5, 0)?
            .reply()
            .context("the X server has no XFIXES")?;
        let window = make_window(&conn, root)?;
        conn.xfixes_select_selection_input(
            window,
            atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?;
        conn.flush()?;
        Ok(X11 {
            conn,
            root,
            window,
            atoms,
            since: x11rb::CURRENT_TIME,
            changed: false,
            copied: None,
        })
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::XfixesSelectionNotify(ev) if ev.selection == self.atoms.CLIPBOARD => {
                self.changed = ev.owner != x11rb::NONE && ev.owner != self.window;
                self.since = ev.selection_timestamp;
            }
            Event::SelectionRequest(ev) => self.hand_over(ev)?,
            Event::SelectionClear(_) => {
                // It may be about what was copied before this.
                let owner = self.conn.get_selection_owner(self.atoms.CLIPBOARD)?;
                if owner.reply()?.owner != self.window {
                    self.copied = None;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// What `what` can be had as.
    fn targets(&self, what: &Put) -> Vec<Atom> {
        let atoms = &self.atoms;
        match what {
            Put::Png(_) => vec![atoms.PNG],
            Put::Text(_) => vec![
                atoms.TEXT_UTF8,
                atoms.UTF8_STRING,
                atoms.TEXT_PLAIN,
                AtomEnum::STRING.into(),
            ],
        }
    }

    /// Give what's copied to the program that asks for it.
    fn hand_over(&self, ev: SelectionRequestEvent) -> Result<()> {
        let property = if ev.property == x11rb::NONE {
            ev.target
        } else {
            ev.property
        };
        let given = match &self.copied {
            Some(what) if self.targets(what).contains(&ev.target) => {
                self.conn.change_property8(
                    PropMode::REPLACE,
                    ev.requestor,
                    property,
                    ev.target,
                    what.bytes(),
                )?;
                true
            }
            Some(what) if ev.target == self.atoms.TARGETS => {
                let mut targets = vec![self.atoms.TARGETS];
                targets.extend(self.targets(what));
                self.conn.change_property32(
                    PropMode::REPLACE,
                    ev.requestor,
                    property,
                    AtomEnum::ATOM,
                    &targets,
                )?;
                true
            }
            _ => false,
        };
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: ev.time,
            requestor: ev.requestor,
            selection: ev.selection,
            target: ev.target,
            property: if given { property } else { x11rb::NONE },
        };
        self.conn
            .send_event(false, ev.requestor, EventMask::NO_EVENT, answer)?;
        self.conn.flush()?;
        Ok(())
    }

    /// The next event that `wanted` takes something from; the others are
    /// handled as usual.
    fn expect<T>(&mut self, end: Instant, wanted: impl Fn(&Event) -> Option<T>) -> Option<T> {
        loop {
            while let Some(event) = self.conn.poll_for_event().ok()? {
                if let Some(found) = wanted(&event) {
                    return Some(found);
                }
                self.handle(event).ok()?;
            }
            if !readable(self.conn.stream().as_fd(), end) {
                return None;
            }
        }
    }

    /// The clipboard as `target`.
    fn fetch(&mut self, target: Atom, end: Instant, longest: usize) -> Option<Vec<u8>> {
        // A window for each, so that what an owner still sends after we
        // gave up on it isn't taken for the next answer.
        let window = make_window(&self.conn, self.root).ok()?;
        let answer = self.fetch_on(window, target, end, longest);
        let _ = self.conn.destroy_window(window);
        let _ = self.conn.flush();
        answer
    }

    fn fetch_on(
        &mut self,
        window: Window,
        target: Atom,
        end: Instant,
        longest: usize,
    ) -> Option<Vec<u8>> {
        let property = self.atoms.DOPAMISK_CLIPBOARD;
        self.conn
            .convert_selection(window, self.atoms.CLIPBOARD, target, property, self.since)
            .ok()?;
        self.conn.flush().ok()?;
        let given = self.expect(end, |ev| match ev {
            Event::SelectionNotify(ev) if ev.requestor == window => {
                Some(ev.property != x11rb::NONE)
            }
            _ => None,
        })?;
        if !given {
            return None;
        }
        let (kind, first) = self.take_property(window, longest)?;
        if kind != self.atoms.INCR {
            return Some(first);
        }
        // Long texts come in parts, each when the last one was taken; an
        // empty one ends it.
        let mut all = Vec::new();
        loop {
            self.expect(end, |ev| match ev {
                Event::PropertyNotify(ev)
                    if ev.window == window
                        && ev.atom == property
                        && ev.state == Property::NEW_VALUE =>
                {
                    Some(())
                }
                _ => None,
            })?;
            let (_, part) = self.take_property(window, longest)?;
            if part.is_empty() {
                return Some(all);
            }
            all.extend(part);
            if all.len() > longest {
                return None;
            }
        }
    }

    /// Its type and value; none when it's too long.
    fn take_property(&self, window: Window, longest: usize) -> Option<(Atom, Vec<u8>)> {
        let property = self.atoms.DOPAMISK_CLIPBOARD;
        let most = (longest / 4) as u32;
        let reply = self
            .conn
            .get_property(true, window, property, AtomEnum::ANY, 0, most)
            .ok()?
            .reply()
            .ok()?;
        (reply.bytes_after == 0).then_some((reply.type_, reply.value))
    }

    fn atom(&self, name: &str) -> Option<Atom> {
        let cookie = self.conn.intern_atom(false, name.as_bytes()).ok()?;
        Some(cookie.reply().ok()?.atom)
    }

    /// What the clipboard can be had as: all of it or nothing, as one of
    /// them may say that it's a secret.
    fn offered(&mut self, end: Instant) -> Option<Vec<String>> {
        let atoms = self.fetch(self.atoms.TARGETS, end, LONGEST)?;
        let (atoms, _) = atoms.as_chunks::<4>();
        if atoms.len() > MOST_KINDS {
            return None;
        }
        let asked: Vec<_> = atoms
            .iter()
            .map(|a| self.conn.get_atom_name(Atom::from_ne_bytes(*a)))
            .collect::<Result<_, _>>()
            .ok()?;
        let name = |r: GetAtomNameReply| String::from_utf8_lossy(&r.name).into_owned();
        let names = asked.into_iter().map(|c| c.reply().map(name));
        names.collect::<Result<_, _>>().ok()
    }

    fn read_as(&mut self, kind: fn(&[String]) -> Option<&str>, longest: usize) -> Option<String> {
        let end = Instant::now() + PATIENCE;
        let offered = self.offered(end)?;
        if self.changed {
            // That was about something else than what's there now, which
            // gets its turn.
            return None;
        }
        let target = self.atom(kind(&offered)?)?;
        let text = self.fetch(target, end, longest)?;
        if self.changed {
            // It may be of what's there now, which may be a secret.
            return None;
        }
        String::from_utf8(text).ok()
    }
}

impl Backend for X11 {
    fn fd(&self) -> BorrowedFd<'_> {
        self.conn.stream().as_fd()
    }

    fn dispatch(&mut self) -> Result<bool> {
        while let Some(event) = self.conn.poll_for_event()? {
            self.handle(event)?;
        }
        Ok(std::mem::take(&mut self.changed))
    }

    fn read(&mut self) -> Option<String> {
        self.read_as(text_kind, LONGEST)
    }

    fn read_html(&mut self) -> Option<String> {
        self.read_as(html_kind, LONGEST_HTML)
    }

    fn put(&mut self, what: Put) -> Result<()> {
        // What's left is for the request itself.
        if what.bytes().len() + 1024 > self.conn.maximum_request_bytes() {
            bail!("it's too large for the X server");
        }
        self.copied = Some(what);
        self.conn
            .set_selection_owner(self.window, self.atoms.CLIPBOARD, x11rb::CURRENT_TIME)?;
        let owner = self.conn.get_selection_owner(self.atoms.CLIPBOARD)?;
        if owner.reply()?.owner != self.window {
            bail!("another program keeps the clipboard");
        }
        Ok(())
    }
}
