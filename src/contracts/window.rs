//! What the Contracts window shows: all contracts of the player's characters,
//! each once, whoever of them it's with. In memory only.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use super::load::{learn_places, learn_types, Eve};
use super::{Bid, Contract, Item, Kind, Status};
use crate::eve_api::in_parallel;
use crate::eve_login::Problem;
use crate::eve_notifications::load::Who;
use crate::eve_notifications::personal::Learned;

/// Of so many contracts it's asked at once what's in them.
const AT_ONCE: usize = 10;
/// And of so many for each character in [`SPAN`] seconds. EVE takes 300 in
/// that time from the window and Notifications together, less if some aren't
/// answered.
const MOST: usize = 100;
const SPAN: i64 = 15 * 60;
/// Of those, so many are for contracts nobody looks at yet: what the player
/// opens doesn't wait for them.
const LATER: usize = 80;
/// After one that EVE didn't answer, the others wait so many seconds.
const PAUSE: i64 = 60;

/// A contract, and which of the player's characters EVE told of it.
#[derive(Clone)]
pub struct Deal {
    pub contract: Contract,
    pub told: Vec<u64>,
}

impl Deal {
    /// EVE doesn't say what a courier brings.
    pub fn is_sealed(&self) -> bool {
        self.contract.kind == Kind::Courier
    }
}

/// Something to ask EVE for: what's in this contract, as this character.
#[derive(Clone, Copy)]
pub struct Inside {
    pub who: u64,
    pub contract: u64,
}

/// The contracts to ask what's in them.
#[derive(Clone, Default, PartialEq)]
pub struct Wanted {
    /// Those the player looks at, the first ones first.
    pub now: Vec<u64>,
    /// And all others, for the search.
    pub later: Vec<u64>,
}

/// What EVE said of the contracts of each.
pub type Told = Vec<(u64, Result<Vec<Contract>, Problem>)>;

/// Ask for the contracts of all of `who`.
pub fn ask(eve: &impl Eve, who: &[Who]) -> Told {
    let told = in_parallel(who, |who| eve.contracts(who.id));
    who.iter().map(|who| who.id).zip(told).collect()
}

/// Ask who and where these are with, and at, if that isn't known.
pub fn learn(eve: &impl Eve, who: &[Who], deals: &[Deal], learned: &mut Learned) {
    let with = deals.iter().flat_map(|deal| {
        let c = &deal.contract;
        [c.issuer, c.issuer_corporation, c.assignee, c.acceptor]
    });
    learned.learn_names(with, |ids| eve.names(ids));
    let may_ask = |id: &&u64| who.iter().any(|who| who.id == **id && who.structures);
    let places = deals.iter().filter_map(|deal| {
        let who = *deal.told.iter().find(may_ask)?;
        let ends = [deal.contract.start, deal.contract.end];
        Some(ends.into_iter().flatten().map(move |id| (who, id)))
    });
    learn_places(eve, places.flatten(), learned);
    learn_types(eve, learned);
}

/// Ask what's in these. The contracts EVE didn't answer for.
pub fn look_inside(eve: &impl Eve, these: &[Inside], learned: &mut Learned) -> Vec<u64> {
    let told = in_parallel(these, |one| eve.items(one.who, one.contract));
    let mut silent = Vec::new();
    for (one, told) in these.iter().zip(told) {
        let inside: Option<Vec<Item>> = match told {
            Ok(items) => items,
            Err(Problem::Forbidden) => None,
            Err(_) => {
                silent.push(one.contract);
                continue;
            }
        };
        learned.contents.insert(one.contract, inside);
    }
    learn_types(eve, learned);
    silent
}

/// Ask for the bids in an auction, and whose they are. None: EVE didn't
/// answer.
pub fn ask_bids(eve: &impl Eve, one: Inside, learned: &mut Learned) -> Option<Vec<Bid>> {
    let mut bids = match eve.bids(one.who, one.contract) {
        Ok(bids) => bids.unwrap_or_default(),
        Err(Problem::Forbidden) => Vec::new(),
        Err(_) => return None,
    };
    bids.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    learned.learn_names(bids.iter().map(|bid| bid.bidder), |ids| eve.names(ids));
    Some(bids)
}

/// The contracts as each character was last told of them.
#[derive(Default)]
pub struct Book {
    told: BTreeMap<u64, (i64, Vec<Contract>)>,
    /// When it was asked what's in a contract, and as whom.
    asked: VecDeque<(i64, u64)>,
    /// EVE didn't answer that: it isn't asked before this time.
    waits: i64,
    /// When it didn't say what's in these.
    silent: HashMap<u64, i64>,
}

impl Book {
    /// Whether EVE has told of anybody's.
    pub fn is_empty(&self) -> bool {
        self.told.is_empty()
    }

    /// Take what EVE told. Those it didn't answer for stay as they were.
    pub fn take(&mut self, told: Told, now: i64) {
        for (who, told) in told {
            if let Ok(contracts) = told {
                self.told.insert(who, (now, contracts));
            }
        }
    }

    /// Forget those told to others only.
    pub fn keep_only(&mut self, left: &HashSet<u64>) {
        self.told.retain(|who, _| left.contains(who));
    }

    /// Each contract once, as EVE last told of it.
    pub fn deals(&self) -> Vec<Deal> {
        let mut all: Vec<_> = self.told.iter().collect();
        all.sort_by_key(|(_, (at, _))| *at);
        let mut deals: Vec<Deal> = Vec::new();
        let mut places: HashMap<u64, usize> = HashMap::new();
        for (who, (_, contracts)) in all {
            // One that was deleted isn't in the game's list either.
            for contract in contracts.iter().filter(|c| c.status != Status::Deleted) {
                match places.get(&contract.id) {
                    Some(at) => {
                        deals[*at].contract = contract.clone();
                        deals[*at].told.push(*who);
                    }
                    None => {
                        places.insert(contract.id, deals.len());
                        deals.push(Deal {
                            contract: contract.clone(),
                            told: vec![*who],
                        });
                    }
                }
            }
        }
        deals
    }

    /// What to ask of now, of the contracts wanted whose contents aren't
    /// known.
    pub fn next_inside(
        &mut self,
        wanted: &Wanted,
        deals: &[Deal],
        learned: &Learned,
        now: i64,
    ) -> Vec<Inside> {
        if self.is_paused(now) {
            return Vec::new();
        }
        let mut next: Vec<Inside> = Vec::new();
        // One that isn't answered doesn't keep the others waiting.
        self.silent.retain(|_, at| (0..SPAN).contains(&(now - *at)));
        let silent = self.silent.clone();
        let later = wanted.later.iter().filter(|id| !silent.contains_key(id));
        let all = (wanted.now.iter().map(|id| (id, MOST))).chain(later.map(|id| (id, LATER)));
        for (id, most) in all {
            if next.len() >= AT_ONCE {
                break;
            }
            if learned.contents.contains_key(id) || next.iter().any(|n| n.contract == *id) {
                continue;
            }
            let Some(deal) = deals.iter().find(|d| d.contract.id == *id) else {
                continue;
            };
            if deal.is_sealed() {
                continue;
            }
            next.extend(self.ask_as(deal, most, now));
        }
        next
    }

    /// The auction `id`, to ask for its bids now.
    pub fn next_bids(&mut self, id: u64, deals: &[Deal], now: i64) -> Option<Inside> {
        let is_it = |d: &&Deal| d.contract.id == id && d.contract.kind == Kind::Auction;
        let deal = deals.iter().find(is_it)?;
        (!self.is_paused(now))
            .then(|| self.ask_as(deal, MOST, now))
            .flatten()
    }

    fn is_paused(&self, now: i64) -> bool {
        now < self.waits && self.waits - now <= PAUSE
    }

    /// Whom to ask for more on a contract: one who was asked less than `most`
    /// times.
    fn ask_as(&mut self, deal: &Deal, most: usize, now: i64) -> Option<Inside> {
        self.asked.retain(|(at, _)| (0..SPAN).contains(&(now - at)));
        let count = |who: &u64| self.asked.iter().filter(|(_, of)| of == who).count();
        let who = deal.told.iter().copied().find(|who| count(who) < most)?;
        self.asked.push_back((now, who));
        Some(Inside {
            who,
            contract: deal.contract.id,
        })
    }

    /// EVE didn't answer what's in these, or an auction's bids.
    pub fn pause(&mut self, silent: &[u64], now: i64) {
        self.silent.extend(silent.iter().map(|id| (*id, now)));
        self.waits = now + PAUSE;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::contract;
    use super::*;
    use crate::contracts::load::Place;
    use crate::eve_api::Called;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    const ANA: u64 = 90_000_001;
    const CID: u64 = 90_000_002;
    const NOW: i64 = 1_796_896_800;
    const HOME: u64 = 1_000_000_000_001;

    fn read(all: &[Value]) -> Vec<Contract> {
        let read = |c: &Value| serde_json::from_value(c.clone()).unwrap();
        all.iter().map(read).collect()
    }

    fn exchange(id: u64, status: &str) -> Value {
        contract(id, "item_exchange", status, json!({}))
    }

    #[test]
    fn one_that_two_were_told_of_is_there_once() {
        let mut book = Book::default();
        let hers = read(&[exchange(1, "outstanding"), exchange(2, "deleted")]);
        let his = read(&[exchange(1, "finished"), exchange(3, "outstanding")]);
        book.take(vec![(CID, Ok(his))], NOW + 5);
        book.take(vec![(ANA, Ok(hers))], NOW);
        let deals = book.deals();
        let ids: Vec<u64> = deals.iter().map(|d| d.contract.id).collect();
        assert_eq!(ids, [1, 3]);
        assert_eq!(deals[0].told, [ANA, CID]);
        assert!(deals[0].contract.status == Status::Finished, "the last");
        // No answer changes nothing.
        book.take(vec![(ANA, Err(Problem::NoAnswer))], NOW + 60);
        assert_eq!(book.deals()[0].told, [ANA, CID]);
        book.keep_only(&[ANA].into());
        let deals = book.deals();
        assert!(deals.len() == 1 && deals[0].contract.status == Status::Outstanding);
        book.keep_only(&HashSet::new());
        assert!(book.is_empty());
    }

    #[test]
    fn it_never_asks_too_much_of_what_is_inside() {
        let mut book = Book::default();
        let all: Vec<Value> = (1..=150).map(|id| exchange(id, "finished")).collect();
        let courier = contract(151, "courier", "outstanding", json!({}));
        let all = [all, vec![courier]].concat();
        book.take(vec![(ANA, Ok(read(&all)))], NOW);
        let deals = book.deals();
        let mut learned = Learned::default();
        let all: Vec<u64> = (1..=151).rev().collect();
        let later = Wanted {
            now: Vec::new(),
            later: all.clone(),
        };
        let looks = Wanted {
            now: all,
            later: Vec::new(),
        };
        // What's looked at still has some left after all the others.
        for (wanted, most) in [(&later, LATER), (&looks, MOST - LATER)] {
            let mut asked = 0;
            for _ in 0..20 {
                let next = book.next_inside(wanted, &deals, &learned, NOW);
                assert!(next.len() <= AT_ONCE);
                assert!(next.iter().all(|n| n.contract != 151), "it's sealed");
                asked += next.len();
                for one in next {
                    learned.contents.insert(one.contract, None);
                }
            }
            assert_eq!(asked, most);
        }
        let after = NOW + SPAN;
        let next = book.next_inside(&later, &deals, &learned, after);
        assert_eq!(next.len(), AT_ONCE);
        // Those that weren't answered go last.
        let silent: Vec<u64> = next.iter().map(|n| n.contract).collect();
        book.pause(&silent, after);
        let mut next = |wanted, at| book.next_inside(wanted, &deals, &learned, at);
        assert!(next(&later, after + 1).is_empty());
        let others = next(&later, after + PAUSE);
        assert!(others.len() == AT_ONCE && others.iter().all(|n| !silent.contains(&n.contract)));
        // Unless one looks at them.
        assert_eq!(next(&looks, after + PAUSE)[0].contract, silent[0]);
    }

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Eve for Fake {
        fn contracts(&self, _: u64) -> Result<Vec<Contract>, Problem> {
            Err(Problem::NoAnswer)
        }
        fn items(&self, _: u64, contract: u64) -> Result<Option<Vec<Item>>, Problem> {
            match contract {
                1 => Ok(Some(Vec::new())),
                2 => Err(Problem::Forbidden),
                _ => Err(Problem::NoAnswer),
            }
        }
        fn bids(&self, _: u64, contract: u64) -> Result<Option<Vec<Bid>>, Problem> {
            let bid = |who: u64, amount: f64| json!({"bid_id": who, "bidder_id": who, "amount": amount, "date_bid": "2026-12-09T10:00:00Z"});
            match contract {
                1 => {
                    let bids = json!([bid(CID, 5.0), bid(ANA, 7.0)]);
                    Ok(Some(serde_json::from_value(bids).unwrap()))
                }
                2 => Ok(None),
                _ => Err(Problem::NoAnswer),
            }
        }
        fn names(&self, ids: &[u64]) -> Called {
            self.0.lock().unwrap().push(format!("{} names", ids.len()));
            Called {
                named: Vec::new(),
                unknown: ids.to_vec(),
            }
        }
        fn structure(&self, who: u64, id: u64) -> Result<Place, Problem> {
            self.0.lock().unwrap().push(format!("{id} as {who}"));
            Ok(Place {
                name: "HED-GP - Teapot Works".into(),
                system: 30_001_161,
            })
        }
    }

    #[test]
    fn where_and_who_is_asked_once_as_somebody_who_may() {
        let who = |id, structures| Who {
            id,
            name: String::new(),
            structures,
        };
        let more = json!({"start_location_id": HOME, "end_location_id": 60_003_760});
        let deal = Deal {
            contract: read(&[contract(1, "courier", "outstanding", more)]).remove(0),
            told: vec![ANA, CID],
        };
        let (eve, mut learned) = (Fake::default(), Learned::default());
        for _ in 0..2 {
            let who = [who(ANA, false), who(CID, true)];
            learn(&eve, &who, std::slice::from_ref(&deal), &mut learned);
        }
        let asked = eve.0.lock().unwrap().clone();
        assert_eq!(asked, ["3 names".to_string(), format!("{HOME} as {CID}")]);
        assert!(learned.names.structures[&HOME].contains("Teapot"));
    }

    #[test]
    fn the_highest_bid_is_first() {
        let auction = |id| contract(id, "auction", "outstanding", json!({}));
        let mut book = Book::default();
        let all = read(&[auction(1), exchange(4, "outstanding")]);
        book.take(vec![(ANA, Ok(all))], NOW);
        let deals = book.deals();
        assert!(book.next_bids(4, &deals, NOW).is_none(), "it has none");
        let one = book.next_bids(1, &deals, NOW).unwrap();
        let (eve, mut learned) = (Fake::default(), Learned::default());
        let bids = ask_bids(&eve, one, &mut learned).unwrap();
        let amounts: Vec<f64> = bids.iter().map(|bid| bid.amount).collect();
        assert_eq!(amounts, [7., 5.]);
        assert!(bids[0].at().is_some() && learned.nobody.contains(&CID));
        let of = |contract| Inside { who: ANA, contract };
        assert!(ask_bids(&eve, of(2), &mut learned).unwrap().is_empty());
        assert!(ask_bids(&eve, of(3), &mut learned).is_none());
        book.pause(&[], NOW);
        assert!(book.next_bids(1, &deals, NOW + 1).is_none());
    }

    #[test]
    fn what_eve_does_not_tell_is_not_asked_again() {
        let inside = |contract| Inside { who: ANA, contract };
        let mut learned = Learned::default();
        let eve = Fake::default();
        assert!(look_inside(&eve, &[inside(1), inside(2)], &mut learned).is_empty());
        assert!(learned.contents[&1].is_some() && learned.contents[&2].is_none());
        assert_eq!(look_inside(&eve, &[inside(3)], &mut learned), [3]);
        assert!(!learned.contents.contains_key(&3));
    }
}
