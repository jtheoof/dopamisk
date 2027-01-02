//! What was found out about the pilots shown, on the map or in a
//! notification, and asking for the rest (see `crate::pilots::lookup`).
//! One for all who show them: what one had asked, the others know. The
//! pictures of items come from here as well.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{Context, EventEmitter, RenderImage, Task};

use crate::config::MapSettings;
use crate::eve_api::Affiliation;
use crate::intel::popup::{Popup, What};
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
/// The most pictures kept: past that, the oldest of those that aren't shown
/// go, down to half. One of 32 pixels a side is 4 KB. The largest are the logos on
/// the map, up to 144 pixels on a screen at 200%: 140 KB for all three sizes of
/// one, and there are some 150 holders in New Eden.
const PICTURES: usize = 2000;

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

/// Who shows pilots. What's wanted by the first is asked first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Viewer {
    Notifications,
    Map,
    /// An Intel window, by its number, and the row that's open in it. The
    /// map's list has 0.
    Intel(u32),
    IntelOpen(u32),
    Assets,
    /// The accounts and characters whose EVE settings are shown.
    EveSettings,
    /// The character picked in Characters.
    Characters,
    /// The drones there.
    Drones,
    /// What's searched for there, after all that's in sight.
    IntelSearch(u32),
    /// The characters settings are copied to.
    Sync,
    /// The menus with the characters a route is for.
    Routes,
    /// My characters' portraits on the map.
    MapFaces,
    /// What's mined at the sites there.
    MapOres,
    /// The logos of who holds the systems there.
    MapHolders,
    /// That of who holds the system its card is about.
    MapCard,
    /// Theirs on the way to what a notification is about.
    NotificationFaces,
    /// Whose holds are nearly full, what they fly and what's in them.
    NotificationHolds,
    /// Who of mine is held, and the ships.
    NotificationTackled,
    /// The same in the Mining window.
    Mining,
    /// The ships of a tackle in the Intel Scanner.
    Scanner,
    /// What EVE's notifications are about, and whom they were told.
    EveNotifications,
    /// The player's own characters and corporations there: never what a
    /// project is about, as pictures are kept on the disk.
    Opportunities,
    /// The player's own characters there, never whoever a contract is with, and
    /// what's in one as [`Picture::Private`]: pictures are kept on the disk.
    Contracts,
}

/// Pictures came while [`Viewer::Assets`] shows any. Those who observe
/// [`Known`] only hear of it if it's one of theirs.
pub struct OfAssets;

impl EventEmitter<OfAssets> for Known {}

/// What to look up now for one of them, and the pictures it has on
/// screen.
#[derive(Debug, Default, PartialEq)]
pub struct Missing {
    wanted: Wanted,
    shown: Vec<(Picture, u32)>,
    /// How many pixels a side its pictures have.
    side: u32,
}

fn add<T: PartialEq>(to: &mut Vec<T>, what: T) {
    if !to.contains(&what) {
        to.push(what);
    }
}

/// What there is of a picture.
pub enum Drawn {
    /// Not answered yet.
    Waiting,
    Nothing,
    There(Arc<RenderImage>),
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
    pictures: Answers<(Picture, u32), Arc<RenderImage>>,
    /// Those who show any now.
    viewers: BTreeMap<Viewer, Missing>,
    /// How big their pictures were before, to show until those of the new
    /// size are there.
    sides_before: BTreeMap<Viewer, u32>,
    /// From the first time on: its allowance must last, whoever comes and
    /// goes, and with nothing wanted it sleeps.
    lookup: Option<(Lookup, Task<()>)>,
}

impl Known {
    /// `viewer` shows pilots from now on.
    pub fn open(&mut self, viewer: Viewer, cx: &mut Context<Self>) {
        self.viewers.entry(viewer).or_default();
        if self.lookup.is_some() {
            return;
        }
        let (sender, mut learnt) = futures::channel::mpsc::unbounded();
        let lookup = Lookup::start(move |learnt| {
            let _ = sender.unbounded_send(learnt);
        });
        let task = cx.spawn(async move |this, cx| {
            while let Some(first) = learnt.next().await {
                // All there is at once: one redraw.
                let more = std::iter::from_fn(|| learnt.try_recv().ok());
                let all: Vec<Learnt> = std::iter::once(first).chain(more).collect();
                let taken = this.update(cx, |known, cx| {
                    let is_picture = |l: &Learnt| matches!(l, Learnt::Picture(..));
                    if known.viewers.contains_key(&Viewer::Assets) && all.iter().any(is_picture) {
                        cx.emit(OfAssets);
                    }
                    if !all.iter().all(|l| known.is_of_assets(l)) {
                        cx.notify();
                    }
                    all.into_iter().for_each(|learnt| known.take(learnt));
                });
                if taken.is_err() {
                    break;
                }
            }
        });
        self.lookup = Some((lookup, task));
    }

    /// `viewer` doesn't show any more.
    pub fn close(&mut self, viewer: Viewer) {
        if self.viewers.remove(&viewer).is_some() {
            self.ask();
        }
    }

    /// Whether it's a picture that nobody else shows.
    fn is_of_assets(&self, learnt: &Learnt) -> bool {
        let Learnt::Picture(picture, side, _) = learnt else {
            return false;
        };
        let mut others = self.viewers.iter().filter(|(v, _)| **v != Viewer::Assets);
        !others.any(|(_, v)| v.shown.contains(&(*picture, *side)))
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
            Learnt::Picture(picture, side, pixels) => {
                let drawn = pixels.and_then(|p| {
                    let picture = image::RgbaImage::from_raw(p.side, p.side, p.bytes)?;
                    Some(Arc::new(RenderImage::new([image::Frame::new(picture)])))
                });
                self.pictures.keep((picture, side), drawn);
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

    /// The corporation a pilot flies for, and the alliance it's in.
    pub fn flies_for(&self, pilot: u64) -> Option<(GroupId, Option<GroupId>)> {
        let flies_for = self.flies_for.get(pilot)?;
        let corporation = GroupId::Corporation(flies_for.corporation);
        Some((corporation, flies_for.alliance.map(GroupId::Alliance)))
    }

    /// Whether all was answered about who a pilot flies for, if only that
    /// it can't be had.
    pub fn is_settled(&self, pilot: u64) -> bool {
        match self.flies_for(pilot) {
            Some((corporation, alliance)) => {
                self.is_answered(corporation) && alliance.is_none_or(|a| self.is_answered(a))
            }
            None => self.flies_for.0.contains_key(&pilot),
        }
    }

    pub fn corporation(&self, pilot: u64) -> Option<&Group> {
        let flies_for = self.flies_for.get(pilot)?;
        self.group(GroupId::Corporation(flies_for.corporation))
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(id)
    }

    /// Whether that was answered, if only that it can't be had.
    pub fn is_answered(&self, id: GroupId) -> bool {
        self.groups.0.contains_key(&id)
    }

    /// How many corporations and alliances were: another number says that
    /// there may be news.
    pub fn answered(&self) -> usize {
        self.groups.0.len()
    }

    /// As big as `viewer` draws them.
    pub fn picture(&self, viewer: Viewer, picture: Picture) -> Option<Arc<RenderImage>> {
        let side = self.viewers.get(&viewer)?.side;
        let before = || {
            let side = *self.sides_before.get(&viewer)?;
            self.pictures.get((picture, side))
        };
        (self.pictures.get((picture, side)))
            .or_else(before)
            .cloned()
    }

    pub fn drawn(&self, picture: Picture, side: u32) -> Drawn {
        match self.pictures.0.get(&(picture, side)).map(|a| &a.what) {
            None => Drawn::Waiting,
            Some(None) => Drawn::Nothing,
            Some(Some(picture)) => Drawn::There(picture.clone()),
        }
    }

    /// What's missing of the popups that `viewer` shows, each with whether
    /// somebody asked for it, and of the pilots whose tag alone is. None
    /// if that's what is asked for already.
    pub fn missing(
        &self,
        viewer: Viewer,
        popups: &[(&Popup, bool)],
        tagged: &[u64],
        settings: &MapSettings,
        side: u32,
    ) -> Option<Missing> {
        let now = Instant::now();
        let mut wanted = Wanted::default();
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
                    add(&mut wanted.pictures, (Picture::Pilot(id), side));
                }
                let Some(flag) = self.flag(id) else { continue };
                add(&mut wanted.groups, flag);
                if settings.pictures {
                    add(&mut wanted.pictures, (logo(flag), side));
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
                let ship = match &row.what {
                    What::Ship { ship, .. } | What::Lost { ship, .. } => Some(*ship),
                    What::Pilot { ship, .. } => ship.map(|s| s.ship),
                    _ => None,
                };
                if let (Some(ship), true) = (ship, settings.pictures) {
                    add(&mut wanted.pictures, (Picture::Item(ship), side));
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
        self.but_what_is_known(viewer, wanted, side)
    }

    /// The same of pictures, the most wanted first, and for the pilots among
    /// them also who they fly for: both logos and names.
    pub fn missing_with_logos(
        &self,
        viewer: Viewer,
        pictures: impl IntoIterator<Item = Picture>,
        side: u32,
    ) -> Option<Missing> {
        let now = Instant::now();
        let mut wanted = Wanted::default();
        for picture in pictures {
            add(&mut wanted.pictures, (picture, side));
            let Picture::Pilot(id) = picture else {
                continue;
            };
            if self.flies_for.is_due(&id, now) {
                add(&mut wanted.pilots, id);
            }
            let Some((corporation, alliance)) = self.flies_for(id) else {
                continue;
            };
            for group in std::iter::once(corporation).chain(alliance) {
                if self.groups.is_due(&group, now) {
                    add(&mut wanted.groups, group);
                }
                add(&mut wanted.pictures, (logo(group), side));
            }
        }
        self.but_what_is_known(viewer, wanted, side)
    }

    /// The same of the names of corporations and alliances alone, the most
    /// wanted first.
    pub fn missing_groups(
        &self,
        viewer: Viewer,
        groups: impl IntoIterator<Item = GroupId>,
    ) -> Option<Missing> {
        self.missing_groups_and_pictures(viewer, groups, Vec::new())
    }

    /// The same, and of pictures.
    pub fn missing_groups_and_pictures(
        &self,
        viewer: Viewer,
        groups: impl IntoIterator<Item = GroupId>,
        pictures: Vec<(Picture, u32)>,
    ) -> Option<Missing> {
        let now = Instant::now();
        let mut wanted = Wanted {
            pictures,
            ..Default::default()
        };
        let due = |id: &GroupId| self.groups.is_due(id, now);
        wanted.groups = groups.into_iter().filter(due).collect();
        self.but_what_is_known(viewer, wanted, 0)
    }

    /// The same of pictures alone, the most wanted first.
    pub fn missing_pictures(
        &self,
        viewer: Viewer,
        pictures: Vec<(Picture, u32)>,
    ) -> Option<Missing> {
        let wanted = Wanted {
            pictures,
            ..Default::default()
        };
        self.but_what_is_known(viewer, wanted, 0)
    }

    /// `wanted` has all the pictures shown.
    fn but_what_is_known(&self, viewer: Viewer, mut wanted: Wanted, side: u32) -> Option<Missing> {
        let now = Instant::now();
        let shown = wanted.pictures.clone();
        (wanted.pictures).retain(|p| self.pictures.is_due(p, now));
        let missing = Missing {
            wanted,
            shown,
            side,
        };
        (self.viewers.get(&viewer) != Some(&missing)).then_some(missing)
    }

    /// Have it looked up for `viewer`, instead of what was before.
    pub fn want(&mut self, viewer: Viewer, missing: Missing, cx: &mut Context<Self>) {
        // It closed meanwhile.
        let Some(now) = self.viewers.get_mut(&viewer) else {
            return;
        };
        // Those there already are drawn at this size from now on.
        if now.side != missing.side {
            self.sides_before.insert(viewer, now.side);
            cx.notify();
        }
        *now = missing;
        if self.pictures.0.len() > PICTURES {
            for picture in self.drop_oldest(PICTURES / 2) {
                cx.drop_image(picture, None);
            }
        }
        self.ask();
    }

    /// Forget the oldest pictures but `left`, and never one that's shown.
    fn drop_oldest(&mut self, left: usize) -> Vec<Arc<RenderImage>> {
        let shown = |p: &(Picture, u32)| self.viewers.values().any(|v| v.shown.contains(p));
        let all = self.pictures.0.iter().filter(|(p, _)| !shown(p));
        let mut all: Vec<_> = all.map(|(p, answer)| (answer.at, *p)).collect();
        all.sort_unstable_by_key(|(at, _)| *at);
        all.truncate(self.pictures.0.len().saturating_sub(left));
        let gone = all
            .into_iter()
            .filter_map(|(_, p)| self.pictures.0.remove(&p));
        gone.filter_map(|answer| answer.what).collect()
    }

    fn ask(&self) {
        if let Some((lookup, _)) = &self.lookup {
            lookup.want(self.all_wanted());
        }
    }

    /// What all of them want, without what one was told since.
    fn all_wanted(&self) -> Wanted {
        let now = Instant::now();
        fn add<T: PartialEq + Copy>(to: &mut Vec<T>, from: &[T], is_due: impl Fn(&T) -> bool) {
            for what in from {
                if is_due(what) && !to.contains(what) {
                    to.push(*what);
                }
            }
        }
        let mut all = Wanted::default();
        for Missing { wanted, .. } in self.viewers.values() {
            let record = |id: &u64| self.records.is_due(id, now);
            add(&mut all.records, &wanted.records, record);
            add(&mut all.unasked, &wanted.unasked, record);
            add(&mut all.pilots, &wanted.pilots, |id| {
                self.flies_for.is_due(id, now)
            });
            add(&mut all.groups, &wanted.groups, |id| {
                self.groups.is_due(id, now)
            });
            add(&mut all.pictures, &wanted.pictures, |p| {
                self.pictures.is_due(p, now)
            });
        }
        all.unasked.retain(|id| !all.records.contains(id));
        all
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

    /// The map and a notification show the same pilots.
    #[test]
    fn a_pilot_is_asked_about_once() {
        let mut known = Known::default();
        let shows = |records: &[u64], unasked: &[u64], pictures: &[(Picture, u32)]| Missing {
            wanted: Wanted {
                records: records.to_vec(),
                unasked: unasked.to_vec(),
                pictures: pictures.to_vec(),
                ..Default::default()
            },
            shown: pictures.to_vec(),
            side: 20,
        };
        let portrait = (Picture::Pilot(1), 20);
        (known.viewers).insert(Viewer::Map, shows(&[2], &[1, 3], &[portrait]));
        (known.viewers).insert(Viewer::Notifications, shows(&[], &[1, 2], &[portrait]));
        let all = known.all_wanted();
        // 2 was asked for: it doesn't count as unasked as well.
        assert_eq!((all.records, all.unasked), (vec![2], vec![1, 3]));
        assert_eq!(all.pictures, [portrait]);
        // Told to one, known to both, before either draws again.
        known.take(Learnt::Record(1, None));
        assert_eq!(known.all_wanted().unasked, [3]);
        known.close(Viewer::Map);
        assert_eq!(known.all_wanted().records, [] as [u64; 0]);
        assert_eq!(known.all_wanted().unasked, [2]);
    }

    #[test]
    fn the_oldest_pictures_go_first_but_none_that_is_shown() {
        let mut known = Known::default();
        let picture = |id| (Picture::Item(id), 32);
        let first = Instant::now();
        for id in 0..10 {
            let at = first + Duration::from_secs(id.into());
            let answer = Answer { what: None, at };
            known.pictures.0.insert(picture(id), answer);
        }
        let shown = Missing {
            shown: vec![picture(1), picture(9)],
            ..Missing::default()
        };
        known.viewers.insert(Viewer::Assets, shown);
        known.drop_oldest(5);
        let mut left: Vec<u32> = (0..10)
            .filter(|id| known.pictures.0.contains_key(&picture(*id)))
            .collect();
        left.sort();
        assert_eq!(left, [1, 6, 7, 8, 9]);
    }

    #[test]
    fn pictures_of_assets_are_no_news_to_others() {
        let mut known = Known::default();
        let (rifter, shared) = ((Picture::Item(587), 32), (Picture::Item(588), 32));
        known.viewers.insert(Viewer::Map, Missing::default());
        known.viewers.insert(Viewer::Assets, Missing::default());
        let missing = known.missing_pictures(Viewer::Assets, vec![rifter, shared]);
        let missing = missing.unwrap();
        assert_eq!(missing.wanted.pictures, [rifter, shared]);
        known.viewers.insert(Viewer::Assets, missing);
        // It's being asked for already.
        let again = known.missing_pictures(Viewer::Assets, vec![rifter, shared]);
        assert!(again.is_none());
        known.viewers.get_mut(&Viewer::Map).unwrap().shown = vec![shared];
        let came = |(picture, side)| Learnt::Picture(picture, side, None);
        assert!(known.is_of_assets(&came(rifter)) && !known.is_of_assets(&came(shared)));
        assert!(!known.is_of_assets(&Learnt::Record(1, None)));
        // There's none of it: that's not the same as waiting for it.
        assert!(matches!(known.drawn(rifter.0, 32), Drawn::Waiting));
        known.take(came(rifter));
        assert!(matches!(known.drawn(rifter.0, 32), Drawn::Nothing));
        assert!(matches!(known.drawn(rifter.0, 64), Drawn::Waiting));
        assert_eq!(known.all_wanted().pictures, [shared]);
    }

    #[test]
    fn logos_are_wanted_once_it_is_known_whose() {
        let mut known = Known::default();
        let named = [Picture::Pilot(1), Picture::Item(587), Picture::Pilot(1)];
        let wanted = |known: &Known| {
            let missing = known.missing_with_logos(Viewer::Intel(1), named, 28);
            missing.unwrap().wanted
        };
        let first = wanted(&known);
        assert_eq!((first.pilots, first.groups.len()), (vec![1], 0));
        assert_eq!(first.pictures, [(named[0], 28), (named[1], 28)]);
        let flies_for = Affiliation {
            pilot: 1,
            corporation: 70,
            alliance: Some(80),
            faction: None,
        };
        known.take(Learnt::FliesFor(vec![(1, Some(flies_for))]));
        let then = wanted(&known);
        let both = [GroupId::Corporation(70), GroupId::Alliance(80)];
        assert!(then.pilots.is_empty() && then.records.is_empty());
        assert_eq!(then.groups, both);
        for group in both {
            assert!(then.pictures.contains(&(logo(group), 28)));
        }
        // No answer settles it as well.
        known.take(Learnt::Group(both[1], None));
        assert!(!known.is_settled(1) && !known.is_settled(2));
        known.take(Learnt::Group(both[0], None));
        known.take(Learnt::FliesFor(vec![(2, None)]));
        assert!(known.is_settled(1) && known.is_settled(2));
    }

    #[test]
    fn names_that_are_known_are_not_asked_for() {
        let mut known = Known::default();
        let all = [GroupId::Alliance(80), GroupId::Corporation(70)];
        let wanted = |known: &Known| {
            let missing = known.missing_groups(Viewer::IntelSearch(1), all);
            missing.map(|m| m.wanted.groups).unwrap_or_default()
        };
        assert_eq!(wanted(&known), all);
        known.take(Learnt::Group(all[0], None));
        assert!(known.is_answered(all[0]) && !known.is_answered(all[1]));
        assert_eq!((wanted(&known), known.answered()), (vec![all[1]], 1));
    }

    #[test]
    fn pictures_stay_while_those_of_another_size_come() {
        let mut known = Known::default();
        let (rifter, viewer) = (Picture::Item(587), Viewer::Intel(1));
        let sized = |side| Missing {
            side,
            ..Missing::default()
        };
        let pixels = |side: u32| crate::pilots::pictures::Pixels {
            side,
            bytes: vec![0; (side * side * 4) as usize],
        };
        known.viewers.insert(viewer, sized(28));
        known.take(Learnt::Picture(rifter, 28, Some(pixels(28))));
        let big = known.picture(viewer, rifter).unwrap();
        known.viewers.insert(viewer, sized(20));
        assert!(known.picture(viewer, rifter).is_none());
        known.sides_before.insert(viewer, 28);
        assert!(Arc::ptr_eq(&known.picture(viewer, rifter).unwrap(), &big));
        known.take(Learnt::Picture(rifter, 20, Some(pixels(20))));
        assert!(!Arc::ptr_eq(&known.picture(viewer, rifter).unwrap(), &big));
    }

    #[test]
    fn wants_only_what_is_shown_and_unknown() {
        let row = |id| crate::intel::popup::Row {
            time: 0,
            from: None,
            what: What::Pilot {
                id,
                name: String::new(),
                ship: None,
            },
        };
        let popup = Popup {
            time: 0,
            clear: false,
            crowd: Default::default(),
            rows: vec![row(1), row(2)],
            pilots: (1..=30).collect(),
            friends: Vec::new(),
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
            .missing(Viewer::Map, &[(&popup, false)], &[2, 40], &all, 20)
            .unwrap()
            .wanted;
        assert_eq!(wanted.unasked, [2, 3, 4, 5, 6, 7, 8, 40]);
        assert_eq!((wanted.records.len(), &wanted.pilots), (0, &vec![2]));
        assert_eq!(wanted.groups, [GroupId::Alliance(80)]);
        assert_eq!(wanted.pictures.len(), 3);
        let wanted = known
            .missing(Viewer::Map, &[(&popup, true)], &[], &all, 20)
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
            .missing(Viewer::Map, &[(&popup, true)], &[], &off, 20)
            .unwrap()
            .wanted;
        assert!(wanted.records.is_empty() && wanted.pictures.is_empty());
    }
}
