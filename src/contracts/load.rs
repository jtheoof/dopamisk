//! Makes messages of contracts, for the Notifications window: that one was
//! accepted, or expired. EVE has no list of what happened to them, but says
//! when it did. Everything here waits for the network.

use std::collections::HashSet;

use serde::Deserialize;

use super::{Contract, Item, Kind, Status, COURIER};
use crate::eve_api::{in_parallel, Api, Called};
use crate::eve_data;
use crate::eve_login::{Logins, Problem};
use crate::eve_notifications::load::{Answer, Who};
use crate::eve_notifications::message::{grouped, picture_of, type_name, Message, Timer};
use crate::eve_notifications::personal::{self, Learned, CONTRACT};
use crate::eve_notifications::words::Words;

/// Of how many contracts it's asked at once what's in them, for all
/// characters: each is a question of its own. The others' turn is the next
/// time.
const MOST: usize = 30;
/// After so many without an answer the rest waits as well.
const REFUSED: usize = 5;
/// So many things are listed. More are counted.
const LISTED: usize = 4;
/// Only structures have IDs from here on.
const STRUCTURES: u64 = 1 << 32;
const DAY: i64 = 86_400;

/// What's asked of EVE.
pub trait Eve: Sync {
    fn contracts(&self, character: u64) -> Result<Vec<Contract>, Problem>;
    fn items(&self, character: u64, contract: u64) -> Result<Option<Vec<Item>>, Problem>;
    fn names(&self, ids: &[u64]) -> Called;
    /// The ID of the system it's in.
    fn structure(&self, character: u64, id: u64) -> Result<u32, Problem>;
}

/// The real one.
pub struct Esi;

impl Eve for Esi {
    fn contracts(&self, character: u64) -> Result<Vec<Contract>, Problem> {
        super::ask(Logins::shared(), character)
    }

    fn items(&self, character: u64, contract: u64) -> Result<Option<Vec<Item>>, Problem> {
        super::items(Logins::shared(), character, contract)
    }

    fn names(&self, ids: &[u64]) -> Called {
        Api::shared().named(ids)
    }

    fn structure(&self, character: u64, id: u64) -> Result<u32, Problem> {
        #[derive(Deserialize)]
        struct Place {
            solar_system_id: u32,
        }
        let found: Place = Logins::shared().structure(character, id)?;
        Ok(found.solar_system_id)
    }
}

/// What happened to a contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Happened {
    Accepted,
    Finished,
    Failed,
    Rejected,
    Expired,
    Assigned,
}

impl Happened {
    /// As in `kinds::KINDS`.
    fn kind(self) -> &'static str {
        match self {
            Happened::Accepted => "ContractAccepted",
            Happened::Finished => "ContractFinished",
            Happened::Failed => "ContractFailed",
            Happened::Rejected => "ContractRejected",
            Happened::Expired => "ContractExpired",
            Happened::Assigned => "ContractAssigned",
        }
    }
}

/// What there is to tell `me` of it, and when that was.
fn happened(c: &Contract, me: u64, learned: &mut Learned, now: i64) -> Vec<(Happened, i64)> {
    let mine = c.issuer == me;
    let mut all: Vec<(Happened, Option<i64>)> = Vec::new();
    if c.assignee == me && !mine {
        all.push((Happened::Assigned, c.issued()));
    }
    let accepted = (Happened::Accepted, c.accepted().or(c.completed()));
    match c.status {
        Status::Outstanding if mine && c.expires().is_some_and(|at| at <= now) => {
            all.push((Happened::Expired, c.expires()));
        }
        Status::InProgress if mine => all.push(accepted),
        Status::Finished | Status::FinishedIssuer | Status::FinishedContractor if mine => {
            all.push(accepted);
            // The others are done as soon as they're accepted.
            if c.kind == Kind::Courier && c.status != Status::FinishedIssuer {
                all.push((Happened::Finished, c.completed()));
            }
        }
        Status::Failed if mine || c.acceptor == me => {
            if mine {
                all.push(accepted);
            }
            all.push((Happened::Failed, c.completed().or(due(c))));
        }
        Status::Rejected if mine => {
            let at = c.completed().or_else(|| {
                // It was answered since it was last asked, or else before.
                let since = learned.outstanding.contains(&c.id).then_some(now);
                let at = learned.rejected.get(&c.id).copied().or(since);
                let at = at.or(c.issued())?;
                Some(*learned.rejected.entry(c.id).or_insert(at))
            });
            all.push((Happened::Rejected, at));
        }
        _ => {}
    }
    let all = all.into_iter();
    // None from the future, but for what clocks that differ make so.
    let all = all.filter_map(|(what, at)| Some((what, at.filter(|at| *at <= now + DAY)?)));
    all.collect()
}

/// Until when a courier that was accepted has to be there.
fn due(c: &Contract) -> Option<i64> {
    let days = c.days_to_complete.filter(|days| (1..=365).contains(days))?;
    Some(c.accepted()? + days * DAY)
}

/// The other one it's with, and what to call them.
fn other(c: &Contract, what: Happened, me: u64) -> (&'static str, u64) {
    match what {
        Happened::Assigned => ("By", c.issuer),
        Happened::Rejected => ("By", c.assignee),
        Happened::Expired => ("To", c.assignee),
        Happened::Failed if c.issuer != me => ("For", c.issuer),
        _ => ("By", c.acceptor),
    }
}

/// Where it's to be found, or brought.
fn place(c: &Contract) -> Option<u64> {
    match c.kind {
        Kind::Courier => c.end.or(c.start),
        _ => c.start.or(c.end),
    }
}

struct Event<'a> {
    who: &'a Who,
    contract: &'a Contract,
    what: Happened,
    at: i64,
}

/// Ask for the contracts of all of `who`. `known` are the messages there are.
pub fn ask(
    eve: &impl Eve,
    who: &[Who],
    known: &HashSet<u64>,
    learned: &mut Learned,
    now: i64,
) -> Answer {
    let mut answer = Answer::default();
    let told = in_parallel(who, |who| eve.contracts(who.id));
    let mut all: Vec<(&Who, Vec<Contract>)> = Vec::new();
    for (who, told) in who.iter().zip(told) {
        match told {
            Ok(contracts) => {
                answer.answered.insert(who.id);
                all.push((who, contracts));
            }
            Err(problem) => {
                answer.problems.insert(who.id, problem);
            }
        }
    }
    let mut events: Vec<Event> = Vec::new();
    for (who, contracts) in &all {
        for contract in contracts {
            let happened = happened(contract, who.id, learned, now);
            events.extend(happened.into_iter().map(|(what, at)| Event {
                who,
                contract,
                what,
                at,
            }));
        }
    }
    for contract in all.iter().flat_map(|(_, contracts)| contracts) {
        match contract.status {
            Status::Outstanding => learned.outstanding.insert(contract.id),
            _ => learned.outstanding.remove(&contract.id),
        };
    }
    // What happened last matters the most, whoever it was to.
    events.sort_by_key(|e| std::cmp::Reverse(e.at));
    let others = events.iter().map(|e| other(e.contract, e.what, e.who.id).1);
    learned.learn_names(others, |ids| eve.names(ids));
    learn_places(eve, &events, learned);
    learn_contents(eve, &events, learned);
    let told = events.iter().map(|e| message(e, learned)).collect();
    personal::sort(told, known, &mut answer);
    answer
}

fn learn_places(eve: &impl Eve, events: &[Event], learned: &mut Learned) {
    let (mut asked, mut refused) = (HashSet::new(), 0);
    for event in events.iter().filter(|e| e.who.structures) {
        let Some(id) = place(event.contract).filter(|id| *id >= STRUCTURES) else {
            continue;
        };
        if asked.len() >= MOST || refused >= REFUSED {
            break;
        }
        if learned.places.contains_key(&id) || !asked.insert(id) {
            continue;
        }
        match eve.structure(event.who.id, id) {
            Ok(system) => {
                learned.places.insert(id, Some(system));
                continue;
            }
            Err(Problem::Forbidden | Problem::Nothing) => {
                learned.places.insert(id, None);
            }
            Err(_) => {}
        }
        refused += 1;
    }
}

fn learn_contents(eve: &impl Eve, events: &[Event], learned: &mut Learned) {
    let (mut asked, mut refused) = (HashSet::new(), 0);
    for event in events {
        let id = event.contract.id;
        if asked.len() >= MOST || refused >= REFUSED {
            break;
        }
        // What a courier brings is sealed.
        let sealed = event.contract.kind == Kind::Courier;
        if sealed || learned.contents.contains_key(&id) || !asked.insert(id) {
            continue;
        }
        match eve.items(event.who.id, id) {
            Ok(Some(items)) => {
                learned.contents.insert(id, Some(items));
                continue;
            }
            Ok(None) | Err(Problem::Forbidden) => {
                learned.contents.insert(id, None);
            }
            Err(_) => {}
        }
        refused += 1;
    }
}

/// What it's called by what's in it, and all of that if it's more: "Sabre and
/// 11 more".
fn contents(items: &[Item]) -> Option<(String, Vec<String>)> {
    let given = |i: &&Item| i.is_included;
    let mut all: Vec<&Item> = items.iter().filter(given).collect();
    if all.is_empty() {
        all = items.iter().collect();
    }
    let mut each: Vec<(u64, u64)> = Vec::new();
    for item in all {
        match each.iter_mut().find(|(kind, _)| *kind == item.kind) {
            Some((_, count)) => *count = count.saturating_add(item.quantity),
            None => each.push((item.kind, item.quantity)),
        }
    }
    // A ship says more than what's fitted to it.
    let types = eve_data::types();
    let is_ship = |id: u64| u32::try_from(id).is_ok_and(|id| types.is_ship(id));
    each.sort_by_key(|(kind, _)| !is_ship(*kind));
    let name = |kind: u64| type_name(kind).unwrap_or_else(|| "Something new".into());
    let lines = |of: &[(u64, u64)]| -> Vec<String> {
        let line =
            |(kind, count): &(u64, u64)| format!("{} {}", grouped(*count as f64), name(*kind));
        of.iter().map(line).collect()
    };
    match &each[..] {
        [] => None,
        [(kind, 1)] => Some((name(*kind), Vec::new())),
        [_] => Some((lines(&each).remove(0), Vec::new())),
        [(kind, _), rest @ ..] => {
            let title = format!("{} and {} more", name(*kind), rest.len());
            // One more takes no more room than to say so.
            let shown = match each.len() > LISTED + 1 {
                true => LISTED,
                false => each.len(),
            };
            let mut all = lines(&each[..shown]);
            if shown < each.len() {
                all.push(format!("{} more", each.len() - shown));
            }
            Some((title, all))
        }
    }
}

fn message(event: &Event, learned: &Learned) -> Message {
    let Event {
        who,
        contract: c,
        what,
        at,
    } = event;
    let id = CONTRACT | c.id << 3 | *what as u64;
    let mut message = Message::bare(id, *at, what.kind(), personal::told(who));
    message.about = Some(c.id);
    let inside = learned.contents.get(&c.id).and_then(Option::as_deref);
    let (title, all) = inside.and_then(contents).unwrap_or_else(|| {
        let kind = match c.kind {
            Kind::Courier => COURIER,
            Kind::Auction => "Auction",
            Kind::Loan => "Loan",
            Kind::ItemExchange => "Item Exchange",
            Kind::Unknown => "Contract",
        };
        (kind.into(), Vec::new())
    });
    (message.what, message.contents) = (Some(title.into()), all);
    let universe = eve_data::universe();
    message.system = place(c).and_then(|id| match learned.places.get(&id) {
        Some(system) => universe.with_id((*system)?),
        None => universe.of_station(id),
    });
    let (label, other) = other(c, *what, who.id);
    message.picture = picture_of(other);
    let name = learned.names.of(other).map(|name| name.after(label));
    let isk = |label: &str, isk: Option<f64>| {
        let isk = isk.filter(|isk| *isk > 0.)?;
        Some(Words::from(format!("{label}{} ISK", grouped(isk))))
    };
    let price = isk("", c.price);
    let more = [
        name,
        price,
        isk("Reward ", c.reward),
        isk("Collateral ", c.collateral),
    ];
    message.more = more.into_iter().flatten().collect();
    message.timer = match (what, c.status) {
        (Happened::Assigned, Status::Outstanding) => c.expires().map(|at| ("Expires", at)),
        (Happened::Accepted, Status::InProgress) => due(c).map(|at| ("Complete by", at)),
        _ => None,
    }
    .map(|(what, at)| Timer { what, at });
    message
}

#[cfg(test)]
mod tests {
    use super::super::tests::contract;
    use super::*;
    use crate::eve_api::Named;
    use crate::eve_notifications::book::Book;
    use crate::standings::Standings;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    const ANA: u64 = 90_000_001;
    const BEN: u64 = 90_000_002;
    /// 2026-12-10 10:00 EVE time.
    const NOW: i64 = 1_796_896_800;
    const JITA: u64 = 60_003_760;
    const HOME: u64 = 1_000_000_000_001;

    #[derive(Default)]
    struct Fake {
        contracts: Mutex<Vec<Value>>,
        asked: Mutex<Vec<String>>,
        /// It has nothing to say of what's in them.
        silent: bool,
    }

    impl Fake {
        fn of(contracts: &[Value]) -> Fake {
            Fake {
                contracts: Mutex::new(contracts.to_vec()),
                ..Fake::default()
            }
        }
        fn note(&self, what: String) {
            self.asked.lock().unwrap().push(what);
        }
    }

    impl Eve for Fake {
        fn contracts(&self, _: u64) -> Result<Vec<Contract>, Problem> {
            let all = self.contracts.lock().unwrap().clone().into_iter();
            Ok(all.map(|c| serde_json::from_value(c).unwrap()).collect())
        }
        fn items(&self, _: u64, contract: u64) -> Result<Option<Vec<Item>>, Problem> {
            self.note(format!("items {contract}"));
            if self.silent {
                return Err(Problem::NoAnswer);
            }
            let drake = json!([{"type_id": 24698, "quantity": 1, "is_included": true}]);
            Ok(Some(serde_json::from_value(drake).unwrap()))
        }
        fn names(&self, ids: &[u64]) -> Called {
            self.note(format!("names of {}", ids.len()));
            let ben = Named {
                id: BEN,
                name: "Mira Testpilot".into(),
                category: "character".into(),
            };
            Called {
                named: ids.contains(&BEN).then_some(ben).into_iter().collect(),
                unknown: Vec::new(),
            }
        }
        fn structure(&self, _: u64, id: u64) -> Result<u32, Problem> {
            self.note(format!("structure {id}"));
            Ok(30_001_161)
        }
    }

    fn who(id: u64, name: &str) -> Who {
        Who {
            id,
            name: name.into(),
            structures: true,
        }
    }

    /// The title of each, what's below it, and until what.
    fn says(all: &[Message]) -> Vec<(String, String, Option<&'static str>)> {
        let line = |m: &Message| {
            let details = Words::join(m.details(&Standings::default()), " · ");
            let until = m.timer.as_ref().map(Timer::until);
            (m.title(), details.to_string(), until)
        };
        all.iter().map(line).collect()
    }

    fn told(contracts: &[Value], me: u64) -> Vec<(String, String, Option<&'static str>)> {
        let (eve, mut learned) = (Fake::of(contracts), Learned::default());
        let who = [who(me, "Ana Prime")];
        says(&ask(&eve, &who, &HashSet::new(), &mut learned, NOW).new)
    }

    fn one(
        title: &str,
        below: &str,
        until: Option<&'static str>,
    ) -> (String, String, Option<&'static str>) {
        (title.into(), below.into(), until)
    }

    #[test]
    fn an_exchange_is_accepted_and_done_in_one_row() {
        let done = json!({
            "acceptor_id": BEN, "start_location_id": JITA, "price": 62_000_000.0,
            "date_accepted": "2026-12-02T10:00:00Z", "date_completed": "2026-12-02T10:00:01Z",
        });
        let all = [contract(1, "item_exchange", "finished", done)];
        let row = one(
            "Contract accepted: Drake in Jita",
            "By Mira Testpilot · 62,000,000 ISK",
            None,
        );
        assert_eq!(told(&all, ANA), [row]);
        // Whoever accepted it knows.
        assert_eq!(told(&all, BEN).len(), 1);
        assert!(told(&all, BEN)[0].0.starts_with("Contract assigned to you"));
    }

    #[test]
    fn couriers_have_a_way_to_go() {
        let courier = |status, more: Value| {
            let mut all = json!({
                "acceptor_id": BEN, "assignee_id": 0, "price": 0.0, "reward": 18e6,
                "collateral": 9e8, "start_location_id": JITA, "end_location_id": HOME,
                "days_to_complete": 3, "date_accepted": "2026-12-09T10:00:00Z",
            });
            let more = more.as_object().unwrap().clone();
            all.as_object_mut().unwrap().extend(more);
            contract(2, "courier", status, all)
        };
        let below = "By Mira Testpilot · Reward 18,000,000 ISK · Collateral 900,000,000 ISK";
        let accepted = |until| one("Contract accepted: Courier to HED-GP", below, until);
        let under_way = courier("in_progress", json!({}));
        assert_eq!(told(&[under_way], ANA), [accepted(Some("to complete"))]);
        let done = json!({"date_completed": "2026-12-10T09:00:00Z"});
        let finished = one("Contract finished: Courier to HED-GP", below, None);
        assert_eq!(
            told(&[courier("finished", done.clone())], ANA),
            [finished, accepted(None)]
        );
        let failed = |below: &str| one("Contract failed: Courier to HED-GP", below, None);
        let lost = courier("failed", done);
        assert_eq!(
            told(std::slice::from_ref(&lost), ANA),
            [failed(below), accepted(None)]
        );
        let mine = told(&[lost], BEN);
        assert!(mine.len() == 1 && mine[0].0 == failed("").0);
    }

    #[test]
    fn what_nobody_took_and_what_waits_for_an_answer() {
        let ends = |at: &str| json!({"date_expired": at, "start_location_id": JITA, "price": 5.0});
        let over = contract(
            3,
            "item_exchange",
            "outstanding",
            ends("2026-12-10T09:00:00Z"),
        );
        let waits = contract(
            4,
            "item_exchange",
            "outstanding",
            ends("2026-12-17T10:00:00Z"),
        );
        let all = [over, waits];
        let expired = one(
            "Contract expired: Drake in Jita",
            "To Mira Testpilot · 5 ISK",
            None,
        );
        assert_eq!(told(&all, ANA), [expired]);
        let to_ben = told(&all, BEN);
        assert_eq!(to_ben.len(), 2);
        let title = "Contract assigned to you: Drake in Jita";
        assert!(to_ben
            .iter()
            .all(|t| t.0 == title && t.2 == Some("until it expires")));
        // Nobody else's.
        assert!(told(&all, 90_000_003).is_empty());
    }

    /// EVE may not say when: it's when it was noticed, and stays so.
    #[test]
    fn one_that_is_rejected_keeps_its_time() {
        let of = |status| contract(5, "item_exchange", status, json!({}));
        let (eve, mut learned) = (Fake::of(&[of("outstanding")]), Learned::default());
        let (who, mut book) = ([who(ANA, "Ana Prime")], Book::default());
        let mut look = |now, contracts: Vec<Value>, learned: &mut Learned| {
            *eve.contracts.lock().unwrap() = contracts;
            let known = book.before().known;
            book.take(ask(&eve, &who, &known, learned, now), now);
            book.all()
                .iter()
                .map(|m| (m.short.clone(), m.time))
                .collect::<Vec<_>>()
        };
        assert!(look(NOW, vec![of("outstanding")], &mut learned).is_empty());
        let rejected = [("Contract rejected".to_string(), NOW + 300)];
        assert_eq!(
            look(NOW + 300, vec![of("rejected")], &mut learned),
            rejected
        );
        assert_eq!(
            look(NOW + 600, vec![of("rejected")], &mut learned),
            rejected
        );
        let mut later = Learned::default();
        let issued = NOW - 9 * DAY;
        assert_eq!(look(NOW, vec![of("rejected")], &mut later)[0].1, issued);
    }

    #[test]
    fn each_is_asked_about_once_and_never_too_many() {
        let done = |id| {
            let done = json!({
                "acceptor_id": BEN, "start_location_id": HOME,
                "date_accepted": "2026-12-02T10:00:00Z",
            });
            contract(id, "item_exchange", "finished", done)
        };
        let all: Vec<Value> = (1..=50).map(done).collect();
        let (eve, mut learned) = (Fake::of(&all), Learned::default());
        let (who, mut book) = ([who(ANA, "Ana Prime")], Book::default());
        let mut look = |eve: &Fake, learned: &mut Learned| {
            let known = book.before().known;
            book.take(ask(eve, &who, &known, learned, NOW), NOW);
            let named = book
                .all()
                .iter()
                .filter(|m| m.what.as_deref() == Some("Drake"));
            (named.count(), eve.asked.lock().unwrap().drain(..).count())
        };
        // One question for the names, one for the structure.
        assert_eq!(look(&eve, &mut learned), (MOST, MOST + 2));
        assert_eq!(look(&eve, &mut learned), (50, 20));
        assert_eq!(look(&eve, &mut learned), (50, 0));
        let silent = Fake {
            silent: true,
            ..Fake::of(&all)
        };
        let asked = look(&silent, &mut Learned::default()).1;
        assert_eq!(asked, REFUSED + 2);
    }

    #[test]
    fn it_is_called_by_what_is_in_it() {
        let item = |kind, quantity, is_included| Item {
            kind,
            quantity,
            is_included,
        };
        assert!(contents(&[]).is_none());
        let of = |items: &[Item]| contents(items).unwrap();
        assert_eq!(of(&[item(34, 400_000, true)]).0, "400,000 Tritanium");
        // The ship first, and only what's given.
        let (title, all) = of(&[
            item(34, 10, true),
            item(22456, 1, true),
            item(34, 5, true),
            item(35, 1, false),
        ]);
        assert_eq!(title, "Sabre and 1 more");
        assert_eq!(all, ["1 Sabre", "15 Tritanium"]);
        // Somebody wants to buy.
        assert_eq!(of(&[item(35, 2, false)]).0, "2 Pyerite");
        let many: Vec<Item> = (34..=41).map(|kind| item(kind, 1, true)).collect();
        let (title, all) = of(&many);
        assert!(title.ends_with(" and 7 more") && all.len() == LISTED + 1);
        assert_eq!(all[LISTED], "4 more");
    }
}
