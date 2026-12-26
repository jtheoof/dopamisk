//! Changes made to an overview, put on top of another version of it: the game
//! saved it meanwhile. What both changed is as it was changed here. What's
//! there already isn't put there again.

use std::collections::{BTreeMap, BTreeSet};

use super::{filter_label, is_eves, label, Filter, Look, Setup, Tab, ALL_BRACKETS};

/// `now`, which was `base`, on top of `fresh`, and what couldn't be put there,
/// each as "the tab "Mining" was removed in the game".
pub fn rebase(base: &Setup, now: &Setup, fresh: &Setup) -> (Setup, Vec<String>) {
    // It was put there already.
    if now.is_saved(fresh) {
        return (fresh.clone(), Vec::new());
    }
    let mut on = On {
        base,
        now,
        to: fresh.clone(),
        names: BTreeMap::new(),
        tabs: BTreeMap::new(),
        lost: Vec::new(),
    };
    on.filters();
    on.change_tabs();
    on.add_tabs();
    on.move_tabs();
    on.remove_tabs();
    on.remove_filters();
    looks(&base.tags, &now.tags, &mut on.to.tags);
    looks(&base.backgrounds, &now.backgrounds, &mut on.to.backgrounds);
    for (i, on_now) in now.options.iter().enumerate() {
        if *on_now != base.options[i] {
            on.to.options[i] = *on_now;
        }
    }
    (on.to, on.lost)
}

/// Give the tabs of `fresh`, the same overview read again, the IDs they have
/// in `known`. Those that are new get one that isn't in `other` either.
pub fn keep_ids(known: &Setup, other: &Setup, fresh: &mut Setup) {
    let mut on = On {
        base: known,
        now: known,
        to: fresh.clone(),
        names: BTreeMap::new(),
        tabs: BTreeMap::new(),
        lost: Vec::new(),
    };
    on.find_tabs();
    let known_as: BTreeMap<usize, usize> = on.tabs.iter().map(|(id, to)| (*to, *id)).collect();
    let used = known.tabs().chain(other.tabs()).map(|t| t.id + 1);
    let mut next = used.max().unwrap_or(0);
    for tab in fresh.windows.iter_mut().flatten() {
        tab.id = known_as.get(&tab.id).copied().unwrap_or_else(|| {
            next += 1;
            next - 1
        });
    }
}

struct On<'a> {
    base: &'a Setup,
    now: &'a Setup,
    to: Setup,
    /// What a filter of `now` is called in `to`, if not the same.
    names: BTreeMap<&'a str, String>,
    /// The tabs of `now` and `base`, by their ID there, in `to`.
    tabs: BTreeMap<usize, usize>,
    lost: Vec<String>,
}

const UNCLEAR: &str = "it isn't clear which one it is in the game";

fn tab_says(tab: &Tab) -> String {
    format!("the tab \"{}\"", label(&tab.name))
}

fn filter_says(name: &str) -> String {
    format!("the filter \"{}\"", filter_label(name))
}

/// What was added to and taken from a set here, done to another.
fn change_set<T: Ord + Clone>(base: &BTreeSet<T>, now: &BTreeSet<T>, to: &mut BTreeSet<T>) {
    to.extend(now.difference(base).cloned());
    to.retain(|one| now.contains(one) || !base.contains(one));
}

fn change_filter(base: &Filter, now: &Filter, to: &mut Filter) {
    change_set(&base.groups, &now.groups, &mut to.groups);
    let states = base.exceptions.keys().chain(now.exceptions.keys());
    for state in states {
        let (old, new) = (base.exceptions.get(state), now.exceptions.get(state));
        match new {
            _ if old == new => {}
            Some(new) => drop(to.exceptions.insert(*state, *new)),
            None => drop(to.exceptions.remove(state)),
        }
    }
}

fn looks(base: &[Look], now: &[Look], to: &mut Vec<Look>) {
    for look in now {
        let old = base.iter().find(|l| l.state == look.state);
        let Some(there) = to.iter_mut().find(|l| l.state == look.state) else {
            if old != Some(look) {
                to.push(*look);
            }
            continue;
        };
        if old.is_none_or(|old| old.on != look.on) {
            there.on = look.on;
        }
        if old.is_none_or(|old| old.color != look.color) {
            there.color = look.color;
        }
        if old.is_none_or(|old| old.blinks != look.blinks) {
            there.blinks = look.blinks;
        }
    }
    let order = |of: &[Look]| of.iter().map(|l| l.state).collect::<Vec<_>>();
    if order(base) != order(now) {
        // Those that are only there come last.
        let at = |look: &Look| now.iter().position(|l| l.state == look.state);
        to.sort_by_key(|look| at(look).unwrap_or(usize::MAX));
    }
}

impl<'a> On<'a> {
    fn filters(&mut self) {
        // Another has its name now: the tabs that use it get that one.
        for old in self.removed() {
            if self.now.filter(&old.name).is_some() {
                self.to.filters.retain(|f| f.name != old.name);
            }
        }
        self.rename_filters();
        for filter in &self.now.filters {
            let old = (filter.was.as_ref()).and_then(|was| {
                self.base
                    .filters
                    .iter()
                    .find(|b| b.was.as_ref() == Some(was))
            });
            match old {
                Some(old) if old == filter => {}
                Some(old) => self.change_filter(old, filter),
                None => match self.to.filters.iter_mut().find(|f| f.name == filter.name) {
                    Some(there) => {
                        there.groups.clone_from(&filter.groups);
                        there.exceptions.clone_from(&filter.exceptions);
                    }
                    None => self.to.filters.push(Filter {
                        was: None,
                        ..filter.clone()
                    }),
                },
            }
        }
    }

    fn removed(&self) -> Vec<&'a Filter> {
        let kept = |old: &&Filter| self.now.filters.iter().any(|f| f.was == old.was);
        self.base.filters.iter().filter(|b| !kept(b)).collect()
    }

    /// All at once, as two may have changed names.
    fn rename_filters(&mut self) {
        let named = |f: &'a Filter| -> Option<(&'a str, &'a str)> {
            let old = self.base.filters.iter().find(|b| b.was == f.was)?;
            let renamed = f.was.is_some() && old.name != f.name;
            (renamed && self.to.filter(&old.name).is_some()).then_some((&*old.name, &*f.name))
        };
        let all: Vec<_> = self.now.filters.iter().filter_map(named).collect();
        let between = |i: usize| format!("\u{0}{i}");
        for (i, (old, _)) in all.iter().enumerate() {
            let _ = self.to.rename_filter(old, &between(i));
        }
        for (i, (old, new)) in all.iter().enumerate() {
            if self.to.rename_filter(&between(i), new).is_ok() {
                continue;
            }
            let _ = self.to.rename_filter(&between(i), old);
            let (says, taken) = (filter_says(old), filter_label(new));
            (self.lost).push(format!("{says} isn't renamed: there's another \"{taken}\""));
            self.names.insert(new, old.to_string());
        }
    }

    fn change_filter(&mut self, old: &'a Filter, filter: &'a Filter) {
        // Also under its new name if that couldn't be given.
        let to = self.names.get(filter.name.as_str());
        let name = to.unwrap_or(&filter.name).clone();
        match self.to.filters.iter_mut().find(|f| f.name == name) {
            Some(there) => change_filter(old, filter, there),
            None => {
                let says = filter_says(&old.name);
                self.lost.push(format!("{says} was removed in the game"));
            }
        }
    }

    /// What a filter that a tab was given here is called now, if it's there.
    fn filter_there(&self, name: &str) -> Option<String> {
        let to = self.names.get(name).map_or(name, |n| n.as_str());
        let there = self.to.filter(to).is_some() || is_eves(to) || to == ALL_BRACKETS;
        // Some name one that isn't in the file.
        (there || self.now.filter(name).is_none()).then(|| to.to_string())
    }

    /// What a filter of `base` is called in `to`, if it's as it was.
    fn called(&self, name: &str) -> String {
        let its = self.base.filter(name).and_then(|f| f.was.as_ref());
        let now = its.and_then(|w| self.now.filters.iter().find(|f| f.was.as_ref() == Some(w)));
        let now = now.map_or(name, |f| &*f.name);
        self.names.get(now).map_or(now, |n| &**n).to_string()
    }

    /// Whether a tab of `of`, which is `base` or `now`, may be one of `to` by
    /// its name. With several of that name it also needs the same filter and
    /// brackets, and there have to be as many of those: which one is gone
    /// can't be told, and the game may have given the others new numbers.
    fn same_name(&self, of: &Setup, tab: &Tab, there: &Tab) -> bool {
        if tab.name != there.name {
            return false;
        }
        let named = |s: &Setup| s.tabs().filter(|t| t.name == tab.name).count();
        if named(of) <= 1 && named(&self.to) <= 1 {
            return true;
        }
        let shows = |t: &Tab| {
            let brackets = t.brackets.as_deref().map(|b| self.called(b));
            (self.called(&t.filter), brackets)
        };
        let its = shows(tab);
        let as_there = |t: &Tab| t.filter == its.0 && t.brackets == its.1;
        let here = of.tabs().filter(|t| t.name == tab.name && shows(t) == its);
        let all = self.to.tabs().filter(|t| t.name == tab.name && as_there(t));
        as_there(there) && here.count() == all.count()
    }

    /// Find the tabs again: by their number and name, then by either name
    /// alone, then by their number and filter, as one that was renamed in the
    /// game has them, each only if it's just one.
    fn find_tabs(&mut self) {
        // With fewer tabs, another may have its number now.
        let fewer = self.to.tabs().count() < self.base.tabs().count();
        for way in 0..5 {
            // By the name it has here, if no other had that before.
            let new = |b: &Tab, n: &Tab, t: &Tab| {
                n.name != b.name
                    && !self.base.tabs().any(|other| other.name == n.name)
                    && self.same_name(self.now, n, t)
            };
            let same = |b: &Tab, n: &Tab, t: &Tab| match way {
                0 => b.key == t.key && self.same_name(self.base, b, t),
                1 => b.key == t.key && new(b, n, t),
                2 => self.same_name(self.base, b, t),
                3 => new(b, n, t),
                _ => {
                    let brackets = b.brackets.as_deref().map(|b| self.called(b));
                    let shows = self.called(&b.filter) == t.filter && brackets == t.brackets;
                    !fewer && b.key == t.key && shows
                }
            };
            let found: Vec<(usize, usize)> = (self.base.tabs())
                .filter(|b| !self.tabs.contains_key(&b.id))
                .filter_map(|b| {
                    let now = self.now.tab(b.id).unwrap_or(b);
                    let taken = |id: usize| self.tabs.values().any(|t| *t == id);
                    let mut all = (self.to.tabs()).filter(|t| !taken(t.id) && same(b, now, t));
                    let one = all.next()?;
                    all.next().is_none().then_some((b.id, one.id))
                })
                .collect();
            for (id, there) in &found {
                // Two may have found the same.
                if found.iter().filter(|(_, t)| t == there).count() == 1 {
                    self.tabs.insert(*id, *there);
                }
            }
        }
    }

    /// Whether a tab that wasn't found may still be there, as one of those
    /// that are nobody's.
    fn may_be_there(&self, tab: &Tab) -> bool {
        let taken = |id: usize| self.tabs.values().any(|t| *t == id);
        let shows = self.called(&tab.filter);
        let mut free = self.to.tabs().filter(|t| !taken(t.id));
        free.any(|t| t.name == tab.name || (t.key == tab.key && t.filter == shows))
    }

    fn change_tabs(&mut self) {
        self.find_tabs();
        for old in self.base.tabs() {
            let Some(now) = self.now.tab(old.id) else {
                continue;
            };
            // As it's called since.
            let is = |name: &str| self.filter_there(name).unwrap_or_default();
            let renamed = |name: &str| {
                let its = self.base.filter(name).and_then(|f| f.was.as_ref());
                let now =
                    its.and_then(|w| self.now.filters.iter().find(|f| f.was.as_ref() == Some(w)));
                now.map_or(name.to_string(), |f| f.name.clone())
            };
            let filter = (renamed(&old.filter) != now.filter).then_some(&now.filter);
            let brackets = old.brackets.as_deref().map(renamed);
            let brackets = (brackets != now.brackets).then_some(&now.brackets);
            let (name, color) = (old.name != now.name, old.color != now.color);
            if !name && !color && filter.is_none() && brackets.is_none() {
                continue;
            }
            let there = self.tabs.get(&old.id).copied();
            let gone = |f: &str| self.filter_there(f).is_none();
            let lost = [filter.map(|f| &**f), brackets.and_then(|b| b.as_deref())];
            let lost: BTreeSet<&str> = lost.into_iter().flatten().filter(|f| gone(f)).collect();
            let (to_filter, to_brackets) = (
                filter.filter(|f| !gone(f)).map(|f| is(f)),
                brackets
                    .filter(|b| !b.as_deref().is_some_and(gone))
                    .map(|b| b.as_deref().map(is)),
            );
            let Some(tab) = there.and_then(|id| self.to.tab_mut(id)) else {
                let says = tab_says(old);
                self.lost.push(match self.may_be_there(old) {
                    true => format!("{says} isn't changed: {UNCLEAR}"),
                    false => format!("{says} was removed in the game"),
                });
                continue;
            };
            if name {
                tab.name.clone_from(&now.name);
            }
            if color {
                tab.color = now.color;
            }
            if let Some(filter) = to_filter {
                tab.filter = filter;
            }
            if let Some(brackets) = to_brackets {
                tab.brackets = brackets;
            }
            for filter in lost {
                let (filter, tab) = (filter_says(filter), tab_says(now));
                (self.lost).push(format!(
                    "{tab} doesn't get {filter}: that was removed in the game"
                ));
            }
        }
    }

    fn remove_tabs(&mut self) {
        for old in self.base.tabs().filter(|b| self.now.tab(b.id).is_none()) {
            let Some(there) = self.tabs.remove(&old.id) else {
                if self.may_be_there(old) {
                    let says = tab_says(old);
                    (self.lost).push(format!("{says} isn't removed: {UNCLEAR}"));
                }
                continue;
            };
            if !self.to.remove_tab(there) {
                let says = tab_says(old);
                (self.lost).push(format!(
                    "{says} isn't removed: it's the last one in its window"
                ));
            }
        }
    }

    /// Put the tabs in the order they have here, if that was changed. Those
    /// that are only in the game's come last in their window.
    fn move_tabs(&mut self) {
        let order = |of: &Setup| -> Vec<Vec<usize>> {
            let in_both = |id: &usize| self.base.tab(*id).is_some() && self.now.tab(*id).is_some();
            let ids = |w: &Vec<Tab>| w.iter().map(|t| t.id).filter(in_both).collect();
            of.windows.iter().map(ids).collect()
        };
        if order(self.base) == order(self.now) {
            return;
        }
        if self.to.windows.len() != self.now.windows.len() {
            let says = "the tabs aren't moved: the overview windows aren't the same in the game";
            self.lost.push(says.into());
            return;
        }
        let place = |tab: &Tab| -> Option<(usize, usize)> {
            let id = *self.tabs.iter().find(|(_, there)| **there == tab.id)?.0;
            let window = self.now.window_of(id)?;
            let its = &self.now.windows[window];
            Some((window, its.iter().position(|t| t.id == id)?))
        };
        let mut placed: Vec<Vec<(usize, Tab)>> = vec![Vec::new(); self.to.windows.len()];
        for (window, tab) in (self.to.windows.iter().enumerate())
            .flat_map(|(w, tabs)| tabs.iter().map(move |t| (w, t)))
        {
            let (window, at) = place(tab).unwrap_or((window, usize::MAX));
            placed[window].push((at, tab.clone()));
        }
        // A window keeps a tab.
        if placed.iter().any(Vec::is_empty) {
            let says = "the tabs aren't moved: a window would have none left";
            self.lost.push(says.into());
            return;
        }
        for (window, mut tabs) in placed.into_iter().enumerate() {
            tabs.sort_by_key(|(at, _)| *at);
            self.to.windows[window] = tabs.into_iter().map(|(_, t)| t).collect();
        }
    }

    fn add_tabs(&mut self) {
        for (window, tabs) in self.now.windows.iter().enumerate() {
            // From the last, each before the one that's after it.
            for (at, new) in tabs.iter().enumerate().rev() {
                if self.base.tab(new.id).is_some() {
                    continue;
                }
                let says = tab_says(new);
                let Some(filter) = self.filter_there(&new.filter) else {
                    let filter = filter_says(&new.filter);
                    (self.lost).push(format!(
                        "{says} isn't added: {filter} was removed in the game"
                    ));
                    continue;
                };
                let brackets = new.brackets.as_deref().map(|b| self.filter_there(b));
                let brackets = brackets.map(|b| b.unwrap_or_else(|| ALL_BRACKETS.into()));
                let taken = |id: usize| self.tabs.values().any(|t| *t == id);
                let next = self.to.tabs().map(|t| t.id + 1).max().unwrap_or(0);
                let tab = Tab {
                    // The one it has here, if it's free.
                    id: self.to.tab(new.id).map_or(new.id, |_| next),
                    key: None,
                    filter,
                    brackets,
                    ..new.clone()
                };
                let Some(there) = self.to.windows.get(window) else {
                    (self.lost).push(format!("{says} isn't added: its window is gone"));
                    continue;
                };
                // It was added already.
                if let Some(same) = there.iter().find(|t| !taken(t.id) && t.same(&tab)) {
                    self.tabs.insert(new.id, same.id);
                    continue;
                }
                let after = tabs[at + 1..].iter();
                let before = after.filter_map(|t| self.tabs.get(&t.id));
                let mut places = before.filter_map(|id| there.iter().position(|t| t.id == *id));
                let place = places.next().unwrap_or(there.len());
                self.tabs.insert(new.id, tab.id);
                self.to.windows[window].insert(place, tab);
            }
        }
    }

    fn remove_filters(&mut self) {
        for old in self.removed() {
            if self.to.filter(&old.name).is_none() || self.now.filter(&old.name).is_some() {
                continue;
            }
            if self.to.remove_filter(&old.name).is_err() {
                let says = filter_says(&old.name);
                (self.lost).push(format!("{says} isn't removed: a tab uses it in the game"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::account;
    use super::super::{read, save, Exception};
    use super::*;

    const PACK: &str = "<color=0xFF66CCFF>Tést One</color>";

    fn base() -> Setup {
        read(&account()).unwrap()
    }

    /// Changes here, and changes in the game: with a file between, as there
    /// is.
    fn both(here: fn(&mut Setup), there: fn(&mut Setup)) -> (Setup, Vec<String>) {
        let (base, mut now, mut fresh) = (base(), base(), base());
        here(&mut now);
        there(&mut fresh);
        let mut root = account();
        save(&mut root, &base, &fresh).unwrap();
        let fresh = read(&root).unwrap();
        let (to, lost) = rebase(&base, &now, &fresh);
        save(&mut root, &fresh, &to).unwrap();
        let done = read(&root).unwrap();
        (done, lost)
    }

    #[test]
    fn a_tab_is_the_same_one_when_its_read_again() {
        let known = base();
        let mut now = known.clone();
        let added = now.add_tab(0, "Mine", "").unwrap();
        // In the game: another first, and the last one of the window renamed.
        let mut fresh = base();
        let there = fresh.add_tab(0, "Theirs", "").unwrap();
        let first = fresh.windows[0][0].id;
        fresh.move_tab(there, 0, Some(first));
        let last = fresh.windows[0].len() - 1;
        fresh.windows[0][last].name = "Another".into();
        for (n, tab) in fresh.windows.iter_mut().flatten().enumerate() {
            tab.id = 50 - n;
        }
        keep_ids(&known, &now, &mut fresh);
        let ids = |s: &Setup| -> Vec<usize> { s.windows[0].iter().map(|t| t.id).collect() };
        assert_eq!(ids(&fresh)[1..], ids(&known)[..]);
        assert!(now.tab(ids(&fresh)[0]).is_none());
        let (to, lost) = rebase(&known, &now, &fresh);
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(to.tab(added).unwrap().name, "Mine");
        assert_eq!(to.tab(ids(&fresh)[0]).unwrap().name, "Theirs");
        assert_eq!(to.changes(&fresh), 1);
    }

    /// Three tabs, as their name and filter.
    fn three(tabs: [(&str, &str); 3]) -> Setup {
        let mut setup = base();
        let mut all: Vec<Tab> = setup.tabs().cloned().collect();
        for (n, (tab, (name, filter))) in all.iter_mut().zip(tabs).enumerate() {
            (tab.id, tab.key) = (n, Some(n as i128));
            (tab.name, tab.filter) = (name.into(), filter.into());
            tab.brackets = None;
        }
        setup.windows = vec![all];
        setup
    }

    #[test]
    fn another_tab_isnt_taken_for_the_one_that_was_changed() {
        let was = three([("Ores", "Everything"), ("Ores", PACK), ("All", PACK)]);
        // As the game has them without one: with new numbers.
        let without = |gone: usize| {
            let mut fresh = was.clone();
            fresh.windows[0].remove(gone);
            for (n, tab) in fresh.windows[0].iter_mut().enumerate() {
                (tab.id, tab.key) = (n, Some(n as i128));
            }
            fresh
        };
        let mut now = was.clone();
        now.windows[0][0].name = "Mine".into();
        // The other of the same name has its number now.
        let (to, lost) = rebase(&was, &now, &without(0));
        assert_eq!(names(&to), [["Ores", "All"]]);
        assert_eq!(lost.len(), 1, "{lost:?}");
        // This one is still there.
        let (to, lost) = rebase(&was, &now, &without(1));
        assert_eq!(
            (names(&to), lost.len()),
            (vec![vec!["Mine".into(), "All".into()]], 0)
        );
        // One removed, and the next renamed.
        let mut now = was.clone();
        now.windows[0][1].name = "Mine".into();
        let mut fresh = without(1);
        fresh.windows[0][1].name = "Theirs".into();
        let (to, lost) = rebase(&was, &now, &fresh);
        assert_eq!(names(&to), [["Ores", "Theirs"]]);
        assert_eq!(
            lost,
            ["the tab \"Ores\" isn't changed: it isn't clear which one it is in the game"]
        );
        // Two alike, and one is gone: neither is removed.
        let was = three([("Ores", PACK), ("Ores", PACK), ("All", PACK)]);
        let mut now = was.clone();
        now.windows[0].remove(0);
        let mut fresh = was.clone();
        fresh.windows[0].remove(1);
        let (to, lost) = rebase(&was, &now, &fresh);
        assert_eq!(
            (names(&to), lost.len()),
            (vec![vec!["Ores".into(), "All".into()]], 1)
        );
    }

    fn names(setup: &Setup) -> Vec<Vec<String>> {
        let its = |w: &Vec<Tab>| w.iter().map(|t| label(&t.name)).collect();
        setup.windows.iter().map(its).collect()
    }

    fn tab<'a>(setup: &'a Setup, name: &str) -> &'a Tab {
        setup.tabs().find(|t| label(&t.name) == name).unwrap()
    }

    #[test]
    fn both_changes_are_there() {
        let (done, lost) = both(
            |s| {
                s.tab_mut(2).unwrap().name = "Mine".into();
                s.tab_mut(1).unwrap().filter = "Everything".into();
                s.tags[0].blinks = true;
                s.options[3] = true;
            },
            |s| {
                s.tab_mut(2).unwrap().color = Some([1.0, 0.0, 0.0]);
                s.add_tab(0, "New", "Everything").unwrap();
                s.tags[0].color = [0.0, 0.0, 1.0];
                s.options[2] = true;
            },
        );
        assert_eq!(lost, [""; 0]);
        assert_eq!(names(&done), [vec!["Tëst", "Mine", "New"], vec!["Sample"]]);
        assert_eq!(tab(&done, "Mine").color, Some([1.0, 0.0, 0.0]));
        assert_eq!(tab(&done, "Sample").filter, "Everything");
        assert!(done.tags[0].blinks && done.options[2] && done.options[3]);
        assert_eq!(done.tags[0].color, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn what_both_changed_is_as_here() {
        let (done, lost) = both(
            |s| {
                s.tab_mut(2).unwrap().name = "Here".into();
                s.tags[0].color = [0.0, 1.0, 0.0];
            },
            |s| {
                s.tab_mut(2).unwrap().name = "There".into();
                s.tags[0].color = [1.0, 0.0, 0.0];
            },
        );
        assert_eq!(lost, [""; 0]);
        assert_eq!(names(&done)[0], ["Tëst", "Here"]);
        assert_eq!(done.tags[0].color, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_filter_gets_what_changed_of_it() {
        let (done, lost) = both(
            |s| {
                let i = s.filters.iter().position(|f| f.name == PACK).unwrap();
                s.filters[i].groups.insert(30);
                s.filters[i].exceptions.remove(&13);
                s.rename_filter(PACK, "Pals").unwrap();
            },
            |s| {
                let i = s.filters.iter().position(|f| f.name == PACK).unwrap();
                s.filters[i].groups.insert(31);
                s.filters[i].groups.remove(&25);
                s.filters[i].exceptions.insert(48, Exception::Never);
                s.tab_mut(2).unwrap().filter = PACK.into();
            },
        );
        assert_eq!(lost, [""; 0]);
        let pals = done.filter("Pals").unwrap();
        assert_eq!(pals.groups, BTreeSet::from([26, 30, 31]));
        let states = [(11, Exception::Always), (48, Exception::Never)];
        assert_eq!(pals.exceptions, BTreeMap::from(states));
        assert!(done.filter(PACK).is_none());
        assert_eq!(tab(&done, "All").filter, "Pals");
    }

    #[test]
    fn what_cant_be_put_there_is_said() {
        let (done, lost) = both(
            |s| {
                s.tab_mut(2).unwrap().name = "Mine".into();
                s.tags[0].blinks = true;
            },
            |s| assert!(s.remove_tab(2)),
        );
        assert_eq!(lost, ["the tab \"All\" was removed in the game"]);
        // The rest is there.
        assert!(done.tags[0].blinks);
        let (done, lost) = both(
            |s| {
                s.remove_filter("DefaultPreset_1").err().map_or((), |_| {
                    s.tab_mut(1).unwrap().filter = "Everything".into();
                    s.remove_filter("DefaultPreset_1").unwrap();
                })
            },
            |s| s.tab_mut(2).unwrap().filter = "DefaultPreset_1".into(),
        );
        assert_eq!(lost.len(), 1);
        assert!(lost[0].ends_with("isn't removed: a tab uses it in the game"));
        assert!(done.filter("DefaultPreset_1").is_some());
    }

    #[test]
    fn tabs_keep_the_order_they_have_here() {
        let (done, lost) = both(
            |s| {
                assert!(s.move_tab(0, 0, None));
                let new = s.add_tab(0, "New", "Everything").unwrap();
                assert!(s.move_tab(new, 0, Some(0)));
            },
            |s| assert!(s.add_tab(0, "Theirs", "Everything").is_some()),
        );
        assert_eq!(lost, [""; 0]);
        assert_eq!(names(&done)[0], ["All", "New", "Tëst", "Theirs"]);
        // Only here: those of the game stay where they are.
        let (done, _) = both(
            |s| s.tab_mut(0).unwrap().name = "Here".into(),
            |s| assert!(s.move_tab(0, 0, None)),
        );
        assert_eq!(names(&done)[0], ["All", "Here"]);
        // The one tab of a window makes way for another.
        let (done, lost) = both(
            |s| {
                s.add_tab(1, "New", "Everything").unwrap();
                assert!(s.remove_tab(1));
            },
            |s| s.options[2] = true,
        );
        assert_eq!((names(&done)[1].join(" "), lost.len()), ("New".into(), 0));
    }

    #[test]
    fn filters_change_names() {
        let swap = |s: &mut Setup| {
            s.rename_filter("Everything", "x").unwrap();
            s.rename_filter(PACK, "Everything").unwrap();
            s.rename_filter("x", PACK).unwrap();
        };
        let (done, lost) = both(swap, |s| s.options[2] = true);
        assert_eq!(lost, [""; 0]);
        assert!(done.filter("Everything").unwrap().groups.contains(&26));
        assert_eq!(tab(&done, "All").filter, PACK);
        // One that the game has by then stays, and so does the name here.
        let (done, lost) = both(
            |s| s.rename_filter("Everything", "Mine").unwrap(),
            |s| s.copy_filter(PACK, "Mine").unwrap(),
        );
        assert_eq!(
            lost,
            ["the filter \"Everything\" isn't renamed: there's another \"Mine\""]
        );
        assert_eq!(tab(&done, "All").filter, "Everything");
    }

    /// Numbers that look random, the same each time.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % sides.max(1)
        }

        /// Change anything, as one could on the page. `mark`: whose names.
        fn change(&mut self, s: &mut Setup, mark: &str) {
            let ids: Vec<usize> = s.tabs().map(|t| t.id).collect();
            let id = ids[self.roll(ids.len())];
            let filters: Vec<String> = s.filters.iter().map(|f| f.name.clone()).collect();
            let filter = filters[self.roll(filters.len())].clone();
            let (n, window) = (self.roll(1000), self.roll(s.windows.len()));
            // The page leaves EVE's own as they are.
            let eves = is_eves(&filter);
            match self.roll(11) {
                6 | 8 | 9 if eves => {}
                0 => s.tab_mut(id).unwrap().name = format!("{mark}{n}"),
                1 => s.tab_mut(id).unwrap().color = Some([n as f64 / 1000.0, 0.0, 1.0]),
                2 => s.tab_mut(id).unwrap().filter = filter,
                3 => drop(s.remove_tab(id)),
                4 => drop(s.add_tab(window, &format!("{mark}{n}"), &filter)),
                5 => drop(s.move_tab(id, window, Some(ids[self.roll(ids.len())]))),
                6 => drop(s.rename_filter(&filter, &format!("{mark}{n}"))),
                7 => drop(s.copy_filter(&filter, &format!("{mark}{n}"))),
                8 => drop(s.remove_filter(&filter)),
                9 => {
                    let at = s.filters.iter().position(|f| f.name == filter).unwrap();
                    s.filters[at].groups.insert(n as i128);
                }
                _ => {
                    let (from, to) = (self.roll(s.tags.len()), self.roll(s.tags.len()));
                    s.tags[from].blinks ^= true;
                    super::super::step_look(&mut s.tags, from, to);
                }
            }
        }
    }

    #[test]
    fn whatever_is_changed() {
        let base = base();
        for seed in 0..4000 {
            let mut dice = Dice(seed);
            let (mut now, mut there) = (base.clone(), base.clone());
            for _ in 0..1 + dice.roll(6) {
                dice.change(&mut now, "h");
            }
            for _ in 0..dice.roll(5) {
                dice.change(&mut there, "g");
            }
            // On what it was made from, it's just that.
            let (alone, lost) = rebase(&base, &now, &base);
            assert!(now.is_saved(&alone) && lost.is_empty(), "{seed}: {lost:?}");
            assert!(rebase(&base, &base, &there).0.is_saved(&there), "{seed}");
            let mut root = account();
            save(&mut root, &base, &there).unwrap();
            let fresh = read(&root).unwrap();
            let (to, _) = rebase(&base, &now, &fresh);
            // It can be written, each tab has its filter, no window is empty.
            save(&mut root, &fresh, &to).unwrap_or_else(|e| panic!("{seed}: {e}"));
            let done = read(&root).unwrap();
            let named = |t: &Tab| is_eves(&t.filter) || done.filter(&t.filter).is_some();
            assert!(done.tabs().all(named), "{seed}: {:?}", names(&done));
            assert!(done.windows.iter().all(|w| !w.is_empty()), "{seed}");
        }
    }
}
