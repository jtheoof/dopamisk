//! The websites sites come from: hearing from their pages' scripts, asking
//! their JSON addresses, and setting one up.
//!
//! One that's being set up is a [`Draft`]: nothing of it is kept, nor on the
//! map, before it's saved.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt as _;
use gpui::{App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter};

use super::Mining;
use crate::config::Config;
use crate::eve_api::fake_eve;
use crate::eve_login::Token;
use crate::intel::positions::now;
use crate::mining::book::{Report, Source};
use crate::mining::columns::{read, read_best, Missing, Picks, Reading, Role};
use crate::mining::feed::{self, Told};
use crate::mining::keys;
use crate::mining::listen::{new_key, Door, Listener, Sent, PORT};
use crate::mining::script::script;
use crate::mining::settings::{address, BadAddress, SourceSettings, Way};
use crate::mining::table::Table;
use crate::panel::history::{Form, Forms};
use crate::panel::store::Store;

/// Why a source told nothing the last time.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// The page has no table at all.
    NoTable,
    Table(Missing),
    Feed(feed::Trouble),
    Key(keys::Trouble),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::NoTable => f.write_str("The page has no table. Are you logged in there?"),
            Trouble::Table(missing) => missing.fmt(f),
            Trouble::Feed(trouble) => trouble.fmt(f),
            Trouble::Key(trouble) => trouble.fmt(f),
        }
    }
}

/// How a source is doing, since Dopamisk started.
#[derive(Default)]
pub struct Doing {
    /// When it last told something, Unix time.
    pub heard: Option<i64>,
    /// What's wrong since, and when that was.
    pub trouble: Option<(Trouble, i64)>,
    /// When that began, until it's told that it stopped.
    failing: Option<i64>,
    told: bool,
    /// What a page said last: the one table that was read.
    table: Option<(Table, i64)>,
    /// When to ask an address again.
    due: i64,
    asking: bool,
    /// What an address answered last, and its name for it.
    last: Option<(String, String)>,
}

/// A source that tells nothing for so long, in seconds, has stopped: one
/// answer that doesn't come is nothing to tell.
const STOPPED: i64 = 3600;

/// A source stopped telling of its sites.
pub struct Stopped {
    /// What it's called.
    pub name: String,
    pub why: Trouble,
}

impl EventEmitter<Stopped> for Mining {}

/// Waiting is said after so long: many answers come sooner.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// What came of a draft so far.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Nothing,
    Table(Table, Reading),
    Feed(Told),
    Trouble(Trouble),
}

impl Doing {
    /// It told something.
    fn works(&mut self, now: i64) {
        self.heard = Some(now);
        (self.trouble, self.failing, self.told) = (None, None, false);
    }

    fn fails(&mut self, why: Trouble, now: i64) {
        self.trouble = Some((why, now));
        self.failing.get_or_insert(now);
    }

    /// Why it stopped, once.
    fn stopped(&mut self, now: i64) -> Option<Trouble> {
        let long = self.failing.is_some_and(|since| now - since >= STOPPED);
        if !long || self.told {
            return None;
        }
        self.told = true;
        self.trouble.as_ref().map(|(why, _)| why.clone())
    }
}

impl Found {
    pub fn reports(&self) -> Option<&[Report]> {
        match self {
            Found::Table(_, reading) if reading.missing.is_none() => Some(&reading.reports),
            Found::Feed(told) => Some(&told.reports),
            _ => None,
        }
    }
}

/// A source being set up, or set up again.
pub struct Draft {
    pub source: SourceSettings,
    /// As it was when the form was opened.
    was: SourceSettings,
    pub is_new: bool,
    /// Where its key in the keyring is for, if it may have one.
    kept: Option<String>,
    /// What was typed. None: the one in the keyring, if there is one.
    key: Option<Token>,
    pub found: Found,
    heard: i64,
    /// The script was copied for this draft.
    pub copied: bool,
    /// What it waits for: its address to answer, or its key to be kept.
    pub busy: Option<&'static str>,
    /// For long enough to say so.
    pub busy_shown: bool,
    /// Changes with what would make an answer that's on its way wrong. No two
    /// drafts have the same.
    turn: u32,
}

fn next_turn() -> u32 {
    static TURN: AtomicU32 = AtomicU32::new(0);
    TURN.fetch_add(1, Ordering::Relaxed)
}

impl Draft {
    pub fn address(&self) -> Result<reqwest::Url, BadAddress> {
        address(&self.source.address, self.source.way, fake_eve().is_some())
    }

    /// Whether the keyring may have its key: not for another website.
    pub fn may_have_key(&self) -> bool {
        let site = self.address().ok().map(|url| site(&url));
        site.is_some() && site == self.kept
    }

    /// What it's called if it has no name.
    pub fn default_name(&self) -> String {
        let url = self.address().ok();
        let host = url.as_ref().and_then(|u| u.host_str()).unwrap_or_default();
        host.trim_start_matches("www.").to_string()
    }

    pub fn can_be_saved(&self) -> bool {
        self.address().is_ok() && self.found.reports().is_some()
    }

    fn is_changed(&self) -> bool {
        self.source != self.was || self.key.is_some()
    }

    /// Whether saving it undoes nothing: its source is as it was when the
    /// form was opened, but for being paused.
    fn fits(&self, sources: &[SourceSettings]) -> bool {
        let listed = sources.iter().find(|s| s.id == self.source.id);
        let as_it_was = |s: &SourceSettings| {
            let paused = s.paused;
            *s == SourceSettings {
                paused,
                ..self.was.clone()
            }
        };
        self.is_new || listed.is_some_and(as_it_was)
    }

    /// Its source may have been paused, or resumed, since it was left.
    fn catch_up(&mut self, sources: &[SourceSettings]) {
        if let Some(listed) = sources.iter().find(|s| s.id == self.source.id) {
            self.source.paused = listed.paused;
            self.was.paused = listed.paused;
        }
    }

    /// The key that was typed, for its field, which shows dots.
    pub fn typed_key(&self) -> &str {
        self.key.as_ref().map_or("", Token::reveal)
    }

    fn start_over(&mut self) {
        self.found = Found::Nothing;
        self.end();
    }

    fn end(&mut self) {
        self.turn = next_turn();
        self.busy = None;
        self.busy_shown = false;
    }
}

pub struct Sources {
    store: Entity<Store>,
    doing: HashMap<String, Doing>,
    listener: Option<Listener>,
    /// Pages can't be heard.
    pub deaf: Option<String>,
    /// Why a key couldn't be deleted, by the ID of its source.
    pub left: BTreeMap<String, String>,
    /// Changes to the keyring that aren't done. No source is saved until
    /// they are: one could undo the other.
    changing: usize,
    send: mpsc::UnboundedSender<Sent>,
    pub draft: Option<Draft>,
    /// Those left by going back.
    pub forms: Forms<Draft>,
}

impl Sources {
    pub fn start(store: &Entity<Store>, follows: bool, cx: &mut Context<Mining>) -> Sources {
        let (send, mut sent) = mpsc::unbounded();
        if !follows {
            cx.observe(store, |m, _, cx| m.sync_sources(cx)).detach();
            cx.spawn(async move |this, cx| {
                while let Some(sent) = sent.next().await {
                    if this.update(cx, |m, cx| m.page_sent(sent, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Sources {
            store: store.clone(),
            doing: HashMap::new(),
            listener: None,
            deaf: None,
            left: BTreeMap::new(),
            changing: 0,
            send,
            draft: None,
            forms: Forms::default(),
        }
    }

    pub fn is_changing_keys(&self) -> bool {
        self.changing > 0
    }

    pub fn doing(&self, id: &str) -> Option<&Doing> {
        self.doing.get(id)
    }

    fn listed<'a>(&self, cx: &'a App) -> &'a [SourceSettings] {
        &self.store.read(cx).config().mining.sources
    }

    fn find(&self, id: &str, cx: &App) -> Option<SourceSettings> {
        self.listed(cx).iter().find(|s| s.id == id).cloned()
    }

    /// Who may send, the draft in the place of what it was made from.
    fn doors(&self, cx: &App) -> Vec<Door> {
        let draft = self.draft.as_ref();
        let is_drafts = |id: &str| draft.is_some_and(|d| d.source.id == id);
        // The browser may have the script of a form that was left.
        let left = self.forms.unsaved().and_then(|form| {
            let fits = |d: &Draft| d.fits(self.listed(cx));
            form.left(|d| (d.copied && fits(d)).then(|| d.source.clone()))?
        });
        let left = left.filter(|s| !is_drafts(&s.id));
        let is_left = |id: &str| left.as_ref().is_some_and(|s| s.id == id);
        let listed = self.listed(cx).iter();
        let listed = listed.filter(|s| !s.paused && !is_drafts(&s.id) && !is_left(&s.id));
        // One that's paused stays so, unless its script was copied again.
        let draft = draft.filter(|d| !d.source.paused || d.copied);
        let draft = draft.map(|d| &d.source);
        let door = |s: &SourceSettings| {
            let url = address(&s.address, s.way, false).ok()?;
            let open = s.way == Way::Page && !s.script.is_empty();
            open.then(|| Door {
                id: s.id.clone(),
                hash: s.script.clone(),
                origin: url.origin().ascii_serialization(),
            })
        };
        let all = listed.chain(draft).chain(&left);
        all.filter_map(door).collect()
    }

    /// What the draft waited for since `turn`, also if its form was left.
    fn answer(&mut self, turn: u32, change: impl FnOnce(&mut Draft)) {
        match &mut self.draft {
            Some(draft) if draft.turn == turn => change(draft),
            _ => {
                let left = self.forms.unsaved();
                let left = left.filter(|form| form.left(|d| d.turn == turn) == Some(true));
                left.map(|form| form.change(change));
            }
        }
    }

    /// The form that was left with a script for the source `id`, which may
    /// send by now.
    pub fn left_for(&self, id: &str) -> Option<Form<Draft>> {
        let form = self.forms.unsaved()?;
        let has = form.left(|d| d.copied && d.source.id == id);
        (has == Some(true)).then(|| form.clone())
    }
}

impl Mining {
    /// Open or close the way in for pages, and forget sources that are gone.
    pub fn sync_sources(&mut self, cx: &mut Context<Self>) {
        if self.follows {
            return;
        }
        let doors = self.sources.doors(cx);
        match (&self.sources.listener, doors.is_empty()) {
            (_, true) => {
                self.sources.listener = None;
                self.sources.deaf = None;
            }
            (Some(listener), false) => listener.set_doors(doors),
            (None, false) => self.listen(doors),
        }
        let ids: Vec<String> = self
            .sources
            .listed(cx)
            .iter()
            .map(|s| s.id.clone())
            .collect();
        self.sources.doing.retain(|id, _| ids.contains(id));
        if self.loaded && self.book.keep_sets(&ids) {
            self.changed(cx);
        }
        self.ask_due(cx);
        cx.notify();
    }

    fn listen(&mut self, doors: Vec<Door>) {
        let send = self.sources.send.clone();
        let opened = Listener::open(PORT, doors, move |sent| {
            let _ = send.unbounded_send(sent);
        });
        self.sources.deaf = match opened {
            Ok(listener) => {
                self.sources.listener = Some(listener);
                None
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => Some(format!(
                "Another program uses port {PORT}, so pages can't reach Dopamisk. Is Dopamisk \
                 running twice?"
            )),
            Err(e) => Some(format!("Pages can't reach Dopamisk: {e}.")),
        };
    }

    /// Every few seconds.
    pub(super) fn tick_sources(&mut self, cx: &mut Context<Self>) {
        if self.sources.deaf.is_some() {
            // Whoever had the port may be gone.
            self.sync_sources(cx);
        }
        self.ask_due(cx);
        self.tell_stopped(cx);
    }

    fn tell_stopped(&mut self, cx: &mut Context<Self>) {
        let now = now();
        let on: Vec<SourceSettings> = (self.sources.listed(cx).iter())
            .filter(|s| !s.paused)
            .cloned()
            .collect();
        for source in on {
            let doing = self.sources.doing.get_mut(&source.id);
            if let Some(why) = doing.and_then(|d| d.stopped(now)) {
                let name = source.name;
                cx.emit(Stopped { name, why });
            }
        }
    }

    /// The script of a page sent its tables.
    fn page_sent(&mut self, sent: Sent, cx: &mut Context<Self>) {
        let Sent {
            source: id,
            tables,
            heard,
        } = sent;
        let draft = self.sources.draft.as_ref().filter(|d| d.source.id == id);
        let source = draft.map(|d| d.source.clone()).or_else(|| {
            let form = self.sources.left_for(&id)?;
            form.left(|d| d.source.clone())
        });
        let Some(source) = source.or_else(|| self.sources.find(&id, cx)) else {
            return;
        };
        let picks = source.columns;
        let picked = picks.clone();
        // Only the table that's read is kept.
        let read = cx.background_spawn(async move {
            let (best, reading) = read_best(&tables, &picks, heard)?;
            Some((tables.into_iter().nth(best)?, reading))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |m, cx| m.page_read(&id, read, &picked, heard, cx));
        })
        .detach();
    }

    fn page_read(
        &mut self,
        id: &str,
        read: Option<(Table, Reading)>,
        picked: &Picks,
        heard: i64,
        cx: &mut Context<Self>,
    ) {
        let left = self.sources.left_for(id);
        let draft = self.sources.draft.as_mut().filter(|d| d.source.id == id);
        if draft.is_some() || left.is_some() {
            let told = |draft: &mut Draft| {
                draft.heard = heard;
                draft.found = match read {
                    Some((table, reading)) => Found::Table(table, reading),
                    None => Found::Trouble(Trouble::NoTable),
                };
                // They may have been picked while it was read.
                if draft.source.columns != *picked {
                    draft.read_again();
                }
            };
            match (draft, left) {
                (Some(draft), _) => told(draft),
                (None, Some(left)) => {
                    left.change(told);
                }
                (None, None) => {}
            }
            cx.notify();
            return;
        }
        let there = self.sources.find(id, cx).is_some_and(|s| !s.paused);
        if !there {
            return;
        }
        let doing = self.sources.doing.entry(id.to_string()).or_default();
        // A page without the table says nothing about the sites: what it
        // said before still counts.
        match read {
            Some((table, reading)) if reading.missing.is_none() => {
                doing.table = Some((table, heard));
                doing.works(heard);
                self.book.replace(&Source::Set(id.into()), reading.reports);
                self.changed(cx);
            }
            read => {
                let why = read.and_then(|(_, r)| r.missing);
                let why = why.map_or(Trouble::NoTable, Trouble::Table);
                doing.fails(why, heard);
                cx.notify();
            }
        }
    }

    fn ask_due(&mut self, cx: &mut Context<Self>) {
        if self.follows {
            return;
        }
        let now = now();
        let json = self.sources.listed(cx).iter();
        let json = json.filter(|s| s.way == Way::Json && !s.paused).cloned();
        for source in json.collect::<Vec<_>>() {
            let Ok(url) = address(&source.address, Way::Json, fake_eve().is_some()) else {
                continue;
            };
            let id = source.id;
            let doing = self.sources.doing.entry(id.clone()).or_default();
            if doing.asking || doing.due > now {
                continue;
            }
            doing.asking = true;
            doing.due = now + feed::EVERY;
            let last = doing.last.clone();
            let of = id.clone();
            let at = url.clone();
            let asked = cx.background_spawn(async move { ask(&of, &at, None, last) });
            cx.spawn(async move |this, cx| {
                let asked = asked.await;
                let _ = this.update(cx, |m, cx| m.address_said(&id, &url, asked, cx));
            })
            .detach();
        }
    }

    fn address_said(&mut self, id: &str, url: &reqwest::Url, asked: Asked, cx: &mut Context<Self>) {
        let source = self.sources.find(id, cx);
        let at = source.as_ref().filter(|s| s.way == Way::Json);
        let at = at.and_then(|s| address(&s.address, s.way, fake_eve().is_some()).ok());
        if at.as_ref() != Some(url) {
            // Set up for another address meanwhile.
            if let Some(doing) = self.sources.doing.get_mut(id) {
                doing.asking = false;
            }
            return;
        }
        let Some(doing) = self.sources.doing.get_mut(id) else {
            return;
        };
        doing.asking = false;
        if source.is_some_and(|s| s.paused) {
            return;
        }
        let now = now();
        match asked.said {
            Ok(told) => {
                doing.last = asked.last;
                doing.works(now);
                self.book.replace(&Source::Set(id.into()), told.reports);
                self.changed(cx);
            }
            Err((trouble, wait)) => {
                doing.due = now + wait;
                doing.fails(trouble, now);
                cx.notify();
            }
        }
    }

    /// Let the user unlock the keyring, then ask again.
    pub fn unlock_keys(&mut self, cx: &mut Context<Self>) {
        let unlocked = cx.background_spawn(async { keys::unlock() });
        cx.spawn(async move |this, cx| {
            if unlocked.await.is_err() {
                return;
            }
            let _ = this.update(cx, |m, cx| {
                for doing in m.sources.doing.values_mut() {
                    if matches!(doing.trouble, Some((Trouble::Key(_), _))) {
                        doing.due = 0;
                    }
                }
                m.ask_due(cx);
            });
        })
        .detach();
    }

    /// Begin a new source, or set `id` up again: with the changes that wait,
    /// if there are some.
    pub fn set_up(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let same = |d: &Draft| !d.is_new && Some(d.source.id.as_str()) == id;
        let waits = self.sources.forms.unsaved();
        let waits = waits.filter(|form| form.left(same) == Some(true)).cloned();
        if waits.is_some_and(|form| self.reopen(&form, cx)) {
            return;
        }
        let source = id.and_then(|id| self.sources.find(id, cx));
        let is_new = source.is_none();
        let source = source.unwrap_or_else(|| SourceSettings {
            // Any few random letters.
            id: new_key().map_or_else(|_| now().to_string(), |(_, h)| h[..8].to_string()),
            ..SourceSettings::default()
        });
        // What the page said last is enough to choose its columns.
        let table = self.sources.doing(&source.id).and_then(|d| d.table.clone());
        let (found, heard) = match table {
            Some((table, heard)) => {
                let reading = read(&table, &source.columns, heard);
                (Found::Table(table, reading), heard)
            }
            None => (Found::Nothing, 0),
        };
        let kept = (source.way == Way::Json && !is_new).then(|| {
            let url = address(&source.address, Way::Json, fake_eve().is_some());
            url.map(|url| site(&url)).unwrap_or_default()
        });
        self.set_aside();
        self.sources.forms.begin();
        self.sources.draft = Some(Draft {
            was: source.clone(),
            source,
            is_new,
            kept,
            key: None,
            found,
            heard,
            copied: false,
            busy: None,
            busy_shown: false,
            turn: next_turn(),
        });
        self.sync_sources(cx);
    }

    /// The open form is left as it is, for who comes back to it. Until then
    /// what its page sends is for the source as it's saved, unless the script
    /// was copied for the form.
    fn set_aside(&mut self) {
        if let Some(mut draft) = self.sources.draft.take() {
            let has_changes = draft.is_changed();
            if !has_changes {
                draft.end();
            }
            self.sources.forms.leave(draft, has_changes);
        }
    }

    /// Show the list of websites. Not while the form is being saved.
    pub fn leave_draft(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self
            .sources
            .draft
            .as_ref()
            .is_some_and(|d| d.busy.is_some());
        if busy && self.sources.is_changing_keys() {
            return false;
        }
        self.set_aside();
        self.sync_sources(cx);
        cx.notify();
        true
    }

    /// Whether the website of a form that was left can still be saved.
    fn is_good(&self, form: &Form<Draft>, cx: &App) -> bool {
        form.left(|d| d.fits(self.sources.listed(cx))) == Some(true)
    }

    /// Open a form again as it was left. Whether it's there.
    pub fn reopen(&mut self, form: &Form<Draft>, cx: &mut Context<Self>) -> bool {
        if self.sources.draft.is_some() && self.sources.forms.open() == form {
            return true;
        }
        if !self.is_good(form, cx) {
            return false;
        }
        self.set_aside();
        self.sources.draft = self.sources.forms.reopen(form);
        let sources = self.sources.listed(cx);
        if let Some(draft) = &mut self.sources.draft {
            draft.catch_up(sources);
        }
        self.sync_sources(cx);
        cx.notify();
        true
    }

    /// The form with changes that waits to be gone on with.
    pub fn unsaved(&self, cx: &App) -> Option<Form<Draft>> {
        let unsaved = self.sources.forms.unsaved();
        unsaved.filter(|form| self.is_good(form, cx)).cloned()
    }

    /// Leave the source as it was.
    pub fn drop_draft(&mut self, cx: &mut Context<Self>) {
        self.sources.draft = None;
        self.sync_sources(cx);
    }

    fn with_draft(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Draft)) {
        if let Some(draft) = &mut self.sources.draft {
            change(draft);
            if draft.is_changed() {
                // Another one waits no more, nor for anything: its script
                // isn't let in either.
                let left = self.sources.forms.unsaved();
                left.map(|form| form.change(Draft::end));
                if self.sources.forms.changed() {
                    self.sync_sources(cx);
                }
            }
            cx.notify();
        }
    }

    pub fn draft_name(&mut self, name: String, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| d.source.name = name);
    }

    /// The script is for the old address, then.
    pub fn draft_address(&mut self, address: String, cx: &mut Context<Self>) {
        let changes = |d: &Draft| d.source.address != address;
        if !self.sources.draft.as_ref().is_some_and(changes) {
            return;
        }
        self.with_draft(cx, |d| {
            d.source.address = address;
            d.source.script.clear();
            d.copied = false;
            d.start_over();
        });
        self.sync_sources(cx);
    }

    pub fn draft_way(&mut self, way: Way, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            if d.source.way != way {
                d.source.way = way;
                d.start_over();
            }
        });
        self.sync_sources(cx);
    }

    pub fn draft_key(&mut self, key: String, cx: &mut Context<Self>) {
        let key = key.trim().to_string();
        self.with_draft(cx, |d| {
            d.key = (!key.is_empty()).then(|| Token::new(key));
            d.start_over();
        });
    }

    /// Which column is what, or None to find it again.
    pub fn draft_column(&mut self, role: Role, title: Option<String>, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            d.source.columns.pick(role, title);
            d.read_again();
        });
    }

    /// What `status` means, or None if it says nothing.
    pub fn draft_status(&mut self, status: String, means: Option<bool>, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            let picks = &mut d.source.columns;
            picks.available.retain(|s| *s != status);
            picks.mined.retain(|s| *s != status);
            match means {
                Some(true) => picks.available.push(status),
                Some(false) => picks.mined.push(status),
                None => {}
            }
            d.read_again();
        });
    }

    /// Copy the draft's script, with a new key: one copied before doesn't
    /// get in any more.
    pub fn copy_script(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.sources.draft else {
            return;
        };
        let (Ok(url), Ok((key, hash))) = (draft.address(), new_key()) else {
            return;
        };
        let name = match draft.source.name.trim() {
            "" => draft.default_name(),
            name => name.to_string(),
        };
        let text = script(&draft.source.id, &name, &url, &key);
        self.with_draft(cx, |d| {
            d.source.script = hash;
            d.copied = true;
            d.start_over();
        });
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.sync_sources(cx);
    }

    /// The draft waits for something, which is said if it takes a while.
    /// What was there before stays until then.
    fn begin(&mut self, what: &'static str, cx: &mut Context<Self>) -> u32 {
        let Some(draft) = &mut self.sources.draft else {
            return 0;
        };
        draft.end();
        draft.busy = Some(what);
        let turn = draft.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |m, cx| {
                m.sources.answer(turn, |draft| draft.busy_shown = true);
                cx.notify();
            });
        })
        .detach();
        turn
    }

    /// Ask the draft's address, to see what it tells.
    pub fn check_address(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.sources.draft else {
            return;
        };
        let Ok(url) = draft.address() else { return };
        if draft.busy.is_some() {
            return;
        }
        let (id, key) = (draft.source.id.clone(), draft.key.clone());
        let turn = self.begin("Asking the website…", cx);
        let asked = cx.background_spawn(async move { ask(&id, &url, key, None) });
        cx.spawn(async move |this, cx| {
            let asked = asked.await;
            let _ = this.update(cx, |m, cx| {
                m.sources.answer(turn, |draft| {
                    draft.end();
                    draft.heard = now();
                    draft.found = match asked.said {
                        Ok(told) => Found::Feed(told),
                        Err((trouble, _)) => Found::Trouble(trouble),
                    };
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Keep the draft, and put its sites on the map.
    pub fn save_draft(&mut self, cx: &mut Context<Self>) {
        if self.sources.is_changing_keys() {
            return;
        }
        let draft = self.sources.draft.as_mut();
        let ready = |d: &&mut Draft| d.busy.is_none() && d.can_be_saved();
        let Some(draft) = draft.filter(ready) else {
            return;
        };
        let Ok(url) = draft.address() else { return };
        let name = match draft.source.name.trim() {
            "" => draft.default_name(),
            name => name.to_string(),
        };
        draft.source.name = name.clone();
        let Some(key) = draft.key.clone().filter(|_| draft.source.way == Way::Json) else {
            self.keep_draft(cx);
            return;
        };
        let id = draft.source.id.clone();
        let turn = self.begin("Keeping the key in the keyring…", cx);
        let of = id.clone();
        self.sources.changing += 1;
        let kept = cx.background_spawn(async move { keys::write(&of, &site(&url), &name, &key) });
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            let _ = this.update(cx, |m, cx| {
                m.sources.changing -= 1;
                let draft = m.sources.draft.as_mut();
                let Some(draft) = draft.filter(|d| d.turn == turn) else {
                    // It was given up meanwhile, and so is its key.
                    let source = m.sources.find(&id, cx);
                    m.keep_keys(&id, source.as_ref(), cx);
                    return;
                };
                draft.end();
                match kept {
                    Ok(()) => m.keep_draft(cx),
                    Err(e) => {
                        draft.found = Found::Trouble(Trouble::Key(e));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.sources.draft.take() else {
            return;
        };
        let source = draft.source;
        let id = source.id.clone();
        let doing = self.sources.doing.entry(id.clone()).or_default();
        *doing = Doing {
            heard: Some(draft.heard),
            due: draft.heard + feed::EVERY,
            ..Doing::default()
        };
        let reports = match draft.found {
            Found::Table(table, reading) => {
                doing.table = Some((table, draft.heard));
                reading.reports
            }
            Found::Feed(told) => told.reports,
            _ => Vec::new(),
        };
        self.book.replace(&Source::Set(id), reports);
        let json = |s: &SourceSettings| s.way == Way::Json;
        let keyed = json(&source) || self.sources.find(&source.id, cx).is_some_and(|s| json(&s));
        if keyed {
            self.keep_keys(&source.id, Some(&source), cx);
        }
        self.edit(cx, move |c| put(&mut c.mining.sources, &source));
        self.changed(cx);
    }

    /// Delete the keys of the source `id` that aren't for where `source`, what
    /// it is now, has its sites from.
    fn keep_keys(&mut self, id: &str, source: Option<&SourceSettings>, cx: &mut Context<Self>) {
        let name = source.map(|s| s.name.clone());
        let at = source.filter(|s| s.way == Way::Json);
        let at = at.and_then(|s| address(&s.address, s.way, fake_eve().is_some()).ok());
        self.drop_keys(id, name.unwrap_or_default(), at.map(|url| site(&url)), cx);
    }

    /// Delete the keys of a source, but for the one for `site`.
    fn drop_keys(&mut self, id: &str, name: String, site: Option<String>, cx: &mut Context<Self>) {
        let id = id.to_string();
        let of = id.clone();
        self.sources.changing += 1;
        let gone = cx.background_spawn(async move { keys::keep_only(&of, site.as_deref()) });
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            let _ = this.update(cx, |m, cx| {
                m.sources.changing -= 1;
                match gone {
                    Ok(()) => {
                        m.sources.left.remove(&id);
                    }
                    // Nor any key, as far as anyone can tell.
                    Err(keys::Trouble::NoKeyring) => {}
                    Err(why) => {
                        let why = format!(
                            "A key is still in the keyring, as \u{201C}{}\u{201D}: delete it \
                             there. {why}",
                            keys::label(&name)
                        );
                        m.sources.left.insert(id, why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pause(&mut self, id: &str, paused: bool, cx: &mut Context<Self>) {
        let id = id.to_string();
        if let Some(doing) = self.sources.doing.get_mut(&id) {
            doing.trouble = None;
        }
        self.edit(cx, move |c| {
            for source in c.mining.sources.iter_mut().filter(|s| s.id == id) {
                source.paused = paused;
            }
        });
    }

    /// Its sites and its key go too.
    pub fn remove_source(&mut self, id: &str, cx: &mut Context<Self>) {
        let of = id.to_string();
        let name = self.sources.find(id, cx).map(|s| s.name);
        self.drop_keys(id, name.unwrap_or_default(), None, cx);
        let draft = self.sources.draft.as_ref();
        if draft.is_some_and(|d| d.source.id == id) {
            self.sources.draft = None;
        }
        self.edit(cx, move |c| c.mining.sources.retain(|s| s.id != of));
    }

    /// The observer of the store does the rest.
    fn edit(&mut self, cx: &mut Context<Self>, edit: impl Fn(&mut Config) + Send + 'static) {
        self.sources.store.update(cx, |store, cx| {
            store.edit(edit);
            cx.notify();
        });
    }
}

impl Draft {
    fn read_again(&mut self) {
        if let Found::Table(table, reading) = &mut self.found {
            *reading = read(table, &self.source.columns, self.heard);
        }
    }
}

fn put(sources: &mut Vec<SourceSettings>, source: &SourceSettings) {
    match sources.iter_mut().find(|s| s.id == source.id) {
        // It may have been paused since its form was opened.
        Some(old) => {
            let paused = old.paused;
            *old = SourceSettings {
                paused,
                ..source.clone()
            };
        }
        None => sources.push(source.clone()),
    }
}

struct Asked {
    said: Result<Told, (Trouble, i64)>,
    /// What to remember of the answer.
    last: Option<(String, String)>,
}

/// What a key is for: another address there may have it too.
fn site(url: &reqwest::Url) -> String {
    url.origin().ascii_serialization()
}

/// Ask an address for its sites, with `typed` or the key in the keyring.
fn ask(
    id: &str,
    url: &reqwest::Url,
    typed: Option<Token>,
    last: Option<(String, String)>,
) -> Asked {
    let said = (|| {
        let key = match typed {
            Some(key) => Some(key),
            None => keys::read(id, &site(url)).map_err(|e| (Trouble::Key(e), feed::EVERY))?,
        };
        let etag = last.as_ref().map(|(etag, _)| etag.as_str());
        let answer = feed::ask(url, key.as_ref(), etag)
            .map_err(|failed| (Trouble::Feed(failed.trouble), failed.wait))?;
        let text = answer.text.or_else(|| last.clone().map(|(_, text)| text));
        let text = text.unwrap_or_default();
        let told = feed::read(&text, now()).map_err(|e| (Trouble::Feed(e), feed::EVERY))?;
        Ok((told, answer.etag.map(|etag| (etag, text))))
    })();
    match said {
        Ok((told, last)) => Asked {
            said: Ok(told),
            last,
        },
        Err(e) => Asked {
            said: Err(e),
            last: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_once_that_a_source_stopped() {
        let why = || Trouble::NoTable;
        let mut doing = Doing::default();
        doing.works(100);
        doing.fails(why(), 200);
        assert_eq!(doing.stopped(300), None);
        // It may come back in between.
        doing.works(400);
        doing.fails(why(), 500);
        doing.fails(why(), 4000);
        assert_eq!(doing.stopped(500 + STOPPED - 1), None);
        assert_eq!(doing.stopped(500 + STOPPED), Some(why()));
        assert_eq!(doing.stopped(9000), None);
        doing.works(9100);
        doing.fails(why(), 9200);
        assert_eq!(doing.stopped(9200 + STOPPED), Some(why()));
    }

    #[test]
    fn a_form_from_before_its_source_was_saved_anew_is_gone() {
        let source = |script: &str, paused| SourceSettings {
            id: "abc".into(),
            script: script.into(),
            paused,
            ..SourceSettings::default()
        };
        let mut draft = Draft {
            source: source("mine", false),
            was: source("old", false),
            is_new: false,
            kept: None,
            key: None,
            found: Found::Nothing,
            heard: 0,
            copied: true,
            busy: None,
            busy_shown: false,
            turn: 0,
        };
        assert!(draft.fits(&[source("old", false)]));
        assert!(!draft.fits(&[source("newer", false)]) && !draft.fits(&[]));
        // Paused in the list meanwhile: that's no change of the form's.
        let paused = [source("old", true)];
        assert!(draft.fits(&paused));
        draft.catch_up(&paused);
        assert!(draft.source.paused && draft.source.script == "mine");
        draft.source.script = "old".into();
        assert!(!draft.is_changed());
        draft.is_new = true;
        assert!(draft.fits(&[]));
    }

    #[test]
    fn saving_a_form_keeps_what_was_paused_meanwhile() {
        let source = SourceSettings {
            id: "abc".into(),
            ..SourceSettings::default()
        };
        let mut sources = vec![SourceSettings {
            paused: true,
            ..source.clone()
        }];
        let named = SourceSettings {
            name: "Timers".into(),
            ..source
        };
        put(&mut sources, &named);
        assert!(sources[0].paused && sources[0].name == "Timers");
    }
}
