//! What was found out about the pilots shown on the map, and asking for
//! the rest (see `crate::pilots::lookup`).

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{App, Context, RenderImage, Task};

use super::Map;
use crate::config::MapSettings;
use crate::eve_api::Affiliation;
use crate::map::popup::{Popup, What};
use crate::pilots::groups::{Group, GroupId};
use crate::pilots::lookup::{Learnt, Lookup, Wanted};
use crate::pilots::pictures::Picture;
use crate::pilots::stats::Stats;

/// When to ask again: after an answer, and after none.
const GOOD_FOR: Duration = Duration::from_secs(6 * 3600);
const RETRY: Duration = Duration::from_secs(60);
/// Pilots of a system looked up to find the worst, also those without a
/// row: in a popup nobody asked for, and in one that's looked at.
const UNASKED: usize = 8;
const ASKED: usize = 20;
/// The most pictures kept once they aren't shown.
const PICTURES: usize = 300;

struct Answer<T> {
    /// None: none came.
    what: Option<T>,
    at: Instant,
}

/// Something asked about, by its ID.
struct Answers<K, T>(HashMap<K, Answer<T>>);

impl<K, T> Default for Answers<K, T> {
    fn default() -> Self {
        Answers(HashMap::new())
    }
}

impl<K: Eq + Hash, T> Answers<K, T> {
    fn get(&self, id: K) -> Option<&T> {
        self.0.get(&id)?.what.as_ref()
    }

    fn keep(&mut self, id: K, what: Option<T>) {
        let at = Instant::now();
        match self.0.get_mut(&id) {
            // An old answer beats none.
            Some(old) if what.is_none() => old.at = at,
            _ => {
                self.0.insert(id, Answer { what, at });
            }
        }
    }

    fn is_due(&self, id: &K, now: Instant) -> bool {
        self.0.get(id).is_none_or(|answer| {
            let good_for = if answer.what.is_some() {
                GOOD_FOR
            } else {
                RETRY
            };
            now.saturating_duration_since(answer.at) > good_for
        })
    }
}

/// What to look up now, and the pictures that are on screen.
pub struct Missing {
    pub wanted: Wanted,
    shown: Vec<Picture>,
}

/// What zKillboard says of a pilot.
pub enum Record<'a> {
    /// Not looked up yet.
    Waiting,
    NoAnswer,
    Known(&'a Stats),
}

#[derive(Default)]
pub struct Known {
    records: Answers<u64, Stats>,
    flies_for: Answers<u64, Affiliation>,
    groups: Answers<GroupId, Group>,
    pictures: Answers<Picture, Arc<RenderImage>>,
    wanted: Wanted,
    /// While the window is open.
    lookup: Option<(Lookup, Task<()>)>,
}

impl Known {
    pub fn open(&mut self, cx: &mut Context<Map>) {
        let (sender, mut learnt) = futures::channel::mpsc::unbounded();
        let lookup = Lookup::start(move |learnt| {
            let _ = sender.unbounded_send(learnt);
        });
        let task = cx.spawn(async move |this, cx| {
            while let Some(first) = learnt.next().await {
                // All there is at once: one redraw.
                let more = std::iter::from_fn(|| learnt.try_recv().ok());
                let all: Vec<Learnt> = std::iter::once(first).chain(more).collect();
                let taken = this.update(cx, |map, cx| {
                    all.into_iter()
                        .for_each(|learnt| map.found_out.take(learnt));
                    cx.notify();
                });
                if taken.is_err() {
                    break;
                }
            }
        });
        self.lookup = Some((lookup, task));
    }

    pub fn close(&mut self) {
        self.lookup = None;
        self.wanted = Wanted::default();
    }

    fn take(&mut self, learnt: Learnt) {
        match learnt {
            Learnt::Record(id, stats) => self.records.keep(id, stats),
            Learnt::FliesFor(pilots) => {
                for (id, flies_for) in pilots {
                    self.flies_for.keep(id, flies_for);
                }
            }
            Learnt::Group(id, group) => self.groups.keep(id, group),
            Learnt::Picture(picture, pixels) => {
                let drawn = pixels.and_then(|p| {
                    let picture = image::RgbaImage::from_raw(p.side, p.side, p.bytes)?;
                    Some(Arc::new(RenderImage::new([image::Frame::new(picture)])))
                });
                self.pictures.keep(picture, drawn);
            }
        }
    }

    pub fn stats(&self, pilot: u64) -> Option<&Stats> {
        self.records.get(pilot)
    }

    pub fn record(&self, pilot: u64) -> Record<'_> {
        match self.records.0.get(&pilot).map(|a| &a.what) {
            None => Record::Waiting,
            Some(None) => Record::NoAnswer,
            Some(Some(stats)) => Record::Known(stats),
        }
    }

    /// The alliance a pilot flies for, else the corporation.
    pub fn flag(&self, pilot: u64) -> Option<GroupId> {
        let flies_for = self.flies_for.get(pilot)?;
        let alliance = flies_for.alliance.map(GroupId::Alliance);
        Some(alliance.unwrap_or(GroupId::Corporation(flies_for.corporation)))
    }

    pub fn corporation(&self, pilot: u64) -> Option<&Group> {
        let flies_for = self.flies_for.get(pilot)?;
        self.group(GroupId::Corporation(flies_for.corporation))
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(id)
    }

    pub fn picture(&self, picture: Picture) -> Option<Arc<RenderImage>> {
        self.pictures.get(picture).cloned()
    }

    /// What's missing of the popups shown, each with whether somebody
    /// asked for it, and of the pilots whose tag alone is. None if that's what is asked for already.
    pub fn missing(
        &self,
        popups: &[(&Popup, bool)],
        tagged: &[u64],
        settings: &MapSettings,
        side: u32,
    ) -> Option<Missing> {
        let now = Instant::now();
        let mut wanted = Wanted {
            side,
            ..Default::default()
        };
        fn add<T: PartialEq>(to: &mut Vec<T>, what: T) {
            if !to.contains(&what) {
                to.push(what);
            }
        }
        for &(popup, asked) in popups {
            let most = if asked { ASKED } else { UNASKED };
            let records = match asked {
                true => &mut wanted.records,
                false => &mut wanted.unasked,
            };
            for &id in popup.pilots.iter().take(most) {
                if settings.tags && self.records.is_due(&id, now) {
                    add(records, id);
                }
            }
            for id in popup.shown() {
                if self.flies_for.is_due(&id, now) {
                    add(&mut wanted.pilots, id);
                }
                if settings.pictures {
                    add(&mut wanted.pictures, Picture::Pilot(id));
                }
                let Some(flag) = self.flag(id) else { continue };
                add(&mut wanted.groups, flag);
                if settings.pictures {
                    add(&mut wanted.pictures, logo(flag));
                }
                // Its name is in the tooltip only.
                if let (true, Some(flies_for)) = (asked, self.flies_for.get(id)) {
                    add(
                        &mut wanted.groups,
                        GroupId::Corporation(flies_for.corporation),
                    );
                }
            }
            for row in &popup.rows {
                if let (What::Ship { ship, .. } | What::Lost { ship, .. }, true) =
                    (&row.what, settings.pictures)
                {
                    add(&mut wanted.pictures, Picture::Ship(*ship));
                }
            }
        }
        for &id in tagged {
            if settings.tags && self.records.is_due(&id, now) {
                add(&mut wanted.unasked, id);
            }
        }
        wanted.unasked.retain(|id| !wanted.records.contains(id));
        wanted.groups.retain(|id| self.groups.is_due(id, now));
        let other_size = side != self.wanted.side;
        let shown = wanted.pictures.clone();
        (wanted.pictures).retain(|p| other_size || self.pictures.is_due(p, now));
        (wanted != self.wanted).then_some(Missing { wanted, shown })
    }

    pub fn want(&mut self, missing: Missing, cx: &mut App) {
        let Missing { wanted, shown } = missing;
        let Some((lookup, _)) = &self.lookup else {
            return;
        };
        // Drawn at another size from now on, or too many to keep.
        let other_size = wanted.side != self.wanted.side;
        if other_size || self.pictures.0.len() > PICTURES {
            let gone = |p: &Picture, _: &mut _| other_size || !shown.contains(p);
            for (_, old) in self.pictures.0.extract_if(gone) {
                if let Some(picture) = old.what {
                    cx.drop_image(picture, None);
                }
            }
        }
        lookup.want(wanted.clone());
        self.wanted = wanted;
    }
}

pub fn logo(id: GroupId) -> Picture {
    match id {
        GroupId::Corporation(id) => Picture::Corporation(id),
        GroupId::Alliance(id) => Picture::Alliance(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_answer_beats_none() {
        let mut answers: Answers<u64, u32> = Answers::default();
        let now = Instant::now();
        assert!(answers.is_due(&1, now));
        answers.keep(1, None);
        assert!(!answers.is_due(&1, now));
        assert!(answers.is_due(&1, now + RETRY * 2));
        answers.keep(1, Some(5));
        assert!(!answers.is_due(&1, now + RETRY * 2));
        answers.keep(1, None);
        assert_eq!(answers.get(1), Some(&5));
    }

    #[test]
    fn wants_only_what_is_shown_and_unknown() {
        let row = |id| crate::map::popup::Row {
            time: 0,
            what: What::Pilot {
                id,
                name: String::new(),
            },
        };
        let popup = Popup {
            time: 0,
            clear: false,
            count: 30,
            rows: vec![row(1), row(2)],
            pilots: (1..=30).collect(),
        };
        let mut known = Known::default();
        known.take(Learnt::Record(1, Some(Stats::default())));
        let flies_for = Affiliation {
            pilot: 1,
            corporation: 70,
            alliance: Some(80),
            faction: None,
        };
        known.take(Learnt::FliesFor(vec![(1, Some(flies_for))]));
        let all = MapSettings::default();
        let wanted = known
            .missing(&[(&popup, false)], &[2, 40], &all, 20)
            .unwrap()
            .wanted;
        assert_eq!(wanted.unasked, [2, 3, 4, 5, 6, 7, 8, 40]);
        assert_eq!((wanted.records.len(), &wanted.pilots), (0, &vec![2]));
        assert_eq!(wanted.groups, [GroupId::Alliance(80)]);
        assert_eq!(wanted.pictures.len(), 3);
        let wanted = known
            .missing(&[(&popup, true)], &[], &all, 20)
            .unwrap()
            .wanted;
        assert_eq!((wanted.records.len(), wanted.unasked.len()), (19, 0));
        // Nothing of what's switched off.
        let off = MapSettings {
            tags: false,
            pictures: false,
            ..MapSettings::default()
        };
        let wanted = known
            .missing(&[(&popup, true)], &[], &off, 20)
            .unwrap()
            .wanted;
        assert!(wanted.records.is_empty() && wanted.pictures.is_empty());
    }
}
