//! What the Contracts window lists: each contract as the player's characters
//! see it, by how far it is, the soonest first.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::config::ContractSettings;
use crate::contracts::load::{contents, due, found, system_of};
use crate::contracts::window::Deal;
use crate::contracts::{Contract, Kind, Status};
use crate::eve_data;
use crate::eve_notifications::message::{clock, grouped};
use crate::eve_notifications::personal::Learned;
use crate::eve_notifications::words::Words;
use crate::notifications::tidy;
use crate::panel::screens::intel_rows;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// The parts of the list, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// Our own: EVE has no such state.
    Attention,
    Outstanding,
    InProgress,
    Finished,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::Attention,
        Group::Outstanding,
        Group::InProgress,
        Group::Finished,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Attention => "Requires Attention",
            Group::Outstanding => "Outstanding",
            Group::InProgress => "In Progress",
            Group::Finished => "Finished",
        }
    }
}

/// Which way its ISK go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pays {
    Get,
    Pay,
    /// How much is known once somebody has won it.
    Bid,
    /// Between the player's own characters, or none at all.
    Neither,
}

/// When it ends, or did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// "19h", and "left" or "to deliver".
    In(String, &'static str),
    /// "Expired", and how long ago if EVE says.
    Since(&'static str, Option<String>),
}

#[derive(Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    pub group: Group,
    /// What its issuer wrote, which people know it by.
    pub wrote: Option<String>,
    /// What's in it, or what kind it is as long as that isn't known.
    pub title: String,
    pub contents: Vec<String>,
    pub kind: Kind,
    /// Where it's to be found, or brought.
    pub system: Option<usize>,
    /// Where a courier takes it from.
    pub from: Option<usize>,
    /// The other one it's with: "To Mira Testpilot", "Public".
    pub with: Words,
    /// The player's character it's of, or both.
    pub own: Vec<(u64, String)>,
    pub isk: f64,
    pub pays: Pays,
    /// When it was issued: "2026-12-27".
    pub issued: Option<String>,
    pub when: When,
}

impl Row {
    /// What's between it and its system: a courier takes things there.
    pub fn toward(&self) -> &'static str {
        match self.kind {
            Kind::Courier => "to",
            _ => "in",
        }
    }

    pub fn system_name(&self) -> Option<&'static str> {
        self.system.map(name_of)
    }

    /// "Courier to HED-GP".
    pub fn whole_title(&self) -> String {
        match self.system_name() {
            Some(system) => format!("{} {} {system}", self.title, self.toward()),
            None => self.title.clone(),
        }
    }

    /// Below its title. `wide`: with its kind.
    pub fn details(&self, wide: bool) -> Words {
        let kind = self.kind.name();
        let first = match self.kind {
            // In a narrow one that's in place of its title.
            _ if !wide => self.wrote.is_some().then(|| self.title.clone()),
            Kind::Courier => self.from.map(|from| format!("From {}", name_of(from))),
            // It says so already.
            _ => (self.title != kind).then(|| kind.to_string()),
        };
        let with = match &self.own[..] {
            [(_, from), (_, to)] if wide => format!("{from} to {to}").into(),
            [_, (_, to)] => format!("To {to}").into(),
            _ => self.with.clone(),
        };
        Words::join(
            [first.map(Words::from), Some(with)].into_iter().flatten(),
            " · ",
        )
    }

    /// What its ISK are.
    pub fn pays(&self, short: bool) -> Option<&'static str> {
        let done = self.group == Group::Finished;
        // Nobody gets, or pays, what didn't come to be.
        let came = !matches!(self.when, When::Since(what, _) if what != FINISHED);
        match self.pays {
            _ if !came || self.group == Group::Attention => None,
            Pays::Get if done => Some("received"),
            Pays::Pay if done => Some("paid"),
            Pays::Get => Some("to get"),
            Pays::Pay => Some("to pay"),
            Pays::Bid if short => Some("bid"),
            Pays::Bid => Some("starting bid"),
            Pays::Neither => None,
        }
    }

    /// The same with when it ends, on one line.
    pub fn below(&self) -> String {
        let pays = self.pays(true);
        match (&self.when, pays) {
            (When::In(time, "left"), Some(pays)) => format!("{pays} · {time}"),
            (When::In(time, what), _) => format!("{time} {what}"),
            (When::Since(_, Some(ago)), Some(pays)) => format!("{pays} · {ago}"),
            (When::Since(what, Some(ago)), None) => format!("{what} {ago}"),
            (When::Since(what, None), _) => what.to_string(),
        }
    }
}

/// A line of the list.
#[derive(Clone, PartialEq)]
pub enum Line {
    Band {
        group: Group,
        count: usize,
        /// "62,000,000 ISK", "to get".
        sums: Vec<(String, &'static str)>,
        /// It's folded, or not. None: it can't be.
        open: Option<bool>,
    },
    Row(Box<Row>),
}

impl intel_rows::Row for Line {
    fn key(line: &Rc<Self>) -> usize {
        match &**line {
            Line::Band { group, .. } => *group as usize,
            // The bands' are far below.
            Line::Row(row) => row.id as usize,
        }
    }
}

/// What the player asked for.
pub struct Asked<'a> {
    /// In small letters.
    pub term: &'a str,
    pub own: &'a ContractSettings,
    /// What's finished is listed too.
    pub finished: bool,
    pub now: i64,
}

#[derive(Default)]
pub struct Listed {
    pub lines: Vec<Line>,
    /// How many there are, with what's folded, and before the search and the
    /// filter.
    pub shown: usize,
    pub all: usize,
    /// How many there are of each type, and how many each character has.
    pub kinds: HashMap<Kind, usize>,
    pub characters: HashMap<u64, usize>,
    /// Those of the types and characters picked, whether they match the search or are
    /// folded or not.
    pub picked: Vec<u64>,
    /// How many of them EVE hasn't said yet what's in them.
    pub unread: usize,
}

pub fn name_of(system: usize) -> &'static str {
    &eve_data::universe().systems[system].name
}

pub fn isk(isk: f64) -> String {
    format!("{} ISK", grouped(isk))
}

/// "12d", "2d 4h", "19h" and "40m".
pub fn left(secs: i64) -> String {
    // Not "0m" for the last one.
    let minutes = (secs + 59).div_euclid(60).max(1);
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h"),
        (10.., _) | (_, 0) => format!("{days}d"),
        _ => format!("{days}d {hours}h"),
    }
}

/// "3h ago", "yesterday" and "5d ago".
pub fn ago(secs: i64) -> String {
    match (secs / DAY, secs / HOUR, secs / 60) {
        (..=0, ..=0, ..=0) => "just now".into(),
        (0, 0, minutes) => format!("{minutes}m ago"),
        (0, hours, _) => format!("{hours}h ago"),
        (1, ..) => "yesterday".into(),
        (days, ..) => format!("{days}d ago"),
    }
}

fn day(at: i64) -> String {
    let clock = clock(at);
    clock.split(' ').next().unwrap_or_default().to_string()
}

/// The most that's shown of what an issuer wrote.
const LONGEST: usize = 200;

/// What its issuer wrote, on one line, if it says anything.
fn wrote(c: &Contract) -> Option<String> {
    let wrote = tidy(c.title.as_deref()?, LONGEST);
    (!wrote.is_empty()).then_some(wrote)
}

/// How one ended that was accepted and done.
const FINISHED: &str = "Finished";

/// What the game calls how far it is.
pub fn status(c: &Contract, now: i64) -> &'static str {
    match c.status {
        Status::Outstanding if is_expired(c, now) => "Expired",
        Status::Outstanding => "Outstanding",
        Status::InProgress => "In Progress",
        Status::Finished | Status::FinishedIssuer | Status::FinishedContractor => FINISHED,
        Status::Cancelled => "Cancelled",
        Status::Rejected => "Rejected",
        Status::Failed => "Failed",
        Status::Deleted => "Deleted",
        Status::Reversed => "Reversed",
        Status::Unknown => "Unknown",
    }
}

fn is_expired(c: &Contract, now: i64) -> bool {
    c.expires().is_some_and(|at| at <= now)
}

/// What the player has to look after: what nobody took and waits to be taken
/// back, and a courier who's late. What it's called, and since when.
fn needs_attention(c: &Contract, is_issuer: bool, now: i64) -> Option<(&'static str, Option<i64>)> {
    match c.status {
        Status::Outstanding if is_issuer && is_expired(c, now) => Some(("Expired", c.expires())),
        Status::Rejected if is_issuer => Some(("Rejected", c.completed())),
        Status::InProgress if c.kind == Kind::Courier => {
            let due = due(c).filter(|due| *due <= now)?;
            Some(("Late", Some(due)))
        }
        _ => None,
    }
}

/// Which group it's in, when it ends or did, and that in Unix time.
fn place(c: &Contract, is_issuer: bool, delivers: bool, now: i64) -> (Group, When, Option<i64>) {
    let since = |what, at: Option<i64>| When::Since(what, at.map(|at| ago(now - at)));
    if let Some((what, at)) = needs_attention(c, is_issuer, now) {
        return (Group::Attention, since(what, at), at);
    }
    let said = status(c, now);
    match c.status {
        Status::Outstanding if !is_expired(c, now) => {
            let at = c.expires();
            let when = at.map(|at| When::In(left(at - now), "left"));
            (Group::Outstanding, when.unwrap_or(since(said, None)), at)
        }
        Status::InProgress => {
            let at = due(c);
            let what = if delivers { "to deliver" } else { "left" };
            let when = at.map(|at| When::In(left(at - now), what));
            (Group::InProgress, when.unwrap_or(since(said, None)), at)
        }
        _ => {
            let expired = is_expired(c, now) && c.status == Status::Outstanding;
            let at = c.completed().or(expired.then(|| c.expires()).flatten());
            (Group::Finished, since(said, at), at)
        }
    }
}

/// The ISK it's about: what the issuer gets for it, or else pays.
fn price(c: &Contract) -> (f64, bool) {
    let some = |isk: Option<f64>| isk.filter(|isk| *isk > 0.);
    match (some(c.price), some(c.reward)) {
        (Some(price), _) => (price, true),
        (None, Some(reward)) => (reward, false),
        (None, None) => (0., true),
    }
}

/// The other one it's with, for whoever issued it or not.
fn with(c: &Contract, is_issuer: bool, learned: &Learned) -> Words {
    let is_courier = c.kind == Kind::Courier;
    let taken = c.acceptor > 0;
    let (label, other) = match (is_issuer, is_courier) {
        (true, true) if taken => ("With", c.acceptor),
        (true, _) if taken => ("To", c.acceptor),
        (true, _) => ("To", c.assignee),
        (false, true) => ("For", c.issuer),
        (false, false) => ("From", c.issuer),
    };
    if other == 0 {
        return "Public".into();
    }
    let name = learned.names.of(other).map(|name| name.after(label));
    name.unwrap_or_default()
}

/// A contract as the player sees it, and when it ends or did. `own`: the names
/// of their characters.
pub fn row(
    deal: &Deal,
    own: &HashMap<u64, String>,
    learned: &Learned,
    now: i64,
) -> (Row, Option<i64>) {
    let c = &deal.contract;
    let of = |id: u64| own.get(&id).map(|name| (id, name.clone()));
    let taker = of(c.acceptor).or_else(|| of(c.assignee).filter(|_| c.acceptor == 0));
    let issuer = of(c.issuer);
    let is_issuer = issuer.is_some();
    let delivers = of(c.acceptor).is_some();
    let (group, when, at) = place(c, is_issuer, delivers, now);
    let (isk, to_issuer) = price(c);
    let both: Vec<(u64, String)> = issuer.into_iter().chain(taker).collect();
    let is_between = both.len() == 2;
    let pays = match c.kind {
        _ if is_between || isk == 0. => Pays::Neither,
        Kind::Auction => Pays::Bid,
        _ if is_issuer == to_issuer => Pays::Get,
        _ => Pays::Pay,
    };
    let inside = learned.contents.get(&c.id).and_then(Option::as_deref);
    let (title, contents) = inside
        .and_then(|items| contents(items, learned))
        .unwrap_or_else(|| (c.kind.name().into(), Vec::new()));
    let is_courier = c.kind == Kind::Courier;
    let system = |id: Option<u64>| id.and_then(|id| system_of(id, learned));
    let row = Row {
        id: c.id,
        group,
        wrote: wrote(c),
        title,
        contents,
        kind: c.kind,
        system: system(if is_courier { c.end } else { c.start.or(c.end) }),
        from: system(c.start.filter(|_| is_courier)),
        with: with(c, is_issuer, learned),
        own: match both.is_empty() {
            // EVE told somebody of it, as whatever they are to it.
            true => deal.told.iter().copied().find_map(of).into_iter().collect(),
            false => both,
        },
        isk,
        pays,
        issued: c.issued().map(day),
        when,
    };
    (row, at)
}

/// Whether `term` is in what's known of it, but for its items.
fn matches(row: &Row, c: &Contract, term: &str) -> bool {
    let has = |text: &str| text.to_lowercase().contains(term);
    let systems = [row.system, row.from].into_iter().flatten().map(name_of);
    let mut own = row.own.iter().map(|(_, name)| name.as_str());
    has(row.kind.name())
        || has(&row.with)
        || matches!(&row.when, When::Since(what, _) if has(what))
        || c.title.as_deref().is_some_and(has)
        || systems.into_iter().any(has)
        || own.any(has)
}

/// The ISK of these, and what's to be delivered, for their band.
fn sums(rows: &[Row]) -> Vec<(String, &'static str)> {
    let of = |pays: Pays| {
        let these = rows.iter().filter(|row| row.pays == pays);
        these.map(|row| row.isk).sum::<f64>()
    };
    let deliver = |row: &&Row| matches!(row.when, When::In(_, "to deliver")) && row.own.len() == 1;
    let deliver = rows.iter().filter(deliver).count();
    let deliver = (deliver > 0).then(|| (deliver.to_string(), "to deliver"));
    let pays = [(of(Pays::Get), "to get"), (of(Pays::Pay), "to pay")];
    let pays = pays.into_iter().filter(|(sum, _)| *sum > 0.);
    (deliver.into_iter())
        .chain(pays.map(|(sum, what)| (isk(sum), what)))
        .collect()
}

/// Adds those whom these were told to `own`, as long as the keyring doesn't
/// say who they are.
pub fn add_told(own: &mut HashMap<u64, String>, deals: &[Deal], learned: &Learned) {
    for id in deals.iter().flat_map(|deal| &deal.told) {
        let name = own.entry(*id).or_default();
        if name.is_empty() {
            *name = learned.names.all.get(id).cloned().unwrap_or_default();
        }
    }
}

pub fn list(
    deals: &[Deal],
    own: &HashMap<u64, String>,
    learned: &Learned,
    asked: &Asked,
) -> Listed {
    let mut listed = Listed {
        all: deals.len(),
        ..Listed::default()
    };
    let searched = !asked.term.is_empty();
    let left_out: HashSet<u64> = asked.own.left_out_characters.iter().copied().collect();
    let mut groups: HashMap<Group, Vec<(Option<i64>, Row, bool)>> = HashMap::new();
    for deal in deals {
        let (mut row, at) = row(deal, own, learned, asked.now);
        *listed.kinds.entry(row.kind).or_default() += 1;
        for (id, _) in &row.own {
            *listed.characters.entry(*id).or_default() += 1;
        }
        let is_theirs = !row.own.iter().all(|(id, _)| left_out.contains(id));
        if !is_theirs || !asked.own.lists(row.kind) {
            continue;
        }
        let inside = learned.contents.get(&row.id);
        listed.unread += usize::from(inside.is_none() && !deal.is_sealed());
        let items = inside.and_then(Option::as_deref).filter(|_| searched);
        let items = items.and_then(|items| found(items, asked.term, learned));
        let found = !searched || items.is_some() || matches(&row, &deal.contract, asked.term);
        // Which of its items it's about.
        if let Some(these) = items {
            (row.title, row.contents) = these;
        }
        groups.entry(row.group).or_default().push((at, row, found));
    }
    for group in Group::ALL {
        let Some(mut all) = groups.remove(&group) else {
            continue;
        };
        all.sort_by_key(|(at, row, _)| {
            let at = at.unwrap_or(i64::MAX);
            match group {
                // What was last first.
                Group::Attention | Group::Finished => (at.saturating_neg(), row.id),
                _ => (at, row.id),
            }
        });
        // What a search finds isn't hidden.
        let folds = group == Group::Finished && !searched;
        let is_open = !folds || asked.finished;
        listed.picked.extend(all.iter().map(|(_, row, _)| row.id));
        let found = all.into_iter().filter(|(_, _, found)| *found);
        let rows: Vec<Row> = found.map(|(_, row, _)| row).collect();
        if rows.is_empty() {
            continue;
        }
        listed.shown += rows.len();
        listed.lines.push(Line::Band {
            group,
            count: rows.len(),
            sums: match group {
                Group::Outstanding | Group::InProgress => sums(&rows),
                _ => Vec::new(),
            },
            open: folds.then_some(is_open),
        });
        if is_open {
            listed
                .lines
                .extend(rows.into_iter().map(|row| Line::Row(Box::new(row))));
        }
    }
    listed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::tests::contract;
    use crate::contracts::Item;
    use serde_json::{json, Value};

    const ANA: u64 = 90_000_001;
    const MIRA: u64 = 90_000_002;
    const CID: u64 = 90_000_003;
    /// 2026-12-10 10:00 EVE time.
    const NOW: i64 = 1_796_896_800;
    const JITA: u64 = 60_003_760;
    const AMARR: u64 = 60_008_494;

    fn own() -> HashMap<u64, String> {
        [(ANA, "Ana Prime".into()), (CID, "Cid Demo".into())].into()
    }

    fn learned() -> Learned {
        let mut learned = Learned::default();
        learned.names.all.insert(MIRA, "Mira Testpilot".into());
        let drake = Item {
            kind: 24698,
            quantity: 1,
            is_included: true,
            raw_quantity: None,
        };
        learned.contents.insert(1, Some(vec![drake]));
        learned
    }

    fn deal(id: u64, kind: &str, status: &str, more: Value) -> Deal {
        let mut all = json!({
            "start_location_id": JITA, "end_location_id": AMARR,
            "date_expired": "2026-12-12T14:00:00Z",
        });
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        Deal {
            contract: serde_json::from_value(contract(id, kind, status, all)).unwrap(),
            told: vec![ANA],
        }
    }

    fn listed(deals: &[Deal], term: &str, finished: bool) -> Listed {
        let asked = Asked {
            term,
            own: &ContractSettings::default(),
            finished,
            now: NOW,
        };
        list(deals, &own(), &learned(), &asked)
    }

    fn listed_with(deals: &[Deal], picked: &ContractSettings) -> Listed {
        let asked = Asked {
            term: "",
            own: picked,
            finished: false,
            now: NOW,
        };
        list(deals, &own(), &learned(), &asked)
    }

    /// Each line as it's read in a wide window, and what a narrow one has at
    /// the right.
    fn says(deals: &[Deal]) -> Vec<String> {
        let line = |line: &Line| match line {
            Line::Band {
                group, count, sums, ..
            } => {
                let sums: Vec<String> =
                    sums.iter().map(|(n, what)| format!("{n} {what}")).collect();
                format!("{} {count}: {}", group.name(), sums.join(", "))
            }
            Line::Row(row) => format!(
                "{} | {} | {} | {}",
                row.whole_title(),
                row.details(true),
                isk(row.isk),
                row.below()
            ),
        };
        listed(deals, "", true).lines.iter().map(line).collect()
    }

    #[test]
    fn what_is_open_is_the_soonest_first_with_its_sums() {
        let ends = |at: &str| json!({"date_expired": at, "price": 95e6, "issuer_id": MIRA, "assignee_id": ANA});
        let all = [
            deal(
                1,
                "item_exchange",
                "outstanding",
                json!({"price": 62e6, "assignee_id": 0}),
            ),
            deal(
                2,
                "item_exchange",
                "outstanding",
                ends("2026-12-11T05:00:00Z"),
            ),
            deal(
                3,
                "courier",
                "outstanding",
                json!({
                    "price": 0.0, "reward": 18e6, "assignee_id": 0,
                    "date_expired": "2026-12-15T12:00:00Z",
                }),
            ),
            deal(
                4,
                "auction",
                "outstanding",
                json!({
                    "price": 150e6, "assignee_id": 0, "date_expired": "2026-12-22T12:00:00Z",
                }),
            ),
        ];
        assert_eq!(
            says(&all),
            [
                "Outstanding 4: 62,000,000 ISK to get, 113,000,000 ISK to pay",
                "Item Exchange in Jita | From Mira Testpilot | 95,000,000 ISK | to pay · 19h",
                "Drake in Jita | Item Exchange · Public | 62,000,000 ISK | to get · 2d 4h",
                "Courier to Amarr | From Jita · Public | 18,000,000 ISK | to pay · 5d 2h",
                "Auction in Jita | Public | 150,000,000 ISK | bid · 12d",
            ]
        );
    }

    #[test]
    fn couriers_on_the_way() {
        let courier = |id, issuer: u64, acceptor: u64, days: i64| {
            deal(
                id,
                "courier",
                "in_progress",
                json!({
                    "price": 0.0, "reward": 9e6, "issuer_id": issuer, "acceptor_id": acceptor,
                    "assignee_id": 0, "date_accepted": "2026-12-09T10:00:00Z",
                    "days_to_complete": days,
                }),
            )
        };
        let all = [
            courier(5, ANA, MIRA, 3),
            courier(6, MIRA, ANA, 2),
            courier(7, MIRA, ANA, 1),
        ];
        assert_eq!(
            says(&all),
            [
                "Requires Attention 1: ",
                "Courier to Amarr | From Jita · For Mira Testpilot | 9,000,000 ISK | Late just now",
                "In Progress 2: 1 to deliver, 9,000,000 ISK to get, 9,000,000 ISK to pay",
                "Courier to Amarr | From Jita · For Mira Testpilot | 9,000,000 ISK | 1d to deliver",
                "Courier to Amarr | From Jita · With Mira Testpilot | 9,000,000 ISK | to pay · 2d",
            ]
        );
    }

    #[test]
    fn between_own_characters_it_is_one_row_and_in_no_sum() {
        let mut one = deal(
            8,
            "item_exchange",
            "outstanding",
            json!({
                "price": 7e6, "assignee_id": CID,
            }),
        );
        one.told = vec![CID, ANA];
        assert_eq!(
            says(std::slice::from_ref(&one)),
            [
                "Outstanding 1: ",
                "Item Exchange in Jita | Ana Prime to Cid Demo | 7,000,000 ISK | 2d 4h left",
            ]
        );
        let listed = listed(&[one], "", false);
        assert_eq!((listed.characters[&ANA], listed.characters[&CID]), (1, 1));
        let Line::Row(row) = &listed.lines[1] else {
            panic!()
        };
        assert_eq!(row.details(false), "Item Exchange · To Cid Demo");
        assert_eq!(row.own.len(), 2);
    }

    #[test]
    fn what_went_wrong_is_for_whoever_issued_it() {
        let over = json!({"date_expired": "2026-12-10T07:00:00Z", "assignee_id": 0});
        let rejected = json!({"date_completed": "2026-12-09T08:00:00Z"});
        let mut to_ana = over.clone();
        to_ana["issuer_id"] = json!(MIRA);
        to_ana["assignee_id"] = json!(ANA);
        let all = [
            deal(9, "item_exchange", "rejected", rejected),
            deal(10, "item_exchange", "outstanding", over),
            deal(11, "item_exchange", "outstanding", to_ana),
        ];
        let says = says(&all);
        assert_eq!(says[0], "Requires Attention 2: ");
        assert!(says[1].ends_with("Public | 4,322 ISK | Expired 3h ago"));
        assert!(says[2].ends_with("To Mira Testpilot | 4,322 ISK | Rejected yesterday"));
        // Nothing is to be done about somebody else's.
        assert_eq!(says[3], "Finished 1: ");
        assert!(says[4].ends_with("From Mira Testpilot | 4,322 ISK | Expired 3h ago"));
    }

    #[test]
    fn what_is_finished_is_folded_and_the_last_first() {
        let done = |id, at: &str, status| {
            deal(
                id,
                "item_exchange",
                status,
                json!({
                    "acceptor_id": MIRA, "date_accepted": at, "date_completed": at,
                }),
            )
        };
        let all = [
            done(12, "2026-12-01T10:00:00Z", "finished"),
            done(13, "2026-12-10T09:20:00Z", "finished"),
            done(14, "2026-12-08T09:00:00Z", "cancelled"),
        ];
        let folded = listed(&all, "", false);
        assert!(matches!(
            folded.lines[..],
            [Line::Band {
                count: 3,
                open: Some(false),
                ..
            }]
        ));
        assert!(
            folded.shown == 3 && folded.picked == [13, 14, 12],
            "they're asked about"
        );
        let says = says(&all);
        assert!(says[1].ends_with("received · 40m ago"));
        assert!(says[2].ends_with("Cancelled 2d ago"));
        assert!(says[3].ends_with("received · 9d ago"));
    }

    #[test]
    fn whoever_wants_to_buy_pays() {
        let buys = json!({"price": 0.0, "reward": 5e6});
        let row = |more| {
            let deal = deal(15, "item_exchange", "outstanding", more);
            super::row(&deal, &own(), &learned(), NOW).0
        };
        assert_eq!(row(buys).pays, Pays::Pay);
        let theirs = json!({"price": 0.0, "reward": 5e6, "issuer_id": MIRA, "assignee_id": ANA});
        assert_eq!(row(theirs).pays, Pays::Get);
        assert_eq!(row(json!({"price": 0.0})).pays, Pays::Neither);
    }

    #[test]
    fn the_search_and_the_characters() {
        let all = [
            deal(1, "item_exchange", "outstanding", json!({})),
            deal(
                2,
                "courier",
                "outstanding",
                json!({"title": "Handle with care"}),
            ),
        ];
        let found = |term| listed(&all, term, false).shown;
        assert_eq!(found("drake"), 1);
        assert_eq!(found("mira"), 2);
        assert_eq!(found("with care"), 1);
        assert_eq!(found("amarr"), 1);
        assert_eq!(found("nyx"), 0);
        let of = |line: &Line| match line {
            Line::Row(row) => Some((row.wrote.clone(), row.details(false).to_string())),
            _ => None,
        };
        let rows = listed(&all, "with care", false);
        let there = rows.lines.iter().find_map(of).unwrap();
        assert_eq!(there.0.as_deref(), Some("Handle with care"));
        assert_eq!(there.1, "Courier · To Mira Testpilot");
        let blank = deal(3, "courier", "outstanding", json!({"title": " \n"}));
        let blank = listed(&[blank], "", false);
        assert_eq!(blank.lines.iter().find_map(of).unwrap().0, None);
        let none = listed(&all, "nyx", false);
        assert!(none.lines.is_empty() && none.picked.len() == 2);
        let picked = ContractSettings {
            left_out_characters: vec![ANA],
            ..ContractSettings::default()
        };
        let none = listed_with(&all, &picked);
        assert_eq!((none.shown, none.all, none.characters[&ANA]), (0, 2, 2));
    }

    #[test]
    fn a_keyring_that_cannot_be_read_hides_nothing() {
        let all = [
            deal(1, "item_exchange", "outstanding", json!({"price": 62e6})),
            deal(2, "courier", "outstanding", json!({})),
        ];
        let mut learned = learned();
        learned.names.all.insert(ANA, "Ana Prime".into());
        let mut own = HashMap::new();
        add_told(&mut own, &all, &learned);
        assert_eq!(own, [(ANA, "Ana Prime".to_string())].into());
        let picked = ContractSettings::default();
        let asked = Asked {
            term: "",
            own: &picked,
            finished: false,
            now: NOW,
        };
        let listed = list(&all, &own, &learned, &asked);
        assert_eq!((listed.shown, listed.characters[&ANA]), (2, 2));
    }

    #[test]
    fn the_types() {
        let priced = |isk: f64| json!({"price": isk, "assignee_id": 0});
        let all = [
            deal(1, "item_exchange", "outstanding", priced(62e6)),
            deal(
                2,
                "courier",
                "outstanding",
                json!({"price": 0.0, "reward": 9e6}),
            ),
            deal(3, "auction", "outstanding", priced(150e6)),
            deal(4, "loan", "outstanding", priced(1e6)),
            deal(5, "of_tomorrow", "outstanding", priced(1e6)),
        ];
        let without = |left_out: &[Kind]| {
            let picked = ContractSettings {
                left_out_types: left_out.to_vec(),
                ..ContractSettings::default()
            };
            let listed = listed_with(&all, &picked);
            let row = |line: &Line| match line {
                Line::Row(row) => Some(row.id),
                Line::Band { .. } => None,
            };
            let ids: Vec<u64> = listed.lines.iter().filter_map(row).collect();
            assert_eq!((ids.len(), listed.all), (listed.shown, 5));
            assert_eq!(Kind::ALL.map(|kind| listed.kinds[&kind]), [1, 1, 1]);
            let sums = listed.lines.first().map(|line| match line {
                Line::Band { sums, .. } => sums.iter().map(|(isk, _)| isk.clone()).collect(),
                Line::Row(_) => Vec::new(),
            });
            (ids, sums.unwrap_or_default())
        };
        // What can't be picked is there while nothing is left out.
        assert_eq!(without(&[]).0, [1, 2, 3, 4, 5]);
        let (ids, sums) = without(&[Kind::Auction, Kind::ItemExchange]);
        assert_eq!((ids, sums), (vec![2], vec!["9,000,000 ISK".to_string()]));
        assert_eq!(without(&[Kind::Courier]).0, [1, 3]);
        assert!(without(&Kind::ALL).0.is_empty());
    }

    #[test]
    fn a_search_finds_every_item_and_says_which() {
        let item = |kind, quantity, is_included| Item {
            kind,
            quantity,
            is_included,
            raw_quantity: None,
        };
        // Drake, Sabre, Scourge Light Missile and minerals.
        let given = [24698, 22456, 209, 34, 35, 36, 37, 38];
        let mut items: Vec<Item> = given.map(|kind| item(kind, 3, true)).into();
        items.push(item(40, 700, false));
        let mut learned = learned();
        learned.contents.insert(1, Some(items));
        let done = json!({"date_completed": "2026-12-08T09:00:00Z"});
        let all = [
            deal(1, "item_exchange", "finished", done),
            deal(2, "item_exchange", "outstanding", json!({})),
            deal(3, "courier", "outstanding", json!({})),
        ];
        let list = |term| {
            let asked = Asked {
                term,
                own: &ContractSettings::default(),
                finished: false,
                now: NOW,
            };
            super::list(&all, &own(), &learned, &asked)
        };
        let title = |term| {
            let rows = list(term).lines.into_iter().filter_map(|line| match line {
                Line::Row(row) => Some((row.title, row.contents.len())),
                Line::Band { open, .. } => {
                    assert_eq!(open, None, "it can't be folded");
                    None
                }
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(title("mexallon"), [("3 Mexallon".to_string(), 0)]);
        assert_eq!(title("megacyte"), [("700 Megacyte".to_string(), 0)]);
        let both = title("iu");
        assert_eq!(both, [("3 Tritanium and 1 more".to_string(), 2)]);
        assert!(title("nyx").is_empty());
        // The courier is sealed.
        assert_eq!(list("nyx").unread, 1);
        assert_eq!(list("").lines.len(), 4);
    }

    #[test]
    fn how_long() {
        let each = [1, 3600, 86_400, 100_000, 12 * 86_400 + 7200].map(left);
        assert_eq!(each, ["1m", "1h", "1d", "1d 3h", "12d"]);
        let each = [-5, 90, 7200, 100_000, 200_000].map(ago);
        assert_eq!(
            each,
            ["just now", "1m ago", "2h ago", "yesterday", "2d ago"]
        );
    }
}
