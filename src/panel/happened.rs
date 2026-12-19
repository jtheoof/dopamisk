//! What happened lately (`crate::feed`), kept on the UI thread for as long
//! as the app runs: one for all who show it. Screens observe the entity.

use std::ops::Deref;

use gpui::{prelude::*, App, Context, Entity, Subscription};

use super::intel::{AskedFor, Intel, News, Told};
use super::store::Store;
use crate::config::{MapIntel, Near};
use crate::eve_data;
use crate::feed::History;
use crate::intel::kills::Kill;
use crate::intel::positions::now;
use crate::intel::range::Range;
use crate::map::intel::NEW;

/// Kills count as reported within so many jumps of my characters, if the
/// Intel Feed doesn't say how near: they come from all of New Eden.
const NEAR: u32 = 9;

pub struct Happened {
    history: History,
    store: Entity<Store>,
    intel: Entity<Intel>,
    _subs: Vec<Subscription>,
}

/// To look at it: what changes it is here.
impl Deref for Happened {
    type Target = History;

    fn deref(&self) -> &History {
        &self.history
    }
}

impl Happened {
    pub fn start(store: &Entity<Store>, intel: &Entity<Intel>, cx: &mut App) -> Entity<Happened> {
        cx.new(|cx| {
            let mut happened = Happened {
                history: History::default(),
                store: store.clone(),
                intel: intel.clone(),
                _subs: vec![
                    cx.observe(store, |h: &mut Happened, _, cx| h.look_again(cx)),
                    cx.observe(intel, |h, _, cx| h.look_again(cx)),
                    cx.subscribe(intel, |h, _, news: &News, cx| h.came(news, cx)),
                    cx.subscribe(intel, |h, _, asked: &AskedFor, cx| h.asked_for(asked, cx)),
                ],
            };
            happened.choose(cx);
            happened
        })
    }

    /// Something else may be asked for, or a character moved.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if self.choose(cx) {
            cx.notify();
        }
    }

    fn choose(&mut self, cx: &App) -> bool {
        let config = self.store.read(cx).config();
        let intel = self.intel.read(cx);
        let range = Range::new(config, &intel.positions);
        (self.history).choose(config.map.intel, range, &intel.jumps)
    }

    /// Reports and kills came.
    fn came(&mut self, news: &News, cx: &mut Context<Self>) {
        self.choose(cx);
        if news.restart {
            self.history.restart();
        }
        let now = now();
        for heard in &news.heard {
            let system = heard.sense.moved_to.or(heard.system);
            if let Some(system) = system.filter(|&s| is_on_map(s)) {
                (self.history).report(heard.report.time, system, &heard.sense, now);
            }
        }
        let jumps = self.intel.read(cx).jumps.clone();
        for kill in news.kills.iter().filter(|k| is_on_map(k.system)) {
            let near = jumps.get(&kill.system).is_some_and(|&n| n <= NEAR)
                || (self.history.range().near != Near::Everywhere
                    && self.history.is_near(kill.system));
            // They're often known a minute or two late, when no popup
            // opens for them either.
            let counts = now - kill.time < NEW && near;
            self.history.kill(kill, counts, now);
        }
        self.settled(cx);
    }

    /// This kill, which came, counts wherever it is: the player sees its
    /// system.
    pub fn in_sight(&mut self, kill: &Kill, cx: &mut Context<Self>) {
        self.history.kill(kill, true, now());
        self.settled(cx);
    }

    /// Some of what came is what an alert asks for.
    fn asked_for(&mut self, asked: &AskedFor, cx: &mut Context<Self>) {
        let (system, time) = match &asked.what {
            Told::Heard(heard) => (heard.sense.moved_to.or(heard.system), heard.report.time),
            Told::Kill(kill) => (Some(kill.system), kill.time),
        };
        let Some(system) = system.filter(|&s| is_on_map(s)) else {
            return;
        };
        if let Told::Kill(kill) = &asked.what {
            // Listed however old or far: an alert told of it.
            self.history.kill(kill, true, now());
        }
        (self.history).asked_for(system, time, asked.alerts.clone());
        self.settled(cx);
    }

    /// All of it was looked at.
    pub fn see(&mut self, cx: &mut Context<Self>) {
        if self.history.unseen() > 0 {
            self.history.see();
            cx.notify();
        }
    }

    /// Something else is listed.
    pub fn list(&mut self, which: MapIntel, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.edit(move |c| c.map.intel = which);
            cx.notify();
        });
        self.look_again(cx);
    }

    fn settled(&mut self, cx: &mut Context<Self>) {
        self.history.settle();
        cx.notify();
    }
}

fn is_on_map(system: usize) -> bool {
    eve_data::universe().systems[system].map.is_some()
}
