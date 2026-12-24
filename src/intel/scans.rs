//! The scans linked in the intel channels: each is read once, a few at the
//! same time, on threads of their own, so that intel never waits for a
//! website. Strangers write the links: only so many are read in a while.

use crate::dscan_site::{self, Link, Scan, Site};
use crate::source::ask::{Failed, Trouble};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

/// Read at the same time.
const PARALLEL: usize = 2;
/// The most read, in so many seconds, and the most that wait for it: those
/// linked last are read first.
const MOST: usize = 30;
const WHILE: i64 = 600;
/// And of one author's, who could use them all up otherwise.
const EACH: usize = 5;
/// The most remembered.
const KEPT: usize = 200;
/// One that couldn't be read is asked for again after so many seconds, if
/// it's linked again, and a website that has trouble is left alone for as
/// long, or for as long as it says, an hour at most.
const AGAIN: i64 = 60;
const LONGEST_WAIT: i64 = 3600;

type Answer = (Link, Result<Scan, Failed>);

pub struct Scans {
    read: fn(&Link) -> Result<Scan, Failed>,
    /// And when it was linked last.
    known: HashMap<Link, (Arc<Scan>, i64)>,
    /// When the others were asked for.
    asked: HashMap<Link, i64>,
    /// Those to read and who linked them, the last linked last.
    waiting: Vec<(Link, String)>,
    reading: usize,
    send: mpsc::Sender<Answer>,
    answers: mpsc::Receiver<Answer>,
    /// Until when a website is left alone.
    quiet: HashMap<Site, i64>,
    /// When counting began, and how many were read since, in all and of each
    /// author's.
    since: i64,
    used: usize,
    used_by: HashMap<String, usize>,
}

impl Default for Scans {
    fn default() -> Self {
        Scans::reading(dscan_site::read)
    }
}

impl Scans {
    /// With another way to read them, for tests.
    pub fn reading(read: fn(&Link) -> Result<Scan, Failed>) -> Self {
        let (send, answers) = mpsc::channel();
        Scans {
            read,
            known: HashMap::new(),
            asked: HashMap::new(),
            waiting: Vec::new(),
            reading: 0,
            send,
            answers,
            quiet: HashMap::new(),
            since: 0,
            used: 0,
            used_by: HashMap::new(),
        }
    }

    /// What's in a scan that `author` linked, if it was read. If not, it will
    /// be: `poll` has it then.
    pub fn get(&mut self, link: &Link, author: &str, now: i64) -> Option<Arc<Scan>> {
        if let Some((scan, last)) = self.known.get_mut(link) {
            *last = now;
            return Some(scan.clone());
        }
        let asked = self.asked.get(link);
        if asked.is_none_or(|asked| now - asked >= AGAIN) && !self.waits(link) {
            self.asked.insert(link.clone(), now);
            self.waiting.push((link.clone(), author.to_string()));
            let theirs = |(_, by): &&(Link, String)| by == author;
            let extra = if self.waiting.iter().filter(theirs).count() > EACH {
                self.waiting.iter().position(|w| theirs(&w))
            } else {
                (self.waiting.len() > MOST).then_some(0)
            };
            if let Some(extra) = extra {
                let (oldest, _) = self.waiting.remove(extra);
                self.asked.remove(&oldest);
            }
        }
        None
    }

    fn waits(&self, link: &Link) -> bool {
        self.waiting.iter().any(|(l, _)| l == link)
    }

    /// The scans read since, once each. Call it now and then: it goes on with
    /// those that wait.
    pub fn poll(&mut self, now: i64) -> Vec<(Link, Arc<Scan>)> {
        let mut read = Vec::new();
        while let Ok((link, answer)) = self.answers.try_recv() {
            self.reading -= 1;
            match answer {
                Ok(scan) => {
                    let scan = Arc::new(scan);
                    self.asked.remove(&link);
                    self.known.insert(link.clone(), (scan.clone(), now));
                    read.push((link, scan));
                }
                Err(failed) => self.failed(&link, &failed, now),
            }
        }
        while self.known.len() > KEPT {
            let oldest = self.known.iter().min_by_key(|(_, (_, last))| *last);
            let Some(oldest) = oldest.map(|(link, _)| link.clone()) else {
                break;
            };
            self.known.remove(&oldest);
        }
        let waiting = &self.waiting;
        self.asked.retain(|link, asked| {
            now - *asked < LONGEST_WAIT.max(WHILE) || waiting.iter().any(|(l, _)| l == link)
        });
        self.start(now);
        read
    }

    fn failed(&mut self, link: &Link, failed: &Failed, now: i64) {
        // Without the ID: whoever has it sees the scan.
        let site = link.site;
        eprintln!("Intel: no scan from {}: {}", site.name(), failed.trouble);
        // One that refuses a scan may still show others.
        let busy = match failed.trouble {
            Trouble::NoAnswer => true,
            Trouble::Says(status) => status == 429 || status >= 500,
            _ => false,
        };
        if busy {
            let wait = failed.wait.unwrap_or(AGAIN).clamp(AGAIN, LONGEST_WAIT);
            self.quiet.insert(site, now + wait);
        }
    }

    fn start(&mut self, now: i64) {
        if now - self.since >= WHILE || now < self.since {
            (self.since, self.used) = (now, 0);
            self.used_by.clear();
        }
        while self.reading < PARALLEL && self.used < MOST {
            let quiet = |site| self.quiet.get(&site).is_some_and(|until| now < *until);
            let had = |by| self.used_by.get(by).is_some_and(|used| *used >= EACH);
            let next = (self.waiting.iter()).rposition(|(link, by)| !quiet(link.site) && !had(by));
            let Some(next) = next else {
                return;
            };
            let (link, by) = self.waiting.remove(next);
            let (read, send) = (self.read, self.send.clone());
            let spawned = std::thread::Builder::new()
                .name("shared-scan".into())
                .spawn(move || {
                    let answer = read(&link);
                    let _ = send.send((link, answer));
                });
            if let Err(e) = spawned {
                eprintln!("Intel: couldn't read a scan: {e}");
                return;
            }
            self.reading += 1;
            self.used += 1;
            *self.used_by.entry(by).or_default() += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const NOW: i64 = 1_000_000;

    fn link(n: usize) -> Link {
        Link::said(&format!("https://dscan.info/v/{n:012x}")).unwrap()
    }

    /// As many ships as the ID says; none answers for 13, 14 is gone
    /// and 15 refused.
    fn read(link: &Link) -> Result<Scan, Failed> {
        let trouble = |trouble| {
            Err(Failed {
                trouble,
                wait: None,
            })
        };
        let id = link.url().rsplit('/').next().map(String::from).unwrap();
        match u32::from_str_radix(&id, 16).unwrap() {
            13 => trouble(Trouble::NoAnswer),
            14 => trouble(Trouble::Says(404)),
            15 => trouble(Trouble::Key),
            others => Ok(Scan {
                ships: vec![],
                others,
            }),
        }
    }

    /// Poll until nothing is being read: how many ships each had.
    fn settle(scans: &mut Scans, now: i64) -> Vec<u32> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut all = Vec::new();
        loop {
            all.extend(scans.poll(now).into_iter().map(|(_, scan)| scan.others));
            if scans.reading == 0 || Instant::now() > end {
                all.sort_unstable();
                return all;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn each_is_read_once() {
        let mut scans = Scans::reading(read);
        assert_eq!(scans.get(&link(3), "Scout", NOW), None);
        assert_eq!(scans.get(&link(3), "Scout", NOW), None);
        assert_eq!(scans.get(&link(5), "Scout", NOW), None);
        assert_eq!(settle(&mut scans, NOW), [3, 5]);
        assert_eq!(scans.used, 2);
        assert_eq!(scans.get(&link(3), "Scout", NOW + 1).unwrap().others, 3);
        assert!(settle(&mut scans, NOW + 1).is_empty());
        assert_eq!(scans.used, 2);
    }

    #[test]
    fn a_flood_of_links_reads_the_last_few() {
        let mut scans = Scans::reading(read);
        for n in 100..200 {
            scans.get(&link(n), &n.to_string(), NOW);
        }
        let last: Vec<u32> = (170..200).collect();
        assert_eq!(settle(&mut scans, NOW), last);
        scans.get(&link(300), "Scout", NOW + 1);
        assert!(settle(&mut scans, NOW + 1).is_empty(), "enough for now");
        assert_eq!(settle(&mut scans, NOW + WHILE), [300]);
        for n in 1000..1000 + KEPT {
            scans
                .known
                .insert(link(n), (Arc::new(read(&link(1)).unwrap()), NOW + n as i64));
        }
        scans.poll(NOW + WHILE);
        assert_eq!(scans.known.len(), KEPT);
    }

    #[test]
    fn nobody_uses_up_the_reads_of_others() {
        let mut scans = Scans::reading(read);
        for n in 100..150 {
            scans.get(&link(n), "Flooder", NOW);
        }
        scans.get(&link(3), "Scout", NOW);
        assert_eq!(settle(&mut scans, NOW), [3, 145, 146, 147, 148, 149]);
        scans.get(&link(200), "Flooder", NOW + 1);
        scans.get(&link(4), "Scout", NOW + 1);
        assert_eq!(settle(&mut scans, NOW + 1), [4]);
        assert_eq!(settle(&mut scans, NOW + WHILE), [200]);
    }

    #[test]
    fn a_website_in_trouble_is_left_alone() {
        let mut scans = Scans::reading(read);
        scans.get(&link(14), "Scout", NOW);
        scans.get(&link(15), "Other", NOW);
        assert!(settle(&mut scans, NOW).is_empty());
        scans.get(&link(2), "Scout", NOW);
        assert_eq!(
            settle(&mut scans, NOW),
            [2],
            "one that's gone or refused is no trouble"
        );
        scans.get(&link(13), "Scout", NOW);
        assert!(settle(&mut scans, NOW).is_empty());
        scans.get(&link(4), "Scout", NOW + 1);
        assert!(settle(&mut scans, NOW + 1).is_empty());
        let used = scans.used;
        scans.get(&link(13), "Scout", NOW + 2);
        assert_eq!(settle(&mut scans, NOW + AGAIN), [4]);
        assert_eq!(scans.used, used + 1, "that one isn't asked for again");
    }
}
