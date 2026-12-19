//! Setting destinations, for the screens: `crate::waypoint` does it on a
//! thread of its own, and this says how it went. Screens observe the
//! entity. Only a click may call [`Waypoints::send`].

// Until a window has a button for it.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, SharedString};

use super::kit::Tone;
use crate::eve_login::Logins;
use crate::waypoint::{self, Ask, News};

/// One over before that isn't shown as going on: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);
/// How long it's said that all went well. Trouble stays until the next one.
const GOOD_NEWS: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct Waypoints {
    /// What was clicked, in order: the first is being done.
    asked: VecDeque<Ask>,
    /// It's been going on for long enough to show it.
    pub busy_shown: bool,
    /// How the last one went.
    pub said: Vec<(SharedString, Tone)>,
    /// Counts what was begun and said, to tell whether it's still the same.
    turn: usize,
}

impl Waypoints {
    pub fn new(cx: &mut App) -> Entity<Waypoints> {
        cx.new(|_| Waypoints::default())
    }

    /// Do it, after those clicked before. A second click on the same, such
    /// as a double click, doesn't add it twice.
    pub fn send(&mut self, ask: Ask, cx: &mut Context<Self>) {
        if self.asked.back() == Some(&ask) {
            return;
        }
        self.asked.push_back(ask);
        if self.asked.len() == 1 {
            self.next(cx);
        }
    }

    /// The user read it.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.said.clear();
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.asked.front().cloned() else {
            return;
        };
        self.later(BUSY_AFTER, |s| s.busy_shown = true, cx);
        let said = cx.background_spawn(async move {
            let clients = waypoint::open_clients();
            match waypoint::send(Logins::shared(), &ask, clients.as_deref()) {
                Ok(went) => waypoint::says(&ask, &went),
                Err(problem) => vec![(problem.to_string(), News::Bad)],
            }
        });
        cx.spawn(async move |this, cx| {
            let said = said.await;
            let _ = this.update(cx, |s, cx| s.end(said, cx));
        })
        .detach();
    }

    fn end(&mut self, said: Vec<(String, News)>, cx: &mut Context<Self>) {
        self.asked.pop_front();
        self.busy_shown = false;
        let all_good = said.iter().all(|(_, news)| *news != News::Bad);
        let tone = |news| match news {
            News::Good => Tone::Positive,
            News::Aside => Tone::Secondary,
            News::Bad => Tone::Negative,
        };
        let said = said
            .into_iter()
            .map(|(text, news)| (text.into(), tone(news)));
        self.said = said.collect();
        self.turn += 1;
        if !self.asked.is_empty() {
            self.next(cx);
        } else if all_good {
            self.later(GOOD_NEWS, |s| s.said.clear(), cx);
        }
        cx.notify();
    }

    /// Do `then` in a while, unless something else was begun or said since.
    fn later(
        &mut self,
        after: Duration,
        then: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.turn += 1;
        let turn = self.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |s, cx| {
                if s.turn == turn {
                    then(s);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
