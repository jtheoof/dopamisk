//! The websites that tell who is in Local where somebody watches
//! (`docs/intel-sources.md`): asking them, what they said, and setting one
//! up. Screens observe the entity.
//!
//! One that's being set up is a [`Draft`]: nothing of it is kept, nor on the
//! map, before it's saved. What they say is in memory only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, EventEmitter, Task};
use reqwest::Url;

use super::history::{Form, Forms};
use super::intel::Intel;
use super::sources::{Keeper, KeepsKeys, Setup, Silent};
use super::standings::Standings;
use super::store::Store;
use crate::alerts::rules::When;
use crate::config::{Config, IntelSource, LogIn};
use crate::eve_api::{fake_eve, Api};
use crate::eve_data::universe;
use crate::eve_login::Token;
use crate::intel::follow::{ships_secs, MAX_EXPIRE};
use crate::intel::own_local::{Heres, OwnLocal};
use crate::intel::positions::now;
use crate::intel::state::{remember, Flown, Found, FLOWN};
use crate::intel::watched::{Sights, Watched};
use crate::intel::website::{self, Change, Clock, Kind, Local, Seen, Told, Watch, Who};
use crate::mining::listen::new_key;
use crate::source::address::{self, BadAddress};
use crate::source::ask::{self, Secret};
use crate::source::keys::{self, Keys};
use crate::source::renewed::{Cookies, Unsaved, Wrote};

/// How often it's looked whether there's something to ask, while there is
/// a source. A timer that ends then would be late after the computer slept.
const TICK: Duration = Duration::from_secs(1);
/// How long what a watcher saw waits for EVE to say who new pilots fly for.
const VETTING: Duration = Duration::from_secs(3);
/// How often it's looked again whether an EVE client runs, in seconds.
const LOOK: i64 = 5;

/// Why a source told nothing the last time.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    Address(ask::Trouble),
    Key(keys::Trouble),
}

/// What a website reads, in short: by the error that the answer isn't it.
/// Never what the answer said: it's a stranger's.
pub const FORMATS: &str = "Dopamisk reads one of two formats.\n\n\
     Dopamisk's: \"dopamisk_intel\": 1, \"now\" and \"watched\", a list of systems, \
     each with \"system\", \"read\" and \"pilots\", a list of pilots, each with a \
     \"name\".\n\n\
     Streams: \"streams\", a list, each with \"name\" and \"condition\" (red or \
     green).\n\n\
     More in docs/intel-sources.md on GitHub.";

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use ask::Trouble as Asked;
        f.write_str(match self {
            Trouble::Address(Asked::Page) => "It answered with a page, not JSON.",
            Trouble::Address(Asked::NotJson) => "It answered, but not with JSON.",
            Trouble::Address(Asked::Unknown(_)) => {
                "It answered, but with neither \"streams\" nor \"dopamisk_intel\"."
            }
            Trouble::Address(Asked::NotOurs(_)) => {
                "It has \"dopamisk_intel\", but not the rest of Dopamisk's format."
            }
            Trouble::Address(trouble) => return trouble.fmt(f),
            Trouble::Key(trouble) => return trouble.fmt(f),
        })
    }
}

impl Trouble {
    /// The answer isn't in a format Dopamisk reads.
    pub fn is_format(&self) -> bool {
        use ask::Trouble as Asked;
        matches!(
            self,
            Trouble::Address(
                Asked::Page
                    | Asked::NotJson
                    | Asked::Unknown(_)
                    | Asked::NotOurs(_)
                    | Asked::Unreadable(_)
            )
        )
    }

    /// The website doesn't take the key or the cookie any more: it refuses
    /// it, or, with a cookie, sends to where one logs in. A key's address
    /// that leads elsewhere has only moved.
    pub fn is_logged_out(&self, how: LogIn) -> bool {
        match self {
            Trouble::Address(ask::Trouble::Key) => true,
            Trouble::Address(ask::Trouble::Moved) => how == LogIn::Cookie,
            _ => false,
        }
    }
}

/// What the user is told of, once each time.
#[derive(Debug, Clone, PartialEq)]
pub enum LoggedIn {
    /// A source was logged out, by its ID: it's asked again once it has a
    /// new key or cookie, or is checked.
    Out {
        id: String,
        name: String,
        how: LogIn,
    },
    /// It works again.
    Again { name: String },
}

/// What an intel watcher saw change, for alerts.
#[derive(Debug, Clone, PartialEq)]
pub struct Saw {
    /// The source, by its ID and its name.
    pub id: String,
    pub name: String,
    pub watched: Vec<Watch>,
    /// What else changed: Messages has a line for it, and no alert is asked.
    pub quiet: Vec<Watch>,
}

/// How a source is doing.
pub struct Doing {
    /// The address asked, and the cookie it's shown, if not a key. Another
    /// one starts over.
    address: String,
    cookie: Option<String>,
    /// It told something, and nothing went wrong since.
    pub heard: bool,
    /// What's wrong, and since when something is, in Unix time.
    pub trouble: Option<(Trouble, i64)>,
    /// How many times in a row.
    failed: u32,
    /// When to ask again.
    due: i64,
    /// Which question it has to answer, if one is on its way.
    asking: Option<u32>,
    /// How often the user chose it's asked, in seconds; how often it wants
    /// to be, if it says; and the format it answered in last.
    chosen: Option<u32>,
    said_every: Option<i64>,
    kind: Option<Kind>,
    /// What to remember of its last answer.
    etag: Option<String>,
    clock: Option<Clock>,
    watched: BTreeMap<usize, Local>,
    /// Who it said was where, lately: what changes is news. Changes wait
    /// for the names in them to be looked up.
    seen: Seen,
    changed: Vec<Change>,
    /// Nothing was asked for a while, as EVE didn't run: its next answer
    /// is where things stand, not news.
    rested: bool,
    /// Whom it told of, and whether some are being looked up.
    who: Who,
    looking_up: bool,
    /// So many waits for EVE to say who new pilots fly for: changes wait
    /// for them too, so that a friend sets no alert off.
    vetting: u32,
    /// The question before its first: another one may take its place.
    began: u32,
    /// What the keyring has for it, once read: it's asked every few
    /// seconds, and the keyring needn't be opened each time. Read again
    /// once it's logged out.
    kept: Option<Option<Token>>,
}

impl Doing {
    fn new(address: &str, cookie: Option<String>, chosen: Option<u32>, began: u32) -> Self {
        Doing {
            address: address.to_string(),
            cookie,
            chosen,
            said_every: None,
            kind: None,
            heard: false,
            trouble: None,
            failed: 0,
            due: 0,
            asking: None,
            etag: None,
            clock: None,
            watched: BTreeMap::new(),
            seen: Seen::default(),
            changed: Vec::new(),
            rested: false,
            who: Who::default(),
            looking_up: false,
            vetting: 0,
            began,
            kept: None,
        }
    }

    fn works(&mut self, now: i64) {
        (self.heard, self.trouble, self.failed) = (true, None, 0);
        self.due = now + self.every();
    }

    fn log_in(&self) -> LogIn {
        match self.cookie {
            Some(_) => LogIn::Cookie,
            None => LogIn::Key,
        }
    }

    /// How often it's asked while it answers, in seconds.
    fn every(&self) -> i64 {
        website::every(self.chosen, self.kind, self.said_every)
    }

    /// Its cookie wasn't taken, and there's another: that's asked with as
    /// soon as the website wants to be asked again.
    fn tries_another(&mut self, failed: &ask::Failed, now: i64) {
        let every = self.every();
        let asks = failed
            .wait
            .map(|_| website::wait(Some(failed), 1, every, 0.0));
        self.due = now + asks.unwrap_or(every);
        (self.kept, self.etag) = (None, None);
    }

    /// When to ask again is in `failed`, if it's the address.
    fn fails(&mut self, why: Trouble, failed: Option<&ask::Failed>, now: i64) {
        let since = self.trouble.as_ref().map_or(now, |(_, since)| *since);
        self.trouble = Some((why, since));
        self.failed = self.failed.saturating_add(1);
        self.due = now + website::wait(failed, self.failed, self.every(), jitter());
        // All of it next time.
        self.etag = None;
    }
}

/// Whether `source` alerts for `systems`.
fn alert_in(source: &mut IntelSource, systems: &[usize], on: bool) {
    let all = &universe().systems;
    let ids = systems.iter().filter_map(|&s| all.get(s)).map(|s| s.id);
    for id in ids {
        source.no_alerts.retain(|&off| off != id);
        if !on {
            source.no_alerts.push(id);
        }
    }
    source.no_alerts.sort_unstable();
}

/// The systems turned off, `live` as they are now, with those a form changed
/// from what it began with, `was`, as it has them, `source`: a bell clicked
/// meanwhile isn't undone.
fn merge_alerts(live: &[u32], source: &[u32], was: &[u32]) -> Vec<u32> {
    let mut off: BTreeSet<u32> = live.iter().copied().collect();
    for &id in source.iter().chain(was) {
        match (source.contains(&id), was.contains(&id)) {
            (true, false) => off.insert(id),
            (false, true) => off.remove(&id),
            _ => continue,
        };
    }
    off.into_iter().collect()
}

/// The last ship of each pilot in `a` or `b`.
fn newest(a: &Flown, b: &Flown) -> Flown {
    let mut all = a.clone();
    for (&id, &flew) in b {
        match all.get(&id) {
            Some(last) if last.time >= flew.time => {}
            _ => _ = all.insert(id, flew),
        }
    }
    all
}

/// What came of a draft so far.
#[derive(Debug, Clone, PartialEq)]
pub enum Tried {
    Nothing,
    /// And when it was asked.
    Told(Told, i64),
    Trouble(Trouble),
}

/// A source being set up, or set up again.
pub struct Draft {
    pub source: IntelSource,
    /// As it was when the form was opened.
    was: IntelSource,
    pub is_new: bool,
    /// Its key, and what the form waits for.
    pub setup: Setup,
    pub tried: Tried,
    /// Another key or cookie is to take the place of the one in the
    /// keyring.
    pub replacing: bool,
    /// Its field has to take the keyboard, once.
    pub paste: bool,
    /// What a website sent in the place of the cookie that was typed.
    renewed: Option<Renewed>,
}

/// A cookie that a website sent in the place of `of`, for that website and
/// that name only.
struct Renewed {
    site: String,
    name: String,
    of: Token,
    value: Token,
}

/// What the user is told when a source is logged out: a title, and what to
/// do.
pub fn logged_out(name: &str, how: LogIn) -> (String, String) {
    let text = match how {
        LogIn::Key => "The key no longer works: paste a new one.",
        LogIn::Cookie => "The cookie expired: paste a new one.",
    };
    (format!("Logged out of {name}"), text.into())
}

/// What a source's ID is told by where it can't be sent as it is: the same
/// in all of Dopamisk, while it runs.
pub fn mark(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// The longest name of a cookie: they're words, as `session`.
const COOKIE_NAME: usize = 40;

/// Where a source is: plain HTTP only on this computer, in a debug build.
fn address(text: &str) -> Result<Url, BadAddress> {
    address::address(text, true)
}

impl Draft {
    pub fn address(&self) -> Result<Url, BadAddress> {
        address(&self.source.address)
    }

    /// What it's called if it has no name.
    pub fn default_name(&self) -> String {
        address::default_name(self.address().ok().as_ref())
    }

    /// Once its address answered; another name needs no answer, nor does
    /// how often it's asked.
    pub fn can_be_saved(&self) -> bool {
        fn asked(s: &IntelSource) -> (&str, LogIn, &str) {
            (&s.address, s.log_in, s.cookie_name())
        }
        let same =
            !self.is_new && asked(&self.source) == asked(&self.was) && self.setup.key().is_none();
        let bad = self.source.log_in == LogIn::Cookie && self.bad_cookie().is_some();
        self.address().is_ok() && !bad && (same || matches!(self.tried, Tried::Told(..)))
    }

    /// The one in the keyring is kept: it's for this website, and of the
    /// same kind.
    pub fn keeps_secret(&self) -> bool {
        !self.replacing && self.setup.key().is_none() && self.may_use_kept()
    }

    /// The one in the keyring may be shown to the website: it's for it, and
    /// for this way to log in.
    fn may_use_kept(&self) -> bool {
        let url = self.address().ok();
        self.source.log_in == self.was.log_in && self.setup.may_have_key(url.as_ref())
    }

    /// The cookie that came in the place of the one typed, if that's still
    /// for the same website and name.
    fn renewed(&self) -> Option<&Renewed> {
        let site = address::site(&self.address().ok()?);
        let (name, typed) = (self.source.shown_cookie()?, self.setup.key()?);
        let renewed = self.renewed.as_ref()?;
        ((&renewed.site, &renewed.name, &renewed.of) == (&site, &name, &typed)).then_some(renewed)
    }

    /// What's wrong with the cookie's name or the value typed.
    pub fn bad_cookie(&self) -> Option<&'static str> {
        let plain = self.address().is_ok_and(|url| url.scheme() != "https");
        if plain && !cfg!(debug_assertions) {
            return Some("A cookie goes only over https://.");
        }
        let name = self.source.cookie_name();
        if !ask::cookie_fits(name, "") {
            return Some("A cookie's name can't have spaces, commas, quotes, = or ;.");
        }
        // Its value, in the wrong field: it would go in the settings file.
        if name.len() > COOKIE_NAME {
            return Some("A cookie's name is short: paste its value below.");
        }
        (!ask::cookie_fits("name", self.setup.typed()))
            .then_some("Paste only the value, without the cookie's name or a ;.")
    }

    /// Its name before it's edited.
    pub fn was_named(&self) -> &str {
        &self.was.name
    }

    fn is_changed(&self) -> bool {
        self.source != self.was || self.setup.key().is_some()
    }

    /// Whether saving it undoes nothing: its source is as it was when the
    /// form was opened, but for being paused.
    fn fits(&self, sources: &[IntelSource]) -> bool {
        let listed = sources.iter().find(|s| s.id == self.source.id);
        self.is_new
            || listed.is_some_and(|s| (&s.name, &s.address) == (&self.was.name, &self.was.address))
    }
}

impl IntelSource {
    /// The cookie it's asked with, if not a key: `session` until it's named.
    pub fn cookie_name(&self) -> &str {
        match self.cookie.trim() {
            "" => "session",
            name => name,
        }
    }

    fn shown_cookie(&self) -> Option<String> {
        (self.log_in == LogIn::Cookie).then(|| self.cookie_name().to_string())
    }

    /// Whether what it sees in a system may set off an alert.
    pub fn alerts_in(&self, system: usize) -> bool {
        let id = universe().systems.get(system).map(|s| s.id);
        !id.is_some_and(|id| self.no_alerts.contains(&id))
    }

    /// What of `watch` may set off an alert: nothing of the systems it
    /// doesn't alert for.
    pub fn for_alerts(&self, watch: &Watch) -> Option<Watch> {
        match watch {
            Watch::Local { system, .. } => self.alerts_in(*system).then(|| watch.clone()),
            Watch::Blind { systems, since } => {
                let systems: Vec<usize> = (systems.iter().copied())
                    .filter(|&s| self.alerts_in(s))
                    .collect();
                let since = *since;
                (!systems.is_empty()).then_some(Watch::Blind { systems, since })
            }
        }
    }
}

pub struct IntelSources {
    store: Entity<Store>,
    standings: Entity<Standings>,
    watched: Watched,
    /// The watched systems now, and when that changes by itself.
    pub sights: Rc<Sights>,
    /// Who's in Local with the player's own characters, as Threats reads
    /// it, and when that changes by itself.
    local: OwnLocal,
    pub own: Rc<Heres>,
    own_next: Option<i64>,
    intel: Entity<Intel>,
    /// The last ship each pilot the watchers read was in, apart from the
    /// channels'.
    ships: Flown,
    /// Those and the channels', the last of each pilot: only a hint of what
    /// they fly now.
    pub flown: Rc<Flown>,
    next: Option<i64>,
    doing: HashMap<String, Doing>,
    /// The cookies the websites sent anew.
    cookies: Cookies,
    /// Whether an EVE client runs, when last looked: nobody is asked
    /// otherwise.
    pub playing: bool,
    looking: bool,
    /// When to look again, if none did.
    look: i64,
    pub keeper: Keeper,
    pub draft: Option<Draft>,
    /// Those left by going back.
    pub forms: Forms<Draft>,
    ticking: Option<Task<()>>,
    /// How many were asked, ever.
    questions: u32,
    /// Those that were logged out, as the user was told: until they work
    /// again.
    out: HashSet<String>,
}

impl EventEmitter<LoggedIn> for IntelSources {}
impl EventEmitter<Saw> for IntelSources {}

impl KeepsKeys for IntelSources {
    const KEYS: Keys = website::KEYS;

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn change_waiting(&mut self, turn: u32, change: impl FnOnce(&mut Setup)) {
        self.answer(turn, |draft| change(&mut draft.setup));
    }
}

impl IntelSources {
    /// `asks`: whether there's a map to ask for.
    pub fn start(
        store: &Entity<Store>,
        standings: &Entity<Standings>,
        intel: &Entity<Intel>,
        asks: bool,
        cx: &mut App,
    ) -> Entity<IntelSources> {
        cx.new(|cx| {
            if asks {
                cx.observe(store, |s: &mut Self, _, cx| s.sync(cx)).detach();
                cx.on_app_quit(Self::save_last_cookies).detach();
            }
            cx.observe(intel, |s: &mut Self, _, cx| s.flow(cx)).detach();
            let mut sources = IntelSources {
                store: store.clone(),
                standings: standings.clone(),
                watched: Watched::default(),
                sights: Rc::default(),
                local: OwnLocal::default(),
                own: Rc::default(),
                own_next: None,
                intel: intel.clone(),
                ships: Flown::new(),
                flown: intel.read(cx).flown.clone(),
                next: None,
                doing: HashMap::new(),
                cookies: Cookies::default(),
                playing: true,
                looking: false,
                look: 0,
                keeper: Keeper::default(),
                draft: None,
                forms: Forms::default(),
                ticking: None,
                questions: 0,
                out: HashSet::new(),
            };
            if asks {
                sources.sync(cx);
                let mut locals = crate::local_scan::locals();
                cx.spawn(async move |this, cx| {
                    while let Some(reads) = locals.next().await {
                        let read = |s: &mut Self, cx: &mut Context<Self>| {
                            s.local.tell(&reads, now());
                            s.look_around(cx);
                        };
                        if this.update(cx, read).is_err() {
                            break;
                        }
                    }
                })
                .detach();
            }
            sources
        })
    }

    fn listed<'a>(&self, cx: &'a App) -> &'a [IntelSource] {
        &self.store.read(cx).config().intel.sources
    }

    fn find(&self, id: &str, cx: &App) -> Option<IntelSource> {
        self.listed(cx).iter().find(|s| s.id == id).cloned()
    }

    pub fn doing(&self, id: &str) -> Option<&Doing> {
        self.doing.get(id)
    }

    /// How many systems a source watches, and how many of them weren't read
    /// for a while.
    pub fn count(&self, id: &str) -> (usize, usize) {
        self.watched.count(id, now())
    }

    /// The config may have changed: ask those there are, and forget what the
    /// others said.
    fn sync(&mut self, cx: &mut Context<Self>) {
        type On = (String, Option<String>, Option<u32>);
        let on: BTreeMap<String, On> = (self.listed(cx).iter())
            .filter(|s| !s.paused)
            .map(|s| (s.id.clone(), (s.address.clone(), s.shown_cookie(), s.every)))
            .collect();
        self.doing.retain(|id, d| {
            on.get(id)
                .is_some_and(|(a, c, _)| (a, c) == (&d.address, &d.cookie))
        });
        let listed = &self.store.read(cx).config().intel.sources;
        self.cookies
            .keep(|id, site, name| shows(listed, id, site, name));
        let same: Vec<String> = self.doing.keys().cloned().collect();
        self.watched.keep(&same);
        let listed: Vec<&String> = self.listed(cx).iter().map(|s| &s.id).collect();
        self.out.retain(|id| listed.contains(&id));
        let now = now();
        for (id, (address, cookie, chosen)) in on {
            self.questions = self.questions.wrapping_add(1);
            let doing = || Doing::new(&address, cookie, chosen, self.questions);
            let doing = self.doing.entry(id).or_insert_with(doing);
            if doing.chosen != chosen {
                // Asked sooner if it's to be asked more often, but not
                // while it's left alone.
                doing.chosen = chosen;
                if doing.failed == 0 {
                    doing.due = doing.due.min(now + doing.every());
                }
            }
        }
        self.keep_ticking(cx);
        self.refresh(cx);
        // How long ships are remembered may have changed.
        self.remember(cx);
    }

    /// Look again now and then, while there's something that changes by
    /// itself.
    fn keep_ticking(&mut self, cx: &mut Context<Self>) {
        if self.doing.is_empty() && self.own_next.is_none() {
            self.ticking = None;
        } else if self.ticking.is_none() {
            self.ticking = Some(cx.spawn(async move |this, cx| loop {
                if this.update(cx, |s: &mut Self, cx| s.tick(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            }));
        }
    }

    /// These are in Local of `system` with one of the player's characters,
    /// among `count` hostiles.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn name_own(
        &mut self,
        system: usize,
        pilots: Vec<Found>,
        count: u32,
        cx: &mut Context<Self>,
    ) {
        self.local.name(system, pilots, count);
        self.look_around(cx);
    }

    /// Who's in Local with the player's own characters now.
    fn look_around(&mut self, cx: &mut Context<Self>) {
        let expire = self.expires(cx);
        let (own, next) = self.local.here(now(), expire);
        self.own_next = next;
        if *self.own != own {
            self.own = Rc::new(own);
            cx.notify();
        }
        self.keep_ticking(cx);
    }

    /// How long who was seen counts, in seconds.
    fn expires(&self, cx: &App) -> i64 {
        let expire = self.store.read(cx).config().intel.expire_secs;
        i64::from(expire.clamp(1, MAX_EXPIRE))
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = now();
        self.blind(now, cx);
        self.save_cookies(now, cx);
        if self.next.is_some_and(|next| next <= now) {
            self.refresh(cx);
        }
        if self.own_next.is_some_and(|next| next <= now) {
            self.look_around(cx);
        }
        let is_due = |d: &Doing| d.asking.is_none() && d.due <= now;
        if self.looking || now < self.look || !self.doing.values().any(is_due) {
            return;
        }
        self.looking = true;
        let playing = cx.background_spawn(async {
            fake_eve().is_some() || !crate::eve_match::running_client_pids().is_empty()
        });
        cx.spawn(async move |this, cx| {
            let playing = playing.await;
            let _ = this.update(cx, |s, cx| {
                s.looking = false;
                if std::mem::replace(&mut s.playing, playing) != playing {
                    cx.notify();
                }
                match playing {
                    true => s.ask_due(cx),
                    false => s.look = now + LOOK,
                }
            });
        })
        .detach();
    }

    /// Write the cookies that were renewed to the keyring, now and then. One
    /// that can't be is still in memory, and tried again much later.
    fn save_cookies(&mut self, now: i64, cx: &mut Context<Self>) {
        // What the user does with a key goes first.
        if self.keeper.is_changing() {
            return;
        }
        for unsaved in self.cookies.due(now) {
            let (gate, turn) = (self.keeper.gate.clone(), self.keeper.gate.turn());
            let (id, value) = (unsaved.id.clone(), unsaved.value.clone());
            let wrote = cx.background_spawn(async move {
                match gate.change_since(turn, || write(&unsaved)) {
                    Some(Ok(true)) => Wrote::Done,
                    Some(Ok(false)) => Wrote::Replaced,
                    Some(Err(_)) => Wrote::Failed,
                    None => Wrote::NotNow,
                }
            });
            cx.spawn(async move |this, cx| {
                let wrote = wrote.await;
                let _ = this.update(cx, |s, _| {
                    s.cookies.wrote(&id, &value, wrote);
                    if let (Wrote::Replaced, Some(doing)) = (wrote, s.doing.get_mut(&id)) {
                        // The keyring is read again.
                        doing.kept = None;
                    }
                });
            })
            .detach();
        }
    }

    /// Write those that are left when Dopamisk quits, which waits for it, but
    /// not for long.
    pub fn save_last_cookies(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let unsaved = match self.keeper.is_changing() {
            true => Vec::new(),
            false => self.cookies.unsaved(),
        };
        let (gate, turn) = (self.keeper.gate.clone(), self.keeper.gate.turn());
        cx.background_spawn(async move {
            for unsaved in unsaved {
                let _ = gate.change_since(turn, || write(&unsaved));
            }
        })
    }

    /// Work out what's shown.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let expire = self.expires(cx);
        let (sights, next) = self.watched.sights(now(), expire);
        self.next = next;
        if *self.sights != sights {
            self.sights = Rc::new(sights);
            self.remember(cx);
        }
        cx.notify();
    }

    /// The last ship of each pilot the watchers say what they fly, for as
    /// long as those of the channels are remembered.
    fn remember(&mut self, cx: &mut Context<Self>) {
        let intel = &self.store.read(cx).config().intel;
        let secs = i64::from(ships_secs(intel.ships_secs, intel.expire_secs));
        for (&system, sight) in self.sights.iter().filter(|(_, s)| !s.dark) {
            for found in &sight.read.found {
                if let Found::Pilot {
                    id,
                    ship: Some(ship),
                    ..
                } = *found
                {
                    remember(&mut self.ships, id, ship, sight.read.read, Some(system));
                }
            }
        }
        let since = now() - secs;
        self.ships.retain(|_, flew| secs > 0 && flew.time > since);
        if self.ships.len() > FLOWN {
            let mut last: Vec<(i64, u64)> = (self.ships.iter())
                .map(|(id, flew)| (flew.time, *id))
                .collect();
            last.sort_unstable_by_key(|&(time, id)| (std::cmp::Reverse(time), id));
            for (_, id) in &last[FLOWN..] {
                self.ships.remove(id);
            }
        }
        self.flow(cx);
    }

    /// The last ship of each pilot, the watchers' with the channels'.
    fn flow(&mut self, cx: &mut Context<Self>) {
        let theirs = self.intel.read(cx).flown.clone();
        self.flown = match self.ships.is_empty() {
            true => theirs,
            false => Rc::new(newest(&theirs, &self.ships)),
        };
    }

    fn ask_due(&mut self, cx: &mut Context<Self>) {
        let now = now();
        for (id, doing) in &mut self.doing {
            let Ok(url) = address(&doing.address) else {
                continue;
            };
            if doing.asking.is_some() || doing.due > now {
                continue;
            }
            self.questions = self.questions.wrapping_add(1);
            let (id, question) = (id.clone(), self.questions);
            doing.asking = Some(question);
            let (of, etag, clock) = (id.clone(), doing.etag.clone(), doing.clock);
            let (cookie, kept) = (doing.cookie.clone(), doing.kept.clone());
            let mut asked = Asked {
                site: address::site(&url),
                name: cookie.clone(),
                turn: self.cookies.turn(&id),
                sent: None,
            };
            let name = cookie.as_deref();
            let held = name.and_then(|n| self.cookies.held(&id, &asked.site, n));
            let said = cx.background_spawn(async move {
                let ask = |sent: &Option<Token>| {
                    let (cookie, etag) = (cookie.as_deref(), etag.as_deref());
                    ask(&url, sent.as_ref(), cookie, etag, clock)
                };
                if held.is_some() {
                    let said = ask(&held);
                    asked.sent = held;
                    return (asked, None, said);
                }
                let kept = match kept {
                    Some(kept) => kept,
                    None => match website::KEYS.read(&of, &asked.site) {
                        Ok(kept) => kept,
                        Err(why) => return (asked, None, Err(Silent::Key(why))),
                    },
                };
                let said = ask(&kept);
                asked.sent.clone_from(&kept);
                (asked, Some(kept), said)
            });
            cx.spawn(async move |this, cx| {
                let (asked, kept, said) = said.await;
                let _ = this.update(cx, |s, cx| s.said(&id, question, asked, kept, said, cx));
            })
            .detach();
        }
    }

    fn said(
        &mut self,
        id: &str,
        question: u32,
        asked: Asked,
        kept: Option<Option<Token>>,
        said: Result<Said, Silent>,
        cx: &mut Context<Self>,
    ) {
        let is_new = asked.turn != self.cookies.turn(id);
        let said = said.map(|said| {
            // Also if it was paused meanwhile, or asked elsewhere there.
            let listed = &self.store.read(cx).config().intel.sources;
            learn(&mut self.cookies, listed, id, &asked, said.renewed);
            said.told
        });
        // It may have been paused, or set up for another address or key.
        let doing = self.doing.get_mut(id);
        let Some(doing) = doing.filter(|d| d.asking == Some(question)) else {
            return;
        };
        doing.asking = None;
        if kept.is_some() && !is_new {
            doing.kept = kept;
        }
        let now = now();
        let works = said.is_ok();
        match said {
            Ok(None) => {
                doing.works(now);
                self.watched.same(id, now);
            }
            Ok(Some((told, etag))) => {
                // What was there when it was first asked, or while it
                // couldn't be, isn't news: only what changes from now.
                let baseline = doing.trouble.is_some() || !doing.heard || doing.rested;
                doing.rested = false;
                (doing.changed).extend(doing.seen.take(&told.watched, now, baseline));
                (doing.said_every, doing.kind) = (told.every, Some(told.kind));
                doing.clock = Some(told.clock);
                doing.works(now);
                doing.etag = etag;
                doing.watched = told.watched;
                self.tell(id, cx);
                self.look_up(id, cx);
                self.changed(id, cx);
            }
            Err(Silent::Address(failed)) => {
                let why = Trouble::Address(failed.trouble.clone());
                let out = why.is_logged_out(doing.log_in());
                let sent = asked.sent.as_ref().filter(|_| asked.name.is_some());
                // It may be a new cookie that never worked, also if it leads
                // to a page: the one before is tried next.
                if sent.is_some_and(|sent| {
                    let page = why.is_format() && self.cookies.is_unproven(id, sent);
                    (out || page) && self.cookies.refused(id, sent, now)
                }) {
                    doing.tries_another(&failed, now);
                    return;
                }
                doing.fails(why, Some(&failed), now);
                if out {
                    // Not again until it has another key, or is checked.
                    doing.due = i64::MAX;
                    doing.kept = None;
                    self.logged_out(id, cx);
                }
            }
            Err(Silent::Key(why)) => doing.fails(Trouble::Key(why), None, now),
        }
        if works && self.out.remove(id) {
            let name = self.find(id, cx).map(|s| s.name).unwrap_or_default();
            cx.emit(LoggedIn::Again { name });
        }
        self.refresh(cx);
    }

    /// Tell the user, once until it works again.
    fn logged_out(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(source) = self.find(id, cx) else {
            return;
        };
        if self.out.insert(id.to_string()) {
            cx.emit(LoggedIn::Out {
                id: id.to_string(),
                name: source.name,
                how: source.log_in,
            });
        }
    }

    /// Those that logged the player out, as they were told, by their IDs.
    pub fn out(&self) -> &HashSet<String> {
        &self.out
    }

    /// Whether it was logged out, and not asked since.
    pub fn is_logged_out(&self, id: &str) -> bool {
        let doing = self.doing.get(id);
        doing
            .is_some_and(|d| (d.trouble.as_ref()).is_some_and(|(t, _)| t.is_logged_out(d.log_in())))
    }

    /// Take in what a source told, with those of its pilots that are known.
    fn tell(&mut self, id: &str, cx: &mut Context<Self>) {
        let name = self.find(id, cx).map(|s| s.name).unwrap_or_default();
        let Some(doing) = self.doing.get_mut(id) else {
            return;
        };
        let reads = doing.who.reads(&doing.watched);
        let new = doing.who.new_pilots(&reads, now());
        self.watched.tell(id, &name, reads, now());
        if new.is_empty() {
            return;
        }
        // One of them may be a friend of ours: what changed waits until EVE
        // says, but not for long.
        doing.vetting += 1;
        let (id, began) = (id.to_string(), doing.began);
        let answered = self.standings.update(cx, |s, cx| s.want_answered(new, cx));
        cx.spawn(async move |this, cx| {
            let late = cx.background_executor().timer(VETTING);
            futures::future::select(answered, late).await;
            let _ = this.update(cx, |s, cx| {
                let doing = s.doing.get_mut(&id);
                let Some(doing) = doing.filter(|d| d.began == began) else {
                    return;
                };
                doing.vetting = doing.vetting.saturating_sub(1);
                s.changed(&id, cx);
            });
        })
        .detach();
    }

    /// Tell what changed, once the names in it were looked up.
    fn changed(&mut self, id: &str, cx: &mut Context<Self>) {
        let name = self.find(id, cx).map(|s| s.name).unwrap_or_default();
        let ready = |d: &&mut Doing| !d.looking_up && d.vetting == 0;
        let Some(doing) = self.doing.get_mut(id).filter(ready) else {
            return;
        };
        let changed = std::mem::take(&mut doing.changed);
        let who = &doing.who;
        let watch = |c: Change| Watch::Local {
            system: c.system,
            read: c.read,
            before: who.found(&c.before, c.before_others),
            there: who.found(&c.pilots, c.others),
            came: who.found(&c.came, 0),
            said: who.sides(c.before.iter().chain(&c.pilots)),
        };
        let (news, quiet): (Vec<Change>, Vec<Change>) =
            changed.into_iter().partition(|change| change.news);
        let all = |changes: Vec<Change>| changes.into_iter().map(watch).collect::<Vec<_>>();
        let (watched, quiet) = (all(news), all(quiet));
        if !watched.is_empty() || !quiet.is_empty() {
            let id = id.to_string();
            cx.emit(Saw {
                id,
                name,
                watched,
                quiet,
            });
        }
    }

    /// Tell which systems aren't read any more, while EVE runs.
    fn blind(&mut self, now: i64, cx: &mut Context<Self>) {
        let mut saw = Vec::new();
        for (id, doing) in &mut self.doing {
            // Logged out, the user was told already.
            if !self.playing || self.out.contains(id) {
                doing.seen.rest();
                doing.rested = true;
                continue;
            }
            let systems = doing.seen.blind(now);
            if !systems.is_empty() {
                let since = now - website::BLIND;
                saw.push((id.clone(), Watch::Blind { systems, since }));
            }
        }
        for (id, blind) in saw {
            let name = self.find(&id, cx).map(|s| s.name).unwrap_or_default();
            cx.emit(Saw {
                id,
                name,
                watched: vec![blind],
                quiet: Vec::new(),
            });
        }
    }

    /// Who the names without an ID are. That can take a while, so they count
    /// as others until then.
    fn look_up(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(doing) = self.doing.get_mut(id).filter(|d| !d.looking_up) else {
            return;
        };
        let names = doing.who.unknown(&doing.watched, now());
        if names.is_empty() {
            return;
        }
        doing.looking_up = true;
        let (id, began) = (id.to_string(), doing.began);
        let said = cx.background_spawn(async move { Api::shared().pilots(&names) });
        cx.spawn(async move |this, cx| {
            let said = said.await;
            let _ = this.update(cx, |s, cx| {
                let doing = s.doing.get_mut(&id);
                let Some(doing) = doing.filter(|d| d.began == began) else {
                    return;
                };
                doing.looking_up = false;
                doing.who.learn(said);
                s.tell(&id, cx);
                s.changed(&id, cx);
                s.refresh(cx);
            });
        })
        .detach();
    }

    /// Let the user unlock the keyring, then ask again.
    pub fn unlock_keys(&mut self, cx: &mut Context<Self>) {
        let again = |s: &mut Self, _: &mut Context<Self>| {
            for doing in s.doing.values_mut() {
                if matches!(doing.trouble, Some((Trouble::Key(_), _))) {
                    doing.due = 0;
                }
            }
        };
        self.unlock(again, cx);
    }

    pub fn pause(&mut self, id: &str, paused: bool, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.edit(cx, move |c| {
            for source in c.intel.sources.iter_mut().filter(|s| s.id == id) {
                source.paused = paused;
            }
        });
    }

    /// Its key goes too.
    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        self.out.remove(id);
        self.cookies.forget(id);
        let of = id.to_string();
        let name = self.find(id, cx).map(|s| s.name);
        self.drop_keys(id, name.unwrap_or_default(), None, cx);
        self.edit(cx, move |c| c.intel.sources.retain(|s| s.id != of));
    }

    /// The systems a watcher reports now.
    pub fn systems(&self, id: &str) -> BTreeSet<usize> {
        let doing = self.doing.get(id);
        doing.map_or_else(BTreeSet::new, |d| d.watched.keys().copied().collect())
    }

    /// Turn a system's alerts on or off, at once.
    pub fn alerts(&mut self, id: &str, system: usize, on: bool, cx: &mut Context<Self>) {
        let id = id.to_string();
        // An open form shows it too, and keeps it.
        if let Some(draft) = self.draft.as_mut().filter(|d| d.source.id == id) {
            alert_in(&mut draft.source, &[system], on);
            alert_in(&mut draft.was, &[system], on);
            cx.notify();
        }
        self.edit(cx, move |c| {
            for source in c.intel.sources.iter_mut().filter(|s| s.id == id) {
                alert_in(source, &[system], on);
            }
        });
    }

    /// The observer of the store does the rest.
    fn edit(&mut self, cx: &mut Context<Self>, edit: impl Fn(&mut Config) + Send + 'static) {
        self.store.update(cx, |store, cx| {
            store.edit(edit);
            cx.notify();
        });
    }
}

/// Setting one up.
impl IntelSources {
    /// What the draft waited for since `turn`, also if its form was left.
    fn answer(&mut self, turn: u32, change: impl FnOnce(&mut Draft)) {
        match &mut self.draft {
            Some(draft) if draft.setup.turn() == turn => change(draft),
            _ => {
                let left = self.forms.unsaved();
                let left = left.filter(|form| form.left(|d| d.setup.turn() == turn) == Some(true));
                left.map(|form| form.change(change));
            }
        }
    }

    /// Begin a new source, or set `id` up again: with the changes that wait,
    /// if there are some.
    pub fn set_up(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let same = |d: &Draft| !d.is_new && Some(d.source.id.as_str()) == id;
        let waits = self.forms.unsaved();
        let waits = waits.filter(|form| form.left(same) == Some(true)).cloned();
        if waits.is_some_and(|form| self.reopen(&form, cx)) {
            return;
        }
        self.new_draft(id, cx);
    }

    /// Set `id` up again with another key or cookie, its field ready for
    /// it: what was left of another form of it is let go.
    pub fn log_in_again(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.find(id, cx).is_none() {
            return;
        }
        let open = self
            .draft
            .as_ref()
            .is_some_and(|d| d.source.id == id && !d.is_new);
        if !open {
            self.new_draft(Some(id), cx);
        }
        if let Some(draft) = &mut self.draft {
            (draft.replacing, draft.paste) = (true, true);
        }
        cx.notify();
    }

    /// The same, of the source with this [`mark`].
    pub fn log_in_again_to(&mut self, mark: u64, cx: &mut Context<Self>) {
        let listed = self.listed(cx).iter();
        if let Some(id) = listed
            .map(|s| &s.id)
            .find(|id| self::mark(id) == mark)
            .cloned()
        {
            self.log_in_again(&id, cx);
        }
    }

    /// The form has given the keyboard to the field of the key.
    pub fn pasting(&mut self) {
        if let Some(draft) = &mut self.draft {
            draft.paste = false;
        }
    }

    fn new_draft(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let source = id.and_then(|id| self.find(id, cx));
        let is_new = source.is_none();
        let source = source.unwrap_or_else(|| IntelSource {
            // Any few random letters.
            id: new_key().map_or_else(|_| now().to_string(), |(_, h)| h[..8].to_string()),
            ..IntelSource::default()
        });
        let kept = address(&source.address).ok().filter(|_| !is_new);
        self.set_aside();
        self.forms.begin();
        self.draft = Some(Draft {
            was: source.clone(),
            source,
            is_new,
            setup: Setup::new(kept.as_ref().map(address::site)),
            tried: Tried::Nothing,
            replacing: false,
            paste: false,
            renewed: None,
        });
        cx.notify();
    }

    /// The open form is left as it is, for who comes back to it.
    fn set_aside(&mut self) {
        if let Some(mut draft) = self.draft.take() {
            let has_changes = draft.is_changed();
            if !has_changes {
                draft.setup.end();
            }
            self.forms.leave(draft, has_changes);
        }
    }

    /// Show the list. Not while the form is being saved.
    pub fn leave_draft(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.draft.as_ref().is_some_and(|d| d.setup.busy.is_some());
        if busy && self.keeper.is_changing() {
            return false;
        }
        self.set_aside();
        cx.notify();
        true
    }

    /// Whether the source of a form that was left can still be saved.
    fn is_good(&self, form: &Form<Draft>, cx: &App) -> bool {
        form.left(|d| d.fits(self.listed(cx))) == Some(true)
    }

    /// Open a form again as it was left. Whether it's there.
    pub fn reopen(&mut self, form: &Form<Draft>, cx: &mut Context<Self>) -> bool {
        if self.draft.is_some() && self.forms.open() == form {
            return true;
        }
        if !self.is_good(form, cx) {
            return false;
        }
        self.set_aside();
        self.draft = self.forms.reopen(form);
        // Bells may have been clicked since.
        let live = (self.draft.as_ref()).and_then(|d| self.find(&d.source.id, cx));
        if let (Some(draft), Some(live)) = (&mut self.draft, live) {
            draft.source.no_alerts = merge_alerts(
                &live.no_alerts,
                &draft.source.no_alerts,
                &draft.was.no_alerts,
            );
            draft.was.no_alerts = live.no_alerts;
        }
        cx.notify();
        true
    }

    /// The form with changes that waits to be gone on with.
    pub fn unsaved(&self, cx: &App) -> Option<Form<Draft>> {
        let unsaved = self.forms.unsaved();
        unsaved.filter(|form| self.is_good(form, cx)).cloned()
    }

    /// Leave the source as it was.
    pub fn drop_draft(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        cx.notify();
    }

    fn with_draft(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Draft)) {
        if let Some(draft) = &mut self.draft {
            change(draft);
            if draft.is_changed() {
                // Another one waits no more, nor for anything.
                let left = self.forms.unsaved();
                left.map(|form| form.change(|d| d.setup.end()));
                self.forms.changed();
            }
            cx.notify();
        }
    }

    pub fn draft_name(&mut self, name: String, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| d.source.name = name);
    }

    pub fn draft_address(&mut self, address: String, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            if d.source.address != address {
                d.source.address = address;
                d.tried = Tried::Nothing;
                d.setup.end();
            }
        });
    }

    pub fn draft_log_in(&mut self, how: LogIn, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            if d.source.log_in != how {
                d.source.log_in = how;
                d.tried = Tried::Nothing;
                d.setup.end();
            }
        });
    }

    pub fn draft_cookie(&mut self, name: String, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            if d.source.cookie != name {
                d.source.cookie = name;
                d.tried = Tried::Nothing;
                d.setup.end();
            }
        });
    }

    pub fn draft_every(&mut self, every: Option<u32>, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| d.source.every = every);
    }

    /// Whether these systems alert.
    pub fn draft_alerts(&mut self, systems: &[usize], on: bool, cx: &mut Context<Self>) {
        let systems = systems.to_vec();
        self.with_draft(cx, move |d| alert_in(&mut d.source, &systems, on));
    }

    /// The systems the draft's watcher reports now, or did when it was
    /// checked, and those it doesn't alert for.
    pub fn draft_systems(&self) -> BTreeSet<usize> {
        let Some(draft) = &self.draft else {
            return BTreeSet::new();
        };
        let mut all = self.systems(&draft.source.id);
        if let Tried::Told(told, _) = &draft.tried {
            all.extend(told.watched.keys());
        }
        let systems = &universe().systems;
        let off = |id: &u32| systems.iter().position(|s| s.id == *id);
        all.extend(draft.source.no_alerts.iter().filter_map(off));
        all
    }

    /// Another key or cookie is to be pasted.
    pub fn replace(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            (draft.replacing, draft.paste) = (true, true);
            cx.notify();
        }
    }

    pub fn draft_key(&mut self, key: String, cx: &mut Context<Self>) {
        self.with_draft(cx, |d| {
            d.setup.type_key(&key);
            d.tried = Tried::Nothing;
            d.setup.end();
        });
    }

    /// The draft waits for something. What was there before stays until then.
    fn begin(&mut self, what: &'static str, cx: &mut Context<Self>) -> u32 {
        let Some(draft) = &mut self.draft else {
            return 0;
        };
        draft.setup.end();
        draft.setup.busy = Some(what);
        let turn = draft.setup.turn();
        self.say_busy(turn, cx);
        turn
    }

    /// Ask the draft's address, to see what it tells.
    pub fn check_address(&mut self, cx: &mut Context<Self>) {
        let ready = |d: &&Draft| d.setup.busy.is_none();
        let Some(draft) = self.draft.as_ref().filter(ready) else {
            return;
        };
        let Ok(url) = draft.address() else { return };
        let id = draft.source.id.clone();
        let cookie = draft.source.shown_cookie();
        // Never what's kept for another way to log in, or another website.
        let kept = draft.may_use_kept();
        let mut asked = Asked {
            site: address::site(&url),
            name: cookie.clone(),
            turn: self.cookies.turn(&id),
            sent: None,
        };
        let name = cookie.as_deref();
        let typed = draft.setup.key();
        let was_typed = typed.is_some();
        // What was renewed goes first.
        let newer = match &typed {
            Some(_) => draft.renewed().map(|r| r.value.clone()),
            None => {
                (name.filter(|_| kept)).and_then(|name| self.cookies.latest(&id, &asked.site, name))
            }
        };
        let turn = self.begin("Asking the website…", cx);
        let at = now();
        let of = id.clone();
        let said = cx.background_spawn(async move {
            let ask = |sent: Option<&Token>| ask(&url, sent, cookie.as_deref(), None, None);
            let mut refused = None;
            if let Some(newer) = newer {
                let said = ask(Some(&newer));
                if !is_refused(&said) {
                    asked.sent = Some(newer);
                    return (asked, None, said);
                }
                refused = Some(newer);
            }
            let sent = match typed {
                None if kept => website::KEYS.read(&of, &asked.site).map_err(Silent::Key),
                typed => Ok(typed),
            };
            let said = sent.and_then(|sent| {
                let said = ask(sent.as_ref());
                asked.sent = sent;
                said
            });
            (asked, refused, said)
        });
        cx.spawn(async move |this, cx| {
            let (asked_with, refused, said) = said.await;
            let _ = this.update(cx, |s, cx| {
                let mut typed = None;
                let asked = said.map(|said| {
                    if was_typed {
                        typed = said.renewed;
                    } else if kept {
                        if let Some(refused) = &refused {
                            s.cookies.refused(&id, refused, at);
                        }
                        let listed = &s.store.read(cx).config().intel.sources;
                        learn(&mut s.cookies, listed, &id, &asked_with, said.renewed);
                    }
                    said.told
                });
                // What's saved works again: it's asked again, after this.
                let due = |d: &&mut Doing| d.due == i64::MAX;
                if let Some(doing) = s.doing.get_mut(&id).filter(due).filter(|_| kept) {
                    if asked.is_ok() {
                        doing.due = now() + doing.every();
                    }
                }
                s.answer(turn, |draft| {
                    draft.setup.end();
                    // By what was typed, which is what's saved.
                    let at_name = (asked_with.name, draft.setup.key());
                    if let (Some(value), (Some(name), Some(of))) = (typed, at_name) {
                        let site = asked_with.site;
                        draft.renewed = Some(Renewed {
                            site,
                            name,
                            of,
                            value,
                        });
                    }
                    draft.tried = match asked {
                        Ok(Some((told, _))) => Tried::Told(told, at),
                        // Not without an ETag.
                        Ok(None) => Tried::Nothing,
                        Err(Silent::Address(failed)) => {
                            Tried::Trouble(Trouble::Address(failed.trouble))
                        }
                        Err(Silent::Key(why)) => Tried::Trouble(Trouble::Key(why)),
                    };
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Keep the draft, and begin to ask.
    pub fn save_draft(&mut self, cx: &mut Context<Self>) {
        if self.keeper.is_changing() {
            return;
        }
        let ready = |d: &&mut Draft| d.setup.busy.is_none() && d.can_be_saved();
        let Some(draft) = self.draft.as_mut().filter(ready) else {
            return;
        };
        let Ok(url) = draft.address() else { return };
        let name = match draft.source.name.trim() {
            "" => draft.default_name(),
            name => name.to_string(),
        };
        draft.source.name = name.clone();
        let Some(key) = draft.setup.key() else {
            self.keep_draft(cx);
            return;
        };
        let id = draft.source.id.clone();
        let turn = self.begin("Keeping the key in the keyring…", cx);
        let of = id.clone();
        let then = move |s: &mut Self, kept: Result<(), _>, cx: &mut Context<Self>| {
            let draft = s.draft.as_mut();
            let Some(draft) = draft.filter(|d| d.setup.turn() == turn) else {
                // It was given up meanwhile, and so is its key.
                let source = s.find(&id, cx);
                if kept.is_ok() && source.is_some() {
                    // The keyring has it already: no cookie from before may
                    // take its place.
                    s.cookies.forget(&id);
                    s.doing.remove(&id);
                    s.sync(cx);
                }
                s.keep_keys(&id, source.as_ref(), cx);
                return;
            };
            draft.setup.end();
            match kept {
                Ok(()) => s.keep_draft(cx),
                Err(e) => {
                    draft.tried = Tried::Trouble(Trouble::Key(e));
                    cx.notify();
                }
            }
        };
        self.keep_key(&of, &url, name, key, then, cx);
        cx.notify();
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let Some(mut draft) = self.draft.take() else {
            return;
        };
        let renewed = draft.renewed().is_some().then(|| draft.renewed.take());
        // Nothing new for another way to log in: what's kept isn't for it.
        let other = draft.source.log_in != draft.was.log_in && draft.setup.key().is_none();
        let pasted = draft.setup.key().is_some();
        let (source, was) = (draft.source, draft.was);
        let dropped = other && !draft.is_new;
        if pasted || dropped {
            self.cookies.forget(&source.id);
        }
        // The keyring has what was pasted: what came in its place is yet to
        // be tried.
        if let Some(new) = renewed.flatten() {
            let (at, turn) = ((&*new.site, &*new.name), self.cookies.turn(&source.id));
            (self.cookies).take(&source.id, at, turn, &new.of, new.value, now());
        }
        match dropped {
            true => self.drop_keys(&source.id, source.name.clone(), None, cx),
            false => self.keep_keys(&source.id, Some(&source), cx),
        }
        // Its key may be another one.
        self.doing.remove(&source.id);
        if dropped {
            // What's kept is for the other way, and may not be deleted yet:
            // nothing is shown until another is pasted.
            self.questions = self.questions.wrapping_add(1);
            let (cookie, every) = (source.shown_cookie(), source.every);
            let mut doing = Doing::new(&source.address, cookie, every, self.questions);
            doing.kept = Some(None);
            self.doing.insert(source.id.clone(), doing);
        }
        self.edit(cx, move |c| {
            if let Some(was) = put(&mut c.intel.sources, &source, &was) {
                renamed(c, &was, &source.name);
            }
        });
    }

    /// Delete the keys of the source `id` that aren't for where `source`, what
    /// it is now, is asked.
    fn keep_keys(&mut self, id: &str, source: Option<&IntelSource>, cx: &mut Context<Self>) {
        let name = source.map(|s| s.name.clone());
        let at = source.and_then(|s| address(&s.address).ok());
        self.drop_keys(id, name.unwrap_or_default(), at.as_ref(), cx);
    }
}

/// Save `source`, which its form had as `was` to begin with. Its name before,
/// if that's another.
fn put(sources: &mut Vec<IntelSource>, source: &IntelSource, was: &IntelSource) -> Option<String> {
    let mut renamed = None;
    match sources.iter_mut().find(|s| s.id == source.id) {
        // It may have been paused since its form was opened, and bells
        // clicked.
        Some(old) => {
            renamed = (old.name != source.name).then(|| old.name.clone());
            let paused = old.paused;
            let no_alerts = merge_alerts(&old.no_alerts, &source.no_alerts, &was.no_alerts);
            *old = IntelSource {
                paused,
                no_alerts,
                ..source.clone()
            };
        }
        None => sources.push(source.clone()),
    }
    renamed
}

/// What calls a watcher by its name, `was`, calls it `now`: the alerts that
/// tick it, and the Intel windows that leave it out.
fn renamed(config: &mut Config, was: &str, now: &str) {
    let rename = |names: &mut Vec<String>| {
        for name in names.iter_mut().filter(|n| *n == was) {
            *name = now.to_string();
        }
        let mut seen = HashSet::new();
        names.retain(|n| seen.insert(n.clone()));
    };
    for rule in &mut config.alerts.rules {
        if let When::Watchers(w) = &mut rule.when {
            rename(&mut w.watchers);
        }
    }
    for window in &mut config.intel.windows {
        rename(&mut window.left_out_websites);
    }
}

/// From 0 to 1, a little different each time.
fn jitter() -> f64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    f64::from(nanos.map_or(0, |d| d.subsec_nanos()) % 1000) / 1000.0
}

/// How a website was asked: at which one, with the cookie of this name, if
/// it's no key, and of this turn (see [`Cookies::turn`]), and its value.
struct Asked {
    site: String,
    name: Option<String>,
    turn: u32,
    sent: Option<Token>,
}

/// Whether the source `id` is one of `listed`, paused or not, that shows
/// `site` the cookie `name`.
fn shows(listed: &[IntelSource], id: &str, site: &str, name: &str) -> bool {
    let source = listed.iter().find(|s| s.id == id);
    source.is_some_and(|s| {
        s.shown_cookie().as_deref() == Some(name)
            && address(&s.address).is_ok_and(|url| address::site(&url) == site)
    })
}

/// What a good answer says of the cookie of the source `id`: it works, and
/// `renewed` is the next.
fn learn(
    cookies: &mut Cookies,
    listed: &[IntelSource],
    id: &str,
    asked: &Asked,
    renewed: Option<Token>,
) {
    let (Some(name), Some(sent)) = (&asked.name, &asked.sent) else {
        return;
    };
    if !shows(listed, id, &asked.site, name) {
        return;
    }
    cookies.works(id, sent);
    if let Some(new) = renewed {
        cookies.take(id, (&asked.site, name), asked.turn, sent, new, now());
    }
}

/// Whether a cookie wasn't taken.
fn is_refused(said: &Result<Said, Silent>) -> bool {
    let Err(Silent::Address(failed)) = said else {
        return false;
    };
    let why = Trouble::Address(failed.trouble.clone());
    why.is_logged_out(LogIn::Cookie) || why.is_format()
}

/// Write a renewed cookie to the keyring. Not for the UI thread.
fn write(unsaved: &Unsaved) -> Result<bool, keys::Trouble> {
    let Unsaved {
        id,
        site,
        was,
        value,
    } = unsaved;
    website::KEYS.renew(id, site, was, value)
}

/// What a website answered.
struct Said {
    /// What it tells, and its name for that. None if nothing changed.
    told: Option<(Told, Option<String>)>,
    /// The cookie it was asked with, sent anew.
    renewed: Option<Token>,
}

/// Ask an address, showing it `sent`, as the cookie named `cookie` if
/// there's one, for what's new since `etag`. An answer that can't be read
/// renews no cookie: it may be the page where one logs in.
fn ask(
    url: &Url,
    sent: Option<&Token>,
    cookie: Option<&str>,
    etag: Option<&str>,
    clock: Option<Clock>,
) -> Result<Said, Silent> {
    // Before the answer was made, so that no read seems newer than it is.
    let before = now();
    let secret = sent.map(|value| Secret { value, cookie });
    let answer = ask::ask(url, secret, etag, website::LONGEST).map_err(Silent::Address)?;
    let renewed = answer.renewed;
    let Some(text) = answer.text else {
        let told = None;
        return Ok(Said { told, renewed });
    };
    let told = website::read(&text, before - answer.age, clock).map_err(|trouble| {
        let wait = None;
        Silent::Address(ask::Failed { trouble, wait })
    })?;
    let told = Some((told, answer.etag));
    Ok(Said { told, renewed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renamed_watcher_keeps_its_alerts_and_windows() {
        use crate::alerts::rules::{BuiltIn, Rule, Watchers};
        let mut config = Config::build_default(1920, 1080);
        let names = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let watchers = Watchers {
            watchers: names(&["Lookout", "Far Eye"]),
            ..Default::default()
        };
        let rule = Rule::new(When::Watchers(watchers), BuiltIn::Chime);
        config.alerts.rules.push(rule);
        config.intel.windows[0].left_out_websites = names(&["Lookout"]);
        let source = IntelSource {
            id: "a".into(),
            name: "Lookout".into(),
            ..Default::default()
        };
        config.intel.sources.push(source.clone());
        let now = IntelSource {
            name: "Far Eye".into(),
            ..source.clone()
        };
        let was = put(&mut config.intel.sources, &now, &source);
        assert_eq!(was.as_deref(), Some("Lookout"));
        renamed(&mut config, "Lookout", "Far Eye");
        let When::Watchers(w) = &config.alerts.rules.last().unwrap().when else {
            panic!("not watchers");
        };
        assert_eq!(w.watchers, names(&["Far Eye"]));
        assert_eq!(
            config.intel.windows[0].left_out_websites,
            names(&["Far Eye"])
        );
        // Saved as it was, it's no other.
        assert_eq!(put(&mut config.intel.sources, &now, &now), None);
    }

    #[test]
    fn a_renewed_cookie_is_taken_though_its_website_was_paused_or_edited() {
        let token = |value: &str| Token::new(value.into());
        let source = IntelSource {
            id: "a".into(),
            address: "https://intel.example/a".into(),
            log_in: LogIn::Cookie,
            ..IntelSource::default()
        };
        let site = "https://intel.example";
        let taken = |now: IntelSource| {
            let mut cookies = Cookies::default();
            let asked = Asked {
                site: site.into(),
                name: source.shown_cookie(),
                turn: cookies.turn("a"),
                sent: Some(token("old")),
            };
            learn(&mut cookies, &[now], "a", &asked, Some(token("new")));
            cookies.held("a", site, "session") == Some(token("new"))
        };
        let with = |change: fn(&mut IntelSource)| {
            let mut source = source.clone();
            change(&mut source);
            source
        };
        assert!(taken(with(|_| {})));
        assert!(taken(with(|s| s.paused = true)));
        assert!(taken(
            with(|s| s.address = "https://intel.example/b".into())
        ));
        // It's for another website now, another cookie or a key, or gone.
        assert!(!taken(with(
            |s| s.address = "https://other.example/a".into()
        )));
        assert!(!taken(with(|s| s.cookie = "sid".into())));
        assert!(!taken(with(|s| s.log_in = LogIn::Key)));
        assert!(!taken(with(|s| s.id = "b".into())));
    }

    #[test]
    fn a_cookie_renewed_in_a_form_stays_with_its_website() {
        let token = |value: &str| Token::new(value.into());
        let mut draft = Draft {
            source: IntelSource {
                address: "https://intel.example/a".into(),
                log_in: LogIn::Cookie,
                ..IntelSource::default()
            },
            was: IntelSource::default(),
            is_new: true,
            setup: Setup::new(None),
            tried: Tried::Nothing,
            replacing: false,
            paste: false,
            renewed: Some(Renewed {
                site: "https://intel.example".into(),
                name: "session".into(),
                of: token("typed"),
                value: token("new"),
            }),
        };
        draft.setup.type_key("typed");
        let has = |d: &Draft| d.renewed().is_some_and(|r| r.value == token("new"));
        assert!(has(&draft));
        draft.source.address = "https://intel.example/b".into();
        assert!(has(&draft));
        draft.source.address = "https://other.example/a".into();
        assert!(!has(&draft));
        draft.source.address = "https://intel.example/a".into();
        draft.source.cookie = "sid".into();
        assert!(!has(&draft));
        draft.source.cookie.clear();
        draft.source.log_in = LogIn::Key;
        assert!(!has(&draft));
        draft.source.log_in = LogIn::Cookie;
        draft.setup.type_key("another");
        assert!(!has(&draft));
    }

    #[test]
    fn another_cookie_is_tried_no_sooner_than_the_website_wants() {
        let mut doing = Doing::new("https://intel.example/", Some("session".into()), None, 0);
        doing.said_every = Some(20);
        doing.kind = Some(Kind::Dopamisk);
        let mut due = |wait| {
            let trouble = ask::Trouble::Key;
            doing.tries_another(&ask::Failed { trouble, wait }, 100);
            doing.due - 100
        };
        assert_eq!((due(None), due(Some(5)), due(Some(300))), (20, 20, 300));
    }

    #[test]
    fn some_systems_alert_and_others_do_not() {
        let at = |name| universe().find(name).unwrap();
        let (hed, ge) = (at("HED-GP"), at("GE-8JV"));
        let source = IntelSource {
            no_alerts: vec![universe().systems[ge].id],
            ..Default::default()
        };
        assert!(source.alerts_in(hed) && !source.alerts_in(ge));
        // One it starts to watch later alerts.
        assert!(source.alerts_in(at("SV5-8N")));
        let local = |system| Watch::Local {
            system,
            read: 0,
            before: Vec::new(),
            there: Vec::new(),
            came: Vec::new(),
            said: Default::default(),
        };
        assert!(source.for_alerts(&local(hed)).is_some());
        assert!(source.for_alerts(&local(ge)).is_none());
        let blind = |systems| Watch::Blind { systems, since: 0 };
        assert_eq!(
            source.for_alerts(&blind(vec![hed, ge])),
            Some(blind(vec![hed]))
        );
        assert_eq!(source.for_alerts(&blind(vec![ge])), None);
    }

    #[test]
    fn systems_are_turned_on_and_off() {
        let at = |name| universe().find(name).unwrap();
        let (hed, ge) = (at("HED-GP"), at("GE-8JV"));
        let mut source = IntelSource::default();
        alert_in(&mut source, &[hed, ge], false);
        alert_in(&mut source, &[ge], false);
        assert_eq!(source.no_alerts.len(), 2, "once each");
        assert!(!source.alerts_in(hed) && !source.alerts_in(ge));
        alert_in(&mut source, &[hed], true);
        assert!(source.alerts_in(hed) && !source.alerts_in(ge));
        alert_in(&mut source, &[ge], true);
        assert!(
            source.no_alerts.is_empty(),
            "nothing written while all alert"
        );
    }

    #[test]
    fn a_bell_clicked_while_a_form_is_open_is_kept() {
        // Turned off: 1 by the form, 2 by a bell meanwhile; 3 on by the
        // form, 4 on by a bell; 5 off all along.
        let was = [3, 4, 5];
        let form = [1, 4, 5];
        let live = [2, 3, 5];
        assert_eq!(merge_alerts(&live, &form, &was), [1, 2, 5]);
        let source = |no_alerts: &[u32]| IntelSource {
            id: "a".into(),
            no_alerts: no_alerts.to_vec(),
            ..IntelSource::default()
        };
        let mut sources = vec![source(&live)];
        put(&mut sources, &source(&form), &source(&was));
        assert_eq!(sources[0].no_alerts, [1, 2, 5]);
    }

    #[test]
    fn the_last_ship_of_each_is_hinted() {
        use crate::intel::state::Flew;
        let flew = |ship, time| Flew {
            ship,
            time,
            system: None,
        };
        let channels: Flown = [(1, flew(10, 100)), (2, flew(20, 300))].into();
        let watchers: Flown = [(1, flew(11, 200)), (2, flew(21, 200)), (3, flew(31, 50))].into();
        let all = newest(&channels, &watchers);
        let ships = |id| all[&id].ship;
        assert_eq!((ships(1), ships(2), ships(3)), (11, 20, 31));
    }

    #[test]
    fn a_source_that_fails_is_asked_less_and_less() {
        let mut doing = Doing::new("https://intel.example/", None, None, 0);
        doing.kind = Some(Kind::Streams);
        let gone = ask::Failed {
            trouble: ask::Trouble::NoAnswer,
            wait: None,
        };
        let mut fail = |now| {
            doing.fails(Trouble::Address(gone.trouble.clone()), Some(&gone), now);
            (doing.due - now, doing.trouble.as_ref().unwrap().1)
        };
        // Twice as long each time, a little less, up to 2 minutes; since
        // when is when it began.
        let waits = [
            fail(100),
            fail(108),
            fail(124),
            fail(156),
            fail(220),
            fail(340),
        ];
        for ((wait, since), most) in waits.into_iter().zip([8, 16, 32, 64, 120, 120]) {
            assert!(wait <= most && wait >= most * 9 / 10, "{wait} {most}");
            assert_eq!(since, 100);
        }
        // Then as often as usual, or as chosen.
        doing.works(500);
        assert_eq!(doing.due, 504);
        doing.chosen = Some(30);
        doing.works(500);
        assert_eq!(doing.due, 530);
        doing.fails(Trouble::Key(keys::Trouble::Locked), None, 500);
        assert!((554..=560).contains(&doing.due), "{}", doing.due);
        assert_eq!(doing.trouble.as_ref().unwrap().1, 500);
    }

    #[test]
    fn a_cookie_is_looked_at_before_it_is_sent() {
        let mut draft = Draft {
            source: IntelSource {
                address: "https://intel.example/".into(),
                log_in: LogIn::Cookie,
                ..IntelSource::default()
            },
            was: IntelSource::default(),
            is_new: true,
            setup: Setup::new(None),
            tried: Tried::Nothing,
            replacing: false,
            paste: false,
            renewed: None,
        };
        assert_eq!(draft.source.cookie_name(), "session");
        assert_eq!(draft.source.shown_cookie().as_deref(), Some("session"));
        draft.setup.type_key("made-up.value_1");
        assert_eq!(draft.bad_cookie(), None);
        for value in ["a;other=b", "a\nb", "a\u{7f}"] {
            draft.setup.type_key(value);
            assert!(draft.bad_cookie().is_some(), "{value:?}");
        }
        draft.setup.type_key("made-up");
        let pasted = "eyJhbGciOiJIUzI1NiJ9.eyJ1c2VyIjoibWFkZS11cCJ9.c2lnbmVk";
        for name in ["my cookie", "a=b", "a;b", pasted] {
            draft.source.cookie = name.into();
            assert!(draft.bad_cookie().is_some(), "{name}");
        }
        draft.source.cookie = "sid".into();
        assert_eq!(draft.bad_cookie(), None);
        // Over plain HTTP only in a debug build, as this one.
        draft.source.address = "http://127.0.0.1:9/intel".into();
        assert_eq!(draft.bad_cookie(), None);
        // Not without an answer, nor with a bad cookie.
        assert!(!draft.can_be_saved());
        draft.source.log_in = LogIn::Key;
        assert_eq!(draft.source.shown_cookie(), None);
    }

    #[test]
    fn says_what_the_answer_is_not() {
        let said = |t| Trouble::Address(t).to_string();
        assert_eq!(
            said(ask::Trouble::Page),
            "It answered with a page, not JSON."
        );
        assert_eq!(
            said(ask::Trouble::NotJson),
            "It answered, but not with JSON."
        );
        assert_eq!(
            said(ask::Trouble::Unknown("intel")),
            "It answered, but with neither \"streams\" nor \"dopamisk_intel\"."
        );
        // Each with what Dopamisk reads, but no other.
        assert!(Trouble::Address(ask::Trouble::Unknown("intel")).is_format());
        assert!(!Trouble::Address(ask::Trouble::Key).is_format());
        assert!(!Trouble::Address(ask::Trouble::Says(500)).is_format());
    }

    #[test]
    fn says_what_to_do_when_logged_out() {
        let (title, text) = logged_out("Lookout", LogIn::Cookie);
        assert_eq!(title, "Logged out of Lookout");
        assert_eq!(text, "The cookie expired: paste a new one.");
        assert_eq!(
            logged_out("A", LogIn::Key).1,
            "The key no longer works: paste a new one."
        );
        let refused = |t, how| Trouble::Address(t).is_logged_out(how);
        for how in [LogIn::Key, LogIn::Cookie] {
            assert!(refused(ask::Trouble::Key, how));
            assert!(
                !refused(ask::Trouble::NoAnswer, how) && !refused(ask::Trouble::Says(500), how)
            );
        }
        // A key's address that leads elsewhere has moved; a cookie's leads
        // to where one logs in.
        assert!(refused(ask::Trouble::Moved, LogIn::Cookie));
        assert!(!refused(ask::Trouble::Moved, LogIn::Key));
        assert_eq!(mark("abc"), mark("abc"));
        assert_ne!(mark("abc"), mark("abd"));
    }

    #[test]
    fn saving_a_form_undoes_nothing() {
        let source = |name: &str, paused| IntelSource {
            id: "abc".into(),
            name: name.into(),
            address: "https://intel.example/".into(),
            paused,
            ..IntelSource::default()
        };
        let draft = Draft {
            source: source("New", false),
            was: source("Old", false),
            is_new: false,
            setup: Setup::new(None),
            tried: Tried::Nothing,
            replacing: false,
            paste: false,
            renewed: None,
        };
        // Only its name: nothing to ask.
        assert!(draft.is_changed() && draft.can_be_saved());
        let mut other = draft;
        other.source.address = "https://other.example/".into();
        assert!(!other.can_be_saved());
        other.source.address.clone_from(&other.was.address);
        other.setup.type_key("made-up");
        assert!(!other.can_be_saved());
        let draft = other;
        assert!(draft.fits(&[source("Old", true)]));
        assert!(!draft.fits(&[source("Newer", false)]) && !draft.fits(&[]));
        let mut listed = vec![source("Old", true)];
        put(&mut listed, &draft.source, &draft.was);
        assert_eq!(listed, [source("New", true)]);
    }
}
