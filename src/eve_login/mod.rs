//! Logins with EVE, one per character, for what only they can see, such as
//! where they are docked, what they have, who their contacts are and what
//! EVE notifies them of, and for setting a destination in their game.
//!
//! - [`Logins`]: all of it, shared by the whole process. A feature asks ESI
//!   with [`Logins::get`] (or `list`, `post` and `act`), for a [`Use`], and gets an answer or a
//!   [`Problem`] to show. A feature with other scopes adds a `Use`: logins
//!   from before then show that they lack it, and go on working for the rest.
//! - `sso`: EVE's login server, and the checks of the tokens it gives.
//! - `callback`: the server on this computer that the browser comes back to.
//! - `keyring`: where logins are kept.
//! - `token`: the type of all that mustn't be seen.
//!
//! Refresh tokens are in the keyring, and read from it when they're needed.
//! Access tokens, which count for 20 minutes, are in memory. Neither goes
//! anywhere else: not in a file, a log, a message or a command line.
//!
//! Everything here waits, for the network, the keyring or the user: call it
//! from a worker thread. Only [`Logins::known`] answers at once.

mod callback;
mod keyring;
mod reach;
mod sso;
#[cfg(test)]
mod tests;
mod token;

pub use reach::Reach;
pub use token::Token;

use self::callback::Callback;
use self::keyring::{Keep, Keyring, Record};
use self::sso::{Denied, Grant, Proof, Sso, Who};
use crate::config::Config;
use crate::eve_api::{self, Api, Listed, Silent};
use crate::intel::positions::now;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long a login waits for the user.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How long until EVE's login server is asked again after it didn't answer.
const RETRY: Duration = Duration::from_secs(30);
/// An access token is replaced so long before it ends.
const EARLY: Duration = Duration::from_secs(60);

/// What a login is for. Each needs the user to allow something (its scopes)
/// on EVE's page; only those here are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Whether the character is docked, for the alerts and Threats.
    Docked,
    /// What the character has, and where.
    Assets,
    /// The names of players' structures, for where that is.
    Structures,
    /// Setting a destination in the game: the only one that changes
    /// anything.
    Waypoints,
    /// The contacts of the character, its corporation and its alliance, for
    /// who's a friend.
    Contacts,
    /// What EVE notifies the character of, for the alerts and the Intel window.
    Notifications,
    /// The home station and the jump clones, for the map.
    Clones,
    /// Which structures a system has, of those the character may see.
    Search,
    /// What the character commands in its fleet, for the mark on its preview.
    Fleet,
    /// What ship the character is in, for the tackled alert.
    Ship,
    /// The projects of the character's corporation, and what it gave.
    Projects,
    /// The contracts the character issued, accepted or was assigned.
    Contracts,
    /// The character's mail, which is only read: nothing is sent, deleted or
    /// marked.
    Mail,
}

impl Use {
    pub const ALL: [Use; 13] = [
        Use::Docked,
        Use::Notifications,
        Use::Contracts,
        Use::Mail,
        Use::Assets,
        Use::Clones,
        Use::Structures,
        Use::Search,
        Use::Waypoints,
        Use::Contacts,
        Use::Fleet,
        Use::Ship,
        Use::Projects,
    ];

    /// What EVE calls what the user allows for it.
    pub fn scopes(self) -> &'static [&'static str] {
        match self {
            Use::Docked => &["esi-location.read_location.v1"],
            Use::Assets => &["esi-assets.read_assets.v1"],
            Use::Structures => &["esi-universe.read_structures.v1"],
            Use::Search => &["esi-search.search_structures.v1"],
            Use::Waypoints => &["esi-ui.write_waypoint.v1"],
            Use::Contacts => &[
                "esi-characters.read_contacts.v1",
                "esi-corporations.read_contacts.v1",
                "esi-alliances.read_contacts.v1",
            ],
            Use::Notifications => &["esi-characters.read_notifications.v1"],
            Use::Clones => &["esi-clones.read_clones.v1"],
            Use::Fleet => &["esi-fleets.read_fleet.v1"],
            Use::Ship => &["esi-location.read_ship_type.v1"],
            Use::Projects => &["esi-corporations.read_projects.v1"],
            Use::Contracts => &["esi-contracts.read_character_contracts.v1"],
            Use::Mail => &["esi-mail.read_mail.v1"],
        }
    }

    /// Whether these scopes, which the user allowed, are enough for it.
    fn is_in(self, allowed: &[String]) -> bool {
        let has = |scope: &&str| allowed.iter().any(|a| a == scope);
        self.scopes().iter().all(has)
    }

    /// The scopes of all of them.
    fn all_scopes() -> Vec<&'static str> {
        let all = Use::ALL.iter().flat_map(|u| u.scopes());
        all.copied().collect()
    }

    /// After "Used for", among others.
    pub fn words(self) -> &'static str {
        match self {
            Use::Docked => "alerts and Overview Threats (whether it's docked)",
            Use::Assets => "assets",
            Use::Structures => "names of structures",
            Use::Search => "structures of a system",
            Use::Waypoints => "setting destinations",
            Use::Contacts => "telling friends from hostiles",
            Use::Notifications => "EVE's notifications",
            Use::Clones => "home station and jump clones",
            Use::Fleet => "marking fleet commanders",
            Use::Ship => "the ship you fly (Tackled Alert, holds in Mining, Mining Alerts)",
            Use::Projects => "corporation projects",
            Use::Contracts => "contracts",
            Use::Mail => "mail",
        }
    }
}

/// Why something couldn't be done, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The user's own can't be read.
    NoClientId,
    NoKeyring,
    Locked,
    Keyring(String),
    PortTaken,
    NoServer(String),
    Cancelled,
    TookTooLong,
    /// The user said no on EVE's page.
    Refused,
    /// EVE's login server, or ESI.
    NoAnswer,
    /// The character may not see it, or do it.
    Forbidden,
    /// There's nothing there.
    Nothing,
    BadToken(&'static str),
    NotLoggedIn,
    /// The user took the access back, at EVE.
    TakenBack,
    /// They haven't allowed this one.
    Lacks(Use),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let says = match self {
            Problem::NoClientId => {
                "There's no client ID in the client_id file of Dopamisk's config folder. Put \
                 your own EVE application's in it, or remove it to use Dopamisk's."
            }
            Problem::NoKeyring => {
                "There's no keyring to keep logins in. Install and start one, such as GNOME \
                 Keyring or KWallet."
            }
            Problem::Locked => "The keyring is locked.",
            Problem::Keyring(why) => return write!(f, "The keyring didn't work: {why}."),
            Problem::PortTaken => {
                "Another program uses port 17865, maybe another Dopamisk, or another EVE tool, \
                 with a login waiting. Finish or close that one, then try again."
            }
            Problem::NoServer(why) => {
                return write!(f, "Dopamisk can't wait for EVE's answer: {why}.")
            }
            Problem::Cancelled => "The login was cancelled.",
            Problem::TookTooLong => "Nobody logged in within five minutes. Try again.",
            Problem::Refused => "EVE didn't log you in: it was refused on its page.",
            Problem::NoAnswer => "EVE's server didn't answer. Try again in a minute.",
            Problem::Forbidden => "EVE doesn't allow this character to do that.",
            Problem::Nothing => "EVE has nothing to say about that.",
            Problem::BadToken(why) => return write!(f, "EVE's answer can't be trusted: {why}."),
            Problem::NotLoggedIn => "This character isn't logged in.",
            Problem::TakenBack => "EVE doesn't accept this login any more. Log in again.",
            Problem::Lacks(_) => "This login doesn't allow it yet. Log in again.",
        };
        f.write_str(says)
    }
}

impl From<Silent> for Problem {
    fn from(why: Silent) -> Self {
        match why {
            Silent::NoAnswer => Problem::NoAnswer,
            Silent::Forbidden => Problem::Forbidden,
            Silent::Nothing => Problem::Nothing,
        }
    }
}

/// A character that logged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub id: u64,
    pub name: String,
    scopes: Vec<String>,
    /// EVE doesn't accept it any more.
    pub taken_back: bool,
}

impl Login {
    /// Whether it can be used for this.
    pub fn allows(&self, what: Use) -> bool {
        !self.taken_back && what.is_in(&self.scopes)
    }

    #[cfg(test)]
    pub fn made_up(id: u64, name: &str, uses: &[Use]) -> Login {
        Login {
            id,
            name: name.into(),
            scopes: (uses.iter().flat_map(|u| u.scopes()))
                .map(|s| s.to_string())
                .collect(),
            taken_back: false,
        }
    }
}

impl From<&Record> for Login {
    fn from(record: &Record) -> Self {
        Login {
            id: record.id,
            name: record.name.clone(),
            scopes: record.scopes.clone(),
            taken_back: record.refresh.is_none(),
        }
    }
}

/// Which logins there are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Known {
    /// Not looked at yet: see [`Logins::look`].
    #[default]
    Unread,
    /// By name.
    Read(Vec<Login>),
    /// The keyring doesn't say.
    Trouble(Problem),
}

impl Known {
    pub fn logins(&self) -> &[Login] {
        match self {
            Known::Read(logins) => logins,
            _ => &[],
        }
    }

    /// Whether `other` says the same, in whatever order the logins are.
    pub fn same_as(&self, other: &Known) -> bool {
        match (self, other) {
            (Known::Read(ours), Known::Read(theirs)) => {
                ours.len() == theirs.len() && ours.iter().all(|l| theirs.contains(l))
            }
            _ => self == other,
        }
    }

    /// The login of the character so called.
    pub fn of(&self, name: &str) -> Option<&Login> {
        let same = |l: &&Login| l.name.eq_ignore_ascii_case(name);
        self.logins().iter().find(same)
    }
}

/// The characters logged in, by ID. It may wait for the keyring, which isn't
/// unlocked for it. Tests have none: they don't look in the user's.
pub fn names() -> Vec<(u64, String)> {
    if cfg!(test) {
        return Vec::new();
    }
    let logins = Logins::shared();
    let known = match logins.known() {
        known @ Known::Read(_) => known,
        _ => logins.look(),
    };
    let all = known.logins().iter();
    all.map(|l| (l.id, l.name.clone())).collect()
}

/// A character's tokens. Whoever has it locked is the only one to ask EVE
/// for new ones.
#[derive(Default)]
struct Held {
    access: Option<Access>,
    /// A refresh token EVE gave and the keyring didn't take: the one there
    /// may not count any more.
    unkept: Option<Given>,
    /// The one the keyring had then.
    kept: Option<Token>,
    /// When EVE's login server last didn't answer.
    failed: Option<Instant>,
}

struct Access {
    token: Token,
    until: Instant,
    scopes: Vec<String>,
}

pub struct Logins {
    api: &'static Api,
    sso: Sso,
    keep: Box<dyn Keep>,
    client_id: fn() -> Option<String>,
    held: Mutex<HashMap<u64, Arc<Mutex<Held>>>>,
    known: Mutex<Known>,
}

/// A refresh token, and the application it was given to.
type Given = (String, Token);

/// All that may still count of a login.
fn given(record: Record) -> impl Iterator<Item = Given> {
    let tokens = record.refresh.into_iter().chain(record.older);
    tokens.map(move |t| (record.client_id.clone(), t))
}

/// A lock whose last owner may have panicked: what's behind these is whole
/// at any time.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ID of Dopamisk's application at EVE. Not a secret: it's in the
/// address of EVE's login page. There's no secret that goes with it.
const CLIENT_ID: &str = "f17f6d5478a74631bd26060f3a765e00";

/// Dopamisk's, or the one in `client_id` in the config folder, for those who
/// have an application of their own at EVE. None if that file has no ID in
/// it: logging in with another than the one meant would be a surprise.
fn client_id() -> Option<String> {
    let path = Config::config_dir().join("client_id");
    match std::fs::read_to_string(path) {
        Ok(text) => own_client_id(&text),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(CLIENT_ID.into()),
        Err(_) => None,
    }
}

fn own_client_id(text: &str) -> Option<String> {
    let id = text.trim();
    let right = (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric());
    right.then(|| id.to_string())
}

/// A login that waits for the user: see [`Waiting::wait`].
pub struct Waiting {
    /// EVE's page, to open in the browser.
    pub page: String,
    callback: Callback,
    state: String,
    proof: Proof,
    client_id: String,
}

/// A login that EVE answered: see [`Logins::finish`].
pub struct Answered {
    code: Token,
    proof: Proof,
    client_id: String,
}

impl Waiting {
    /// Wait for the user, five minutes at most.
    pub fn wait(self, cancel: &AtomicBool) -> Result<Answered, Problem> {
        Ok(Answered {
            code: self.callback.wait(&self.state, cancel, PATIENCE)?,
            proof: self.proof,
            client_id: self.client_id,
        })
    }
}

impl Logins {
    /// The ones everything in this process shares.
    pub fn shared() -> &'static Logins {
        static LOGINS: OnceLock<Logins> = OnceLock::new();
        LOGINS.get_or_init(|| Logins {
            api: Api::shared(),
            sso: Sso::new(),
            keep: Box::new(Keyring),
            client_id,
            held: Mutex::default(),
            known: Mutex::default(),
        })
    }

    /// ESI, for what needs no login.
    pub fn api(&self) -> &'static Api {
        self.api
    }

    /// Which logins there are, as last seen. Doesn't wait.
    pub fn known(&self) -> Known {
        lock(&self.known).clone()
    }

    /// Whether a character is still logged in, before something of theirs is
    /// kept: another Dopamisk may have logged them out, which only the
    /// keyring tells. If it doesn't, nobody logged out.
    pub fn still_has(&self, character: u64) -> bool {
        !self.still_in(&[character]).is_empty()
    }

    /// Those of these characters who are, reading the keyring once.
    pub fn still_in(&self, characters: &[u64]) -> Vec<u64> {
        let known = self.known();
        let kept = self.keep.all();
        let here = |id: &u64| match &known {
            Known::Read(logins) => logins.iter().any(|l| l.id == *id),
            _ => true,
        };
        let there = |id: &u64| (kept.as_ref()).map_or(true, |all| all.iter().any(|r| r.id == *id));
        let still = characters.iter().filter(|id| here(id) && there(id));
        still.copied().collect()
    }

    /// Look in the keyring. It isn't unlocked for that.
    pub fn look(&self) -> Known {
        let known = match self.keep.all() {
            Ok(records) => {
                let mut logins: Vec<Login> = records.iter().map(Login::from).collect();
                logins.sort_by_key(|l| l.name.to_lowercase());
                Known::Read(logins)
            }
            Err(problem) => Known::Trouble(problem),
        };
        lock(&self.known).clone_from(&known);
        known
    }

    /// Have the user unlock the keyring, then look.
    pub fn unlock(&self) -> Known {
        match self.keep.unlock() {
            Ok(()) => self.look(),
            Err(problem) => {
                let known = Known::Trouble(problem);
                lock(&self.known).clone_from(&known);
                known
            }
        }
    }

    /// Start a login: open its `page`, where the user chooses the character,
    /// wait for them, then [`Logins::finish`] it.
    pub fn start(&self) -> Result<Waiting, Problem> {
        let client_id = (self.client_id)().ok_or(Problem::NoClientId)?;
        // Before they've typed a password for nothing.
        self.keep.unlock()?;
        self.waiting(client_id, Callback::open(callback::PORT)?)
    }

    fn waiting(&self, client_id: String, callback: Callback) -> Result<Waiting, Problem> {
        let (state, proof) = (sso::random()?, Proof::new()?);
        let scopes = Use::all_scopes();
        Ok(Waiting {
            page: self.sso.page(&client_id, &scopes, &state, &proof),
            callback,
            state,
            proof,
            client_id,
        })
    }

    /// Keep the login. Whose it is.
    pub fn finish(&self, answered: Answered) -> Result<Login, Problem> {
        let Answered {
            code,
            proof,
            client_id,
        } = answered;
        let grant = self.sso.exchange(&client_id, &code, &proof);
        let grant = grant.map_err(|_| Problem::NoAnswer)?;
        // One that isn't kept shouldn't count either.
        let drop_it = |problem| {
            self.sso.revoke(&client_id, &grant.refresh);
            problem
        };
        let who = self.sso.who(&grant.access, &client_id, now());
        let who = who.map_err(drop_it)?;
        let held = self.held(who.id);
        let mut held = lock(&held);
        let before = held.unkept.iter().cloned();
        let before = before.chain(
            self.keep
                .read(who.id)
                .map_err(drop_it)?
                .into_iter()
                .flat_map(given),
        );
        // The same application's wait for Log Out: should EVE end all of the
        // character's logins with one, this one would be lost. Nobody needs
        // another application's any more.
        let (older, elsewhere): (Vec<Given>, Vec<Given>) = before
            .filter(|(_, token)| *token != grant.refresh)
            .partition(|(client, _)| *client == client_id);
        let older = older.into_iter().map(|(_, token)| token).collect();
        let record = Record {
            id: who.id,
            name: who.name.clone(),
            scopes: who.scopes.clone(),
            client_id: client_id.clone(),
            refresh: Some(grant.refresh.clone()),
            older,
        };
        self.keep.write(&record).map_err(drop_it)?;
        for (client_id, token) in &elsewhere {
            self.sso.revoke(client_id, token);
        }
        self.api.forget(who.id);
        *held = Held {
            access: Some(access(grant, who)),
            ..Held::default()
        };
        self.look();
        Ok(Login::from(&record))
    }

    /// Forget a login, here and at EVE. False if EVE couldn't be told: the
    /// token isn't here any more either way.
    pub fn log_out(&self, id: u64) -> Result<bool, Problem> {
        self.keep.unlock()?;
        let held = self.held(id);
        let mut held = lock(&held);
        let record = self.keep.read(id)?;
        self.keep.remove(id)?;
        let mut told = true;
        let unkept = held.unkept.take();
        for (client_id, token) in unkept.into_iter().chain(record.into_iter().flat_map(given)) {
            told &= self.sso.revoke(&client_id, &token);
        }
        *held = Held::default();
        self.api.forget(id);
        self.look();
        Ok(told)
    }

    /// Ask ESI as a character: `path` without the slash before it. An answer
    /// that still counts, as ESI says, is given again without asking.
    pub fn get<T: serde::de::DeserializeOwned>(
        &self,
        id: u64,
        what: Use,
        path: &str,
    ) -> Result<T, Problem> {
        self.api
            .get_as(id, path, |again| self.access(id, what, again))
            .map_err(missing)
    }

    /// The same, of what may not be there: None then.
    pub fn find<T: serde::de::DeserializeOwned>(
        &self,
        id: u64,
        what: Use,
        path: &str,
    ) -> Result<Option<T>, Problem> {
        let token = |again| self.access(id, what, again);
        match self.api.get_as(id, path, token) {
            Err(Problem::Nothing) => Ok(None),
            answer => answer.map(Some),
        }
    }

    /// What EVE says of a structure: [`Problem::Nothing`] if it's gone. Don't
    /// ask for that one again each time, nor if it's [`Problem::Forbidden`].
    pub fn structure<T: serde::de::DeserializeOwned>(
        &self,
        id: u64,
        structure: u64,
    ) -> Result<T, Problem> {
        let path = format!("universe/structures/{structure}");
        self.find(id, Use::Structures, &path)?
            .ok_or(Problem::Nothing)
    }

    /// The same, of a list that comes in pages: all of it.
    pub fn list<T: serde::de::DeserializeOwned + Send>(
        &self,
        id: u64,
        what: Use,
        path: &str,
    ) -> Result<Listed<T>, Problem> {
        self.api
            .list_as(id, path, |again| self.access(id, what, again))
            .map_err(missing)
    }

    /// Send something to ESI as a character, such as IDs to ask about. What
    /// it answers isn't kept.
    pub fn post<T: serde::de::DeserializeOwned>(
        &self,
        id: u64,
        what: Use,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, Problem> {
        let token = |again| self.access(id, what, again);
        let answer = self.api.post_as(id, path, Some(body), token)?;
        Ok(eve_api::read(&answer)?)
    }

    /// Have ESI do something in the game, as a character. It only says that
    /// it heard. Never do it but on a click: it's the user's game.
    pub fn act(&self, id: u64, what: Use, path: &str) -> Result<(), Problem> {
        let token = |again| self.access(id, what, again);
        self.api.post_as(id, path, None, token).map(|_| ())
    }

    fn held(&self, id: u64) -> Arc<Mutex<Held>> {
        lock(&self.held).entry(id).or_default().clone()
    }

    /// Have nobody ask EVE for a new token, or log in or out, until `ended`
    /// hangs up, or for `time` at most: this process may be stopped then, and
    /// EVE's next refresh token would be lost with it. Tells `held` once those
    /// under way are done, and what the keyring didn't take was tried again.
    pub fn hold(&self, held: &mpsc::Sender<()>, ended: &mpsc::Receiver<()>, time: Duration) {
        let all = lock(&self.held).clone();
        let mut each: Vec<(u64, MutexGuard<Held>)> =
            all.iter().map(|(id, one)| (*id, lock(one))).collect();
        for (id, one) in &mut each {
            self.keep_unkept(*id, one);
        }
        // Last, as the keyring may take its time. Nobody waits for one of
        // those with this one locked.
        let now = lock(&self.held);
        let new = now.iter().filter(|(id, _)| !all.contains_key(id));
        let _new: Vec<MutexGuard<Held>> = new.map(|(_, one)| lock(one)).collect();
        let _ = held.send(());
        let _ = ended.recv_timeout(time);
    }

    /// Try once more to keep what the keyring didn't take.
    fn keep_unkept(&self, id: u64, held: &mut Held) {
        let Some((client_id, token)) = held.unkept.clone() else {
            return;
        };
        let Ok(Some(mut before)) = self.keep.read(id) else {
            return;
        };
        before.refresh = held.kept.clone();
        if self.keep_next(&before, &client_id, &token).is_ok() {
            held.unkept = None;
        }
    }

    /// A token for `what`. `again`: the last one wasn't taken.
    fn access(&self, id: u64, what: Use, again: bool) -> Result<Token, Problem> {
        let held = self.held(id);
        let mut held = lock(&held);
        if again {
            held.access = None;
        }
        if held
            .access
            .as_ref()
            .is_none_or(|a| Instant::now() >= a.until)
        {
            held.access = None;
            if held.failed.is_some_and(|at| at.elapsed() < RETRY) {
                return Err(Problem::NoAnswer);
            }
            let fresh = self.refresh(id, &mut held);
            held.failed = matches!(fresh, Err(Problem::NoAnswer)).then(Instant::now);
            held.access = Some(fresh?);
        }
        let access = held.access.as_ref().ok_or(Problem::NoAnswer)?;
        if !what.is_in(&access.scopes) {
            return Err(Problem::Lacks(what));
        }
        Ok(access.token.clone())
    }

    /// A new access token, for the refresh token there is.
    fn refresh(&self, id: u64, held: &mut Held) -> Result<Access, Problem> {
        let Some(mut record) = self.keep.read(id)? else {
            // Logged out in another Dopamisk, which doesn't have this one.
            if let Some((client_id, token)) = held.unkept.take() {
                self.sso.revoke(&client_id, &token);
            }
            // For this one to know it, too.
            self.look();
            return Err(Problem::NotLoggedIn);
        };
        let (mut client_id, mut refresh) = match held.unkept.clone() {
            Some(unkept) => unkept,
            None => {
                let refresh = record.refresh.clone().ok_or(Problem::TakenBack)?;
                (record.client_id.clone(), refresh)
            }
        };
        let grant = loop {
            match self.sso.refresh(&client_id, &refresh) {
                Ok(grant) => break grant,
                Err(Denied::NoAnswer) => return Err(Problem::NoAnswer),
                Err(Denied::TakenBack) => {
                    // Another Dopamisk may have used it, and kept the next.
                    held.unkept = None;
                    record = self.keep.read(id)?.ok_or(Problem::NotLoggedIn)?;
                    match &record.refresh {
                        Some(other) if *other != refresh => {
                            (client_id, refresh) = (record.client_id.clone(), other.clone());
                        }
                        _ => {
                            record.refresh = None;
                            self.keep.write(&record)?;
                            self.look();
                            return Err(Problem::TakenBack);
                        }
                    }
                }
            }
        };
        // Before anything else: the last one may not count any more.
        if record.refresh.as_ref() != Some(&grant.refresh) {
            held.unkept = Some((client_id.clone(), grant.refresh.clone()));
            held.kept = record.refresh.clone();
            self.keep_next(&record, &client_id, &grant.refresh)?;
        }
        held.unkept = None;
        let who = self.sso.who(&grant.access, &client_id, now())?;
        if who.id != id {
            return Err(Problem::BadToken("it's another character's"));
        }
        Ok(access(grant, who))
    }

    /// Keep the refresh token that came in place of the one in `before`,
    /// unless another Dopamisk changed the entry while EVE answered.
    fn keep_next(&self, before: &Record, client_id: &str, next: &Token) -> Result<(), Problem> {
        let Some(mut record) = self.keep.read(before.id)? else {
            // Logged out.
            self.sso.revoke(client_id, next);
            self.look();
            return Err(Problem::NotLoggedIn);
        };
        if record.refresh.is_none() || record.refresh == before.refresh {
            record.client_id = client_id.to_string();
            record.refresh = Some(next.clone());
        } else if record.client_id == client_id {
            // Logged in again: that one stays, and this one is for Log Out.
            record.older.push(next.clone());
        } else {
            self.sso.revoke(client_id, next);
            return Ok(());
        }
        self.keep.write(&record)
    }
}

/// What should have been there isn't: as good as no answer.
fn missing(problem: Problem) -> Problem {
    if problem != Problem::Nothing {
        return problem;
    }
    eve_api::refused(404);
    Problem::NoAnswer
}

fn access(grant: Grant, who: Who) -> Access {
    let counts = Duration::from_secs(grant.expires_in.min(24 * 3600));
    Access {
        until: Instant::now() + counts.saturating_sub(EARLY),
        token: grant.access,
        scopes: who.scopes,
    }
}
