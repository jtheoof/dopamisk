//! What blinks here does so as in the game, all in step, unless it's told not
//! to: the preview, and the swatches of what blinks.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{canvas, fill, Bounds, ContentMask, Pixels};

use super::*;

/// From bright to dark and back.
const PULSE: Duration = Duration::from_millis(500);
/// Ten a second: each draws what's around it again too.
const FRAME: Duration = Duration::from_millis(100);
/// The least that's left of what blinks.
const DIM: f32 = 0.08;

/// The clock of all that blinks: whoever watches it draws the next frame.
pub(super) struct Pulse {
    /// The desktop asks for less motion.
    less: bool,
    /// As picked here, whatever the desktop asks for.
    on: Option<bool>,
    since: Instant,
    /// Something that blinks was drawn since the last frame.
    drawn: bool,
    going: Option<Task<()>>,
}

impl Pulse {
    pub fn new() -> Self {
        Pulse {
            less: false,
            on: None,
            since: Instant::now(),
            drawn: false,
            going: None,
        }
    }

    pub fn is_on(&self) -> bool {
        self.on.unwrap_or(!self.less)
    }

    pub fn switch(&mut self, cx: &mut Context<Self>) {
        self.on = Some(!self.is_on());
        cx.notify();
    }

    pub fn ask_less(&mut self, less: bool, cx: &mut Context<Self>) {
        self.less = less;
        cx.notify();
    }

    /// How much is left of what blinks, now.
    pub fn strength(&self) -> f32 {
        if !self.is_on() {
            return 1.0;
        }
        let turn = self.since.elapsed().as_secs_f32() / PULSE.as_secs_f32();
        let wave = 0.5 + 0.5 * (turn * std::f32::consts::TAU).cos();
        DIM + (1.0 - DIM) * wave
    }

    /// Something that blinks was drawn: go on, for as long as it's on the
    /// screen.
    pub fn keep_going(&mut self, cx: &mut Context<Self>) {
        self.drawn = true;
        if !self.is_on() {
            self.going = None;
        } else if self.going.is_none() {
            self.going = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(FRAME).await;
                let on = this.update(cx, |this, cx| {
                    let seen = std::mem::take(&mut this.drawn);
                    match seen {
                        true => cx.notify(),
                        false => this.going = None,
                    }
                    seen
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }));
        }
    }
}

/// Where the swatches are that blink, and their colours, as last drawn.
#[derive(Clone, Default)]
pub(super) struct Places(Rc<RefCell<Vec<Place>>>);

type Place = (Bounds<Pixels>, Rgb);

impl Places {
    /// The list is drawn again.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// In the place of a swatch's colour, which [`Swatches`] draws.
    pub fn mark(&self, ink: Rgb) -> impl IntoElement {
        let places = self.0.clone();
        let place = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            if window.content_mask().bounds.intersects(&bounds) {
                places.borrow_mut().push((bounds, ink));
            }
        };
        canvas(place, |_, _, _, _| {}).size_full()
    }
}

/// The colours of the swatches that blink, over the list they're in: that's
/// too much to draw again each time.
pub(super) struct Swatches {
    places: Places,
    pulse: Entity<Pulse>,
    _sub: Subscription,
}

impl Swatches {
    pub fn new(places: Places, pulse: Entity<Pulse>, cx: &mut Context<Self>) -> Self {
        let _sub = cx.observe(&pulse, |this: &mut Self, _, cx| {
            if !this.places.0.borrow().is_empty() {
                cx.notify();
            }
        });
        Swatches {
            places,
            pulse,
            _sub,
        }
    }
}

impl Render for Swatches {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (places, pulse) = (self.places.clone(), self.pulse.clone());
        let draw = move |bounds, (), window: &mut Window, cx: &mut App| {
            let places = places.0.borrow();
            if places.is_empty() {
                return;
            }
            let strength = pulse.update(cx, |pulse, cx| {
                pulse.keep_going(cx);
                pulse.strength()
            });
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for (at, ink) in places.iter() {
                    window.paint_quad(fill(*at, color(*ink).opacity(strength)));
                }
            });
        };
        canvas(|_, _, _| (), draw).size_full()
    }
}
