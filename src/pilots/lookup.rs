//! Finds out about the pilots shown now, from a few threads of its own:
//! who they fly for, what zKillboard makes of them, and the pictures.
//!
//! It's told what's wanted each time that changes, and what isn't any
//! more and wasn't asked yet never is. Pilots shown without anybody
//! asking for them have an allowance, so that a busy evening doesn't
//! become hundreds of requests.

use super::ask::{Asker, Memory};
use super::groups::{Group, GroupId, Groups};
use super::pictures::{self, Picture, Pixels};
use super::stats::Stats;
use crate::eve_api::Affiliation;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Requests at the same time, of each kind.
const RECORDS: usize = 2;
const PEOPLE: usize = 2;
const PICTURES: usize = 3;
/// Pilots looked up unasked: so many at once, then one each so often.
const AT_ONCE: u32 = 30;
const ONE_EACH: Duration = Duration::from_secs(120);

/// What's wanted now, the most wanted first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// What zKillboard makes of these.
    pub records: Vec<u64>,
    /// The same, shown without being asked for.
    pub unasked: Vec<u64>,
    /// Who these fly for.
    pub pilots: Vec<u64>,
    pub groups: Vec<GroupId>,
    /// Each with how many pixels a side it's drawn.
    pub pictures: Vec<(Picture, u32)>,
}

/// None: no answer.
pub enum Learnt {
    Record(u64, Option<Stats>),
    FliesFor(Vec<(u64, Option<Affiliation>)>),
    Group(GroupId, Option<Group>),
    /// None as well if the server has no such picture.
    Picture(Picture, u32, Option<Pixels>),
}

pub struct Lookup(Arc<Inner>);

struct Inner {
    queue: Mutex<Queue>,
    changed: Condvar,
    stopped: AtomicBool,
}

#[derive(Default)]
struct Queue {
    wanted: Wanted,
    /// Being asked about.
    records: HashSet<u64>,
    pilots: HashSet<u64>,
    groups: HashSet<GroupId>,
    pictures: HashSet<(Picture, u32)>,
    allowance: Allowance,
}

enum Job {
    Record(u64),
    FliesFor(Vec<u64>),
    Group(GroupId),
    Picture(Picture, u32),
}

struct Allowance {
    left: u32,
    since: Instant,
}

impl Default for Allowance {
    fn default() -> Self {
        Allowance {
            left: AT_ONCE,
            since: Instant::now(),
        }
    }
}

impl Allowance {
    fn take(&mut self, now: Instant) -> bool {
        while self.left < AT_ONCE && now.saturating_duration_since(self.since) >= ONE_EACH {
            self.left += 1;
            self.since += ONE_EACH;
        }
        if self.left == AT_ONCE {
            self.since = now;
        }
        let any = self.left > 0;
        self.left = self.left.saturating_sub(1);
        any
    }
}

impl Queue {
    fn want(&mut self, mut wanted: Wanted) {
        wanted.records.retain(|id| !self.records.contains(id));
        wanted.unasked.retain(|id| !self.records.contains(id));
        wanted.pilots.retain(|id| !self.pilots.contains(id));
        wanted.groups.retain(|id| !self.groups.contains(id));
        wanted.pictures.retain(|id| !self.pictures.contains(id));
        self.wanted = wanted;
    }

    /// `known`: those that needn't be asked about, so count for nothing.
    fn next_record(&mut self, now: Instant, known: impl Fn(u64) -> bool) -> Option<Job> {
        let wanted = &mut self.wanted;
        let id = if !wanted.records.is_empty() {
            wanted.records.remove(0)
        } else if let Some(at) = wanted.unasked.iter().position(|&id| known(id)) {
            wanted.unasked.remove(at)
        } else if !wanted.unasked.is_empty() && self.allowance.take(now) {
            wanted.unasked.remove(0)
        } else {
            return None;
        };
        self.records.insert(id);
        Some(Job::Record(id))
    }

    fn next_person(&mut self) -> Option<Job> {
        if !self.wanted.pilots.is_empty() {
            let pilots = std::mem::take(&mut self.wanted.pilots);
            self.pilots.extend(&pilots);
            return Some(Job::FliesFor(pilots));
        }
        if self.wanted.groups.is_empty() {
            return None;
        }
        let group = self.wanted.groups.remove(0);
        self.groups.insert(group);
        Some(Job::Group(group))
    }

    /// `kept`: those on disk, which don't wait for what's asked for.
    fn next_picture(&mut self, kept: impl Fn(Picture) -> bool) -> Option<Job> {
        let wanted = &mut self.wanted.pictures;
        if wanted.is_empty() {
            return None;
        }
        let at = wanted.iter().position(|&(p, _)| kept(p)).unwrap_or(0);
        let (picture, side) = wanted.remove(at);
        self.pictures.insert((picture, side));
        Some(Job::Picture(picture, side))
    }

    fn done(&mut self, learnt: &Learnt) {
        match learnt {
            Learnt::Record(id, _) => {
                self.records.remove(id);
            }
            Learnt::FliesFor(pilots) => {
                for (id, _) in pilots {
                    self.pilots.remove(id);
                }
            }
            Learnt::Group(id, _) => {
                self.groups.remove(id);
            }
            Learnt::Picture(picture, side, _) => {
                self.pictures.remove(&(*picture, *side));
            }
        }
    }
}

/// Which of the queue's jobs a thread does.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Records,
    People,
    Pictures,
}

impl Lookup {
    /// What's learnt goes to `send`, from any of the threads.
    pub fn start(send: impl Fn(Learnt) + Send + Sync + 'static) -> Lookup {
        let inner = Arc::new(Inner {
            queue: Mutex::default(),
            changed: Condvar::new(),
            stopped: AtomicBool::new(false),
        });
        let send: Arc<dyn Fn(Learnt) + Send + Sync> = Arc::new(send);
        let each = |does, count| std::iter::repeat_n(does, count);
        let all = each(Does::Records, RECORDS)
            .chain(each(Does::People, PEOPLE))
            .chain(each(Does::Pictures, PICTURES));
        for does in all {
            let (inner, send) = (inner.clone(), send.clone());
            let job = move || inner.work(does, &*send);
            if let Err(e) = std::thread::Builder::new().name("lookup".into()).spawn(job) {
                eprintln!("Map: couldn't start looking pilots up: {e}");
            }
        }
        Lookup(inner)
    }

    /// Want these from now on, instead of what was wanted before.
    pub fn want(&self, wanted: Wanted) {
        self.0.queue.lock().unwrap().want(wanted);
        self.0.changed.notify_all();
    }
}

impl Drop for Lookup {
    fn drop(&mut self) {
        // With the lock, or a thread about to wait would miss it.
        let _queue = self.0.queue.lock();
        self.0.stopped.store(true, Ordering::Relaxed);
        self.0.changed.notify_all();
    }
}

impl Inner {
    fn work(&self, does: Does, send: &dyn Fn(Learnt)) {
        let ask = Asker::new(&self.stopped);
        if does == Does::Pictures {
            static TIDY: std::sync::Once = std::sync::Once::new();
            TIDY.call_once(pictures::tidy);
        }
        let mut unsaved = false;
        loop {
            let job = match self.next(does, false) {
                Some(job) => Some(job),
                None => {
                    if std::mem::take(&mut unsaved) {
                        save(does);
                    }
                    self.next(does, true)
                }
            };
            let Some(job) = job else { return };
            let learnt = match job {
                Job::Record(id) => Learnt::Record(id, ask.stats(id)),
                Job::FliesFor(pilots) => {
                    let answer = || Some(ask.api.affiliations(&pilots)).filter(|a| !a.is_empty());
                    let again = |some: &[u64]| {
                        let may = !ask.is_stopped() && ask.api.quiet_for().is_none();
                        let answer = may.then(|| ask.api.affiliations(some));
                        answer.filter(|a| !a.is_empty())
                    };
                    let found = ask.insist(answer);
                    let found = found.unwrap_or_else(|| without_the_refused(&pilots, &again));
                    let each = |id| (id, found.get(&id).copied());
                    Learnt::FliesFor(pilots.into_iter().map(each).collect())
                }
                Job::Group(id) => Learnt::Group(id, Groups::shared().get(id, &ask)),
                Job::Picture(picture, side) => {
                    Learnt::Picture(picture, side, picture.load(side, &ask))
                }
            };
            unsaved = true;
            self.queue.lock().unwrap().done(&learnt);
            if ask.is_stopped() {
                save(does);
                return;
            }
            send(learnt);
        }
    }

    /// The next job, waiting for one with `wait`. None: there's none, or
    /// it's over.
    fn next(&self, does: Does, wait: bool) -> Option<Job> {
        let memory = Memory::shared();
        let mut queue = self.queue.lock().unwrap();
        while !self.stopped.load(Ordering::Relaxed) {
            let job = match does {
                Does::Records => queue.next_record(Instant::now(), |id| {
                    memory.stats(id, super::now()).is_some()
                }),
                Does::People => queue.next_person(),
                Does::Pictures => queue.next_picture(Picture::is_kept),
            };
            if job.is_some() || !wait {
                return job;
            }
            // Those waiting for the allowance may get some meanwhile.
            let allowed = does == Does::Records && !queue.wanted.unasked.is_empty();
            queue = match allowed {
                true => self.changed.wait_timeout(queue, ONE_EACH).unwrap().0,
                false => self.changed.wait(queue).unwrap(),
            };
        }
        None
    }
}

/// Ask about the halves of a list that was refused, and so on: ESI takes
/// none of it for a single pilot it doesn't know. Not when both halves
/// fail: that's the server.
fn without_the_refused<T>(
    pilots: &[u64],
    ask: &impl Fn(&[u64]) -> Option<HashMap<u64, T>>,
) -> HashMap<u64, T> {
    if pilots.len() < 2 {
        return HashMap::new();
    }
    let (a, b) = pilots.split_at(pilots.len() / 2);
    let (mut found, refused) = match (ask(a), ask(b)) {
        (Some(found), None) => (found, b),
        (None, Some(found)) => (found, a),
        (Some(mut found), Some(more)) => {
            found.extend(more);
            return found;
        }
        (None, None) => return HashMap::new(),
    };
    found.extend(without_the_refused(refused, ask));
    found
}

fn save(does: Does) {
    match does {
        Does::Records => Memory::shared().save(),
        Does::People => Groups::shared().save(),
        Does::Pictures => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(job: Option<Job>) -> Option<u64> {
        match job? {
            Job::Record(id) => Some(id),
            _ => None,
        }
    }

    #[test]
    fn asks_about_each_once_and_only_while_wanted() {
        let mut queue = Queue::default();
        let now = Instant::now();
        let want = |records: &[u64]| Wanted {
            records: records.to_vec(),
            ..Default::default()
        };
        queue.want(want(&[1, 2]));
        assert_eq!(record(queue.next_record(now, |_| false)), Some(1));
        // 1 is being asked about, 2 isn't wanted any more.
        queue.want(want(&[1, 3]));
        assert_eq!(record(queue.next_record(now, |_| false)), Some(3));
        assert_eq!(record(queue.next_record(now, |_| false)), None);
        // No answer: it may be asked again.
        queue.done(&Learnt::Record(1, None));
        queue.want(want(&[1]));
        assert_eq!(record(queue.next_record(now, |_| false)), Some(1));
    }

    #[test]
    fn pictures_on_disk_come_first() {
        let mut queue = Queue::default();
        let wanted = |ids: &[u32]| Wanted {
            pictures: ids.iter().map(|id| (Picture::Item(*id), 32)).collect(),
            ..Default::default()
        };
        let next = |queue: &mut Queue| match queue.next_picture(|p| p == Picture::Item(3)) {
            Some(Job::Picture(Picture::Item(id), 32)) => Some(id),
            _ => None,
        };
        queue.want(wanted(&[1, 2, 3]));
        assert_eq!(next(&mut queue), Some(3));
        assert_eq!(next(&mut queue), Some(1));
        // Scrolled on: 2 isn't asked for any more, 1 still is.
        queue.want(wanted(&[1, 4]));
        assert_eq!(next(&mut queue), Some(4));
        assert_eq!(next(&mut queue), None);
    }

    #[test]
    fn one_refused_pilot_costs_only_itself() {
        let asked = std::cell::Cell::new(0);
        let esi = |down: bool| {
            let asked = &asked;
            move |ids: &[u64]| {
                asked.set(asked.get() + 1);
                let fine = !down && !ids.contains(&7);
                fine.then(|| ids.iter().map(|&id| (id, ())).collect::<HashMap<_, _>>())
            }
        };
        let pilots: Vec<u64> = (1..=20).collect();
        let found = without_the_refused(&pilots, &esi(false));
        assert!(found.len() == 19 && !found.contains_key(&7));
        assert!(asked.replace(0) <= 10);
        assert!(without_the_refused(&pilots, &esi(true)).is_empty());
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn unasked_ones_have_an_allowance() {
        let mut queue = Queue::default();
        let now = Instant::now();
        let many: Vec<u64> = (0..1000).collect();
        queue.want(Wanted {
            unasked: many.clone(),
            ..Default::default()
        });
        let mut take = |now| {
            let mut taken = 0;
            while queue.next_record(now, |id| id == 999).is_some() {
                taken += 1;
            }
            taken
        };
        // The one that's known isn't asked about.
        assert_eq!(take(now), AT_ONCE + 1);
        assert_eq!(take(now), 0);
        assert_eq!(take(now + ONE_EACH * 3), 3);
        // Four hours of it.
        let hours: u32 = (1..=240)
            .map(|m| take(now + ONE_EACH * 3 + Duration::from_secs(60) * m))
            .sum();
        assert_eq!(hours, 120);
        // Pointing at one asks whatever was asked before.
        queue.want(Wanted {
            records: vec![5000],
            ..Default::default()
        });
        assert_eq!(record(queue.next_record(now, |_| false)), Some(5000));
    }
}
