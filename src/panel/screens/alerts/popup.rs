//! Notifications of our own, over the game, as EVE's: a few small cards
//! on the screen and in the place the user chose. A click on one shows
//! its details in place, and its cross dismisses it. They never take the
//! keyboard, and clicks anywhere else, between two of them included, are
//! the game's.
//!
//! They're in one window (see `panel::layer`), open while there's a card.
//! Its size is fixed, since layer-shell windows are placed when they open;
//! only the cards are drawn, and take clicks. One at a time shows its
//! details: the others are cut short meanwhile, and it scrolls if there
//! still isn't enough room.

use std::cell::RefCell;
use std::pin::pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::future::{select, Either};
use gpui::layer_shell::Anchor;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, AnyWindowHandle, App, Bounds, Context, Edges, Entity,
    IntoElement, Pixels, Render, ScrollHandle, SharedString, Subscription, Task, WeakEntity,
    Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::details;
use crate::alerts::engine::Alert;
use crate::alerts::rules::{PopupSettings, Spot};
use crate::clock::ago;
use crate::eve_monitor;
use crate::intel::positions;
use crate::notifications::Notification;
use crate::notify::{self, Urgency};
use crate::panel::kit::frame::{self, Cut};
use crate::panel::kit::icons;
use crate::panel::layer;
use crate::panel::screens::Shared;
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel::tokens::Tokens;

/// Cards at once; the oldest goes when another comes.
const CARDS: usize = 4;
/// How often to look for those whose time is over.
const TICK: Duration = Duration::from_millis(250);
/// How long to wait to be told which monitor EVE is on.
const ANSWER: Duration = Duration::from_millis(500);

struct Card {
    id: usize,
    alert: Alert,
    until: Instant,
    /// Only shows where they are: another one takes its place.
    sample: bool,
}

pub struct Popups {
    shared: Shared,
    /// The oldest first.
    cards: Vec<Card>,
    next_id: usize,
    /// The card showing its details: it stays until it's closed.
    open: Option<usize>,
    /// How far down its details are.
    scroll: ScrollHandle,
    /// How long ago it says it was.
    age: String,
    window: Option<AnyWindowHandle>,
    opening: bool,
    /// They have to be placed anew once the window is open.
    moved: bool,
    /// How the window was opened.
    placed: PopupSettings,
    tick: Option<Task<()>>,
    /// Why the one that was to show where they are didn't.
    pub trouble: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl Popups {
    pub fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let this: WeakEntity<Self> = cx.weak_entity();
        let subs = vec![
            cx.on_window_closed(move |cx, id| {
                let _ = this.update(cx, |p, _| {
                    if p.window.is_some_and(|w| w.window_id() == id) {
                        p.window = None;
                    }
                });
            }),
            // Its screen went, or the one chosen is back.
            cx.observe(&layer::screens(cx), |p, _, cx| p.place(cx)),
            cx.observe(&shared.store, |p, _, cx| {
                if p.placed != p.shared.config(cx).alerts.popup {
                    p.place(cx);
                }
            }),
        ];
        Popups {
            shared: shared.clone(),
            cards: Vec::new(),
            next_id: 0,
            open: None,
            scroll: ScrollHandle::new(),
            age: String::new(),
            window: None,
            opening: false,
            moved: false,
            placed: shared.config(cx).alerts.popup.clone(),
            tick: None,
            trouble: None,
            _subs: subs,
        }
    }

    /// Whether they can be shown on this desktop.
    pub fn supported(cx: &App) -> bool {
        layer::screens(cx).read(cx).supported() == Some(true)
    }

    pub fn show_sample(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        self.cards.retain(|c| !c.sample);
        self.trouble = None;
        self.add(alert, true, cx);
    }

    pub fn show(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        self.add(alert, false, cx);
    }

    fn add(&mut self, alert: &Alert, sample: bool, cx: &mut Context<Self>) {
        let until = self.until(cx);
        self.next_id += 1;
        self.cards.push(Card {
            id: self.next_id,
            alert: alert.clone(),
            until,
            sample,
        });
        if self.cards.len() > CARDS {
            let oldest = self.cards.iter().position(|c| self.open != Some(c.id));
            self.cards.remove(oldest.unwrap_or(0));
        }
        if self.window.is_none() {
            self.open(cx);
        }
        if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if !matches!(this.update(cx, |p, cx| p.expire(cx)), Ok(true)) {
                    break;
                }
            }));
        }
        cx.notify();
    }

    /// When one that shows from now on goes by itself.
    fn until(&self, cx: &Context<Self>) -> Instant {
        let secs = self.shared.config(cx).alerts.popup.secs.max(1);
        Instant::now() + Duration::from_secs(secs.into())
    }

    /// What a card says, while it's there.
    pub fn note(&self, id: usize) -> Option<&Notification> {
        let card = self.cards.iter().find(|c| c.id == id);
        card.map(|c| &c.alert.note)
    }

    /// Show a card's details, in place of another's.
    fn show_details(&mut self, id: usize, cx: &mut Context<Self>) {
        let until = self.until(cx);
        let before = self.open.replace(id);
        self.scroll = ScrollHandle::new();
        if let Some(card) = self.cards.iter_mut().find(|c| Some(c.id) == before) {
            card.until = until;
        }
        cx.notify();
    }

    /// Whether any is left.
    fn expire(&mut self, cx: &mut Context<Self>) -> bool {
        let before = self.cards.len();
        // Only the cards take the pointer: they stay while it's on them.
        let held = self.window.is_some_and(|w| {
            w.update(cx, |_, window, _| window.is_window_hovered())
                .unwrap_or(false)
        });
        if !held {
            let now = Instant::now();
            let open = self.open;
            self.cards.retain(|c| c.until > now || open == Some(c.id));
        }
        let open = self.cards.iter().find(|c| self.open == Some(c.id));
        let age = open.map(|c| ago(positions::now() - c.alert.note.time));
        let age = age.unwrap_or_default();
        if age != self.age {
            self.age = age;
            cx.notify();
        }
        if self.cards.is_empty() {
            self.close(cx);
            self.tick = None;
        }
        if self.cards.len() != before {
            cx.notify();
        }
        !self.cards.is_empty()
    }

    fn dismiss(&mut self, id: usize, cx: &mut Context<Self>) {
        self.cards.retain(|c| c.id != id);
        self.open.take_if(|open| *open == id);
        if self.cards.is_empty() {
            self.close(cx);
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.window.take() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// Where the settings say now: a window can't be moved.
    fn place(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            self.moved = true;
            return;
        }
        self.close(cx);
        if !self.cards.is_empty() {
            self.open(cx);
        }
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let settings = self.shared.config(cx).alerts.popup.clone();
        self.placed.clone_from(&settings);
        if settings.screen.is_some() {
            let screen = settings.screen.clone();
            self.open_on(screen, settings, cx);
            return;
        }
        // Asked each time they show, and not in between: EVE may have
        // moved, and it costs nothing meanwhile.
        self.opening = true;
        let asked = cx.background_spawn(async { eve_monitor::last_used() });
        let late = cx.background_executor().timer(ANSWER);
        cx.spawn(async move |this, cx| {
            let screen = match select(asked, pin!(late)).await {
                Either::Left((screen, _)) => screen,
                Either::Right(_) => None,
            };
            let _ = this.update(cx, |p, cx| {
                p.opening = false;
                // Changed, or dismissed, meanwhile.
                if std::mem::take(&mut p.moved) || p.cards.is_empty() {
                    p.place(cx);
                } else {
                    p.open_on(screen, settings, cx);
                }
            });
        })
        .detach();
    }

    /// Open them on the monitor `screen`, or on the first one if it isn't
    /// there.
    fn open_on(&mut self, screen: Option<String>, settings: PopupSettings, cx: &mut Context<Self>) {
        let screens = layer::screens(cx);
        let screen = screens.read(cx).pick(screen.as_deref()).cloned();
        let high = (screen.as_ref()).and_then(|s| screens.read(cx).height(&s.name));
        let Some(display) = screen.and_then(|s| layer::display(&s.name, cx)) else {
            self.failed("no monitor to show it on", cx);
            return;
        };
        let (side, edge) = (px(settings.side as f32), px(settings.edge as f32));
        let margin = Edges {
            top: edge,
            bottom: edge,
            left: side,
            right: side,
        };
        // On a low screen, for what's at the end to be on it.
        let room = high.map_or(size::POPUP_H, |high| high - edge * 2.);
        let high = size::POPUP_H.min(room).max(size::POPUP_H_MIN);
        let size = gpui::size(size::POPUP_W, high);
        let options = layer::options(
            "dopamisk-alerts",
            display,
            anchor(settings.spot),
            size,
            margin,
        );
        self.opening = true;
        let popups = cx.entity();
        let opened = cx.open_window(options, move |_, cx| {
            cx.new(|cx| PopupView::new(popups, settings.spot, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |p, cx| {
                p.opening = false;
                let moved = std::mem::take(&mut p.moved);
                match opened {
                    Ok(window) => {
                        p.window = Some(window.into());
                        p.trouble = None;
                        if p.cards.is_empty() || moved {
                            p.place(cx);
                        }
                    }
                    Err(e) => {
                        eprintln!("Alerts: couldn't open the notification: {e:#}");
                        p.failed("the window couldn't be opened", cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The desktop says it instead, but for a sample: it's about ours.
    fn failed(&mut self, why: &str, cx: &mut Context<Self>) {
        for card in self.cards.drain(..) {
            if card.sample {
                let trouble = format!(
                    "Nothing shown: {why}. Until it can be, alerts are sent as desktop \
                     notifications."
                );
                self.trouble = Some(trouble.into());
            } else if !card.alert.desktop {
                // Not those sent there already.
                send_to_desktop(&card.alert);
            }
        }
        cx.notify();
    }
}

pub fn send_to_desktop(alert: &Alert) {
    let note = &alert.note;
    notify::send(&note.title, &note.lines().join("\n"), Urgency::Normal);
}

fn anchor(spot: Spot) -> Anchor {
    match spot {
        Spot::TopLeft => Anchor::TOP | Anchor::LEFT,
        Spot::Top => Anchor::TOP,
        Spot::TopRight => Anchor::TOP | Anchor::RIGHT,
        Spot::BottomLeft => Anchor::BOTTOM | Anchor::LEFT,
        Spot::Bottom => Anchor::BOTTOM,
        Spot::BottomRight => Anchor::BOTTOM | Anchor::RIGHT,
    }
}

struct PopupView {
    popups: Entity<Popups>,
    spot: Spot,
    _sub: Subscription,
}

impl PopupView {
    fn new(popups: Entity<Popups>, spot: Spot, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&popups, |_, _, cx| cx.notify());
        PopupView {
            popups,
            spot,
            _sub: sub,
        }
    }
}

/// What a card has under its title at first.
fn lines(card: &Card, brief: bool, t: &Tokens) -> Vec<AnyElement> {
    let mut lines = card.alert.note.lines();
    if brief {
        lines.truncate(1);
    }
    let last = lines.len().saturating_sub(1);
    let lines = lines.into_iter().enumerate().map(|(i, line)| {
        div()
            .pt(size::S2)
            .pr(size::S12)
            .text_size(text::DETAIL)
            // Secondary is too faint on the hover fill.
            .text_color(color(t.text))
            .map(|d| {
                if i == last && !brief {
                    d.line_clamp(3).text_ellipsis()
                } else {
                    d.truncate()
                }
            })
            .child(line)
            .into_any_element()
    });
    lines.collect()
}

/// Where the cards are, as last laid out.
type Places = Rc<RefCell<Vec<Bounds<Pixels>>>>;

/// Tells where the element it's put in is.
fn note_place(places: &Places) -> impl IntoElement {
    let places = places.clone();
    canvas(
        move |bounds, _, _| places.borrow_mut().push(bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

impl PopupView {
    fn card(&self, card: &Card, places: &Places, window: &Window, cx: &App) -> AnyElement {
        let t = tokens(window, cx);
        let open = self.popups.read(cx).open;
        let shows_details = open == Some(card.id);
        // Room for the one that does.
        let brief = open.is_some() && !shows_details;
        let (popups, id) = (self.popups.clone(), card.id);
        let title = SharedString::from(card.alert.note.title.clone());
        let content = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .pl(size::S12)
            .py(size::S8)
            .child(
                div()
                    .flex_none()
                    // Clear of the cross.
                    .pr(size::S4 + size::POPUP_CLOSE + size::S4)
                    .text_size(text::BODY)
                    .text_color(color(t.text_strong))
                    .line_clamp(if brief { 1 } else { 2 })
                    .text_ellipsis()
                    .child(title.clone()),
            )
            .map(|d| {
                if shows_details {
                    d.children(self.details(card, window, cx))
                } else {
                    d.children(lines(card, brief, &t))
                }
            });
        div()
            .id(("card", id))
            .relative()
            .flex()
            .flex_col()
            .child(note_place(places))
            .map(|d| {
                let frame = |hover, pressed| {
                    let (inside, border) = (color(t.surface_popup), color(t.border_popup));
                    frame::backdrop(Cut::BottomRight, Some(inside), hover, pressed, border)
                };
                if shows_details {
                    return d.min_h_0().child(frame(None, None));
                }
                d.flex_none()
                    .cursor_pointer()
                    .hover(|s| s)
                    .child(frame(Some(color(t.hover)), Some(color(t.pressed))))
                    .on_click(move |_, _, cx| popups.update(cx, |p, cx| p.show_details(id, cx)))
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(size::S2)
                    .bg(color(t.warning)),
            )
            .child(content)
            .child(self.cross(id, &title, &t))
            .into_any_element()
    }

    /// What a card has under its title once it's clicked.
    fn details(&self, card: &Card, window: &Window, cx: &App) -> Vec<AnyElement> {
        let note = &card.alert.note;
        let scroll = &self.popups.read(cx).scroll;
        let known = div()
            .id("details")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pt(size::S4)
            .pr(size::S12)
            .child(details::details(note, window, cx));
        let known = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(known)
            .vertical_scrollbar(scroll);
        let shared = &self.popups.read(cx).shared;
        let actions = details::actions(note, card.id, shared, cx);
        let actions = actions.map(|a| div().flex_none().pt(size::S4).child(a));
        let actions = actions.map(|a| a.into_any_element());
        [known.into_any_element()]
            .into_iter()
            .chain(actions)
            .collect()
    }

    /// What dismisses a card, at its top right.
    fn cross(&self, id: usize, title: &str, t: &Tokens) -> impl IntoElement {
        let popups = self.popups.clone();
        gpui_base::Button::new(("dismiss", id))
            .accessibility_label(format!("Dismiss: {title}"))
            .absolute()
            .top(size::S4)
            .right(size::S4)
            .flex()
            .items_center()
            .justify_center()
            .size(size::POPUP_CLOSE)
            .cursor_pointer()
            .text_color(color(t.text))
            // The card under it isn't hovered or pressed with it.
            .block_mouse_except_scroll()
            .hover(|s| s.bg(color(t.selected)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .child(Icon::new(icons::REMOVE).size(size::ICON))
            .on_click(move |_, _, cx| popups.update(cx, |p, cx| p.dismiss(id, cx)))
    }
}

impl Render for PopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let places = Places::default();
        let cards = self.popups.read(cx).cards.iter();
        let mut cards: Vec<AnyElement> = cards
            .map(|card| self.card(card, &places, window, cx))
            .collect();
        // A new one comes at the far end: those there stay where they are,
        // for a click to land on the one it was meant for.
        if self.spot.is_bottom() {
            cards.reverse();
        }
        // Laid out after them.
        let take_clicks = canvas(
            move |_, window, _| window.set_input_region(Some(&places.borrow())),
            |_, _, _, _| {},
        );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(size::S8)
            .font_family(font(cx))
            .when(self.spot.is_bottom(), |d| d.justify_end())
            .children(cards)
            .child(take_clicks.absolute().size_0())
            // gpui keeps the pointer's last place once it's gone, and takes
            // it to be at the top left before it ever came: what's there
            // would look hovered. Drawn again when this changes.
            .when(!window.is_window_hovered(), |d| {
                d.child(div().absolute().inset_0().occlude())
            })
    }
}
