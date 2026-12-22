//! Intel for the screens: what the follower (`crate::intel::follow`)
//! says, kept on the UI thread for as long as the app runs. Screens
//! observe the entity; each change notifies once. What's new in it comes
//! as an event, [`News`].

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures::StreamExt as _;
use gpui::{prelude::*, App, Context, Entity, EventEmitter};

use super::store::Store;
use crate::config::Config;
use crate::eve_data;
use crate::intel::follow::{self, Heard, Settings, Update, HISTORY};
use crate::intel::kills::Kill;
use crate::intel::positions::now;
use crate::intel::state::Known;

/// How many messages of each channel are kept: a busy one pushes out none of
/// the others'.
const HEARD: usize = 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reading {
    /// Being read: who the pilots are may take a few seconds.
    #[default]
    Started,
    NoLogs,
    Done,
}

#[derive(Default)]
pub struct Intel {
    /// The intel channels' messages, the oldest first.
    pub heard: Rc<Vec<Rc<Heard>>>,
    /// Those of them that set off an alert, by address.
    alerted: Rc<HashSet<usize>>,
    /// What's known of each system now.
    pub known: Rc<Known>,
    /// Where each character is.
    pub positions: Rc<Vec<(String, usize)>>,
    /// Jumps from the nearest character to each system it can reach.
    pub jumps: Rc<HashMap<usize, u32>>,
    /// The channels there are logs of, to choose from.
    pub channels: Rc<Vec<String>>,
    /// Whether the channels were read.
    pub reading: Reading,
    settings: Arc<Mutex<Settings>>,
    _subs: Vec<gpui::Subscription>,
}

/// What just came, for the alerts. It may be from a while ago: the
/// channels are read from an hour back.
#[derive(Clone)]
pub struct News {
    /// The channels are read from the start, maybe others: what was heard
    /// before comes again.
    pub restart: bool,
    pub heard: Vec<Rc<Heard>>,
    pub kills: Vec<Kill>,
}

impl EventEmitter<News> for Intel {}

/// Some of the news is what alerts ask for, whether they alerted or were
/// resting. It comes after the [`News`] it's from.
pub struct AskedFor {
    pub what: Told,
    /// The alerts' sentences.
    pub alerts: Vec<String>,
}

pub enum Told {
    Heard(Rc<Heard>),
    Kill(Kill),
}

impl EventEmitter<AskedFor> for Intel {}

impl Intel {
    /// Start following the channels set in the config.
    pub fn start(store: &Entity<Store>, cx: &mut App) -> Entity<Intel> {
        cx.new(|cx| {
            let settings = Arc::new(Mutex::new(wanted(store.read(cx).config())));
            let mut updates = follow::start(Arc::clone(&settings));
            cx.spawn(async move |this, cx| {
                while let Some(update) = updates.next().await {
                    let taken = this.update(cx, |intel: &mut Intel, cx| intel.take(update, cx));
                    if taken.is_err() {
                        break;
                    }
                }
            })
            .detach();
            let follow_config = cx.observe(store, |intel: &mut Intel, store, cx| {
                let wanted = wanted(store.read(cx).config());
                if let Ok(mut settings) = intel.settings.lock() {
                    if settings.reads_others(&wanted) {
                        intel.reading = Reading::Started;
                        cx.notify();
                    }
                    if *settings != wanted {
                        *settings = wanted;
                    }
                }
            });
            Intel {
                settings,
                _subs: vec![follow_config],
                ..Default::default()
            }
        })
    }

    /// `heard` set off an alert.
    pub fn mark_alerted(&mut self, heard: &Rc<Heard>, cx: &mut Context<Self>) {
        let there = |h: &Rc<Heard>| Rc::ptr_eq(h, heard);
        if self.heard.iter().any(there) {
            Rc::make_mut(&mut self.alerted).insert(address(heard));
            cx.notify();
        }
    }

    /// The messages that set off an alert, to ask with [`is_alerted`].
    pub fn alerted(&self) -> Rc<HashSet<usize>> {
        self.alerted.clone()
    }

    fn take(&mut self, update: Update, cx: &mut Context<Self>) {
        self.reading = if update.no_logs {
            Reading::NoLogs
        } else if update.restart || self.reading == Reading::Done {
            Reading::Done
        } else {
            // Of the channels there were before.
            self.reading
        };
        if update.restart {
            self.heard = Rc::default();
            self.known = Rc::default();
        }
        let news = News {
            restart: update.restart,
            heard: update.heard.into_iter().map(Rc::new).collect(),
            kills: update.kills,
        };
        if !news.heard.is_empty() {
            let heard = Rc::make_mut(&mut self.heard);
            heard.extend(news.heard.iter().cloned());
            keep_last(heard, HEARD, |h| &h.report.channel);
        }
        let since = now() - HISTORY;
        if self.heard.first().is_some_and(|h| h.report.time < since) {
            Rc::make_mut(&mut self.heard).retain(|h| h.report.time >= since);
        }
        if !self.alerted.is_empty() {
            // An address is another message's once it's gone.
            let there: HashSet<usize> = self.heard.iter().map(address).collect();
            if !self.alerted.is_subset(&there) {
                Rc::make_mut(&mut self.alerted).retain(|a| there.contains(a));
            }
        }
        if let Some(known) = update.known {
            self.known = Rc::new(known);
        }
        if let Some(positions) = update.positions {
            let from = positions.iter().map(|&(_, system)| system);
            self.jumps = Rc::new(eve_data::universe().jumps(from, u32::MAX));
            self.positions = Rc::new(positions);
        }
        if let Some(channels) = update.channels {
            self.channels = Rc::new(channels);
        }
        if news.restart || !news.heard.is_empty() || !news.kills.is_empty() {
            cx.emit(news);
        }
        cx.notify();
    }
}

/// Keep the last `most` of each kind of what's in `all`, the oldest first.
fn keep_last<T, K: Eq + Hash>(all: &mut Vec<Rc<T>>, most: usize, kind: impl Fn(&T) -> &K) {
    if all.len() <= most {
        return;
    }
    let mut too_many: HashMap<&K, usize> = HashMap::new();
    for one in all.iter() {
        *too_many.entry(kind(one)).or_default() += 1;
    }
    let keep: Vec<bool> = (all.iter())
        .map(|one| match too_many.get_mut(kind(one)) {
            Some(left) if *left > most => {
                *left -= 1;
                false
            }
            _ => true,
        })
        .collect();
    let mut keep = keep.into_iter();
    all.retain(|_| keep.next() == Some(true));
}

fn address(heard: &Rc<Heard>) -> usize {
    Rc::as_ptr(heard) as usize
}

pub fn is_alerted(heard: &Rc<Heard>, alerted: &HashSet<usize>) -> bool {
    alerted.contains(&address(heard))
}

fn wanted(config: &Config) -> Settings {
    Settings {
        intel: config.intel.clone(),
        eve_settings_dir: config.eve_settings_dir.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_channel_pushes_out_no_other() {
        let mut all: Vec<Rc<(&str, u32)>> = vec![Rc::new(("quiet", 0))];
        all.extend((1..=5).map(|i| Rc::new(("busy", i))));
        keep_last(&mut all, 3, |said| &said.0);
        let left: Vec<u32> = all.iter().map(|said| said.1).collect();
        assert_eq!(left, [0, 3, 4, 5]);
    }
}
