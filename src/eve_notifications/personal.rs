//! What contracts and mail have in common: they're asked for as EVE's
//! notifications are, and end up in the same list, but each has a book of its
//! own. What's seen of one says nothing of the other: they come at other times.

use std::collections::{HashMap, HashSet};

use super::load::{Answer, Who};
use super::message::{Is, Message, Names};
use crate::contracts::Item;
use crate::eve_api::Called;

/// Where a message of these is from is in its ID, for none to have that of
/// another: EVE's own are far below.
pub const CONTRACT: u64 = 1 << 62;
pub const MAIL: u64 = 1 << 61;

/// What's known by now, to ask only for the rest. In memory only.
#[derive(Clone, Default)]
pub struct Learned {
    pub names: Names,
    /// IDs that ESI doesn't know.
    pub nobody: HashSet<u64>,
    /// What's in each contract. None: EVE doesn't say.
    pub contents: HashMap<u64, Option<Vec<Item>>>,
    /// The system of each structure, by its ID. None: nobody may see it.
    pub places: HashMap<u64, Option<u32>>,
    /// The contracts that weren't answered yet when last asked.
    pub outstanding: HashSet<u64>,
    /// When one was rejected, if EVE didn't say.
    pub rejected: HashMap<u64, i64>,
    /// Which character was asked for the name of which mailing list.
    pub lists: HashSet<(u64, u64)>,
}

impl Learned {
    /// Ask for the names of these that aren't known.
    pub fn learn_names(
        &mut self,
        ids: impl IntoIterator<Item = u64>,
        ask: impl Fn(&[u64]) -> Called,
    ) {
        let unknown =
            |id: &u64| *id > 0 && !self.names.all.contains_key(id) && !self.nobody.contains(id);
        let ids: HashSet<u64> = ids.into_iter().filter(unknown).collect();
        if ids.is_empty() {
            return;
        }
        let ids: Vec<u64> = ids.into_iter().collect();
        let called = ask(&ids);
        for named in called.named {
            if let Some(is) = Is::of(&named.category) {
                self.names.is.insert(named.id, is);
            }
            self.names.all.insert(named.id, named.name);
        }
        self.nobody.extend(called.unknown);
    }
}

/// Put what each character was told into `answer`: one message for the same,
/// and apart what's known already.
pub fn sort(told: Vec<Message>, known: &HashSet<u64>, answer: &mut Answer) {
    let mut each: Vec<Message> = Vec::new();
    let mut places: HashMap<u64, usize> = HashMap::new();
    for message in told {
        match places.get(&message.id) {
            Some(at) => each[*at].take_in(message),
            None => {
                places.insert(message.id, each.len());
                each.push(message);
            }
        }
    }
    for message in each {
        if known.contains(&message.id) {
            let to = message.to.iter().cloned();
            answer.again.extend(to.map(|to| (message.id, to)));
            answer.better.push(message);
        } else {
            answer.new.push(message);
        }
    }
}

/// How `who` is named on a message.
pub fn told(who: &Who) -> (u64, String) {
    (who.id, who.name.clone())
}
