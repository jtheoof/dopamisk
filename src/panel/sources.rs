//! What all sources at an address have in common, Mining's data addresses
//! for one: asking them with the key in the keyring, and the
//! key and the waiting of a form that sets one up. How such a form is drawn
//! is in `panel::screens::source_form`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context};
use reqwest::Url;

use crate::eve_login::Token;
use crate::source::address::site;
use crate::source::ask::{self, Answer, Secret};
use crate::source::keys::{self, Keys};
use crate::source::renewed::Gate;

/// Waiting is said after so long: many answers come sooner.
const BUSY_AFTER: Duration = Duration::from_millis(150);

/// Why there's no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Silent {
    Address(ask::Failed),
    Key(keys::Trouble),
}

/// Ask an address, with `typed` or the key in the keyring. Not for the UI
/// thread.
pub fn ask(
    keys: Keys,
    id: &str,
    url: &Url,
    typed: Option<Token>,
    etag: Option<&str>,
    longest: u64,
) -> Result<Answer, Silent> {
    let key = match typed {
        Some(key) => Some(key),
        None => keys.read(id, &site(url)).map_err(Silent::Key)?,
    };
    let secret = key.as_ref().map(|value| Secret {
        value,
        cookie: None,
    });
    ask::ask(url, secret, etag, longest).map_err(Silent::Address)
}

/// The key of a source being set up, and what its form waits for.
pub struct Setup {
    /// Where its key in the keyring is for, if it may have one.
    kept: Option<String>,
    /// What was typed. None: the one in the keyring, if there is one.
    key: Option<Token>,
    /// What it waits for: its address to answer, or its key to be kept.
    pub busy: Option<&'static str>,
    /// For long enough to say so.
    pub busy_shown: bool,
    /// Changes with what would make an answer that's on its way wrong. No two
    /// forms have the same.
    turn: u32,
}

fn next_turn() -> u32 {
    static TURN: AtomicU32 = AtomicU32::new(0);
    TURN.fetch_add(1, Ordering::Relaxed)
}

impl Setup {
    pub fn new(kept: Option<String>) -> Self {
        Setup {
            kept,
            key: None,
            busy: None,
            busy_shown: false,
            turn: next_turn(),
        }
    }

    /// Whether the keyring may have the key for `url`: not for another
    /// website.
    pub fn may_have_key(&self, url: Option<&Url>) -> bool {
        let site = url.map(site);
        site.is_some() && site == self.kept
    }

    /// The key that was typed, for its field, which shows dots.
    pub fn typed(&self) -> &str {
        self.key.as_ref().map_or("", Token::reveal)
    }

    pub fn key(&self) -> Option<Token> {
        self.key.clone()
    }

    pub fn type_key(&mut self, key: &str) {
        let key = key.trim();
        self.key = (!key.is_empty()).then(|| Token::new(key.to_string()));
    }

    /// It waits for nothing any more, or for something else.
    pub fn end(&mut self) {
        self.turn = next_turn();
        self.busy = None;
        self.busy_shown = false;
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }
}

/// Changes to the keys in the keyring.
#[derive(Default)]
pub struct Keeper {
    /// Those that aren't done. No source is saved until they are: one could
    /// undo the other.
    changing: usize,
    /// Why a key couldn't be deleted, by the ID of its source.
    pub left: BTreeMap<String, String>,
    /// For what isn't the user's doing, not to undo what is.
    pub gate: Arc<Gate>,
}

impl Keeper {
    pub fn is_changing(&self) -> bool {
        self.changing > 0
    }

    fn begin(&mut self) -> Arc<Gate> {
        self.changing += 1;
        self.gate.announce();
        self.gate.clone()
    }
}

/// Whoever has sources with keys.
pub trait KeepsKeys: Sized + 'static {
    const KEYS: Keys;

    fn keeper(&mut self) -> &mut Keeper;

    /// Change the form that waits since `turn`, also if it was left.
    fn change_waiting(&mut self, turn: u32, change: impl FnOnce(&mut Setup));

    /// A form waits for something, which is said if it takes a while.
    fn say_busy(&mut self, turn: u32, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.change_waiting(turn, |setup| setup.busy_shown = true);
                cx.notify();
            });
        })
        .detach();
    }

    /// Keep the key of a source for `url`, `then` go on.
    fn keep_key(
        &mut self,
        id: &str,
        url: &Url,
        name: String,
        key: Token,
        then: impl FnOnce(&mut Self, Result<(), keys::Trouble>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (id, site) = (id.to_string(), site(url));
        let gate = self.keeper().begin();
        let write = move || Self::KEYS.write(&id, &site, &name, &key);
        let kept = cx.background_spawn(async move { gate.change(write) });
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            let _ = this.update(cx, |this, cx| {
                this.keeper().changing -= 1;
                then(this, kept, cx);
            });
        })
        .detach();
    }

    /// Delete the keys of a source, but for the one for `url`.
    fn drop_keys(&mut self, id: &str, name: String, url: Option<&Url>, cx: &mut Context<Self>) {
        let id = id.to_string();
        let of = id.clone();
        let site = url.map(site);
        let gate = self.keeper().begin();
        let delete = move || Self::KEYS.keep_only(&of, site.as_deref());
        let gone = cx.background_spawn(async move { gate.change(delete) });
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            let _ = this.update(cx, |this, cx| {
                let keeper = this.keeper();
                keeper.changing -= 1;
                match gone {
                    Ok(()) => {
                        keeper.left.remove(&id);
                    }
                    // Nor any key, as far as anyone can tell.
                    Err(keys::Trouble::NoKeyring) => {}
                    Err(why) => {
                        let why = format!(
                            "A key is still in the keyring, as \u{201C}{}\u{201D}: delete it \
                             there. {why}",
                            Self::KEYS.label(&name)
                        );
                        keeper.left.insert(id, why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Let the user unlock the keyring, `then` go on.
    fn unlock(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let unlocked = cx.background_spawn(async { keys::unlock() });
        cx.spawn(async move |this, cx| {
            if unlocked.await.is_ok() {
                let _ = this.update(cx, then);
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_stays_with_its_website() {
        let url = |text| Url::parse(text).unwrap();
        let mut setup = Setup::new(Some("https://x.example".into()));
        assert!(setup.may_have_key(Some(&url("https://x.example/other"))));
        assert!(!setup.may_have_key(Some(&url("https://y.example/"))));
        assert!(!setup.may_have_key(None) && !Setup::new(None).may_have_key(None));
        setup.type_key(" made-up ");
        assert_eq!(setup.typed(), "made-up");
        setup.type_key("  ");
        assert_eq!(setup.key(), None);
        let before = setup.turn();
        setup.end();
        assert_ne!(setup.turn(), before);
    }
}
