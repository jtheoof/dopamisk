//! Setting destinations, for the screens: `crate::waypoint` does it on a
//! thread of its own, and this says how it went. Screens observe the
//! entity. Only a click may call [`Waypoints::send`]. Who it's for is chosen
//! in the menus: see `routes`.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::Duration;

use gpui::{div, prelude::*, App, Context, Div, Entity, SharedString, Task};

use super::intel::Intel;
use super::kit::{column, icons, Button, Note, Spinner, Tone};
use super::logins::Logins as LoggedIn;
use super::screens::{names_in_order, others, Other};
use super::store::Store;
use super::theme::{color, size};
use super::tokens::Tokens;
use crate::eve_login::{Logins, Problem};
use crate::eve_settings::accounts::Accounts;
use crate::pilots::births::Births;
use crate::waypoint::{self, Ask, News, Routed, Went};

/// One over before that isn't shown as going on: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);
/// How long it's said that all went well. Trouble stays until the next one.
const GOOD_NEWS: Duration = Duration::from_secs(6);

/// What the order of the characters depends on.
#[derive(Clone, PartialEq)]
struct OrderedBy {
    dir: Option<PathBuf>,
    others: Vec<Other>,
    accounts: Accounts,
    births: HashMap<u64, i64>,
}

pub struct Waypoints {
    /// Where the characters are.
    intel: Entity<Intel>,
    /// Who was sent a route.
    pub routed: Routed,
    /// What was clicked, in order: the first is being done.
    asked: VecDeque<Ask>,
    /// It's been going on for long enough to show it.
    pub busy_shown: bool,
    /// Who has a client open, as last looked: None if nobody knows.
    pub clients: Option<Vec<String>>,
    /// The same, as the menu that's open shows it: whoever comes waits while
    /// something is lit in its submenu, and a route goes to those shown.
    pub in_menu: Option<Vec<String>>,
    /// All characters by name, in the order of the Characters page. Empty
    /// until it's known.
    pub order: Vec<String>,
    /// The same, from when the menu that's open did: no row moves in it.
    pub order_in_menu: Vec<String>,
    store: Entity<Store>,
    logins: Entity<LoggedIn>,
    /// What the order was last made from.
    ordered_by: Option<OrderedBy>,
    ordering: Task<()>,
    /// How the last one went.
    pub said: Vec<(SharedString, Tone)>,
    /// Counts what was begun and said, to tell whether it's still the same.
    turn: usize,
}

impl Waypoints {
    pub fn new(
        store: &Entity<Store>,
        logins: &Entity<LoggedIn>,
        intel: &Entity<Intel>,
        cx: &mut App,
    ) -> Entity<Waypoints> {
        cx.new(|cx| {
            cx.observe(logins, |s: &mut Waypoints, _, cx| s.look_at_order(cx))
                .detach();
            // The cycle order and the accounts.
            cx.observe(store, |s: &mut Waypoints, _, cx| s.look_at_order(cx))
                .detach();
            cx.observe(intel, |s: &mut Waypoints, intel, cx| {
                let positions = intel.read(cx).positions.clone();
                if s.routed.arrived(&positions) {
                    cx.notify();
                }
            })
            .detach();
            let mut waypoints = Waypoints {
                intel: intel.clone(),
                routed: Routed::default(),
                asked: VecDeque::new(),
                busy_shown: false,
                clients: None,
                in_menu: None,
                order: Vec::new(),
                order_in_menu: Vec::new(),
                store: store.clone(),
                logins: logins.clone(),
                ordered_by: None,
                ordering: Task::ready(()),
                said: Vec::new(),
                turn: 0,
            };
            waypoints.look_at_order(cx);
            waypoints
        })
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

    /// See again who has a client open, for a menu that's being opened. It's
    /// known once the task is over.
    pub fn look(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let clients = cx.background_spawn(async { waypoint::open_clients() });
        cx.spawn(async move |this, cx| {
            let clients = clients.await;
            let _ = this.update(cx, |s, cx| {
                if s.clients != clients {
                    s.clients = clients;
                    cx.notify();
                }
            });
        })
    }

    /// See again which order the characters are in, as what it depends on may
    /// have changed. It reads EVE's settings if it did: not for a menu.
    pub fn look_at_order(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let accounts = store.accounts_path();
        let dir = store.config().eve_settings_dir.clone();
        let logins = self.logins.read(cx).known.logins();
        let others = others(logins, &store.config().characters);
        let before = self.ordered_by.clone();
        let look = cx.background_spawn(async move {
            let by = OrderedBy {
                dir,
                others,
                accounts: Accounts::load_from(&accounts).unwrap_or_default(),
                births: Births::shared().known(),
            };
            (before.as_ref() != Some(&by)).then(|| {
                let order = names_in_order(by.dir.as_deref(), &by.others, &by.accounts, &by.births);
                (by, order)
            })
        });
        // One that's still under way is given up for it.
        self.ordering = cx.spawn(async move |this, cx| {
            let Some((by, order)) = look.await else {
                return;
            };
            let _ = this.update(cx, |s, _| {
                s.ordered_by = Some(by);
                s.order = order;
            });
        });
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
        let sent = cx.background_spawn(async move {
            let clients = waypoint::open_clients();
            let went = waypoint::send(Logins::shared(), &ask, clients.as_deref());
            (ask, went)
        });
        cx.spawn(async move |this, cx| {
            let (ask, went) = sent.await;
            let _ = this.update(cx, |s, cx| s.end(&ask, went, cx));
        })
        .detach();
    }

    fn end(&mut self, ask: &Ask, went: Result<Went, Problem>, cx: &mut Context<Self>) {
        let said = match went {
            Ok(went) => {
                let positions = &self.intel.read(cx).positions;
                self.routed.sent(ask, &went, positions);
                let logged_in = !Logins::shared().known().logins().is_empty();
                waypoint::says(ask, &went, logged_in)
            }
            Err(problem) => vec![(problem.to_string(), News::Bad)],
        };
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

/// How a click that set a destination went, to put over the bottom of what
/// it's in: nothing moves for it.
pub fn said(waypoints: &Entity<Waypoints>, t: &Tokens, cx: &App) -> Option<Div> {
    let dismiss = waypoints.clone();
    let waypoints = waypoints.read(cx);
    let busy = waypoints.busy_shown;
    if !busy && waypoints.said.is_empty() {
        return None;
    }
    let said = waypoints.said.iter().filter(|_| !busy);
    let said = said.map(|(says, tone)| Note::new(says.clone(), *tone).dense());
    let dismiss = Button::icon_only("dismiss", icons::REMOVE, "Dismiss")
        .bare()
        .on_click(move |_, _, cx| dismiss.update(cx, |w, cx| w.dismiss(cx)));
    let sending = busy.then(|| {
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .child(Spinner::new())
            .child(Note::new("Sending it to EVE", Tone::Normal).dense())
    });
    let said = div()
        .flex()
        .items_start()
        .gap(size::S8)
        .max_w_full()
        .pl(size::S12)
        .occlude()
        .bg(color(t.surface_popup))
        .border_1()
        .border_color(color(t.border_popup))
        .child(
            column(size::S2)
                .min_w_0()
                .py(size::S4)
                .children(sending)
                .children(said),
        )
        .when(busy, |d| d.pr(size::S12))
        .when(!busy, |d| d.child(dismiss));
    Some(said)
}
