//! The wormholes reported, for as long as they may be there: hours, where
//! the rest of what's known of a system counts for minutes. Each goes early
//! when somebody says that it's closed.
//!
//! They're as the channels have it, and kept nowhere else: `lookback` reads
//! those of the last hours again when Dopamisk is started. Those the player
//! found are in `finds`.

use super::source::{Mention, Source};
use super::state::{Found, Hole, Known};
use std::collections::BTreeMap;

/// Two can't be told apart from two reports of one: there's one a system.
#[derive(Debug, Clone, PartialEq)]
pub struct Wormhole {
    /// When it was last said to be there, Unix time.
    pub time: i64,
    pub closed: Option<Closed>,
    /// Who said that it's there.
    pub mentions: Vec<Mention>,
    /// What the Probe Scanner tells it by, "ABC-123", if the player has it
    /// there. Several if there are more.
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Closed {
    pub time: i64,
    pub by: Source,
}

/// By the systems' index in the universe.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wormholes(BTreeMap<usize, Wormhole>);

impl Wormholes {
    /// The one in a system, open or closed, if it was there since `since`.
    pub fn at(&self, system: usize, since: i64) -> Option<&Wormhole> {
        self.0.get(&system).filter(|hole| hole.time >= since)
    }

    /// Those that may still be there.
    pub fn open(&self, since: i64) -> impl Iterator<Item = (usize, &Wormhole)> {
        let all = self
            .0
            .keys()
            .filter_map(move |&s| Some((s, self.at(s, since)?)));
        all.filter(|(_, hole)| hole.closed.is_none())
    }

    pub fn is_open(&self, system: usize) -> bool {
        self.0.get(&system).is_some_and(Wormhole::is_open)
    }

    /// The player finds an open one in the Probe Scanner by this.
    pub fn has_id(&mut self, system: usize, id: &str) {
        let hole = self.0.get_mut(&system).filter(|hole| hole.is_open());
        if let Some(hole) = hole.filter(|hole| !hole.ids.iter().any(|i| i == id)) {
            hole.ids.push(id.to_string());
            hole.ids.sort();
        }
    }

    /// Somebody said this of the one in a system.
    pub fn said(&mut self, system: usize, says: Hole, said: &Mention) {
        match says {
            Hole::Open => self.reported(system, said),
            Hole::Closed => {
                let open = |hole: &&mut Wormhole| hole.is_open() && said.time >= hole.time;
                if let Some(hole) = self.0.get_mut(&system).filter(open) {
                    hole.closed = Some(Closed {
                        time: said.time,
                        by: said.by.clone(),
                    });
                }
            }
        }
    }

    fn reported(&mut self, system: usize, said: &Mention) {
        let last = self.0.get_mut(&system);
        match last {
            Some(hole) if said.time <= hole.last_word() => {
                if hole.is_open() {
                    said.add_to(&mut hole.mentions);
                }
            }
            last => {
                let open = last.filter(|hole| hole.is_open());
                let mut mentions = open
                    .map(|h| std::mem::take(&mut h.mentions))
                    .unwrap_or_default();
                said.add_to(&mut mentions);
                let hole = Wormhole {
                    time: said.time,
                    closed: None,
                    mentions,
                    ids: Vec::new(),
                };
                self.0.insert(system, hole);
            }
        }
    }

    /// Forget those from before `since`.
    pub fn forget(&mut self, since: i64) {
        self.0.retain(|_, hole| hole.time >= since);
    }

    /// Take those that were closed out of what's `known`: a report of
    /// minutes ago is there as well.
    pub fn strike(&self, known: &mut Known) {
        for (system, hole) in self.0.iter().filter(|(_, hole)| !hole.is_open()) {
            if let Some(there) = known.get_mut(system) {
                there.retain(|d| d.found != Found::Wormhole || d.time > hole.last_word());
                if there.is_empty() {
                    known.remove(system);
                }
            }
        }
    }
}

impl Wormhole {
    /// "Wormhole", with what the Probe Scanner tells it by.
    pub fn name(&self) -> String {
        match self.ids.is_empty() {
            true => "Wormhole".to_string(),
            false => format!("Wormhole {}", self.ids.join(", ")),
        }
    }

    pub fn is_open(&self) -> bool {
        self.closed.is_none()
    }

    /// When anything was last said of it. What's older was taken into
    /// account: the channels are read back.
    fn last_word(&self) -> i64 {
        self.closed.as_ref().map_or(self.time, |c| c.time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::state::Dated;
    use Hole::{Closed as Gone, Open};

    const HED: usize = 1;

    fn said(time: i64) -> Mention {
        Mention::new(Source::channel("test.intel"), time)
    }

    fn open(all: &Wormholes) -> Option<i64> {
        all.open(0)
            .find(|(s, _)| *s == HED)
            .map(|(_, hole)| hole.time)
    }

    #[test]
    fn a_new_report_starts_the_time_again() {
        let mut all = Wormholes::default();
        all.said(HED, Open, &said(100));
        all.said(HED, Open, &said(500));
        assert_eq!(open(&all), Some(500));
        assert_eq!(all.at(HED, 0).unwrap().mentions, [said(500)]);
        assert!(all.at(HED, 501).is_none());
        // Closed before that, so not by a message that comes late.
        all.said(HED, Gone, &said(400));
        assert_eq!(open(&all), Some(500));
        all.forget(501);
        assert_eq!(all, Wormholes::default());
    }

    #[test]
    fn a_closed_one_stays_closed_until_it_is_said_again() {
        let mut all = Wormholes::default();
        // Nothing there to close.
        all.said(HED, Gone, &said(50));
        assert_eq!(all, Wormholes::default());
        all.said(HED, Open, &said(100));
        all.said(HED, Gone, &said(200));
        // The channels are read again.
        all.said(HED, Open, &said(100));
        assert_eq!(open(&all), None);
        let closed = all.at(HED, 0).unwrap().closed.clone().unwrap();
        assert_eq!((closed.time, closed.by), (200, said(0).by));
        all.said(HED, Open, &said(300));
        assert_eq!(open(&all), Some(300));
    }

    #[test]
    fn a_closed_one_is_not_known_either() {
        let mut all = Wormholes::default();
        all.said(HED, Open, &said(100));
        let there = vec![
            Dated::new(100, Found::Wormhole),
            Dated::new(100, Found::Bubbles),
        ];
        let before: Known = [(HED, there), (2, vec![Dated::new(100, Found::Wormhole)])].into();
        let mut known = before.clone();
        all.strike(&mut known);
        assert_eq!(known, before);
        all.said(HED, Gone, &said(110));
        all.strike(&mut known);
        assert_eq!(known[&HED], [Dated::new(100, Found::Bubbles)]);
        assert_eq!(known[&2], before[&2]);
    }
}
