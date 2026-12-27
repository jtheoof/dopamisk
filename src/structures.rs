//! The structures in a system that my characters may see: those that EVE's
//! search finds by the system's name, which EVE has all their names begin
//! with. Asked when a system's menu or card opens, or a character stays in
//! it with the map open, and kept on disk to be shown at once the next time
//! (see [`kept`]). The Ansiblexes of all systems are found the same way, for
//! the map's lines (see [`bridges`]).

mod bridges;
pub mod kept;

use self::kept::{Disk, Kept, Seen};
use crate::eve_api::in_parallel;
use crate::eve_data;
use crate::eve_login::{Login, Logins, Problem, Use};
use crate::notifications::tidy;
use crate::places::short;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// How long EVE's search is good for, in seconds, and how soon it's asked
/// again if it didn't answer it all.
const GOOD: i64 = 3600;
const AGAIN: i64 = 60;
/// What's known of a structure is asked about again after that: it may have
/// another name, or let others in.
const RENAMED: i64 = 24 * 3600;
/// Names are up to other players: this much of one, on one line.
const LONGEST_NAME: usize = 100;
/// How many of those found are asked about at a time, at most: a short name
/// is in many others.
const MOST: usize = 300;
/// After so many that nobody may see, the others wait for the next time: each
/// counts against ESI's limit of 100 errors a minute, and past it ESI
/// answers nothing at all, not even for the alerts.
const REFUSED: usize = 30;
/// The type of one that Dopamisk doesn't know, or it would look like an NPC
/// station.
pub const UNKNOWN: &str = "Structure";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub id: u64,
    /// Without its system's name.
    pub name: String,
    /// "Keepstar", or "Structure" if Dopamisk doesn't know it.
    pub kind: String,
}

/// What EVE's search found.
#[derive(Debug, Default, Deserialize)]
pub struct Found {
    #[serde(default)]
    structure: Vec<u64>,
}

#[derive(Debug, Deserialize)]
pub struct Told {
    name: String,
    solar_system_id: u32,
    type_id: Option<u32>,
}

/// What's asked of EVE.
pub trait Eve: Sync {
    /// Those of them still logged in: they may log out meanwhile.
    fn logged_in(&self, characters: &[u64]) -> Vec<u64>;
    fn search(&self, character: u64, name: &str) -> Result<Found, Problem>;
    /// [`Problem::Nothing`] if there's no such structure.
    fn structure(&self, character: u64, id: u64) -> Result<Told, Problem>;
}

/// The real one. It gives an answer again for as long as it's good.
pub struct Esi;

impl Eve for Esi {
    fn logged_in(&self, characters: &[u64]) -> Vec<u64> {
        let logins = Logins::shared();
        let still = logins.still_in(characters);
        if still.len() < characters.len() {
            // Another Dopamisk logged someone out: have this one know, or it
            // would ask as them again and again.
            logins.look();
        }
        still
    }

    fn search(&self, character: u64, name: &str) -> Result<Found, Problem> {
        let name = name.replace(' ', "%20").replace('»', "%C2%BB");
        let path = format!(
            "characters/{character}/search?categories=structure&search={name}&strict=false"
        );
        Logins::shared().get(character, Use::Search, &path)
    }

    fn structure(&self, character: u64, id: u64) -> Result<Told, Problem> {
        let path = format!("universe/structures/{id}");
        let told = Logins::shared().find(character, Use::Structures, &path)?;
        told.ok_or(Problem::Nothing)
    }
}

/// Those whose login allows all that's asked for this.
pub fn able(logins: &[Login]) -> Vec<u64> {
    let able = |l: &&Login| l.allows(Use::Search) && l.allows(Use::Structures);
    logins.iter().filter(able).map(|l| l.id).collect()
}

/// What EVE is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum What {
    /// What's in a system (an index).
    System(usize),
    /// The Ansiblexes everywhere.
    Bridges,
}

impl What {
    /// What its file is called: a system's by its ID, and none has 0.
    pub fn id(self) -> u32 {
        match self {
            What::System(system) => eve_data::universe().systems[system].id,
            What::Bridges => 0,
        }
    }

    fn search(self) -> &'static str {
        match self {
            What::System(system) => &eve_data::universe().systems[system].name,
            What::Bridges => bridges::ARROWS,
        }
    }

    /// The name to keep of one that EVE told about, if it's what was asked
    /// for.
    fn name(self, told: &Told) -> Option<String> {
        match self {
            What::Bridges => bridges::kept_name(told.solar_system_id, told.type_id, &told.name),
            What::System(_) => (told.solar_system_id == self.id())
                .then(|| short(&tidy(&told.name, LONGEST_NAME), self.search())),
        }
    }
}

/// What these characters may see, asked of EVE unless that was done lately,
/// by this Dopamisk or another. `before` is what's known here. What's new is
/// kept on disk.
pub fn refresh(eve: &impl Eve, disk: &Disk, able: &[u64], what: What, before: &Kept) -> Kept {
    let now = crate::intel::positions::now();
    let id = what.id();
    let mut before = match disk.read(id, able) {
        Some(other) if other.asked > before.asked => other,
        _ => before.clone(),
    };
    before.keep_only(|id| able.contains(&id));
    if before.is_good(able, now) {
        return before;
    }
    let mut new = ask(eve, able, what, before, now);
    let _one = crate::assets::load::changing();
    // What only someone who logged out meanwhile saw isn't kept.
    let left = eve.logged_in(able);
    new.keep_only(|id| left.contains(&id));
    disk.write(id, &new);
    new
}

/// Ask EVE what there is. A structure that's known is only asked about once
/// a day.
fn ask(eve: &impl Eve, able: &[u64], what: What, before: Kept, now: i64) -> Kept {
    let mut all = true;
    // Who found each: another may not be let see it.
    let mut found: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let searched = in_parallel(able, |&id| eve.search(id, what.search()));
    for (who, answer) in able.iter().zip(searched) {
        match answer {
            Ok(answer) => {
                for id in answer.structure {
                    found.entry(id).or_default().insert(*who);
                }
            }
            Err(_) => all = false,
        }
    }
    let mut seen = before.seen;
    // One that's gone leaves once EVE answered for everyone.
    if all {
        seen.retain(|id, _| found.contains_key(id));
    }
    for (id, who) in found {
        let one = seen.entry(id).or_default();
        match all {
            true => one.who = who,
            false => one.who.extend(who),
        }
    }
    let old = |s: &Seen| !(s.asked..s.asked + RENAMED).contains(&now);
    let mut asked: Vec<(u64, Vec<u64>)> = (seen.iter())
        .filter_map(|(id, s)| {
            let old = old(s);
            // Someone it isn't known to be closed to may be told.
            let who = s.who.iter().filter(|w| old || !s.closed.contains(w));
            let mut who: Vec<u64> = who.filter(|w| able.contains(w)).copied().collect();
            // Who was told the last time likely is again.
            who.sort_by_key(|w| s.told != Some(*w));
            ((old || s.system.is_none()) && !who.is_empty()).then_some((*id, who))
        })
        .collect();
    // Those never asked about come first.
    asked.sort_by_key(|(id, _)| seen[id].asked);
    all &= asked.len() <= MOST;
    asked.truncate(MOST);
    // One that EVE fails to answer is enough to give up: the others would
    // only count against ESI's limits, which the alerts need too.
    let gave_up = AtomicBool::new(false);
    let refused = AtomicUsize::new(0);
    let told = in_parallel(&asked, |(id, who)| {
        let mut closed = BTreeSet::new();
        for (i, &one) in who.iter().enumerate() {
            if gave_up.load(Ordering::Relaxed) || refused.load(Ordering::Relaxed) >= REFUSED {
                // Those who were refused needn't be asked as again.
                return (i > 0).then_some((None, closed, false));
            }
            match eve.structure(one, *id) {
                Ok(told) => return Some((Some((one, told)), closed, true)),
                Err(Problem::Forbidden) => {
                    refused.fetch_add(1, Ordering::Relaxed);
                    closed.insert(one);
                }
                // It's gone, for the others too.
                Err(Problem::Nothing) => {
                    refused.fetch_add(1, Ordering::Relaxed);
                    closed.extend(who);
                    break;
                }
                Err(_) => {
                    gave_up.store(true, Ordering::Relaxed);
                    return None;
                }
            }
        }
        Some((None, closed, true))
    });
    for ((id, _), told) in asked.into_iter().zip(told) {
        let (Some(one), Some((told, closed, whole))) = (seen.get_mut(&id), told) else {
            all = false;
            continue;
        };
        all &= whole;
        if old(one) {
            one.closed.clear();
            one.asked = now;
        }
        one.closed.extend(closed);
        one.told = told.as_ref().map(|(who, _)| *who);
        let told = told.map(|(_, told)| told);
        one.system = told.as_ref().map(|t| t.solar_system_id);
        // Another system's name may begin the same, or be in a name: those
        // are only remembered not to be asked about each time.
        let kept = told.and_then(|t| Some((what.name(&t)?, t.type_id)));
        (one.name, one.kind) = kept.unwrap_or_default();
    }
    Kept {
        asked: now,
        until: now + if all { GOOD } else { AGAIN },
        by: able.iter().copied().collect(),
        seen,
    }
}

/// The kinds of places a system's menu lists, as in EVE's Structure Browser,
/// for the player to leave some out.
pub mod kinds {
    pub struct Group {
        pub title: &'static str,
        /// What the names of its types have in them, faction ones too.
        pub kinds: &'static [&'static str],
    }

    pub const STATIONS: &str = "NPC Stations";
    pub const OTHERS: usize = 4;
    pub const STATION_GROUP: usize = 5;
    /// In the order they're listed.
    pub const GROUPS: [Group; 6] = [
        Group {
            title: "Citadels",
            kinds: &["Astrahus", "Fortizar", "Keepstar"],
        },
        Group {
            title: "Engineering Complexes",
            kinds: &["Raitaru", "Azbel", "Sotiyo"],
        },
        Group {
            title: "Refineries",
            kinds: &["Athanor", "Tatara"],
        },
        Group {
            title: "FLEX Structures",
            kinds: &["Ansiblex", "Metenox", "Pharolux", "Tenebrex"],
        },
        // What Dopamisk doesn't know yet can't be left out.
        Group {
            title: "Other Structures",
            kinds: &[],
        },
        Group {
            title: STATIONS,
            kinds: &[STATIONS],
        },
    ];

    /// The group of a type, by its name, and its kind if it's known.
    pub fn of(name: &str) -> (usize, Option<&'static str>) {
        let known = GROUPS.iter().enumerate().find_map(|(i, group)| {
            let kind = group.kinds.iter().find(|kind| name.contains(**kind))?;
            Some((i, Some(*kind)))
        });
        known.unwrap_or((OTHERS, None))
    }

    pub fn is_out(left_out: &[String], kind: &str) -> bool {
        left_out.iter().any(|k| k == kind)
    }

    /// List these, or leave them out. What isn't known here stays as it is:
    /// a newer Dopamisk may have put it there.
    pub fn switch(left_out: &mut Vec<String>, kinds: &[&str], on: bool) {
        left_out.retain(|k| !kinds.contains(&k.as_str()));
        if !on {
            left_out.extend(kinds.iter().map(|k| k.to_string()));
        }
    }

    pub fn all() -> impl Iterator<Item = &'static str> {
        GROUPS.iter().flat_map(|g| g.kinds).copied()
    }

    /// What's listed, in a few words.
    pub fn says(left_out: &[String]) -> String {
        let out: Vec<&str> = all().filter(|k| is_out(left_out, k)).collect();
        if out.is_empty() {
            return "All Types".into();
        }
        match GROUPS.iter().find(|g| g.kinds == out) {
            Some(group) => format!("All but {}", group.title),
            None if out.len() == 1 => format!("All but {}", out[0]),
            None => format!("{} of {} Types", all().count() - out.len(), all().count()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        /// "search 1", or "10 as 1".
        asked: Mutex<Vec<String>>,
        down: bool,
        /// What the second one's search finds, unless it doesn't answer.
        second: Option<Vec<u64>>,
        /// How many more there are, which nobody may see.
        more: u64,
        /// Those aren't there at all.
        none: bool,
        gone: Vec<u64>,
        renamed: bool,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                second: Some(vec![10, 12]),
                ..Fake::default()
            }
        }

        /// What was asked since the last time.
        fn asked(&self) -> Vec<String> {
            let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked.sort();
            asked
        }
    }

    impl Eve for Fake {
        fn logged_in(&self, characters: &[u64]) -> Vec<u64> {
            let here = characters.iter().filter(|c| !self.gone.contains(c));
            here.copied().collect()
        }

        fn search(&self, character: u64, name: &str) -> Result<Found, Problem> {
            assert_eq!(name, "HED-GP");
            let asked = format!("search {character}");
            self.asked.lock().unwrap().push(asked);
            let mut structure = match character {
                1 => vec![10, 11, 13],
                _ => self.second.clone().ok_or(Problem::NoAnswer)?,
            };
            structure.extend(100..100 + self.more);
            Ok(Found { structure })
        }

        fn structure(&self, character: u64, id: u64) -> Result<Told, Problem> {
            let asked = format!("{id} as {character}");
            self.asked.lock().unwrap().push(asked);
            if self.down {
                return Err(Problem::NoAnswer);
            }
            let there = eve_data::universe().systems[hed()].id;
            let told = |name: &str, solar_system_id| {
                Ok(Told {
                    name: name.into(),
                    solar_system_id,
                    // One is newer than Dopamisk's data.
                    type_id: Some(if id == 12 { u32::MAX } else { 35834 }),
                })
            };
            match (character, id) {
                (1, 10) => Err(Problem::Forbidden),
                (_, 10) if self.renamed => told("HED-GP - Zed Keepstar", there),
                (_, 10) => told("HED-GP - Example Keepstar", there),
                (_, 11) => told("Jita - Not HED-GP", 30000142),
                (_, 12) => told("HED-GP - Another\nOne", there),
                _ if self.none => Err(Problem::Nothing),
                _ => Err(Problem::Forbidden),
            }
        }
    }

    fn hed() -> usize {
        eve_data::universe().find("HED-GP").unwrap()
    }

    /// Ask as these after `before`, so many seconds later.
    fn after(fake: &Fake, able: &[u64], before: &Kept, secs: i64) -> Kept {
        ask(
            fake,
            able,
            What::System(hed()),
            before.clone(),
            before.asked + secs,
        )
    }

    fn first(fake: &Fake, able: &[u64]) -> Kept {
        ask(
            fake,
            able,
            What::System(hed()),
            Kept::default(),
            1_800_000_000,
        )
    }

    fn ids(kept: &Kept, able: &[u64]) -> Vec<u64> {
        kept.there(able, hed()).iter().map(|s| s.id).collect()
    }

    fn is_all(kept: &Kept) -> bool {
        kept.until - kept.asked == GOOD
    }

    #[test]
    fn finds_what_any_of_them_may_see_in_that_system() {
        let uses = [Use::Search, Use::Structures];
        let logins = [
            Login::made_up(1, "Ana Prime", &uses),
            Login::made_up(2, "Ben Sample", &uses),
            // From before there was a search.
            Login::made_up(3, "Mira Testpilot", &[Use::Structures]),
        ];
        let able = able(&logins);
        assert_eq!(able, [1, 2]);
        let fake = Fake::new();
        let kept = first(&fake, &able);
        let found = kept.there(&able, hed());
        let found: Vec<_> = found
            .iter()
            .map(|s| (s.id, &s.name[..], &s.kind[..]))
            .collect();
        assert!(is_all(&kept));
        let want = [
            (12, "Another One", "Structure"),
            (10, "Example Keepstar", "Keepstar"),
        ];
        assert_eq!(found, want);
        // One finds the Keepstar, but may not see it.
        assert!(ids(&kept, &[1]).is_empty());
        assert_eq!(ids(&kept, &[2]), [12, 10]);

        let down = |more| Fake {
            down: true,
            more,
            ..Fake::new()
        };
        let none = first(&down(0), &able);
        assert_eq!((ids(&none, &able), is_all(&none)), (vec![], false));
        // It doesn't ask about hundreds when EVE is down.
        let many = down(250);
        assert!(!is_all(&first(&many, &able)));
        assert!(many.asked().len() < 50);
    }

    #[test]
    fn stops_after_a_few_dozen_refusals_and_goes_on_the_next_time() {
        for none in [false, true] {
            let many = Fake {
                more: 70,
                none,
                ..Fake::new()
            };
            let mut kept = first(&many, &[1, 2]);
            let mut asked = many.asked();
            // Those being asked about by the others end.
            let at_most = REFUSED + 8 + 2 + 3;
            assert!(!is_all(&kept) && asked.len() <= at_most);
            for _ in 0..8 {
                kept = after(&many, &[1, 2], &kept, AGAIN);
                let more = many.asked();
                assert!(more.len() <= at_most);
                asked.extend(more);
            }
            assert!(is_all(&kept));
            assert_eq!(ids(&kept, &[1, 2]), [12, 10]);
            // Nobody was asked twice as, and one is enough to hear that
            // there's none.
            asked.retain(|a| !a.starts_with("search"));
            let count = asked.len();
            asked.sort();
            asked.dedup();
            assert_eq!(asked.len(), count);
            let each = if none { 1 } else { 2 };
            assert_eq!(count, 5 + 70 * each);
        }
    }

    #[test]
    fn a_name_leaves_with_the_one_who_was_told() {
        let dir = std::env::temp_dir().join(format!("dopamisk-told-{}", std::process::id()));
        let disk = Disk::at(dir.clone());
        let id = eve_data::universe().systems[hed()].id;
        let file = dir.join(format!("{id}.json"));
        let text = || std::fs::read_to_string(&file).unwrap();
        // The Keepstar is closed to 1, who found it, and 2 was told.
        let mut fake = Fake::new();
        refresh(&fake, &disk, &[1, 2], What::System(hed()), &Kept::default());
        assert!(text().contains("Example Keepstar"));
        disk.keep_only(&[1]);
        assert!(!text().contains("Example Keepstar"));
        let left = disk.read(id, &[1]).unwrap();
        let blank = Seen {
            who: BTreeSet::from([1]),
            closed: BTreeSet::from([1]),
            ..Seen::default()
        };
        assert_eq!(left.seen[&10], blank);
        assert!(!left.is_good(&[1], left.asked));

        // 2 and 3 find it, and only 2 was asked as. It's shown for 3, until
        // 2 logs out: then EVE is asked as 3.
        disk.keep_only(&[]);
        fake.asked();
        let both = refresh(&fake, &disk, &[2, 3], What::System(hed()), &Kept::default());
        assert!(!fake.asked().contains(&"10 as 3".into()));
        assert_eq!(ids(&both, &[3]), [12, 10]);
        // Also from the file as it was, and from what's in memory.
        assert!(ids(&disk.read(id, &[3]).unwrap(), &[3]).is_empty());
        disk.keep_only(&[3]);
        assert!(!text().contains("Example Keepstar"));
        let third = refresh(&fake, &disk, &[3], What::System(hed()), &both);
        assert!(fake.asked().contains(&"10 as 3".into()));
        assert_eq!(ids(&third, &[3]), [12, 10]);

        // The last one logs out as EVE answers: there's no file.
        fake.gone = vec![2, 3];
        refresh(&fake, &disk, &[2, 3], What::System(hed()), &Kept::default());
        assert!(!file.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn asks_only_about_what_is_new_until_the_next_day() {
        let mut fake = Fake::new();
        let kept = first(&fake, &[1, 2]);
        assert_eq!(fake.asked().len(), 2 + 5);
        fake.renamed = true;
        let later = after(&fake, &[1, 2], &kept, GOOD);
        assert_eq!(fake.asked(), ["search 1", "search 2"]);
        assert_eq!(ids(&later, &[1, 2]), [12, 10]);
        // Someone new may be let see what's closed to the others.
        after(&fake, &[1, 2, 3], &later, 0);
        let asked = fake.asked();
        assert_eq!(asked, ["search 1", "search 2", "search 3"]);
        fake.second = Some(vec![10, 12, 13, 14]);
        after(&fake, &[1, 2], &later, GOOD);
        assert_eq!(
            fake.asked(),
            ["13 as 2", "14 as 2", "search 1", "search 2"],
            "13 was closed to 1"
        );
        fake.second = Some(vec![10, 12]);
        let next_day = after(&fake, &[1, 2], &kept, RENAMED);
        // 2 was told of the Keepstar, so 1 isn't asked as first.
        assert_eq!(fake.asked().len(), 2 + 4);
        let there = next_day.there(&[2], hed());
        assert_eq!(there[1].name, "Zed Keepstar");
        // Those that EVE doesn't answer for keep their name.
        fake.down = true;
        let still = after(&fake, &[1, 2], &kept, RENAMED);
        assert_eq!(ids(&still, &[1, 2]), [12, 10]);
        assert!(!is_all(&still));
    }

    #[test]
    fn what_is_gone_leaves_after_a_whole_answer() {
        let mut fake = Fake::new();
        let kept = first(&fake, &[1, 2]);
        fake.second = None;
        let silent = after(&fake, &[1, 2], &kept, GOOD);
        assert_eq!(ids(&silent, &[1, 2]), [12, 10]);
        assert!(!is_all(&silent));
        fake.second = Some(vec![12]);
        let whole = after(&fake, &[1, 2], &silent, AGAIN);
        assert_eq!(ids(&whole, &[1, 2]), [12]);
        assert!(is_all(&whole));
    }

    #[test]
    fn what_is_on_disk_is_not_asked_again_for_an_hour() {
        let dir = std::env::temp_dir().join(format!("dopamisk-places-{}", std::process::id()));
        let disk = Disk::at(dir.clone());
        let mut fake = Fake::new();
        let kept = refresh(&fake, &disk, &[1, 2], What::System(hed()), &Kept::default());
        assert!(!fake.asked().is_empty());
        // As after a restart.
        let again = refresh(&fake, &disk, &[1, 2], What::System(hed()), &Kept::default());
        assert_eq!((&again, fake.asked()), (&kept, vec![]));
        assert_eq!(ids(&again, &[1, 2]), [12, 10]);
        // For someone who wasn't asked as, it is. And who logs out as EVE
        // answers leaves nothing.
        fake.gone = vec![2];
        let left = refresh(
            &fake,
            &disk,
            &[1, 2, 3],
            What::System(hed()),
            &Kept::default(),
        );
        assert!(!fake.asked().is_empty());
        let id = eve_data::universe().systems[hed()].id;
        assert_eq!(disk.read(id, &[1, 3]), Some(left.clone()));
        assert!(left.seen[&12].who.contains(&3), "3 finds it too");
        assert!(ids(&left, &[1, 3]).is_empty(), "but only 2 was told");
        assert!(left.seen.values().all(|s| !s.who.contains(&2)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn kinds_can_be_left_out() {
        assert_eq!(kinds::of("'Moreau' Fortizar"), (0, Some("Fortizar")));
        assert_eq!(kinds::of("Ansiblex Jump Bridge"), (3, Some("Ansiblex")));
        assert_eq!(kinds::of("Something New"), (kinds::OTHERS, None));
        assert_eq!(kinds::GROUPS[kinds::STATION_GROUP].title, kinds::STATIONS);
        // Each is a type of the game's.
        for kind in kinds::all().filter(|k| *k != kinds::STATIONS) {
            let types = eve_data::types();
            let named = |id: u32| types.get(id).is_some_and(|t| t.name.contains(kind));
            assert!((35825..81827).any(named), "{kind}");
        }
        let mut out = vec!["From Later".to_string()];
        assert_eq!(kinds::says(&out), "All Types");
        kinds::switch(&mut out, kinds::GROUPS[3].kinds, false);
        assert_eq!(kinds::says(&out), "All but FLEX Structures");
        kinds::switch(&mut out, &["Ansiblex"], true);
        assert_eq!(kinds::says(&out), "10 of 13 Types");
        kinds::switch(&mut out, kinds::GROUPS[3].kinds, true);
        assert_eq!(out, ["From Later"]);
    }

    #[test]
    fn eve_can_search_for_every_system() {
        for s in &eve_data::universe().systems {
            assert!(s.name.len() >= 3 && !s.name.contains(['&', '#', '+', '%']));
        }
        assert!(serde_json::from_str::<Found>("{}")
            .unwrap()
            .structure
            .is_empty());
    }
}
