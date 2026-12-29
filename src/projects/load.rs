//! Asks EVE for the projects, once a minute while somebody looks. A project
//! says when it last changed, so only those that did are asked about again.
//! Waits for the network: from a worker thread only.

use super::words::Corporation as Shown;
use super::{Details, Listed, Place, Project, Step, Trouble};
use crate::eve_api::{in_parallel, Called};
use crate::eve_data;
use crate::eve_login::{Logins, Problem, Use};
use crate::notifications::tidy;
use crate::standings::is_npc;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// For so long EVE may give the same answer, whatever changed since.
const CACHED: Duration = Duration::from_secs(60);
/// EVE takes so much from a character in `WINDOW`: an answer costs 2, and one
/// that it can't have 5. It allows 600, and says nothing at all to
/// anybody for a while after that.
const ALLOWED: u32 = 450;
const WINDOW: Duration = Duration::from_secs(15 * 60);
const ANSWER: u32 = 2;
const REFUSAL: u32 = 5;
/// So much of it is left to the lists: what's new shows in them first.
const FOR_LISTS: u32 = 90;
/// Until a character that EVE refused is asked for again.
const REFUSED: Duration = Duration::from_secs(10 * 60);
/// Structures are asked about one by one, at most so many at once: the others'
/// turn is the next time.
const STRUCTURES: usize = 40;
/// After so many of them that it doesn't tell of the rest waits as well: ESI
/// allows 100 errors in a minute, for everything that asks.
const UNKNOWN: usize = 20;
/// The same for what a character asks of projects: these cost more than they
/// were taken to.
const MISSING: usize = 30;
/// At most so many pages of 100 projects.
const PAGES: usize = 20;
/// Names are up to other players: this much of one, on one line.
const LONGEST_NAME: usize = 100;

/// A part of a corporation's list, the oldest change first.
#[derive(Clone, Default, Deserialize)]
pub struct Page {
    #[serde(default)]
    pub projects: Vec<Listed>,
    #[serde(default)]
    pub cursor: Cursor,
}

/// Where the parts before and after it start.
#[derive(Clone, Default, Deserialize)]
pub struct Cursor {
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Structure {
    pub name: String,
    pub solar_system_id: u32,
    pub type_id: Option<u32>,
}

#[derive(Clone, Copy)]
pub enum Part<'a> {
    Latest,
    Before(&'a str),
    After(&'a str),
}

/// What's asked of EVE.
pub trait Eve: Sync {
    /// Those who are logged in and allow it.
    fn able(&self) -> Vec<u64>;
    /// The corporations these are in, of those EVE told about.
    fn corporations(&self, characters: &[u64]) -> HashMap<u64, u64>;
    /// The projects of one that take contributions.
    fn list(&self, character: u64, corporation: u64, part: Part) -> Result<Page, Problem>;
    /// None: it's gone.
    fn details(
        &self,
        character: u64,
        corporation: u64,
        id: &str,
    ) -> Result<Option<Details>, Problem>;
    /// What the character gave. None: there's nothing to be told.
    fn given(&self, character: u64, corporation: u64, id: &str) -> Result<Option<i64>, Problem>;
    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem>;
    /// Corporations, constellations and others, which are public.
    fn names(&self, ids: &[u64]) -> Called;
    /// Forget what the character was told.
    fn forget(&self, character: u64);
}

/// The real one.
pub struct Esi<'a>(pub &'a Logins);

impl Eve for Esi<'_> {
    fn able(&self) -> Vec<u64> {
        let known = self.0.known();
        let able = known.logins().iter().filter(|l| l.allows(Use::Projects));
        let able: Vec<u64> = able.map(|l| l.id).collect();
        match able.is_empty() {
            true => able,
            false => self.0.still_in(&able),
        }
    }

    fn corporations(&self, characters: &[u64]) -> HashMap<u64, u64> {
        let all = self.0.api().affiliations(characters).into_iter();
        all.map(|(id, who)| (id, who.corporation)).collect()
    }

    fn list(&self, character: u64, corporation: u64, part: Part) -> Result<Page, Problem> {
        let path = list_path(corporation, "Active", part);
        self.0.get(character, Use::Projects, &path)
    }

    fn details(
        &self,
        character: u64,
        corporation: u64,
        id: &str,
    ) -> Result<Option<Details>, Problem> {
        let path = format!("corporations/{corporation}/projects/{id}");
        self.0.find(character, Use::Projects, &path)
    }

    fn given(&self, character: u64, corporation: u64, id: &str) -> Result<Option<i64>, Problem> {
        #[derive(Deserialize)]
        struct Given {
            contributed: i64,
        }
        let path = format!("corporations/{corporation}/projects/{id}/contribution/{character}");
        let given: Option<Given> = self.0.find(character, Use::Projects, &path)?;
        Ok(given.map(|g| g.contributed))
    }

    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem> {
        let path = format!("universe/structures/{id}");
        let there = self.0.find(character, Use::Structures, &path)?;
        there.ok_or(Problem::Nothing)
    }

    fn names(&self, ids: &[u64]) -> Called {
        self.0.api().named(ids)
    }

    fn forget(&self, character: u64) {
        self.0.api().forget(character);
    }
}

pub(super) fn list_path(corporation: u64, state: &str, part: Part) -> String {
    let path = format!("corporations/{corporation}/projects?state={state}&limit=100");
    let (way, cursor) = match part {
        Part::Latest => return path,
        Part::Before(cursor) => ("before", cursor),
        Part::After(cursor) => ("after", cursor),
    };
    // It's EVE's, and may have anything in it.
    let cursor = cursor.bytes().map(|b| match b.is_ascii_alphanumeric() {
        true => char::from(b).to_string(),
        false => format!("%{b:02X}"),
    });
    format!("{path}&{way}={}", cursor.collect::<String>())
}

/// It's part of an address.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Forget what EVE answered about projects, which is kept beside the book.
/// Structures are asked for by others too: they ask once more.
pub fn forget_answers(logins: &Logins) {
    logins.api().forget_paths(|path| {
        let of_corporation = path.strip_prefix("corporations/");
        of_corporation.is_some_and(|rest| rest.contains("/projects"))
            || path.starts_with("universe/structures/")
    });
}

/// A project, and when what's known of it was asked.
struct Kept {
    project: Project,
    /// Since when it's known to be as the list has it.
    changed: Instant,
    details: Option<Instant>,
    given: BTreeMap<u64, Instant>,
}

#[derive(Default)]
struct Corporation {
    /// The player's characters in it.
    members: Vec<u64>,
    /// When EVE last said what projects there are, in Unix time.
    told: Option<i64>,
    /// The last to change comes last.
    projects: Vec<Kept>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Details,
    Given,
}

struct Question {
    corporation: u64,
    id: String,
    character: u64,
    what: What,
    /// When it was last asked.
    last: Option<Instant>,
}

enum Answer {
    Details(Option<Box<Details>>),
    Given(Option<i64>),
}

impl Answer {
    /// EVE has nothing by that ID, which counts as an error.
    fn is_missing(&self) -> bool {
        matches!(self, Answer::Details(None) | Answer::Given(None))
    }
}

/// All that's known of the projects. In memory only.
#[derive(Default)]
pub struct Projects {
    corporations: BTreeMap<u64, Corporation>,
    /// None: EVE knows of nobody by that ID.
    names: HashMap<u64, Option<String>>,
    /// Structures by ID, each with the character who may see it.
    structures: HashMap<u64, (u64, Structure)>,
    /// The structures EVE doesn't tell a character of.
    shut: HashSet<(u64, u64)>,
    /// The corporations that EVE doesn't show a character the projects of.
    refused: HashMap<(u64, u64), Instant>,
    /// The corporations whose list just didn't come: their projects wait too.
    silent: HashSet<u64>,
    /// What each character asked for lately.
    spent: HashMap<u64, VecDeque<(Instant, u32)>>,
}

impl Projects {
    /// The corporations by ID, and their projects.
    #[cfg(test)]
    pub(super) fn all(&self) -> impl Iterator<Item = (u64, impl Iterator<Item = &Project>)> {
        let all = self.corporations.iter();
        all.map(|(id, c)| (*id, c.projects.iter().map(|k| &k.project)))
    }

    /// What a place is called, if that's known.
    pub fn place(&self, place: Place) -> Option<&str> {
        let universe = eve_data::universe();
        match place {
            Place::System(id) => Some(&universe.systems[universe.with_id(id)?].name),
            Place::Region(id) => {
                let region = universe.regions.iter().find(|r| r.id == id)?;
                Some(&region.name)
            }
            Place::Station(id) => universe.station_name(id),
            Place::Structure(id) => Some(&self.structures.get(&id)?.1.name),
            Place::Constellation(id) => self.name(id.into()),
            Place::Other(_) => None,
        }
    }

    /// All of it in words, for whoever shows it.
    pub fn shown(&self) -> Vec<Shown> {
        let all = self.corporations.iter();
        all.map(|(id, c)| {
            let projects = c.projects.iter().map(|k| &k.project);
            Shown::new(*id, &c.members, c.told, projects, self)
        })
        .collect()
    }

    /// What a corporation, a constellation and others are called, if that's
    /// known.
    pub fn name(&self, id: u64) -> Option<&str> {
        self.names.get(&id)?.as_deref()
    }

    /// What the corporations are called whose projects EVE shows to none of the
    /// characters in them.
    pub fn refused(&self) -> Vec<String> {
        let names = self.all_refused().filter_map(|id| self.name(id));
        names.map(String::from).collect()
    }

    fn all_refused(&self) -> impl Iterator<Item = u64> + '_ {
        let ids: BTreeSet<u64> = self.refused.keys().map(|(_, id)| *id).collect();
        ids.into_iter()
            .filter(|id| !self.corporations.contains_key(id))
    }

    /// The structure, and who may see it.
    pub fn structure(&self, id: u64) -> Option<(u64, &Structure)> {
        self.structures.get(&id).map(|(by, s)| (*by, s))
    }

    /// Drop what only others than these characters may see. Returns who those
    /// were.
    pub fn keep_only(&mut self, characters: &[u64]) -> Vec<u64> {
        let members = self.corporations.values().flat_map(|c| &c.members);
        let known = members.chain(self.spent.keys());
        let gone = known.filter(|c| !characters.contains(c)).copied();
        let gone: BTreeSet<u64> = gone.collect();
        for corporation in self.corporations.values_mut() {
            corporation.members.retain(|c| characters.contains(c));
        }
        self.drop_unseen();
        self.structures.retain(|_, (by, _)| characters.contains(by));
        self.shut.retain(|(by, _)| characters.contains(by));
        self.refused.retain(|(by, _), _| characters.contains(by));
        self.spent.retain(|by, _| characters.contains(by));
        gone.into_iter().collect()
    }

    /// The same, and nothing that EVE told them stays anywhere.
    fn keep_able(&mut self, eve: &impl Eve) -> Vec<u64> {
        let able = eve.able();
        for gone in self.keep_only(&able) {
            eve.forget(gone);
        }
        able
    }

    /// Drop the projects of the corporations that EVE last told of at a time
    /// that `is_old`. Whether there were any.
    pub fn drop_old(&mut self, is_old: impl Fn(i64) -> bool) -> bool {
        let mut dropped = false;
        for corporation in self.corporations.values_mut() {
            if corporation.told.is_some_and(&is_old) {
                (corporation.told, corporation.projects) = (None, Vec::new());
                dropped = true;
            }
        }
        if dropped {
            let left = self.all_details().flat_map(Details::places);
            let left = left.filter_map(|place| match place {
                Place::Structure(id) => Some(id),
                _ => None,
            });
            let left: HashSet<u64> = left.collect();
            self.structures.retain(|id, _| left.contains(id));
            self.shut.retain(|(_, id)| left.contains(id));
            let needed = self.needed_names();
            self.names.retain(|id, _| needed.contains(id));
        }
        dropped
    }

    fn all_details(&self) -> impl Iterator<Item = &Details> {
        let projects = self.corporations.values().flat_map(|c| &c.projects);
        projects.filter_map(|k| k.project.details.as_ref())
    }

    fn needed_names(&self) -> HashSet<u64> {
        let mut needed: HashSet<u64> = self.corporations.keys().copied().collect();
        needed.extend(self.all_details().flat_map(Details::named));
        needed.extend(self.all_refused());
        needed
    }

    /// Drop all of it but how much each character asked for: EVE goes on
    /// counting that.
    pub fn forget(&mut self) {
        *self = Projects {
            spent: std::mem::take(&mut self.spent),
            ..Projects::default()
        };
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.corporations.is_empty()
            && self.names.is_empty()
            && self.structures.is_empty()
            && self.shut.is_empty()
            && self.refused.is_empty()
            && self.silent.is_empty()
    }

    /// One that knows something.
    #[cfg(test)]
    pub fn made_up() -> Self {
        Projects {
            names: HashMap::from([(98_000_001, Some("Example Corp".into()))]),
            ..Projects::default()
        }
    }

    /// Drop the corporations nobody is in, and what those gave who aren't in
    /// one any more.
    fn drop_unseen(&mut self) {
        self.corporations.retain(|_, c| !c.members.is_empty());
        for corporation in self.corporations.values_mut() {
            let members = &corporation.members;
            for kept in &mut corporation.projects {
                kept.given.retain(|by, _| members.contains(by));
                kept.project.given.retain(|by, _| members.contains(by));
            }
        }
    }

    /// Ask EVE for what may be new. What went wrong; what was known of that
    /// stays.
    #[cfg(test)]
    pub(super) fn refresh(&mut self, eve: &impl Eve) -> Vec<Trouble> {
        self.refresh_at(eve, Instant::now(), 0)
    }

    #[cfg(test)]
    pub(super) fn refresh_at(&mut self, eve: &impl Eve, now: Instant, time: i64) -> Vec<Trouble> {
        let mut troubles = self.refresh_lists(eve, now, time);
        troubles.extend(self.refresh_each(eve, now));
        troubles
    }

    /// The first half of [`Self::refresh`]: what projects there are. There's
    /// something to show then. `time` is now in Unix time, which goes on while
    /// the computer sleeps.
    pub fn refresh_lists(&mut self, eve: &impl Eve, now: Instant, time: i64) -> Vec<Trouble> {
        let mut troubles = Vec::new();
        let able = self.keep_able(eve);
        self.find_members(eve, &able, &mut troubles);
        let corporations: Vec<u64> = self.corporations.keys().copied().collect();
        self.silent.clear();
        for corporation in corporations {
            let before = troubles.len();
            if self.list(eve, corporation, now, &mut troubles) {
                let told = self.corporations.get_mut(&corporation);
                told.into_iter().for_each(|c| c.told = Some(time));
            }
            if troubles[before..].iter().any(|t| !is_theirs(&t.why)) {
                self.silent.insert(corporation);
            }
        }
        self.drop_unseen();
        self.find_names(eve, &mut troubles);
        troubles
    }

    /// The second: what's to be done, and who gave what.
    pub fn refresh_each(&mut self, eve: &impl Eve, now: Instant) -> Vec<Trouble> {
        let mut troubles = Vec::new();
        self.ask_each(eve, now, &mut troubles);
        self.find_names(eve, &mut troubles);
        self.name_structures(eve, &mut troubles);
        // Somebody may have logged out meanwhile.
        self.keep_able(eve);
        troubles
    }

    fn find_members(&mut self, eve: &impl Eve, able: &[u64], troubles: &mut Vec<Trouble>) {
        if able.is_empty() {
            return;
        }
        let is_in = eve.corporations(able);
        if able.iter().any(|c| !is_in.contains_key(c)) {
            troubles.push(Trouble {
                step: Step::Corporation,
                why: Problem::NoAnswer,
            });
        }
        for (id, corporation) in &mut self.corporations {
            corporation.members.retain(|c| {
                let stays = is_in.get(c).is_none_or(|now| now == id);
                if !stays {
                    eve.forget(*c);
                }
                stays
            });
        }
        // NPC corporations have no projects.
        for (character, id) in is_in.into_iter().filter(|(_, id)| !is_npc(*id)) {
            let members = &mut self.corporations.entry(id).or_default().members;
            if !members.contains(&character) {
                members.push(character);
                members.sort_unstable();
            }
        }
        self.drop_unseen();
    }

    /// What projects a corporation has, as the first of the characters in it
    /// is told that EVE tells. Whether anybody was.
    fn list(&mut self, eve: &impl Eve, id: u64, now: Instant, troubles: &mut Vec<Trouble>) -> bool {
        self.refused.retain(|_, at| now < *at + REFUSED);
        let members = self.corporations[&id].members.clone();
        let mut waits = false;
        for character in members {
            let refused = self.refused.contains_key(&(character, id));
            if !refused && !self.may_ask(character, ALLOWED, now) {
                waits = true;
                continue;
            }
            let listed = match refused {
                true => Err(Problem::Forbidden),
                false => self.walk(eve, character, id, now),
            };
            let why = match listed {
                Ok(listed) => {
                    self.merge(id, listed, now);
                    return true;
                }
                Err(why) => why,
            };
            let theirs = is_theirs(&why);
            troubles.push(Trouble {
                step: Step::List,
                why,
            });
            if !theirs {
                // The others would hear the same.
                return false;
            }
            if !refused {
                self.spend(character, REFUSAL - ANSWER, now);
                self.refuse(eve, character, id, now);
            }
            self.leaves(character, id);
        }
        // Nobody may ask for now: that isn't the same as no projects.
        if waits {
            troubles.push(Trouble {
                step: Step::List,
                why: Problem::NoAnswer,
            });
        }
        false
    }

    /// EVE doesn't show a character the projects of a corporation: they may
    /// have left it.
    fn refuse(&mut self, eve: &impl Eve, character: u64, id: u64, now: Instant) {
        self.refused.insert((character, id), now);
        eve.forget(character);
    }

    fn leaves(&mut self, character: u64, id: u64) {
        if let Some(corporation) = self.corporations.get_mut(&id) {
            corporation.members.retain(|c| *c != character);
        }
    }

    /// All of a corporation's list.
    fn walk(
        &mut self,
        eve: &impl Eve,
        character: u64,
        id: u64,
        now: Instant,
    ) -> Result<Vec<Listed>, Problem> {
        let mut ask = |part: Part| {
            self.spend(character, ANSWER, now);
            eve.list(character, id, part)
        };
        let latest = ask(Part::Latest)?;
        let (after, mut before) = (latest.cursor.after, latest.cursor.before);
        let mut pages = vec![latest.projects];
        while let Some(cursor) = before.take() {
            if pages.last().is_none_or(Vec::is_empty) || pages.len() >= PAGES {
                break;
            }
            let page = ask(Part::Before(&cursor))?;
            before = page.cursor.before.filter(|next| *next != cursor);
            pages.push(page.projects);
        }
        // One that changed meanwhile moved to the end, and may have been
        // on none of them.
        if pages.iter().filter(|p| !p.is_empty()).count() > 1 {
            if let Some(after) = after {
                pages.insert(0, ask(Part::After(&after))?.projects);
            }
        }
        let mut seen = HashSet::new();
        let newest_first = pages.into_iter().flat_map(|p| p.into_iter().rev());
        let mut all: Vec<Listed> = newest_first
            .filter(|p| is_id(&p.id) && seen.insert(p.id.clone()))
            .collect();
        all.reverse();
        Ok(all)
    }

    /// Take a corporation's list over, with what's known of the projects.
    fn merge(&mut self, id: u64, listed: Vec<Listed>, now: Instant) {
        let Some(corporation) = self.corporations.get_mut(&id) else {
            return;
        };
        let old = std::mem::take(&mut corporation.projects).into_iter();
        let mut old: HashMap<String, Kept> =
            old.map(|k| (k.project.listed.id.clone(), k)).collect();
        let listed = listed.into_iter().map(|mut listed| {
            listed.name = tidy(&listed.name, LONGEST_NAME);
            match old.remove(&listed.id) {
                Some(mut kept) => {
                    if kept.project.listed.last_modified != listed.last_modified {
                        kept.changed = now;
                    }
                    kept.project.listed = listed;
                    kept
                }
                None => Kept {
                    project: Project {
                        listed,
                        details: None,
                        given: BTreeMap::new(),
                    },
                    changed: now,
                    details: None,
                    given: BTreeMap::new(),
                },
            }
        });
        corporation.projects = listed.collect();
    }

    /// Ask for the details, and what each character gave, where that may
    /// have changed: first what was never asked, then the longest ago.
    fn ask_each(&mut self, eve: &impl Eve, now: Instant, troubles: &mut Vec<Trouble>) {
        let mut questions = Vec::new();
        let listed = (self.corporations.iter()).filter(|(id, _)| !self.silent.contains(id));
        for (corporation, one) in listed {
            for kept in &one.projects {
                let question = |what, character, last: Option<Instant>| Question {
                    corporation: *corporation,
                    id: kept.project.listed.id.clone(),
                    character,
                    what,
                    last,
                };
                if is_due(kept.details, kept.changed, now) {
                    // Whoever asked for the list.
                    let first = one.members.first();
                    questions.extend(first.map(|c| question(What::Details, *c, kept.details)));
                }
                for character in &one.members {
                    let last = kept.given.get(character).copied();
                    if is_due(last, kept.changed, now) {
                        questions.push(question(What::Given, *character, last));
                    }
                }
            }
        }
        questions.sort_by_key(|q| q.last);
        questions.retain(|q| {
            let may = self.may_ask(q.character, ALLOWED - FOR_LISTS, now);
            if may {
                self.spend(q.character, ANSWER, now);
            }
            may
        });
        // One for each first: who isn't told that isn't told the rest.
        let of = |q: &Question| (q.character, q.corporation);
        questions.sort_by_key(|q| q.what != What::Given);
        let mut met = HashSet::new();
        let (first, mut rest): (Vec<_>, Vec<_>) =
            questions.into_iter().partition(|q| met.insert(of(q)));
        rest.sort_by_key(|q| q.last);
        let refused = Mutex::new(HashSet::new());
        let missing: Mutex<HashMap<u64, usize>> = Mutex::default();
        for questions in [first, rest] {
            let answers = in_parallel(&questions, |q| {
                if refused.lock().unwrap().contains(&of(q)) {
                    return None;
                }
                let (character, corporation) = of(q);
                if missing.lock().unwrap().get(&character) >= Some(&MISSING) {
                    return None;
                }
                let answer = match q.what {
                    What::Details => eve
                        .details(character, corporation, &q.id)
                        .map(|d| Answer::Details(d.map(Box::new))),
                    What::Given => eve.given(character, corporation, &q.id).map(Answer::Given),
                };
                if matches!(answer, Err(Problem::Forbidden)) {
                    refused.lock().unwrap().insert(of(q));
                }
                if answer.as_ref().is_ok_and(Answer::is_missing) {
                    *missing.lock().unwrap().entry(character).or_default() += 1;
                }
                Some(answer)
            });
            for (question, answer) in questions.into_iter().zip(answers) {
                match answer {
                    Some(answer) => self.take(question, answer, now, troubles),
                    None => self.get_back(question.character, now),
                }
            }
        }
        for (character, corporation) in refused.into_inner().unwrap() {
            self.refuse(eve, character, corporation, now);
            self.leaves(character, corporation);
        }
        self.drop_unseen();
    }

    fn take(
        &mut self,
        question: Question,
        answer: Result<Answer, Problem>,
        now: Instant,
        troubles: &mut Vec<Trouble>,
    ) {
        let character = question.character;
        let missing = answer.as_ref().is_ok_and(Answer::is_missing);
        if missing || matches!(answer, Err(Problem::Forbidden)) {
            self.spend(character, REFUSAL - ANSWER, now);
        }
        if matches!(answer, Err(Problem::NoAnswer)) {
            // It wasn't sent, or EVE doesn't count it.
            self.get_back(character, now);
        }
        let Some(corporation) = self.corporations.get_mut(&question.corporation) else {
            return;
        };
        let projects = &mut corporation.projects;
        let is_it = |k: &Kept| k.project.listed.id == question.id;
        let Some(at) = projects.iter().position(is_it) else {
            return;
        };
        let kept = &mut projects[at];
        match question.what {
            _ if answer.is_err() => {}
            What::Details => kept.details = Some(now),
            What::Given => {
                kept.given.insert(character, now);
            }
        }
        match answer {
            Ok(Answer::Details(Some(details))) => kept.project.details = Some(*details),
            Ok(Answer::Details(None)) => {
                projects.remove(at);
            }
            Ok(Answer::Given(given)) => {
                kept.project.given.insert(character, given.unwrap_or(0));
            }
            Err(why) => troubles.push(Trouble {
                step: match question.what {
                    What::Details => Step::Details,
                    What::Given => Step::Contribution,
                },
                why,
            }),
        }
    }

    /// Ask for the names of the structures that projects are for, as those
    /// who are in the corporation.
    fn name_structures(&mut self, eve: &impl Eve, troubles: &mut Vec<Trouble>) {
        let mut unknown: BTreeMap<u64, &[u64]> = BTreeMap::new();
        for corporation in self.corporations.values() {
            let projects = corporation.projects.iter();
            for place in projects.flat_map(|k| k.project.details.iter().flat_map(Details::places)) {
                if let Place::Structure(id) = place {
                    if !self.structures.contains_key(&id) {
                        unknown.insert(id, &corporation.members);
                    }
                }
            }
        }
        let shut = &self.shut;
        let unknown: Vec<(u64, &[u64])> = unknown.into_iter().collect();
        let (asked, told_not) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let answers = in_parallel(&unknown, |(id, members)| {
            let mut refused = Vec::new();
            for character in members.iter().filter(|c| !shut.contains(&(**c, *id))) {
                if told_not.load(Relaxed) >= UNKNOWN || asked.fetch_add(1, Relaxed) >= STRUCTURES {
                    break;
                }
                match eve.structure(*character, *id) {
                    Ok(structure) => return (refused, Some(Ok((*character, structure)))),
                    // It may be gone, too.
                    Err(Problem::Forbidden | Problem::Nothing) => {
                        told_not.fetch_add(1, Relaxed);
                        refused.push((*character, *id));
                    }
                    Err(Problem::Lacks(_)) => {}
                    Err(why) => {
                        told_not.fetch_add(1, Relaxed);
                        return (refused, Some(Err(why)));
                    }
                }
            }
            (refused, None)
        });
        let ids: Vec<u64> = unknown.iter().map(|(id, _)| *id).collect();
        for (id, (refused, answer)) in ids.into_iter().zip(answers) {
            self.shut.extend(refused);
            match answer {
                Some(Ok((by, mut structure))) => {
                    structure.name = tidy(&structure.name, LONGEST_NAME);
                    self.structures.insert(id, (by, structure));
                }
                Some(Err(why)) => troubles.push(Trouble {
                    step: Step::Structure,
                    why,
                }),
                None => {}
            }
        }
    }

    /// The names of the corporations, and of what their projects are about.
    /// Those that aren't needed any more go.
    fn find_names(&mut self, eve: &impl Eve, troubles: &mut Vec<Trouble>) {
        let mut needed = self.needed_names();
        self.names.retain(|id, _| needed.contains(id));
        needed.retain(|id| !self.names.contains_key(id));
        if needed.is_empty() {
            return;
        }
        let ids: Vec<u64> = needed.iter().copied().collect();
        let called = eve.names(&ids);
        for one in called.named {
            self.names
                .insert(one.id, Some(tidy(&one.name, LONGEST_NAME)));
        }
        self.names
            .extend(called.unknown.iter().map(|id| (*id, None)));
        if ids.iter().any(|id| !self.names.contains_key(id)) {
            troubles.push(Trouble {
                step: Step::Names,
                why: Problem::NoAnswer,
            });
        }
    }

    /// Whether there's room for one more question, of `allowed`.
    fn may_ask(&mut self, character: u64, allowed: u32, now: Instant) -> bool {
        let spent = self.spent.entry(character).or_default();
        while spent.front().is_some_and(|(at, _)| now >= *at + WINDOW) {
            spent.pop_front();
        }
        spent.iter().map(|(_, cost)| cost).sum::<u32>() + REFUSAL <= allowed
    }

    /// A question of `now` that cost nothing.
    fn get_back(&mut self, character: u64, now: Instant) {
        let Some(spent) = self.spent.get_mut(&character) else {
            return;
        };
        if let Some(at) = spent.iter().rposition(|one| *one == (now, ANSWER)) {
            spent.remove(at);
        }
    }

    fn spend(&mut self, character: u64, cost: u32, now: Instant) {
        let spent = self.spent.entry(character).or_default();
        spent.push_back((now, cost));
    }
}

/// Whether it's about the character: another may be told.
pub fn is_theirs(why: &Problem) -> bool {
    matches!(
        why,
        Problem::Forbidden | Problem::NotLoggedIn | Problem::TakenBack | Problem::Lacks(_)
    )
}

/// Whether to ask again. Right after a change EVE may still give the answer
/// from before it, so that one is asked for once more.
fn is_due(asked: Option<Instant>, changed: Instant, now: Instant) -> bool {
    asked.is_none_or(|asked| asked < changed + CACHED && now >= asked + CACHED)
}
