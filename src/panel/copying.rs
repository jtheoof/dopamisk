//! Puts text on the clipboard for a button that isn't in the window with the
//! focus, and keeps how far that button is. The player pastes it: nothing is
//! sent, and no client is given a key or a click.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use gpui::{prelude::*, ClipboardItem, Context};

use super::kit::Act;
use crate::scanner::clipboard::{Asking, Put};
use crate::tackled::message::To;

/// Whose button it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Of {
    /// That of one of my characters who's held.
    Tackle(String, To),
    /// The notification with that number.
    Card(usize),
}

#[derive(Default)]
pub struct Copying {
    /// How many texts were copied, here or in the Intel Scanner. What takes
    /// longer to make mustn't take their place on the clipboard.
    texts: Arc<AtomicUsize>,
    /// Whose was copied last, and how far its button is.
    last: Option<(Of, Act)>,
    /// The way to the clipboard for a window that never has the focus.
    clipboard: Option<Asking>,
}

impl Copying {
    pub fn use_clipboard(&mut self, clipboard: Asking) {
        self.clipboard = Some(clipboard);
    }

    /// See the field.
    pub fn texts(&self) -> Arc<AtomicUsize> {
        self.texts.clone()
    }

    /// How far that button is.
    pub fn act(&self, of: &Of) -> Act {
        let last = self.last.as_ref().filter(|(last, _)| last == of);
        last.map(|(_, act)| *act).unwrap_or_default()
    }

    /// Those buttons have something else to copy now.
    pub fn forget(&mut self, which: impl Fn(&Of) -> bool) {
        self.last.take_if(|(of, _)| which(of));
    }

    pub fn put(&mut self, of: Of, text: String, cx: &mut Context<Self>) {
        let asking = self.clipboard.clone();
        let words = text.clone();
        let put = cx.background_spawn(async move {
            asking.is_some_and(|a| a.put(Put::Text(words.as_str().into())).is_ok())
        });
        self.texts.fetch_add(1, Ordering::Relaxed);
        self.last = Some((of.clone(), self.act(&of).begin()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = put.await;
            let _ = this.update(cx, |t, cx| {
                // Another one's text may be there by now.
                if !t.last.as_ref().is_some_and(|(last, _)| *last == of) {
                    return;
                }
                if !done {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                t.last = Some((of, Act::done()));
                cx.notify();
            });
        })
        .detach();
    }
}
