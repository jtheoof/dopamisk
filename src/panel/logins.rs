//! The logins with EVE for the screens: what `crate::eve_login` knows, and
//! what it's doing, on the UI thread. Its work, which waits for the
//! keyring, the network and the user, is done on others. Screens observe
//! the entity.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{prelude::*, App, Context, Entity, SharedString};

use super::kit::Tone;
use super::lineup::Order;
use crate::eve_login::{Known, Logins as Kept, Problem};

/// Where the user sees, and takes back, what they allowed.
pub const ALLOWED: &str = "https://developers.eveonline.com/authorized-apps";

/// A job over before that isn't shown: it would only flicker.
const BUSY_AFTER: Duration = Duration::from_millis(150);
/// How long it's said that something went well.
const GOOD_NEWS: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Default)]
pub enum Doing {
    #[default]
    Nothing,
    /// In words, for a spinner.
    Busy(&'static str),
    /// For the user, on EVE's page.
    Waiting {
        page: SharedString,
        cancel: Arc<AtomicBool>,
    },
}

#[derive(Default)]
pub struct Logins {
    /// In the order of the Characters page.
    pub known: Known,
    order: Order,
    pub doing: Doing,
    /// It's been going on for long enough to show it.
    pub busy_shown: bool,
    /// Counts what was begun and said, to tell whether it's still the same.
    turn: usize,
    /// What came of the last thing done.
    pub said: Option<(SharedString, Tone)>,
    /// EVE couldn't be told of a log out.
    pub untold: bool,
}

impl Logins {
    pub fn new(cx: &mut App) -> Entity<Logins> {
        cx.new(|_| Logins::default())
    }

    /// Look in the keyring. Nothing does before a screen, or an alert, needs
    /// it.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        let known = cx.background_spawn(async { Kept::shared().look() });
        cx.spawn(async move |this, cx| {
            known.await;
            let _ = this.update(cx, |s, cx| s.sync(cx));
        })
        .detach();
    }

    /// Take in what changed meanwhile.
    pub fn sync(&mut self, cx: &mut Context<Self>) {
        let known = self.sorted(Kept::shared().known());
        if self.known != known {
            self.known = known;
            cx.notify();
        }
    }

    pub fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        self.order = order;
        let known = self.sorted(self.known.clone());
        if self.known != known {
            self.known = known;
            cx.notify();
        }
    }

    fn sorted(&self, mut known: Known) -> Known {
        if let Known::Read(logins) = &mut known {
            self.order.sort(logins, |l| &l.name);
        }
        known
    }

    fn is_busy(&self) -> bool {
        !matches!(self.doing, Doing::Nothing)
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

    fn begin(&mut self, what: &'static str, cx: &mut Context<Self>) {
        self.doing = Doing::Busy(what);
        self.later(BUSY_AFTER, |s| s.busy_shown = true, cx);
    }

    fn end(&mut self, said: Option<(String, Tone)>, cx: &mut Context<Self>) {
        self.doing = Doing::Nothing;
        self.busy_shown = false;
        self.untold = false;
        self.said = said.map(|(text, tone)| (text.into(), tone));
        self.known = self.sorted(Kept::shared().known());
        match self.said {
            Some((_, Tone::Positive)) => self.later(GOOD_NEWS, |s| s.said = None, cx),
            // Trouble stays until the next thing is done.
            _ => self.turn += 1,
        }
        cx.notify();
    }

    pub fn unlock(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.begin("Waiting for the keyring", cx);
        let known = cx.background_spawn(async { Kept::shared().unlock() });
        cx.spawn(async move |this, cx| {
            known.await;
            let _ = this.update(cx, |s, cx| s.end(None, cx));
        })
        .detach();
    }

    /// Open EVE's page in the browser, and wait for what it answers.
    pub fn log_in(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.begin("Waiting for the keyring", cx);
        let started = cx.background_spawn(async { Kept::shared().start() });
        cx.spawn(async move |this, cx| {
            let waiting = match started.await {
                Ok(waiting) => waiting,
                Err(problem) => {
                    let _ = this.update(cx, |s, cx| s.failed(problem, cx));
                    return;
                }
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let page = SharedString::from(waiting.page.clone());
            let shown = this.update(cx, |s, cx| {
                // Other users of this computer may see the address, in the
                // arguments of the browser. With it they could at most log in
                // as a character of their own here, which would show.
                cx.open_url(&page);
                let cancel = cancel.clone();
                s.doing = Doing::Waiting { page, cancel };
                s.busy_shown = true;
                s.said = None;
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            let answered = cx.background_spawn(async move { waiting.wait(&cancel) });
            let done = match answered.await {
                Ok(answered) => {
                    // Nothing to cancel any more.
                    let _ = this.update(cx, |s, cx| {
                        s.doing = Doing::Busy("Finishing the login");
                        cx.notify();
                    });
                    cx.background_spawn(async move { Kept::shared().finish(answered) })
                        .await
                }
                Err(problem) => Err(problem),
            };
            let _ = this.update(cx, |s, cx| match done {
                Ok(login) => {
                    let said = format!("{} is logged in.", login.name);
                    s.end(Some((said, Tone::Positive)), cx);
                }
                Err(problem) => s.failed(problem, cx),
            });
        })
        .detach();
    }

    fn failed(&mut self, problem: Problem, cx: &mut Context<Self>) {
        let said = match problem {
            // They know.
            Problem::Cancelled => None,
            problem => Some((problem.to_string(), Tone::Negative)),
        };
        self.end(said, cx);
    }

    /// The browser didn't open, or its page was closed.
    pub fn open_again(&self, cx: &mut Context<Self>) {
        if let Doing::Waiting { page, .. } = &self.doing {
            cx.open_url(page);
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Doing::Waiting { cancel, .. } = &self.doing {
            cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    pub fn log_out(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.begin("Logging out", cx);
        let done = cx.background_spawn(async move { Kept::shared().log_out(id) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |s, cx| match done {
                Ok(true) => s.end(Some((format!("{name} is logged out."), Tone::Positive)), cx),
                Ok(false) => {
                    let said = format!(
                        "{name} is logged out here, but EVE couldn't be told. Take the access \
                         back on its page:"
                    );
                    s.end(Some((said, Tone::Negative)), cx);
                    s.untold = true;
                }
                Err(problem) => s.failed(problem, cx),
            });
        })
        .detach();
    }
}
