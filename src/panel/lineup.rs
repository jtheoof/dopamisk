//! The order of the player's characters: the Characters page's, for every
//! list of them. It's worked out in the background, as EVE's settings have to
//! be read for it, and followed by whoever observes the entity. The logins and
//! where the characters are come in it already.
//!
//! What's sorted by something else, as by value, isn't in it, nor is what
//! follows the cycle order.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{prelude::*, App, Context, Entity, Task};

use super::intel::Intel;
use super::logins::Logins;
use super::screens::{names_in_order, others, Other};
use super::store::Store;
use crate::eve_settings::accounts::Accounts;
use crate::pilots::births::Births;

/// All characters by name, as the Characters page lists them. Empty until
/// that's known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Order(Rc<[String]>);

impl From<Vec<String>> for Order {
    fn from(names: Vec<String>) -> Order {
        Order(names.into())
    }
}

impl Order {
    /// Put `all` in it, each by its `name`. Who isn't on that page, as another
    /// player, comes after those who are, by name.
    pub fn sort<T>(&self, all: &mut [T], name: impl Fn(&T) -> &str) {
        all.sort_by_cached_key(|one| {
            let name = name(one);
            let place = self.0.iter().position(|n| n.eq_ignore_ascii_case(name));
            (place.unwrap_or(usize::MAX), name.to_lowercase())
        });
    }
}

/// Have those there were stay where they were, with new ones after them: for a
/// list that's pointed at. Whether they'd have moved.
pub fn stay<T>(all: &mut [T], place: impl Fn(&T) -> Option<usize>) -> bool {
    let place = |one: &T| place(one).unwrap_or(usize::MAX);
    let moves = !all.is_sorted_by_key(&place);
    all.sort_by_key(place);
    moves
}

/// What the order depends on.
#[derive(Clone, PartialEq)]
struct OrderedBy {
    dir: Option<PathBuf>,
    others: Vec<Other>,
    accounts: Accounts,
    births: HashMap<u64, i64>,
}

pub struct Lineup {
    pub order: Order,
    store: Entity<Store>,
    logins: Entity<Logins>,
    intel: Entity<Intel>,
    /// What the order was last made from.
    ordered_by: Option<OrderedBy>,
    ordering: Task<()>,
}

impl Lineup {
    pub fn start(
        store: &Entity<Store>,
        logins: &Entity<Logins>,
        intel: &Entity<Intel>,
        cx: &mut App,
    ) -> Entity<Lineup> {
        cx.new(|cx| {
            cx.observe(logins, |s: &mut Lineup, _, cx| s.look(cx))
                .detach();
            // The cycle order and the accounts.
            cx.observe(store, |s: &mut Lineup, _, cx| s.look(cx))
                .detach();
            let mut lineup = Lineup {
                order: Order::default(),
                store: store.clone(),
                logins: logins.clone(),
                intel: intel.clone(),
                ordered_by: None,
                ordering: Task::ready(()),
            };
            lineup.look(cx);
            lineup
        })
    }

    /// See again which order they're in, as what it depends on may have
    /// changed. EVE's settings are read if it did.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let accounts = store.accounts_path();
        let dir = store.config().eve_settings_dir.clone();
        // However they're sorted now: that comes from here.
        let mut logins = self.logins.read(cx).known.logins().to_vec();
        logins.sort_by_key(|l| l.id);
        let others = others(&logins, &store.config().characters);
        let before = self.ordered_by.clone();
        let look = cx.background_spawn(async move {
            let by = OrderedBy {
                dir,
                others,
                accounts: Accounts::load_from(&accounts).unwrap_or_default(),
                births: Births::shared().known(),
            };
            (before.as_ref() != Some(&by)).then(|| {
                let order = names_in_order(by.dir.as_deref(), &by.others, &by.accounts, &by.births);
                (by, order)
            })
        });
        // One that's still under way is given up for it.
        self.ordering = cx.spawn(async move |this, cx| {
            let Some((by, order)) = look.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                s.ordered_by = Some(by);
                s.set(order.into(), cx);
            });
        });
    }

    fn set(&mut self, order: Order, cx: &mut Context<Self>) {
        if self.order == order {
            return;
        }
        self.order = order.clone();
        let theirs = order.clone();
        self.logins.update(cx, |l, cx| l.set_order(theirs, cx));
        self.intel.update(cx, |i, cx| i.set_order(order, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(names: &[&str]) -> Order {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        names.into()
    }

    #[test]
    fn others_come_after_those_on_the_page() {
        let page = order(&["Cleo Prime", "Ana Prime", "Bram Testpilot"]);
        let sorted = |page: &Order| {
            let mut all = ["zed Gone", "Ana Prime", "Dan Extra", "cleo prime"];
            page.sort(&mut all, |n| n);
            all
        };
        let want = ["cleo prime", "Ana Prime", "Dan Extra", "zed Gone"];
        assert_eq!(sorted(&page), want);
        // By name until the page's order is known.
        let want = ["Ana Prime", "cleo prime", "Dan Extra", "zed Gone"];
        assert_eq!(sorted(&Order::default()), want);
    }

    #[test]
    fn a_list_thats_pointed_at_stays() {
        let before = ["Ana", "Bram", "Cleo"];
        let place = |n: &&str| before.iter().position(|b| b == n);
        let mut all = ["Cleo", "Mira", "Ana", "Bram"];
        assert!(stay(&mut all, place), "they'd have moved");
        assert_eq!(all, ["Ana", "Bram", "Cleo", "Mira"]);
        assert!(!stay(&mut all, place));
    }
}
