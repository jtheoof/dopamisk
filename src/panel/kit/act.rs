//! What a button that copies or makes something says of it, in its own place
//! (docs/design.md, "A button says what it did"): that it's under way, with
//! an icon that turns, then for a moment that it's done, lit up in the
//! accent with one sweep of light. [`Button::act`](super::Button::act)
//! draws it.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, App, ElementId, IntoElement, RenderOnce, SharedString, Task, Window};

use super::{Note, Spinner, Tone};
use crate::panel::theme::size;

/// What takes longer says that it's under way: no flicker for the rest.
const SLOW: Duration = Duration::from_millis(150);
/// How long it says that it's done.
const DONE: Duration = Duration::from_secs(2);
/// How long the light takes to pass over it.
const SWEEP: Duration = Duration::from_millis(450);

/// How far what a button does is, as the one who does it keeps it. Going
/// from one to the next takes a `notify`; the rest goes by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Act {
    #[default]
    Ready,
    /// Since when. `again`: it still said that it was done, and goes on saying
    /// so until this takes time.
    Busy { since: Instant, again: bool },
    /// Since when.
    Done(Instant),
}

/// What's drawn of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shows {
    Ready,
    /// How long it's been turning.
    Busy(Duration),
    /// How far the light is, from 0 to 1. None once it has passed.
    Done(Option<f32>),
}

impl Act {
    /// It begins, once more maybe.
    pub fn begin(self) -> Self {
        let since = Instant::now();
        let again = matches!(self.shows(since).0, Shows::Done(_));
        Act::Busy { since, again }
    }

    pub fn done() -> Self {
        Act::Done(Instant::now())
    }

    pub fn is_busy(self) -> bool {
        matches!(self, Act::Busy { .. })
    }

    /// Whether it has been for long enough to say so.
    pub fn says_busy(self) -> bool {
        matches!(self.shows(Instant::now()).0, Shows::Busy(_))
    }

    /// What to draw at `now`, and after how long that's something else.
    fn shows(self, now: Instant) -> (Shows, Option<Duration>) {
        match self {
            Act::Ready => (Shows::Ready, None),
            Act::Busy { since, again } => {
                let past = now.saturating_duration_since(since);
                match past.checked_sub(SLOW) {
                    Some(turning) => (Shows::Busy(turning), None),
                    None if again => (Shows::Done(None), Some(SLOW - past)),
                    None => (Shows::Ready, Some(SLOW - past)),
                }
            }
            Act::Done(since) => {
                let past = now.saturating_duration_since(since);
                let light = past.as_secs_f32() / SWEEP.as_secs_f32();
                match DONE.checked_sub(past) {
                    Some(left) if !left.is_zero() => {
                        (Shows::Done((light < 1.).then_some(light)), Some(left))
                    }
                    _ => (Shows::Ready, None),
                }
            }
        }
    }

    /// What to draw now. The view is drawn again when that's over.
    pub(super) fn follow(self, id: &ElementId, window: &mut Window, cx: &mut App) -> Shows {
        let (shows, left) = self.shows(Instant::now());
        // What wakes it, for which state.
        let wakes = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "act".into()),
            cx,
            |_, _| (Act::Ready, None::<Task<()>>),
        );
        if wakes.read(cx).0 != self {
            let view = window.current_view();
            let task = left.map(|left| {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(left).await;
                    cx.update(|cx| cx.notify(view));
                })
            });
            // Not `update`: that would draw it again at once.
            wakes.update(cx, |wakes, _| *wakes = (self, task));
        }
        shows
    }
}

/// The same in a line, where the button that did it isn't in sight: nothing
/// while there's nothing to say.
#[derive(IntoElement)]
pub struct ActLine {
    id: ElementId,
    act: Act,
    busy: SharedString,
    done: SharedString,
}

impl ActLine {
    pub fn new(
        id: impl Into<ElementId>,
        act: Act,
        busy: impl Into<SharedString>,
        done: impl Into<SharedString>,
    ) -> Self {
        ActLine {
            id: id.into(),
            act,
            busy: busy.into(),
            done: done.into(),
        }
    }
}

impl RenderOnce for ActLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = div().flex().items_center().gap(size::S8);
        match self.act.follow(&self.id, window, cx) {
            Shows::Ready => line,
            Shows::Busy(_) => line
                .px(size::S8)
                .child(Spinner::new())
                .child(Note::new(self.busy, Tone::Secondary)),
            Shows::Done(_) => (line.px(size::S8)).child(Note::new(self.done, Tone::Secondary)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_so_only_when_it_takes_time() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let busy = |again| Act::Busy {
            since: start,
            again,
        };
        assert_eq!(
            busy(false).shows(at(50)),
            (Shows::Ready, Some(Duration::from_millis(100)))
        );
        // Pressed again while it says that it's done.
        assert_eq!(busy(true).shows(at(50)).0, Shows::Done(None));
        for again in [false, true] {
            let slow = busy(again).shows(at(150));
            assert_eq!(slow, (Shows::Busy(Duration::ZERO), None));
        }
    }

    #[test]
    fn is_done_for_two_seconds() {
        let start = Instant::now();
        let at = |ms| Act::Done(start).shows(start + Duration::from_millis(ms)).0;
        assert_eq!(at(0), Shows::Done(Some(0.)));
        assert!(matches!(at(449), Shows::Done(Some(_))));
        assert_eq!(at(450), Shows::Done(None));
        assert_eq!(at(1_999), Shows::Done(None));
        assert_eq!(at(2_000), Shows::Ready);
    }
}
