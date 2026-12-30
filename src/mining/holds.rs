//! How full my characters' mining holds are, by the game logs: they tell
//! what came in, what was compressed, and that one is full. How much one
//! takes is known from the ship.
//!
//! They say too that something was unloaded in a station, in how many stacks
//! but not what: if that fits what's in the hold, it's empty after it, and
//! otherwise the player is asked.
//!
//! What's moved by hand in space isn't in the logs. So until a compression or a full
//! one tells how much is in it, or the player does (what they copied from it,
//! or that it's empty), only what came in is known, as the least there is.
//! And nothing at all once the logs can't be right any more.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::log::{Line, Mined};
use super::sessions::free;
use crate::eve_data::{sites, types};

/// After such a break it's another hold, as for the tally.
const BREAK: i64 = 3600;
/// What the player said of it lasts longer, until something is mined.
const SAID: i64 = 4 * 3600;
/// So many stacks more than there are ores in a hold still fit it: some are in
/// two, or something else went with them.
const MORE: u64 = 3;
/// How long it's asked whether a hold is empty, and how long those who unload
/// one after the other are undone together.
const LATELY: i64 = 600;
/// Then nothing takes back any more what was said of a hold: the answer to a
/// question may come ten minutes after it, and Undo is there for a moment more.
const UNDOABLE: i64 = 2 * LATELY;
/// And it isn't shown at all after this.
const DAY: i64 = 24 * 3600;
/// More than fits by this much: some of it was moved.
const TOO_MUCH: f64 = 1.03;
/// How far under the share a hold has to be, for it to be told of again.
const EMPTIED: f64 = 0.1;

/// Units by type, raw or compressed.
pub type Stacks = BTreeMap<u32, u64>;

pub fn volume(stacks: &Stacks) -> f64 {
    let each = |id: &u32| types().get(*id).map_or(0., |t| t.volume);
    stacks.iter().map(|(id, n)| *n as f64 * each(id)).sum()
}

#[derive(Debug, Clone, Default)]
struct Hold {
    /// The type of the ship, once EVE said.
    ship: Option<u32>,
    stacks: Stacks,
    /// What else is in it, in m³: nobody knows what it is.
    other: f64,
    is_known: bool,
    is_full: bool,
    /// As the player said, and nothing came in since.
    is_exact: bool,
    /// How full it was as that was last told, 0 to 1: all of it once EVE said
    /// it's full.
    told: f64,
    last: i64,
}

impl Hold {
    fn m3(&self) -> f64 {
        volume(&self.stacks) + self.other
    }

    /// What's in it isn't known any more.
    fn lose(&mut self) {
        *self = Hold {
            ship: self.ship,
            last: self.last,
            ..Hold::default()
        };
    }

    /// `waited`: for somebody who unloaded in a station.
    fn is_another(&self, time: i64, waited: bool) -> bool {
        let pause = match self.is_exact || waited {
            true => SAID,
            false => BREAK,
        };
        self.is_full || time - self.last > pause
    }
}

/// What the player said is in a hold: the logs before it don't count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    at: i64,
    stacks: Stacks,
    /// It's by the logs: it was unloaded in a station.
    #[serde(default)]
    unloaded: bool,
}

/// How many m³ holds take, by the character's name and the ship.
type Sizes = BTreeMap<String, BTreeMap<u32, f64>>;

/// What's in the file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Of those that depend on skills, or of a ship that isn't in the data
    /// yet: what was in it when EVE said it's full.
    learned: Sizes,
    /// As the player set it.
    sizes: Sizes,
    said: BTreeMap<String, Said>,
    /// When something was unloaded that the player took back: the logs tell of
    /// it again.
    undone: BTreeMap<String, i64>,
}

/// How some holds were, before the player said what's in them.
#[derive(Debug)]
struct Before {
    /// As of when it was said.
    at: i64,
    holds: Vec<(String, Option<Hold>, Option<Said>)>,
    /// What was mined in them since.
    since: Vec<Mined>,
    /// When the last of them was unloaded in a station, if that's why.
    unloaded: Option<i64>,
}

/// Who unloaded something, and it may have been all of the hold.
#[derive(Debug)]
struct Asked {
    who: String,
    at: i64,
    /// What was mined since.
    since: Vec<Mined>,
}

/// What it means for a hold that its ship was unloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unloading {
    Emptied,
    /// Only the player knows. `counted`: there was something in it.
    Asks {
        counted: bool,
    },
}

/// Why what was copied isn't in that hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Not {
    /// The ship has none.
    NoHold,
    TooMuch,
}

/// What there's to show of a hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Inside {
    /// None if it isn't known.
    pub m3: Option<f64>,
    pub size: Option<f64>,
    pub is_full: bool,
    pub is_exact: bool,
    /// What was in it before isn't known: it's this much, or more.
    pub is_at_least: bool,
    /// When the player said what's in it, and whether that was nothing.
    pub said: Option<(i64, bool)>,
    /// It's the logs that said so: it was unloaded.
    pub is_unloaded: bool,
    /// The most room first.
    pub stacks: Vec<(u32, u64)>,
    /// What else is in it, in m³.
    pub other: f64,
    pub is_size_set: bool,
}

impl Inside {
    /// From 0 to 1.
    pub fn share(&self) -> Option<f64> {
        match self.is_full {
            true => Some(1.),
            false => Some((self.m3? / self.size?).min(1.)),
        }
    }
}

#[derive(Debug, Default)]
pub struct Holds {
    /// By the character's name.
    each: BTreeMap<String, Hold>,
    kept: Kept,
    before: Option<Before>,
    asked: Vec<Asked>,
    /// When each last unloaded in a station.
    unloaded: BTreeMap<String, i64>,
    /// Something changed that isn't saved.
    is_new: bool,
    /// Their file is there, but can't be read or set aside: nothing is
    /// written over it.
    locked: bool,
}

impl Holds {
    /// A file that can't be read is kept under another name.
    pub fn load(path: &Path) -> Holds {
        let mut holds = Holds::default();
        match Self::read(path) {
            Ok(kept) => holds.kept = kept,
            Err(e) => {
                eprintln!("Mining: {path:?} can't be read, nothing is saved: {e}");
                holds.locked = true;
            }
        }
        // Nobody knows any more what happened to one of yesterday.
        let now = crate::intel::positions::now();
        holds.kept.said.retain(|_, said| now - said.at < DAY);
        holds.kept.undone.retain(|_, at| now - *at < 2 * DAY);
        holds.restart();
        holds
    }

    fn read(path: &Path) -> std::io::Result<Kept> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Kept::default()),
            Err(e) => return Err(e),
        };
        serde_json::from_str(&text).or_else(|_| {
            let aside = free(path, "unreadable");
            std::fs::rename(path, &aside)?;
            eprintln!("Mining: what holds take can't be read, it's kept in {aside:?}");
            Ok(Kept::default())
        })
    }

    pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// What to save, if there's something new.
    pub fn take_new(&mut self) -> Option<String> {
        let is_new = std::mem::take(&mut self.is_new);
        (is_new && !self.locked).then(|| serde_json::to_string(&self.kept).ok())?
    }

    fn size(&self, who: &str, ship: u32) -> Option<f64> {
        let of = |sizes: &Sizes| sizes.get(who)?.get(&ship).copied();
        // Until something is learned, as with all the skills.
        of(&self.kept.sizes)
            .or_else(|| of(&self.kept.learned))
            .or_else(|| types().mining_hold(ship).map(|(_, most)| most))
    }

    /// It took `m3`, if the data leaves that open.
    fn learn(&mut self, who: &str, ship: u32, m3: f64) {
        let m3 = match types().mining_hold(ship) {
            Some((least, most)) if least == most => return,
            // Something in it may not be counted, but no more than there is.
            Some((least, most)) => m3.clamp(least, most),
            None => m3,
        };
        let ships = self.kept.learned.entry(who.to_string()).or_default();
        if ships.get(&ship).is_none_or(|before| *before < m3) {
            ships.insert(ship, m3);
            self.is_new = true;
        }
    }

    /// The hold of the ship they fly takes this much, or what's learned.
    pub fn set_size(&mut self, who: &str, m3: Option<f64>) {
        let Some(ship) = self.ship(who) else {
            return;
        };
        let ships = self.kept.sizes.entry(who.to_string()).or_default();
        let before = match m3 {
            Some(m3) => ships.insert(ship, m3),
            None => ships.remove(&ship),
        };
        if ships.is_empty() {
            self.kept.sizes.remove(who);
        }
        self.is_new |= before != m3;
    }

    /// EVE says that `who` flies this type of ship.
    pub fn flies(&mut self, who: &str, ship: u32) {
        let hold = self.each.entry(who.to_string()).or_default();
        if hold.ship.is_some_and(|before| before != ship) {
            *hold = Hold::default();
            // It was of the other one.
            self.is_new |= self.kept.said.remove(who).is_some();
            self.before = None;
            self.asked.retain(|asked| asked.who != who);
        }
        let is_new = hold.ship.replace(ship).is_none();
        // EVE said that it's full before it was known of what ship.
        if is_new && hold.is_full && !hold.is_known {
            if let Some(size) = self.size(who, ship) {
                if let Some(hold) = self.each.get_mut(who) {
                    let mut counted = volume(&hold.stacks);
                    if counted > size * TOO_MUCH {
                        hold.stacks.clear();
                        counted = 0.;
                    }
                    (hold.other, hold.is_known) = ((size - counted).max(0.), true);
                }
            }
        }
    }

    /// The logs are read from their start: what they told of is told again.
    pub fn restart(&mut self) {
        for hold in self.each.values_mut() {
            *hold = Hold {
                ship: hold.ship,
                told: hold.told,
                ..Hold::default()
            };
        }
        self.before = None;
        self.unloaded.clear();
        self.asked.clear();
        for (who, said) in self.kept.said.clone() {
            self.fill(&who, &said);
        }
    }

    pub fn ship(&self, who: &str) -> Option<u32> {
        self.each.get(who)?.ship
    }

    // ---- what the player says ----------------------------------------------

    /// Why `stacks` can't be what's in `who`'s hold, if so.
    fn why_not(&self, who: &str, stacks: &Stacks) -> Option<Not> {
        let ship = self.ship(who)?;
        let Some(size) = self.size(who, ship) else {
            // One that's new in the game may have a hold.
            return types().get(ship).map(|_| Not::NoHold);
        };
        let most = types().mining_hold(ship).map_or(size, |(_, most)| most);
        (volume(stacks) > size.max(most) * TOO_MUCH).then_some(Not::TooMuch)
    }

    /// This and nothing else is in `who`'s, by what they copied.
    pub fn set(&mut self, who: &str, stacks: Stacks, at: i64) -> Result<(), Not> {
        if let Some(not) = self.why_not(who, &stacks) {
            return Err(not);
        }
        let unloaded = false;
        let said = Said {
            at,
            stacks,
            unloaded,
        };
        self.say(&[who.to_string()], &said);
        Ok(())
    }

    /// They're empty: the player moved what was in them.
    pub fn clear(&mut self, who: &[String], at: i64) {
        let said = Said {
            at,
            stacks: Stacks::new(),
            unloaded: false,
        };
        self.say(who, &said);
    }

    fn say(&mut self, who: &[String], said: &Said) {
        self.asked.retain(|asked| !who.contains(&asked.who));
        let holds = who.iter().map(|who| {
            let before = self.kept.said.get(who).cloned();
            (who.clone(), self.each.get(who).cloned(), before)
        });
        self.before = Some(Before {
            at: said.at,
            holds: holds.collect(),
            since: Vec::new(),
            unloaded: said.unloaded.then_some(said.at),
        });
        for who in who {
            self.fill(who, said);
            self.kept.said.insert(who.clone(), said.clone());
        }
        self.is_new = true;
    }

    fn fill(&mut self, who: &str, said: &Said) {
        let hold = self.each.entry(who.to_string()).or_default();
        *hold = Hold {
            ship: hold.ship,
            stacks: said.stacks.clone(),
            is_known: true,
            is_exact: true,
            last: said.at,
            ..Hold::default()
        };
    }

    /// As before the player said it, with what was mined since.
    pub fn undo(&mut self) {
        let Some(before) = self.before.take() else {
            return;
        };
        for (who, hold, said) in before.holds {
            if let Some(now) = self.kept.said.get(&who).filter(|said| said.unloaded) {
                self.kept.undone.insert(who.clone(), now.at);
            }
            match said {
                Some(said) => self.kept.said.insert(who.clone(), said),
                None => self.kept.said.remove(&who),
            };
            match hold {
                Some(hold) => self.each.insert(who, hold),
                None => self.each.remove(&who),
            };
        }
        // Those that are asked about have it already.
        let asked = std::mem::take(&mut self.asked);
        for mined in &before.since {
            self.add(mined);
        }
        self.asked = asked;
        self.is_new = true;
    }

    pub fn can_undo(&self) -> bool {
        self.before.is_some()
    }

    // ---- what the logs say ---------------------------------------------------

    /// Its ship was unloaded: the hold is empty, or it's asked.
    fn unload(&mut self, who: &str, stacks: u64, at: i64) -> Option<Unloading> {
        if self
            .kept
            .undone
            .get(who)
            .is_some_and(|undone| at <= *undone)
        {
            return None;
        }
        let hold = self.each.get(who)?;
        let ores = hold.stacks.len() as u64;
        let counted = ores > 0 || hold.is_full;
        let has_hold = || types().mining_hold(hold.ship?);
        // It was empty before, or it's a ship that has none.
        if !counted && (hold.is_known || has_hold().is_none()) {
            return None;
        }
        if ores > 0 && (ores..=ores + MORE).contains(&stacks) {
            self.unloaded(who, at);
            return Some(Unloading::Emptied);
        }
        self.asked.retain(|asked| asked.who != who);
        self.asked.push(Asked {
            who: who.to_string(),
            at,
            since: Vec::new(),
        });
        Some(Unloading::Asks { counted })
    }

    /// Nothing was left in it then.
    fn unloaded(&mut self, who: &str, at: i64) {
        let with = self.before.take().filter(|before| {
            let is_new = before.holds.iter().all(|(name, ..)| name != who);
            is_new && before.unloaded.is_some_and(|last| at - last < LATELY)
        });
        let said = Said {
            at,
            stacks: Stacks::new(),
            unloaded: true,
        };
        self.say(&[who.to_string()], &said);
        if let (Some(before), Some(mut with)) = (&mut self.before, with) {
            with.holds.append(&mut before.holds);
            (before.holds, before.since) = (with.holds, with.since);
        }
    }

    /// Whose holds are empty by what they unloaded, as long as that can be
    /// undone.
    pub fn emptied(&self) -> Vec<&str> {
        let before = self.before.iter().filter(|b| b.unloaded.is_some());
        let holds = before.flat_map(|before| &before.holds);
        holds.map(|(who, ..)| who.as_str()).collect()
    }

    /// Who unloaded lately, and it isn't known if that was all.
    pub fn asked(&self, now: i64) -> Vec<&str> {
        let lately = self.asked.iter().filter(|asked| now - asked.at < LATELY);
        lately.map(|asked| asked.who.as_str()).collect()
    }

    /// It was all, says the player, for those that are asked about at `now`.
    pub fn answer(&mut self, now: i64) {
        for asked in std::mem::take(&mut self.asked) {
            if now - asked.at < LATELY {
                self.unloaded(&asked.who, asked.at);
                let known = self.before.as_ref().map_or(0, |b| b.since.len());
                for mined in &asked.since {
                    self.add(mined);
                }
                // It's in the hold already that an undo brings back.
                if let Some(before) = &mut self.before {
                    before.since.truncate(known);
                }
            }
        }
    }

    /// Whether `who` waited for somebody who unloaded since `last`. If it was
    /// themselves, only the player can say that their hold still has it all.
    fn has_waited(&self, who: &str, last: i64) -> bool {
        match self.unloaded.get(who).filter(|at| **at > last) {
            Some(at) => self.kept.undone.get(who).is_some_and(|undone| undone >= at),
            None => self.unloaded.values().any(|at| *at > last),
        }
    }

    pub fn add(&mut self, mined: &Mined) -> Option<Unloading> {
        let (time, who) = (mined.time, &mined.character);
        self.asked.retain(|asked| time - asked.at < LATELY);
        self.before.take_if(|before| time - before.at > UNDOABLE);
        if let Line::Unloaded { .. } = mined.line {
            let last = self.unloaded.entry(who.clone()).or_default();
            *last = time.max(*last);
        }
        if self.kept.said.get(who).is_some_and(|said| time <= said.at) {
            return None;
        }
        if let Line::Unloaded { stacks } = mined.line {
            return self.unload(who, stacks, time);
        }
        if let Some(asked) = self.asked.iter_mut().find(|asked| asked.who == *who) {
            asked.since.push(mined.clone());
        }
        if let Some(before) = &mut self.before {
            if before.holds.iter().any(|(name, ..)| name == who) {
                before.since.push(mined.clone());
            }
        }
        match &mined.line {
            Line::Yield { ore, units } | Line::Crit { ore, units } => {
                let last = self.each.get(who).map_or(0, |hold| hold.last);
                let waited = self.has_waited(who, last);
                let hold = self.each.entry(who.clone()).or_default();
                // There was room after all: some of it was moved.
                if hold.is_another(time, waited) {
                    hold.lose();
                }
                (hold.last, hold.is_exact) = (time, false);
                match sites().ore(ore) {
                    Some(id) => {
                        let sum = hold.stacks.entry(id).or_default();
                        *sum = sum.saturating_add(*units);
                    }
                    // Something new that takes who knows how much.
                    None => hold.lose(),
                }
            }
            // It's looked at before.
            Line::Unloaded { .. } => {}
            // It stays with the one who did it, who has a line of their own.
            Line::Compressed { by: Some(_), .. } => {}
            Line::Compressed {
                by: None,
                ore,
                units,
            } => {
                let ore = sites().ore(ore)?;
                let hold = self.each.entry(who.clone()).or_default();
                let left = hold.stacks.remove(&ore).unwrap_or(0);
                // Some of it was brought by others.
                hold.is_exact &= left >= *units;
                let left = left.saturating_sub(*units);
                // All of a stack is compressed.
                if left as f64 > *units as f64 * 0.02 {
                    hold.stacks.insert(ore, left);
                }
                if let Some(small) = sites().compressed(ore) {
                    let sum = hold.stacks.entry(small).or_default();
                    *sum = sum.saturating_add(*units);
                }
                (hold.is_known, hold.is_full, hold.last) = (true, false, time);
            }
            Line::HoldFull => self.full(who),
            Line::Residue { .. } | Line::Jumped { .. } | Line::Warped => {}
        }
        None
    }

    /// Now it's sure how much is in it.
    fn full(&mut self, who: &str) {
        let hold = self.each.entry(who.to_string()).or_default();
        // Each of its miners says so.
        if std::mem::replace(&mut hold.is_full, true) {
            return;
        }
        hold.told = 1.;
        let (known, m3, ship) = (hold.is_known, hold.m3(), hold.ship);
        if let Some(ship) = ship.filter(|_| known) {
            self.learn(who, ship, m3);
        }
        let size = ship.and_then(|ship| self.size(who, ship));
        let Some(hold) = self.each.get_mut(who) else {
            return;
        };
        let counted = volume(&hold.stacks);
        match size {
            Some(size) if counted <= size * TOO_MUCH => {
                hold.other = (size - counted).max(0.);
                hold.is_known = true;
            }
            // What was counted stays, for when the ship is known.
            None => (hold.other, hold.is_known) = (0., false),
            Some(_) => {
                hold.stacks.clear();
                (hold.other, hold.is_known) = (0., false);
            }
        }
    }

    // ---- what there's to say -------------------------------------------------

    pub fn inside(&self, who: &str) -> Option<Inside> {
        let hold = self.each.get(who)?;
        let said = self.kept.said.get(who);
        let sizes = self.kept.sizes.get(who);
        let size = hold.ship.and_then(|ship| self.size(who, ship));
        // More than it takes: some of it was moved.
        let fits = size.is_none_or(|size| hold.m3() <= size * TOO_MUCH);
        let is_at_least = !hold.is_known && !hold.is_full && fits && hold.m3() > 0.;
        let is_told = hold.is_known || is_at_least;
        let mut stacks: Vec<(u32, u64)> = match is_told {
            true => hold.stacks.iter().map(|(id, n)| (*id, *n)).collect(),
            false => Vec::new(),
        };
        let m3 = |(id, n): &(u32, u64)| volume(&Stacks::from([(*id, *n)]));
        stacks.sort_by(|a, b| m3(b).total_cmp(&m3(a)));
        Some(Inside {
            m3: is_told.then(|| hold.m3()),
            size,
            is_full: hold.is_full,
            is_exact: hold.is_exact,
            is_at_least,
            // Not of one that was lost since.
            said: (said.filter(|_| hold.is_known)).map(|s| (s.at, s.stacks.is_empty())),
            is_unloaded: said.is_some_and(|said| said.unloaded),
            stacks,
            other: if hold.is_known { hold.other } else { 0. },
            is_size_set: hold
                .ship
                .zip(sizes)
                .is_some_and(|(s, all)| all.contains_key(&s)),
        })
    }

    /// Whose holds something is known of.
    pub fn known(&self) -> impl Iterator<Item = &String> {
        let known = |hold: &Hold| hold.is_known || hold.is_full;
        self.each
            .iter()
            .filter(move |(_, h)| known(h))
            .map(|(who, _)| who)
    }

    /// Whether `who`'s is full to this share (0 to 1), and not all.
    pub fn is_nearly_full(&self, who: &str, share: f64) -> bool {
        let inside = self.inside(who).filter(|inside| !inside.is_full);
        inside
            .and_then(|i| i.share())
            .is_some_and(|full| full >= share)
    }

    /// Those that got to this share (0 to 1), once for each time it's filled:
    /// with more than one share, from the lowest on.
    /// Not of one that nothing came into for long, as after a new start:
    /// nobody mines there any more.
    pub fn newly_nearly_full(&mut self, share: f64, now: i64) -> Vec<String> {
        let mut new = Vec::new();
        let names: Vec<String> = self.each.keys().cloned().collect();
        for who in names {
            let hold = &self.each[&who];
            let (m3, ship) = (hold.m3(), hold.ship);
            let Some((ship, size)) = ship.and_then(|s| Some((s, self.size(&who, s)?))) else {
                continue;
            };
            if hold.is_full {
                continue;
            }
            // The player knows better than the count.
            if m3 > size * TOO_MUCH && !hold.is_exact {
                let most = types().mining_hold(ship).map(|(_, most)| most);
                let most = most.filter(|_| hold.is_known);
                match most {
                    // It takes more than what was learned.
                    Some(most) if size < most && m3 <= most * TOO_MUCH => {
                        self.learn(&who, ship, m3);
                    }
                    _ => {
                        if let Some(hold) = self.each.get_mut(&who) {
                            hold.lose();
                        }
                        continue;
                    }
                }
            }
            if now - self.each[&who].last > BREAK {
                continue;
            }
            let is_near = self.is_nearly_full(&who, share);
            let size = self.size(&who, ship).unwrap_or(size);
            if let Some(hold) = self.each.get_mut(&who) {
                if is_near && hold.told < share {
                    hold.told = share;
                    // The player was just looking at one that's exact.
                    if !hold.is_exact {
                        new.push(who);
                    }
                } else if hold.told >= share && m3 < (share - EMPTIED) * size {
                    hold.told = m3 / size;
                }
            }
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARE: f64 = 0.75;

    fn ship(name: &str) -> u32 {
        types().ship(name).unwrap().id
    }

    /// `m3` of Veldspar, in units of 0.1.
    fn ore(m3: u64) -> Line {
        Line::Yield {
            ore: "Veldspar".into(),
            units: m3 * 10,
        }
    }

    fn compressed(m3: u64) -> Line {
        Line::Compressed {
            by: None,
            ore: "Veldspar".into(),
            units: m3 * 10,
        }
    }

    fn add(holds: &mut Holds, time: i64, line: Line) -> Vec<String> {
        holds.add(&Mined {
            time: 1_800_000_000 + time,
            character: "Ana".into(),
            line,
        });
        holds.newly_nearly_full(SHARE, 1_800_000_000 + time)
    }

    /// Ana's, empty but for what was compressed.
    fn empty(ship_name: &str) -> Holds {
        let mut holds = Holds::default();
        holds.flies("Ana", ship(ship_name));
        assert!(add(&mut holds, 0, ore(1_000)).is_empty());
        assert!(add(&mut holds, 1, compressed(1_000)).is_empty());
        holds
    }

    #[test]
    fn nothing_is_said_before_its_known() {
        let mut holds = Holds::default();
        holds.flies("Ana", ship("Hulk"));
        assert!(add(&mut holds, 0, ore(5_000)).is_empty());
        assert!(!holds.is_nearly_full("Ana", SHARE));
        // Without a ship, neither.
        let mut holds = Holds::default();
        add(&mut holds, 0, compressed(100));
        assert!(add(&mut holds, 1, ore(11_000)).is_empty());
        holds.flies("Ana", ship("Hulk"));
        assert_eq!(holds.newly_nearly_full(SHARE, 1_800_000_001), ["Ana"]);
    }

    #[test]
    fn none_of_what_was_mined_hours_ago() {
        let mut holds = empty("Hulk");
        // All of it is read at once, after a new start.
        holds.add(&Mined {
            time: 1_800_000_010,
            character: "Ana".into(),
            line: ore(9_000),
        });
        let later = 1_800_000_010 + BREAK;
        assert!(holds.newly_nearly_full(SHARE, later + 1).is_empty());
        assert_eq!(holds.newly_nearly_full(SHARE, later), ["Ana"]);
    }

    #[test]
    fn once_for_each_filling() {
        let mut holds = empty("Hulk");
        assert!(add(&mut holds, 10, ore(8_600)).is_empty());
        assert_eq!(add(&mut holds, 20, ore(20)), ["Ana"], "10 are compressed");
        assert!(holds.is_nearly_full("Ana", SHARE));
        assert!(add(&mut holds, 30, ore(1_000)).is_empty());
        assert!(add(&mut holds, 40, Line::HoldFull).is_empty());
        assert!(!holds.is_nearly_full("Ana", SHARE), "it's full");
        assert!(add(&mut holds, 50, compressed(9_620)).is_empty());
        assert!(!add(&mut holds, 60, ore(8_000)).is_empty());
        // A compression for others isn't in this hold.
        let by = Some("Ben".into());
        let line = Line::Compressed {
            by,
            ore: "Veldspar".into(),
            units: 80_000,
        };
        add(&mut holds, 70, line);
        assert!(holds.is_nearly_full("Ana", SHARE));
    }

    #[test]
    fn once_for_each_share() {
        let mut holds = empty("Hulk");
        let mut at = |time: i64, line: Line| {
            holds.add(&Mined {
                time: 1_800_000_000 + time,
                character: "Ana".into(),
                line,
            });
            [0.5, 0.75].map(|s| !holds.newly_nearly_full(s, 1_800_000_000 + time).is_empty())
        };
        assert_eq!(at(10, ore(6_000)), [true, false]);
        assert_eq!(at(20, ore(3_000)), [false, true]);
        assert_eq!(at(30, ore(100)), [false, false]);
        // Down to a tenth of it: both come again.
        assert_eq!(at(40, compressed(9_000)), [false, false]);
        assert_eq!(at(50, ore(8_700)), [true, true]);
    }

    #[test]
    fn compressed_ore_takes_room_too() {
        let mut holds = empty("Hulk");
        // 100 for each 10,000.
        for i in 0..10 {
            add(&mut holds, 10 + 2 * i, ore(10_000));
            add(&mut holds, 11 + 2 * i, compressed(10_000));
        }
        assert!(add(&mut holds, 90, ore(7_600)).is_empty());
        assert_eq!(add(&mut holds, 91, ore(50)), ["Ana"]);
    }

    #[test]
    fn silent_once_ore_was_moved_by_hand() {
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(9_000));
        add(&mut holds, 20, Line::HoldFull);
        assert!(add(&mut holds, 30, ore(5_000)).is_empty());
        assert!(add(&mut holds, 40, ore(9_000)).is_empty());
        // More than fits.
        let mut holds = empty("Hulk");
        assert_eq!(add(&mut holds, 10, ore(9_000)), ["Ana"]);
        assert!(add(&mut holds, 20, ore(9_000)).is_empty());
        assert!(!holds.is_nearly_full("Ana", SHARE));
        // From another day.
        let mut holds = empty("Hulk");
        assert!(add(&mut holds, 5_000, ore(5_000)).is_empty());
    }

    #[test]
    fn a_full_one_corrects_what_was_counted() {
        let mut holds = empty("Hulk");
        // 4,490 were in it that nobody counted.
        add(&mut holds, 10, ore(7_000));
        add(&mut holds, 20, Line::HoldFull);
        add(&mut holds, 30, compressed(7_000));
        assert!(add(&mut holds, 40, ore(4_000)).is_empty());
        assert_eq!(add(&mut holds, 50, ore(100)), ["Ana"]);
    }

    #[test]
    fn a_file_that_can_not_be_read_is_set_aside() {
        let dir = crate::test_dir::TestDir::new();
        let path = dir.join("holds.json");
        for (text, aside) in [
            ("{", "holds.unreadable.json"),
            ("later", "holds.unreadable-2.json"),
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(!Holds::load(&path).locked && !path.exists());
            assert_eq!(std::fs::read_to_string(dir.join(aside)).unwrap(), text);
        }
        // Not even as text: it may be there again the next time.
        std::fs::create_dir(&path).unwrap();
        let mut holds = Holds::load(&path);
        holds.flies("Ana", ship("Mackinaw"));
        holds.set_size("Ana", Some(9_000.));
        assert_eq!(holds.take_new(), None);
    }

    #[test]
    fn learns_what_skills_make_of_it() {
        let mackinaw = ship("Mackinaw");
        let mut holds = empty("Mackinaw");
        assert_eq!(holds.size("Ana", mackinaw), Some(44_296.9));
        add(&mut holds, 10, ore(35_990));
        add(&mut holds, 20, Line::HoldFull);
        assert_eq!(holds.size("Ana", mackinaw), Some(36_000.));
        assert_eq!(holds.size("Ben", mackinaw), Some(44_296.9));
        let kept = holds.take_new().unwrap();
        assert_eq!(holds.take_new(), None);
        let path = std::env::temp_dir().join(format!("dopamisk-holds-{}", std::process::id()));
        std::fs::write(&path, kept).unwrap();
        assert_eq!(Holds::load(&path).size("Ana", mackinaw), Some(36_000.));
        std::fs::remove_file(&path).unwrap();
        // Something was in it that wasn't counted: it takes more.
        add(&mut holds, 30, compressed(35_990));
        add(&mut holds, 40, ore(39_000));
        assert!(holds.size("Ana", mackinaw).unwrap() > 39_000.);
        // One without skills to it is as in the data.
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(5_000));
        add(&mut holds, 20, Line::HoldFull);
        assert_eq!(holds.size("Ana", ship("Hulk")), Some(11_500.));
    }

    #[test]
    fn a_ship_that_is_new_in_the_game() {
        let new = 4_000_000;
        let mut holds = Holds::default();
        holds.flies("Ana", new);
        add(&mut holds, 0, compressed(0));
        assert!(add(&mut holds, 10, ore(20_000)).is_empty());
        add(&mut holds, 20, Line::HoldFull);
        add(&mut holds, 30, compressed(20_000));
        assert_eq!(add(&mut holds, 40, ore(15_000)), ["Ana"]);
    }

    #[test]
    fn what_came_in_is_the_least_there_is() {
        let mut holds = Holds::default();
        holds.flies("Ana", ship("Hulk"));
        add(&mut holds, 10, ore(4_000));
        let inside = holds.inside("Ana").unwrap();
        assert!(inside.is_at_least && inside.stacks.len() == 1);
        assert_eq!(inside.m3, Some(4_000.));
        // It's told of when even that is nearly full.
        assert_eq!(add(&mut holds, 20, ore(5_500)), ["Ana"]);
        // More than it takes: some was moved, and nobody knows how much.
        assert!(add(&mut holds, 30, ore(5_000)).is_empty());
        let inside = holds.inside("Ana").unwrap();
        assert!(!inside.is_at_least && inside.m3.is_none() && inside.stacks.is_empty());
        // What comes after that is the least again.
        add(&mut holds, 35, ore(300));
        assert_eq!(holds.inside("Ana").unwrap().m3, Some(300.));
        // Once it's known, it's no longer the least.
        add(&mut holds, 40, Line::HoldFull);
        assert!(!holds.inside("Ana").unwrap().is_at_least);
    }

    #[test]
    fn another_ship_has_another_hold() {
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(9_000));
        holds.flies("Ana", ship("Hulk"));
        assert!(holds.is_nearly_full("Ana", SHARE));
        holds.flies("Ana", ship("Mackinaw"));
        assert!(!holds.is_nearly_full("Ana", SHARE));
        assert_eq!(holds.ship("Ana"), Some(ship("Mackinaw")));
    }

    fn veldspar() -> u32 {
        sites().ore("Veldspar").unwrap()
    }

    #[test]
    fn what_the_player_copied_is_exact() {
        let mut holds = Holds::default();
        holds.flies("Ana", ship("Hulk"));
        add(&mut holds, 0, ore(500));
        assert!(holds.inside("Ana").unwrap().is_at_least);
        let at = 1_800_000_010;
        let stacks = Stacks::from([(veldspar(), 80_000)]);
        assert_eq!(holds.set("Ana", stacks.clone(), at), Ok(()));
        let inside = holds.inside("Ana").unwrap();
        assert_eq!((inside.m3, inside.is_exact), (Some(8_000.), true));
        assert_eq!(inside.said, Some((at, false)));
        // One from before the copy is in it.
        add(&mut holds, 9, ore(100));
        assert_eq!(holds.inside("Ana").unwrap().m3, Some(8_000.));
        // The reminder doesn't wait for a compression.
        assert!(add(&mut holds, 12, ore(100)).is_empty());
        assert!(!holds.inside("Ana").unwrap().is_exact);
        assert_eq!(add(&mut holds, 13, ore(700)), ["Ana"]);
        // More than fits isn't in a hold, and some ships have none.
        let much = Stacks::from([(veldspar(), 200_000)]);
        assert_eq!(holds.set("Ana", much, at), Err(Not::TooMuch));
        holds.flies("Ben", ship("Rifter"));
        assert_eq!(holds.set("Ben", stacks, at), Err(Not::NoHold));
    }

    #[test]
    fn emptied_and_taken_back() {
        let mut holds = empty("Hulk");
        assert_eq!(add(&mut holds, 10, ore(9_000)), ["Ana"]);
        holds.clear(&["Ana".into(), "Ben".into()], 1_800_000_020);
        assert_eq!(holds.inside("Ana").unwrap().m3, Some(0.));
        assert!(holds.inside("Ben").unwrap().said.unwrap().1);
        add(&mut holds, 30, ore(100));
        assert_eq!(holds.inside("Ana").unwrap().m3, Some(100.));
        assert!(holds.can_undo());
        holds.undo();
        assert!(!holds.can_undo() && holds.inside("Ben").is_none());
        // What came since isn't lost.
        let m3 = holds.inside("Ana").unwrap().m3.unwrap();
        assert!((m3 - 9_110.).abs() < 1e-6, "{m3}");
    }

    fn unloads(holds: &mut Holds, who: &str, time: i64, stacks: u64) -> Option<Unloading> {
        holds.add(&Mined {
            time: 1_800_000_000 + time,
            character: who.into(),
            line: Line::Unloaded { stacks },
        })
    }

    fn m3(holds: &Holds, who: &str) -> Option<f64> {
        holds.inside(who)?.m3
    }

    #[test]
    fn unloaded_in_a_station() {
        // Two: the ore, and what was compressed.
        for (stacks, is) in [
            (1, Unloading::Asks { counted: true }),
            (2, Unloading::Emptied),
            (5, Unloading::Emptied),
            // The cargo, more likely, or units.
            (6, Unloading::Asks { counted: true }),
            (10_000, Unloading::Asks { counted: true }),
        ] {
            let mut holds = empty("Hulk");
            add(&mut holds, 10, ore(4_000));
            assert_eq!(unloads(&mut holds, "Ana", 20, stacks), Some(is), "{stacks}");
            let asks = is != Unloading::Emptied;
            assert_eq!(m3(&holds, "Ana"), Some(if asks { 4_010. } else { 0. }));
            let now = 1_800_000_030;
            assert_eq!(holds.asked(now).len(), usize::from(asks));
            assert_eq!(holds.asked(now + LATELY).len(), 0);
            // What's mined before the answer isn't lost.
            add(&mut holds, 25, ore(300));
            holds.answer(now);
            assert_eq!(m3(&holds, "Ana"), Some(300.));
            assert!(holds.asked(now).is_empty() && holds.inside("Ana").unwrap().is_unloaded);
            holds.undo();
            assert_eq!(m3(&holds, "Ana"), Some(4_310.));
        }
    }

    #[test]
    fn unloaded_with_nothing_known_of_the_hold() {
        let mut holds = Holds::default();
        assert_eq!(unloads(&mut holds, "Ana", 0, 3), None);
        holds.flies("Ana", ship("Rifter"));
        assert_eq!(unloads(&mut holds, "Ana", 1, 3), None);
        holds.flies("Ana", ship("Porpoise"));
        let asks = Some(Unloading::Asks { counted: false });
        assert_eq!(unloads(&mut holds, "Ana", 2, 3), asks);
        holds.answer(1_800_000_003);
        assert_eq!(m3(&holds, "Ana"), Some(0.));
        // Nothing is in it any more.
        assert_eq!(unloads(&mut holds, "Ana", 5, 3), None);
    }

    #[test]
    fn a_hauler_comes_back_with_an_empty_hold() {
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(4_000));
        let porpoise = |holds: &mut Holds, time: i64, m3: u64| {
            let stacks = Stacks::from([(veldspar(), m3 * 10)]);
            holds.set("Dora", stacks, 1_800_000_000 + time)
        };
        holds.flies("Dora", ship("Porpoise"));
        assert_eq!(porpoise(&mut holds, 20, 30_000), Ok(()));
        // More than an hour away, and two more to come back.
        let there = BREAK + 600;
        assert_eq!(
            unloads(&mut holds, "Dora", there, 1),
            Some(Unloading::Emptied)
        );
        assert_eq!(m3(&holds, "Dora"), Some(0.));
        assert_eq!(m3(&holds, "Ana"), Some(4_010.));
        // Undone, it stays so when the logs are read again.
        holds.undo();
        assert_eq!(m3(&holds, "Dora"), Some(30_000.));
        // The miners go on with what was in theirs.
        add(&mut holds, 3 * BREAK, ore(100));
        assert_eq!(m3(&holds, "Ana"), Some(4_110.));
        holds.restart();
        assert_eq!(unloads(&mut holds, "Dora", there, 1), None);
        assert_eq!(m3(&holds, "Dora"), Some(30_000.));
        assert!(unloads(&mut holds, "Dora", there + 60, 1).is_some());
    }

    #[test]
    fn a_miner_who_unloaded_has_another_hold() {
        // Nobody answers whether it was all, for longer than an hour.
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(4_000));
        let asks = Some(Unloading::Asks { counted: true });
        assert_eq!(unloads(&mut holds, "Ana", 100, 50), asks);
        add(&mut holds, 20 + BREAK, ore(100));
        assert_eq!(m3(&holds, "Ana"), Some(100.));
        // It wasn't, says the player.
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(4_000));
        assert!(unloads(&mut holds, "Ana", 100, 2) == Some(Unloading::Emptied));
        holds.undo();
        add(&mut holds, 20 + BREAK, ore(100));
        assert_eq!(m3(&holds, "Ana"), Some(4_110.));
    }

    #[test]
    fn nothing_counts_twice_while_it_is_asked() {
        let mut holds = empty("Hulk");
        add(&mut holds, 10, ore(4_000));
        assert_eq!(unloads(&mut holds, "Ana", 20, 2), Some(Unloading::Emptied));
        add(&mut holds, 25, ore(100));
        let asks = Some(Unloading::Asks { counted: true });
        assert_eq!(unloads(&mut holds, "Ana", 40, 50), asks);
        add(&mut holds, 45, ore(200));
        holds.undo();
        assert_eq!(m3(&holds, "Ana"), Some(4_310.));
        let now = 1_800_000_050;
        assert_eq!(holds.asked(now), ["Ana"]);
        holds.answer(now);
        assert_eq!(m3(&holds, "Ana"), Some(200.));
        // Nothing is kept for an undo that isn't offered any more.
        add(&mut holds, 41 + UNDOABLE, ore(100));
        assert!(!holds.can_undo());
    }

    #[test]
    fn those_who_unload_together_are_undone_together() {
        let mut holds = empty("Hulk");
        let copied = Stacks::from([(veldspar(), 1_000)]);
        holds.set("Ben", copied, 1_800_000_005).unwrap();
        assert!(unloads(&mut holds, "Ana", 10, 1).is_some());
        assert!(unloads(&mut holds, "Ben", 20, 1).is_some());
        assert_eq!(holds.emptied(), ["Ana", "Ben"]);
        holds.undo();
        assert_eq!(
            (m3(&holds, "Ana"), m3(&holds, "Ben")),
            (Some(10.), Some(100.))
        );
        // Not with one the player cleared.
        holds.clear(&["Ana".into()], 1_800_000_030);
        assert!(holds.emptied().is_empty());
    }

    #[test]
    fn what_the_player_said_outlasts_a_restart() {
        let mut holds = empty("Hulk");
        holds.set_size("Ana", Some(12_000.));
        holds.clear(&["Ana".into()], 1_800_000_020);
        let path = std::env::temp_dir().join(format!("dopamisk-said-{}", std::process::id()));
        Holds::save(&path, &holds.take_new().unwrap()).unwrap();
        let mut holds = Holds::load(&path);
        std::fs::remove_file(&path).unwrap();
        holds.flies("Ana", ship("Hulk"));
        holds.restart();
        // All of the log again.
        add(&mut holds, 0, ore(9_000));
        add(&mut holds, 19, Line::HoldFull);
        add(&mut holds, 30, ore(300));
        let inside = holds.inside("Ana").unwrap();
        assert_eq!((inside.m3, inside.size), (Some(300.), Some(12_000.)));
        assert!(inside.is_size_set && !inside.is_full);
        holds.set_size("Ana", None);
        assert_eq!(holds.inside("Ana").unwrap().size, Some(11_500.));
    }

    #[test]
    fn full_before_the_ship_is_known() {
        let mut holds = Holds::default();
        add(&mut holds, 0, Line::HoldFull);
        assert_eq!(holds.inside("Ana").unwrap().m3, None);
        holds.flies("Ana", ship("Hulk"));
        assert_eq!(holds.inside("Ana").unwrap().m3, Some(11_500.));
    }

    #[test]
    fn raw_and_compressed_are_apart() {
        let holds = empty("Hulk");
        let small = sites().compressed(veldspar()).unwrap();
        assert_eq!(holds.inside("Ana").unwrap().stacks, [(small, 10_000)]);
    }
}
