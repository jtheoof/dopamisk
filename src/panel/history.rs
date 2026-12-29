//! Back and forward, in each window by itself (docs/design.md, Back and
//! Forward).
//!
//! A screen says where it is ([`Screen::place`](super::screens::Screen))
//! and goes where it's told to; that's all it does. [`Walk`], one to a
//! window, compares the two after each change of the screen: another place
//! is a step. So no link or button has to tell of one, and what changes the
//! screen and opens a form on it at once is a single step.
//!
//! A place isn't all that a screen shows, only what one would go back to:
//! see the document for what is a step and what isn't.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, App, Context, Entity, FocusHandle, Global, IntoElement, KeystrokeEvent,
    NavigationDirection, Render, Subscription, WeakEntity, Window, WindowId,
};

use super::app::Panel;
use super::kit;
use super::screens::AnyScreen;
use crate::config::Config;

/// The most places kept behind.
const MOST: usize = 50;

/// Some mice tell of a side button twice, as two devices. Two presses so
/// close are one: no finger is that quick (see `mouse_listener`).
const ECHO: Duration = Duration::from_millis(30);

/// Where one is in a screen: a value of the screen's own, which only it
/// looks into. A screen that's all one place has the default.
#[derive(Clone)]
pub struct Place {
    at: Rc<dyn Any>,
    same: fn(&dyn Any, &dyn Any) -> bool,
    led: usize,
    back: usize,
}

impl Place {
    /// `at` is equal to another if one needn't go from one to the other.
    /// What else it holds is as it was when it was left.
    pub fn new<P: PartialEq + 'static>(at: P) -> Self {
        Place {
            at: Rc::new(at),
            same: |a, b| a.downcast_ref::<P>() == b.downcast_ref::<P>(),
            led: 0,
            back: 0,
        }
    }

    /// How often the screen moved by itself so far: that's no step.
    pub fn led(mut self, times: usize) -> Self {
        self.led = times;
        self
    }

    /// How often a button of the screen's own went back so far: that's Back
    /// as well, and not one more step.
    pub fn back(mut self, times: usize) -> Self {
        self.back = times;
        self
    }

    /// Where one is in all the screens of a tab.
    pub fn of_all(each: Vec<Place>) -> Self {
        let (led, back) = each
            .iter()
            .fold((0, 0), |(led, back), p| (led + p.led, back + p.back));
        Place::new(each).led(led).back(back)
    }

    pub fn get<P: 'static>(&self) -> Option<&P> {
        self.at.downcast_ref()
    }

    fn is(&self, other: &Place) -> bool {
        (self.same)(&*self.at, &*other.at)
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.is(other)
    }
}

impl Default for Place {
    fn default() -> Self {
        Place::new(())
    }
}

/// What came of going to a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    There,
    /// It's no more: the next one is tried.
    Gone,
    /// Something is in the way: one stays, and may try again.
    NotNow,
}

/// A form in the history: what was in it when it was left is here, for as
/// long as a place leads back to it. Once it's saved or cancelled there's
/// nothing, and its places are gone.
pub struct Form<T>(Rc<RefCell<Option<T>>>);

impl<T> Form<T> {
    pub fn leave(&self, with: T) {
        *self.0.borrow_mut() = Some(with);
    }

    pub fn take(&self) -> Option<T> {
        self.0.borrow_mut().take()
    }

    /// Look at what was left.
    pub fn left<R>(&self, look: impl FnOnce(&T) -> R) -> Option<R> {
        self.0.borrow().as_ref().map(look)
    }

    /// Change what was left.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.0.borrow_mut().as_mut().map(change)
    }
}

impl<T> Default for Form<T> {
    fn default() -> Self {
        Form(Rc::default())
    }
}

impl<T> Clone for Form<T> {
    fn clone(&self) -> Self {
        Form(self.0.clone())
    }
}

impl<T> std::fmt::Debug for Form<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Form")
    }
}

/// The same form, whatever is in it.
impl<T> PartialEq for Form<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The forms of a screen that has one open at a time. What has changes isn't
/// lost by going elsewhere: the last one waits to be gone on with, also when
/// the history doesn't lead to it any more.
pub struct Forms<T> {
    /// The one that's open, or was last.
    open: Form<T>,
    unsaved: Option<Form<T>>,
}

impl<T> Default for Forms<T> {
    fn default() -> Self {
        Forms {
            open: Form::default(),
            unsaved: None,
        }
    }
}

impl<T> Forms<T> {
    /// The one that's open, for the [`Place`].
    pub fn open(&self) -> &Form<T> {
        &self.open
    }

    /// Another form is open from now on: a new one.
    pub fn begin(&mut self) {
        self.open = Form::default();
    }

    /// The open one was left with `with` in it.
    pub fn leave(&mut self, with: T, has_changes: bool) {
        if has_changes {
            self.unsaved = Some(self.open.clone());
        }
        self.open.leave(with);
    }

    /// Open `form` again: what was in it, if it's still there.
    pub fn reopen(&mut self, form: &Form<T>) -> Option<T> {
        let with = form.take()?;
        self.open = form.clone();
        self.unsaved.take_if(|unsaved| unsaved == form);
        Some(with)
    }

    /// There are changes in the open one: it's the one to go on with now.
    /// Whether another one waited.
    pub fn changed(&mut self) -> bool {
        self.unsaved.take().is_some()
    }

    /// The one that waits with its changes.
    pub fn unsaved(&self) -> Option<&Form<T>> {
        self.unsaved.as_ref()
    }
}

/// A place in a window.
struct Stop {
    /// An index in the window's screens.
    screen: usize,
    place: Place,
    /// What had the keyboard when it was left.
    focus: Option<FocusHandle>,
}

impl Stop {
    fn is(&self, other: &Stop) -> bool {
        self.screen == other.screen && self.place.is(&other.place)
    }
}

/// Where one has been.
struct Trail {
    /// The last one first to go back to at the end, and the same ahead.
    behind: Vec<Stop>,
    here: Stop,
    ahead: Vec<Stop>,
}

impl Trail {
    fn new(here: Stop) -> Self {
        Trail {
            behind: Vec::new(),
            here,
            ahead: Vec::new(),
        }
    }

    /// One is at `stop` now. The place left, if it's a step.
    fn at(&mut self, stop: Stop) -> Option<&mut Stop> {
        let before = &self.here;
        let moved = stop.screen != before.screen;
        if stop.is(before) || (!moved && stop.place.led != before.place.led) {
            self.here.place = stop.place;
            return None;
        }
        let back = !moved && stop.place.back != before.place.back;
        // Where it went back to, if one came by there on this screen.
        let of_screen = self.behind.iter().rev();
        let of_screen = of_screen.take_while(|s| s.screen == stop.screen);
        let passed = of_screen.take_while(|s| !s.is(&stop)).count();
        let left = std::mem::replace(&mut self.here, stop);
        if back {
            let first = self.ahead.len();
            self.ahead.push(left);
            let there = self.behind.len().checked_sub(passed + 1);
            if let Some(there) = there.filter(|&i| self.behind[i].is(&self.here)) {
                self.ahead.extend(self.behind.drain(there + 1..).rev());
                self.behind.pop();
            }
            return self.ahead.get_mut(first);
        }
        self.ahead.clear();
        if self.behind.len() == MOST {
            self.behind.remove(0);
        }
        self.behind.push(left);
        self.behind.last_mut()
    }

    /// Whether there's a place that way.
    fn leads(&self, way: NavigationDirection) -> bool {
        match way {
            NavigationDirection::Back => !self.behind.is_empty(),
            NavigationDirection::Forward => !self.ahead.is_empty(),
        }
    }

    /// Go back or forward, to the first place that `visit` gets to. Whether
    /// there was one.
    fn go(&mut self, way: NavigationDirection, mut visit: impl FnMut(&Stop) -> Arrival) -> bool {
        let (from, to) = match way {
            NavigationDirection::Back => (&mut self.behind, &mut self.ahead),
            NavigationDirection::Forward => (&mut self.ahead, &mut self.behind),
        };
        while let Some(stop) = from.pop() {
            // What was between the two is gone.
            if stop.is(&self.here) {
                continue;
            }
            match visit(&stop) {
                Arrival::Gone => {}
                Arrival::NotNow => {
                    from.push(stop);
                    return false;
                }
                Arrival::There => {
                    to.push(std::mem::replace(&mut self.here, stop));
                    return true;
                }
            }
        }
        false
    }
}

/// Which screens a window has.
#[derive(Clone)]
pub enum Of {
    /// The panel's, the tab picked in Settings.
    Panel,
    /// A feature's own.
    Feature(Rc<dyn AnyScreen>),
}

/// The history of a window, and what moves in it: the mouse's side buttons,
/// and Alt with the left and right arrows. It's drawn at the start of what
/// changes from place to place, without anything to see.
pub struct Walk {
    panel: Entity<Panel>,
    of: Of,
    /// From the first time the window is drawn.
    trail: Option<Trail>,
    /// Where Tab goes on from, if what had the keyboard is gone.
    start: FocusHandle,
    /// Just gone somewhere: the keyboard has yet to follow.
    arrived: Option<Arrived>,
    /// When a side button was pressed last.
    pressed: Option<Instant>,
    _subs: Vec<Subscription>,
}

/// What had the keyboard where one is now, and whether it was there all
/// along.
struct Arrived {
    focus: Option<FocusHandle>,
    stayed: bool,
}

/// The walk of each window, for buttons of a window's own.
#[derive(Default)]
struct Walks(HashMap<WindowId, WeakEntity<Walk>>);

impl Global for Walks {}

fn walk_of(window: &Window, cx: &App) -> Option<Entity<Walk>> {
    let walks = cx.try_global::<Walks>()?;
    walks.0.get(&window.window_handle().window_id())?.upgrade()
}

/// Whether there's a place to go to that way.
pub fn can_go(way: NavigationDirection, window: &Window, cx: &App) -> bool {
    let walk = walk_of(window, cx);
    walk.is_some_and(|walk| walk.read(cx).trail.as_ref().is_some_and(|t| t.leads(way)))
}

/// What the mouse's side buttons do, for a button.
pub fn go(way: NavigationDirection, window: &mut Window, cx: &mut App) {
    if let Some(walk) = walk_of(window, cx) {
        walk.update(cx, |walk, cx| walk.go(way, window, cx));
    }
}

impl Walk {
    /// To be made before the window's views: it has to look first, to know
    /// what had the keyboard.
    pub fn new(panel: &Entity<Panel>, of: Of, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let here = window.window_handle();
            let walk = cx.weak_entity();
            let changed = move |cx: &mut App| {
                let _ = here.update(cx, |_, window, cx| {
                    let _ = walk.update(cx, |walk: &mut Walk, cx| walk.look(window, cx));
                });
            };
            let p = panel.clone();
            let screens: Vec<Subscription> = match &of {
                Of::Panel => {
                    let count = p.read(cx).screens.len();
                    let watch = |i: usize| {
                        let changed = changed.clone();
                        panel.update(cx, |p, cx| p.screens[i].observe(Box::new(changed), cx))
                    };
                    (0..count).map(watch).collect()
                }
                Of::Feature(screen) => vec![screen.observe(Box::new(changed), cx)],
            };
            let mut subs = vec![
                cx.observe_in(panel, window, |walk, _, window, cx| walk.look(window, cx)),
                // After whoever else wants the keys: a key that's being
                // recorded, or an open menu.
                cx.observe_keystrokes(move |walk, ev, window, cx| {
                    if window.window_handle() == here {
                        let way = way_of(ev);
                        let config = walk.panel.read(cx).shared.config(cx);
                        if let Some(way) = way.filter(|way| !is_hotkey(arrow_of(*way), config)) {
                            walk.go(way, window, cx);
                        }
                    }
                }),
            ];
            subs.extend(screens);
            let id = here.window_id();
            let this = cx.weak_entity();
            cx.default_global::<Walks>().0.insert(id, this);
            cx.on_release(move |_, cx| {
                cx.default_global::<Walks>().0.remove(&id);
            })
            .detach();
            Walk {
                panel: p,
                of,
                trail: None,
                start: cx.focus_handle(),
                arrived: None,
                pressed: None,
                _subs: subs,
            }
        })
    }

    fn here(&self, cx: &App) -> Stop {
        let panel = self.panel.read(cx);
        let screen = match self.of {
            Of::Panel => panel.active,
            Of::Feature(_) => 0,
        };
        Stop {
            screen,
            place: screen_of(panel, &self.of, screen).place(cx),
            focus: None,
        }
    }

    fn look(&mut self, window: &Window, cx: &App) {
        let here = self.here(cx);
        let Some(trail) = &mut self.trail else {
            self.trail = Some(Trail::new(here));
            return;
        };
        if let Some(left) = trail.at(here) {
            left.focus = window.focused(cx);
            let screen = screen_of(self.panel.read(cx), &self.of, left.screen);
            left.place = screen.left(&left.place, cx);
        }
    }

    fn go(&mut self, way: NavigationDirection, window: &mut Window, cx: &mut Context<Self>) {
        // What changed until now is seen first.
        self.look(window, cx);
        if !self.trail.as_ref().is_some_and(|t| t.leads(way)) {
            return;
        }
        // As when another screen is picked: what's typed in a setting counts.
        // The screen hears of it before one leaves.
        let focus = window.focused(cx);
        kit::commit_typing(window, cx);
        cx.defer_in(window, move |walk, window, cx| {
            walk.leave(way, focus, window, cx)
        });
    }

    fn leave(
        &mut self,
        way: NavigationDirection,
        focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.look(window, cx);
        let Some(trail) = &mut self.trail else {
            return;
        };
        let screen = screen_of(self.panel.read(cx), &self.of, trail.here.screen);
        trail.here.place = screen.left(&trail.here.place, cx);
        trail.here.focus = focus.clone();
        let (panel, of) = (self.panel.clone(), &self.of);
        let went = trail.go(way, |stop| {
            panel.update(cx, |p, cx| {
                let arrival = screen_of(p, of, stop.screen).go(&stop.place, cx);
                if let (Of::Panel, Arrival::There) = (of, arrival) {
                    p.pick(stop.screen, cx);
                }
                arrival
            })
        });
        if !went {
            // Its typing went on.
            if let Some(focus) = focus.filter(|_| window.focused(cx).is_none()) {
                focus.focus(window, cx);
            }
            return;
        }
        let focus = trail.here.focus.take();
        let stayed = focus.as_ref().is_some_and(|f| f.is_rendered(window));
        self.arrived = Some(Arrived { focus, stayed });
        // It may have got near only.
        let here = self.here(cx);
        if let Some(trail) = &mut self.trail {
            trail.here = here;
        }
        cx.notify();
    }
}

fn screen_of<'a>(panel: &'a Panel, of: &'a Of, index: usize) -> &'a dyn AnyScreen {
    match of {
        Of::Panel => panel.screens[index].as_ref(),
        Of::Feature(screen) => screen.as_ref(),
    }
}

/// Where a key goes, if it's one of ours that nobody took.
fn way_of(ev: &KeystrokeEvent) -> Option<NavigationDirection> {
    let m = ev.keystroke.modifiers;
    let ours = ev.action.is_none() && m.alt && m.number_of_modifiers() == 1;
    if !ours || kit::takes_input(&ev.context_stack) {
        return None;
    }
    match ev.keystroke.key.as_str() {
        "left" => Some(NavigationDirection::Back),
        "right" => Some(NavigationDirection::Forward),
        _ => None,
    }
}

/// The evdev code of the arrow for it.
fn arrow_of(way: NavigationDirection) -> u16 {
    match way {
        NavigationDirection::Back => 105,
        NavigationDirection::Forward => 106,
    }
}

/// Whether Alt and the arrow are a hotkey of Dopamisk's: that works whatever
/// has the focus, and a press isn't to do both. `arrow` is its evdev code.
#[cfg(unix)]
pub fn is_hotkey(arrow: u16, config: &Config) -> bool {
    const ALT: u16 = 56;
    crate::keyboard_listener::is_bound(config, arrow, &[ALT])
}

/// A hotkey's press doesn't get to a window there.
#[cfg(not(unix))]
pub fn is_hotkey(_: u16, _: &Config) -> bool {
    false
}

/// Put the keyboard where it was when the place was left; else leave it, if
/// the screen has put it somewhere; else at the start. Once it's drawn.
fn follow(arrived: Arrived, start: &FocusHandle, window: &mut Window, cx: &mut App) {
    let Arrived { focus, stayed } = arrived;
    let focus = focus.filter(|f| f.is_rendered(window));
    let now = window.focused(cx).is_some_and(|f| f.is_rendered(window));
    match focus {
        Some(focus) if !stayed || !now => focus.focus(window, cx),
        _ if now => {}
        _ => start.focus(window, cx),
    }
}

impl Render for Walk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.trail.is_none() {
            self.look(window, cx);
        }
        if let Some(arrived) = self.arrived.take() {
            let start = self.start.clone();
            window.defer(cx, move |window, cx| follow(arrived, &start, window, cx));
        }
        let walk = cx.weak_entity();
        let go = move |way, window: &mut Window, cx: &mut App| {
            let _ = walk.update(cx, |walk, cx| {
                let now = Instant::now();
                let last = walk.pressed.replace(now);
                if last.is_none_or(|last| now - last >= ECHO) {
                    walk.go(way, window, cx);
                }
            });
        };
        let config = self.panel.read(cx).shared.config(cx);
        div()
            .absolute()
            .track_focus(&self.start)
            .child(kit::side_buttons(config, go))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use NavigationDirection::{Back, Forward};

    fn on(screen: usize, place: Place) -> Stop {
        Stop {
            screen,
            place,
            focus: None,
        }
    }

    fn at(name: &'static str) -> Stop {
        on(0, Place::new(name))
    }

    fn name(stop: &Stop) -> &'static str {
        stop.place.get::<&'static str>().unwrap()
    }

    /// Goes through these, and is at the last.
    fn trail(names: &[&'static str]) -> Trail {
        let mut trail = Trail::new(at(names[0]));
        for name in &names[1..] {
            assert!(trail.at(at(name)).is_some());
        }
        trail
    }

    /// Where one is after going, if there was somewhere.
    fn go(trail: &mut Trail, way: NavigationDirection) -> Option<&'static str> {
        let went = trail.go(way, |_| Arrival::There);
        went.then(|| name(&trail.here))
    }

    #[test]
    fn back_and_forward_again() {
        let mut t = trail(&["list", "form", "map"]);
        assert_eq!(go(&mut t, Back), Some("form"));
        assert_eq!(go(&mut t, Back), Some("list"));
        assert_eq!(go(&mut t, Back), None);
        assert_eq!(name(&t.here), "list");
        assert_eq!(go(&mut t, Forward), Some("form"));
        assert_eq!(go(&mut t, Forward), Some("map"));
        assert_eq!(go(&mut t, Forward), None);
    }

    #[test]
    fn going_elsewhere_drops_what_was_ahead() {
        let mut t = trail(&["a", "b", "c"]);
        go(&mut t, Back);
        t.at(at("d"));
        assert_eq!(go(&mut t, Forward), None);
        assert_eq!(go(&mut t, Back), Some("b"));
    }

    #[test]
    fn staying_is_no_step() {
        let mut t = trail(&["a", "b"]);
        go(&mut t, Back);
        assert!(t.at(at("a")).is_none());
        assert_eq!(go(&mut t, Forward), Some("b"), "nothing was dropped");
    }

    #[test]
    fn the_same_place_on_another_screen_is_another() {
        let mut t = Trail::new(on(0, Place::default()));
        assert!(t.at(on(1, Place::default())).is_some());
        assert!(t.at(on(1, Place::default())).is_none());
        assert!(t.go(Back, |stop| {
            assert_eq!(stop.screen, 0);
            Arrival::There
        }));
    }

    #[test]
    fn what_is_gone_is_skipped_for_good() {
        let mut t = trail(&["a", "gone", "b", "gone", "c"]);
        let visit = |stop: &Stop| match name(stop) {
            "gone" => Arrival::Gone,
            _ => Arrival::There,
        };
        assert!(t.go(Back, visit));
        assert_eq!(name(&t.here), "b");
        assert!(t.go(Back, visit));
        assert_eq!(name(&t.here), "a");
        assert_eq!(go(&mut t, Forward), Some("b"));
        assert_eq!(go(&mut t, Forward), Some("c"));
    }

    #[test]
    fn a_form_that_was_saved_leaves_no_trace() {
        let mut t = trail(&["map", "list", "gone", "list"]);
        let visit = |stop: &Stop| match name(stop) {
            "gone" => Arrival::Gone,
            _ => Arrival::There,
        };
        assert!(t.go(Back, visit));
        assert_eq!(name(&t.here), "map", "not the list once more");
    }

    #[test]
    fn what_cannot_be_reached_now_stays_ahead() {
        let mut t = trail(&["kind", "details", "does", "map"]);
        go(&mut t, Back);
        go(&mut t, Back);
        assert!(!t.go(Forward, |_| Arrival::NotNow));
        assert_eq!(name(&t.here), "details");
        assert_eq!(go(&mut t, Forward), Some("does"));
        assert_eq!(go(&mut t, Forward), Some("map"));
    }

    #[test]
    fn what_moved_by_itself_is_no_step() {
        let place = |name: &'static str, led| on(0, Place::new(name).led(led));
        let mut t = Trail::new(place("here", 0));
        assert!(t.at(place("there", 1)).is_none());
        assert_eq!(name(&t.here), "there");
        assert!(t.at(place("picked", 1)).is_some());
        assert_eq!(go(&mut t, Back), Some("there"));
    }

    #[test]
    fn a_button_that_goes_back_is_back() {
        let place = |name: &'static str, back| on(0, Place::new(name).back(back));
        let mut t = Trail::new(place("kind", 0));
        t.at(place("details", 0));
        t.at(place("kind", 1));
        assert_eq!(go(&mut t, Forward), Some("details"));
    }

    #[test]
    fn a_button_that_goes_back_never_leads_on() {
        let place = |name: &'static str, back| on(0, Place::new(name).back(back));
        // To a step one hasn't seen: an alert begun on the map has its kind.
        let mut t = Trail::new(place("list", 0));
        t.at(place("details", 0));
        t.at(place("kind", 1));
        assert_eq!(go(&mut t, Back), Some("list"));
        assert_eq!(go(&mut t, Forward), Some("kind"));
        assert_eq!(go(&mut t, Forward), Some("details"));
        // Over one in between.
        let mut t = Trail::new(place("list", 0));
        for name in ["kind", "details", "does"] {
            t.at(place(name, 0));
        }
        t.at(place("kind", 1));
        assert_eq!(go(&mut t, Forward), Some("details"));
        assert_eq!(go(&mut t, Forward), Some("does"));
        for name in ["details", "kind", "list"] {
            assert_eq!(go(&mut t, Back), Some(name));
        }
    }

    #[test]
    fn changes_wait_until_there_are_others() {
        let mut forms = Forms::default();
        let first = forms.open().clone();
        forms.leave("half done", true);
        assert!(forms.unsaved() == Some(&first));
        // Another one that's only looked at.
        forms.begin();
        forms.leave("as it was", false);
        assert!(forms.unsaved() == Some(&first));
        assert_eq!(forms.reopen(&first), Some("half done"));
        assert!(forms.unsaved().is_none() && forms.open() == &first);
        // It's open, so there's nothing left to open.
        assert_eq!(forms.reopen(&first), None);
        forms.leave("half done", true);
        forms.begin();
        assert!(forms.changed() && !forms.changed());
        assert!(forms.unsaved().is_none());
    }

    #[test]
    fn it_is_not_endless() {
        let mut t = Trail::new(on(0, Place::new(0)));
        for i in 1..=MOST * 2 {
            t.at(on(0, Place::new(i)));
        }
        assert_eq!(t.behind.len(), MOST);
        assert!(t.go(Back, |_| Arrival::There));
        assert_eq!(t.here.place.get(), Some(&(MOST * 2 - 1)));
    }

    #[test]
    fn a_form_has_what_was_left_in_it_once() {
        let form = Form::<u8>::default();
        let place = Place::new(form.clone());
        assert!(place.is(&Place::new(form.clone())));
        assert!(!place.is(&Place::new(Form::<u8>::default())));
        form.leave(7);
        let led_to = place.get::<Form<u8>>().unwrap();
        assert_eq!(led_to.left(|n| *n), Some(7));
        assert_eq!((led_to.take(), form.take()), (Some(7), None));
    }
}
