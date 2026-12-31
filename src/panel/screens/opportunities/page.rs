//! A project's page.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, relative, AnyElement, App, Bounds,
    ClickEvent, Context, Div, FontWeight, MouseButton, Pixels, Role, SharedString, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::card::{face, of_career, of_mark, progress, reveal, shape};
use super::model::{self, isk, left, number};
use super::moves::{ease, since, RING};
use super::view::{empty, OpportunitiesView};
use super::{At, Shelf};
use crate::intel::positions::now;
use crate::panel::kit::{
    content_size, frame, opportunity_art as art, scroll_by_key, square, thin_meter, Button, Cut,
    Tip as _, Truncated,
};
use crate::panel::routes::{self, Goal, Goals, Routes, To};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::projects::words::{Corporation, Fact, Mark, One, Spot};
use crate::waypoint::Way;

/// So many places have a field of their own.
const PLACES: usize = 6;
/// How much larger the shape behind the head is than a card's.
const LARGER: f32 = 1.4;

impl OpportunitiesView {
    pub(super) fn page(
        &mut self,
        corporation: u64,
        id: &str,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all = self.shared.projects.read(cx).all().clone();
        let Some((corporation, one)) = model::find(&all, corporation, id) else {
            let state = self.state.clone();
            let back = Button::new("back-to-all", "Show All Projects").on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.show(At::Browse(Shelf::Projects), cx))
            });
            let why = "It's over, or whoever saw it has logged out of Dopamisk or left the \
                       corporation.";
            let gone = empty("Project Not Found", why, Some(back.into_any_element()), t);
            return gone.into_any_element();
        };
        let narrow = self.narrow;
        let head = self.head(corporation, one, t, cx);
        let two = |a: Div, b: Div| {
            let half = |d: Div| match narrow {
                true => d.w_full(),
                false => d.flex_1().min_w_0(),
            };
            let both = div().flex().gap(size::S16).when(narrow, |d| d.flex_col());
            both.child(half(a)).child(half(b))
        };
        let filled = self.filled(window);
        let numbers = two(self.numbers(one, filled, t), rewards(one, t));
        let wide = content_size(window).width >= size::OPPORTUNITIES_PLACES;
        let people = self.people(corporation, one, filled, wide, t, cx);
        let intel = self.intel(one, t, window, cx);
        let description = (!one.description.is_empty()).then(|| {
            let words = div().text_size(text::BODY).text_color(color(t.text));
            part("Description", t).child(words.child(one.description.clone()))
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(size::S24)
            .p(size::S16)
            .child(numbers)
            .children(people)
            .children(intel)
            .children(description);
        let scroll = self.page_scroll.clone();
        let ring = frame::shows_ring(&self.page_focus, window);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .track_focus(&self.page_focus)
            .on_key_down(move |ev, window, cx| scroll_by_key(&scroll, ev, window, cx))
            .child(
                div()
                    .id("page")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .child(head)
                    .child(body),
            )
            .vertical_scrollbar(&self.page_scroll)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .into_any_element()
    }

    /// How much of the ring is there: it fills as the page comes.
    fn filled(&self, window: &mut Window) -> f32 {
        let far = since(self.arrived, RING, Instant::now());
        if far < 1. {
            window.request_animation_frame();
        }
        ease(far)
    }

    fn head(&self, corporation: &Corporation, one: &One, t: &Tokens, cx: &App) -> Div {
        let ink = t.card(one.is_completed(), 0.5, false);
        let quiet = color(ink.dim);
        let expires = one.expires.map(|until| match left(until, now()) {
            Some(left) => format!("Expires in {left}"),
            None => "Expired".into(),
        });
        let expires = expires.map(|says| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .text_size(text::DETAIL)
                .text_color(quiet)
                .child(art::icon(art::CLOCK).size(size::ICON))
                .child(says)
        });
        let tag = |icon: Option<&'static str>, says: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(size::S4)
                .h(size::MENU_ITEM)
                .px(size::S8)
                .rounded(size::S4)
                .bg(color(ink.mark))
                .text_size(text::DETAIL)
                .text_color(color(t.text_strong))
                .children(icon.map(|i| art::icon(i).size(size::CARD_MARK_ICON)))
                .child(says)
        };
        let career = one.career.map(|c| tag(Some(of_career(c)), c.name()));
        let kinds = one
            .kind
            .iter()
            .flat_map(|k| k.tags)
            .map(|says| tag(None, says));
        let fill = |amount| linear_color_stop(color(t.surface.mix(ink.tint, amount)), 1.);
        let fill = (linear_color_stop(color(ink.fill), 0.), fill(0.06));
        let name = corporation.name.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(size::S12)
            .p(size::S16)
            .overflow_hidden()
            .bg(linear_gradient(90., fill.0, fill.1))
            .children(shape(one.career, color(ink.tint), LARGER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(self.logo(corporation.id, size::CORPORATION_LOGO_SMALL, t, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(text::CARD_TITLE)
                            .text_color(color(t.text))
                            .children(name.map(|name| Truncated::new("corporation", name))),
                    )
                    .children(expires),
            )
            .child(
                div()
                    .text_size(text::HEADER)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(t.text_strong))
                    .child(one.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(size::S8)
                    .child(tag(Some(art::PROJECTS), Shelf::Projects.name()))
                    .children(career)
                    .children(kinds),
            )
            .children(self.destination(one, t, cx))
    }

    /// Set Destination, if EVE can lead there: not to a whole region.
    fn destination(&self, one: &One, t: &Tokens, cx: &App) -> Option<Div> {
        let goals = one.spots.iter().filter_map(|spot| {
            let system = spot.systems.first().copied();
            Some(Goal::new(spot.goal?, system, spot.name.clone()?, spot.kind))
        });
        let goals: Vec<Goal> = goals.collect();
        let (first, several) = (goals.first()?, goals.len() > 1);
        let (first, end) = (first.id, first.system);
        let (shared, menu) = (self.shared.clone(), self.menu.clone());
        let place = Rc::new(Cell::new(Bounds::default()));
        let drawn = place.clone();
        let button = Button::new("destination", "Set Destination")
            .cut(Cut::Both)
            .on_click(move |ev, window, cx| {
                let groups = vec![Goals {
                    title: "",
                    goals: goals.clone(),
                }];
                let to = To::Places {
                    groups,
                    left_out: 0,
                };
                let by_key = matches!(ev, ClickEvent::Keyboard(_));
                let (menu, place) = (menu.clone(), place.clone());
                // Whose portrait is beside it.
                let (shown, all) = (routes::unticked(&shared, cx), shared.clone());
                Routes::looked_up(&shared, window, cx, move |routes, window, cx| {
                    // Somebody else may be alone in the game by now: the menu
                    // says who first.
                    let is_shown = routes::unticked(&all, cx) == shown;
                    if !several && !routes.is_choice(cx) && is_shown {
                        return routes.send(Way::Set(first), end, cx);
                    }
                    let make = move |cx: &App| vec![routes.items(&to, cx)];
                    menu.update(cx, |menu, cx| {
                        menu.open_under(make, place.get(), by_key, window, cx)
                    });
                });
            });
        let whose = routes::unticked(&self.shared, cx).map(|(id, name)| {
            let face = face(self.face_of(id, cx), size::ROW_PICTURE, t);
            face.id("whose-route").flex_none().tip(name)
        });
        let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
        Some(
            div()
                .relative()
                .flex()
                .flex_col()
                .child(measure.absolute().inset_0())
                .child(button),
        )
        .map(|button| match whose {
            Some(whose) => (div().flex().items_center().gap(size::S8))
                .child(button.flex_1().min_w_0())
                .child(whose),
            None => button,
        })
    }

    fn numbers(&self, one: &One, filled: f32, t: &Tokens) -> Div {
        let ink = t.card(one.is_completed(), 0., false);
        let kind = one.kind;
        let quiet = color(t.text_secondary);
        let icon = kind.map(|k| {
            let icon = art::icon(of_mark(k.mark)).size(size::CARD_MARK);
            icon.text_color(quiet)
        });
        let ring = progress(size::PROJECT_RING, one.share() * filled, color(ink.ring), t);
        let done = format!("{:.0}%", (one.share() * 100.).floor());
        part("Progress", t).child(
            div()
                .flex()
                .items_center()
                .gap(size::S16)
                .child(ring.children(icon))
                .child(
                    div()
                        .min_w_0()
                        .text_size(text::DETAIL)
                        .text_color(quiet)
                        .child(
                            div()
                                .text_size(text::HEADER)
                                .font_weight(FontWeight::BOLD)
                                .text_color(color(t.text_strong))
                                .child(number(one.progress.current)),
                        )
                        .child(format!("/ {}", number(one.progress.desired)))
                        .child(
                            div()
                                .flex()
                                .gap(size::S8)
                                .child(div().text_color(color(t.text)).child(done))
                                .children(kind.map(|k| k.counts)),
                        ),
                ),
        )
    }

    /// The player's characters who may see it: what they gave, and what they
    /// can still get for it.
    fn people(
        &self,
        of: &Corporation,
        one: &One,
        filled: f32,
        wide: bool,
        t: &Tokens,
        cx: &App,
    ) -> Option<Div> {
        if of.members.is_empty() {
            return None;
        }
        let quiet = color(t.text_secondary);
        let pays = one.reward.is_some() && one.terms.reward_per_contribution.is_some();
        let cells = |name: AnyElement, given: AnyElement, earns: Option<AnyElement>| {
            let cell = |wide: f32| div().flex().items_center().min_w_0().w(relative(wide));
            div()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(color(t.divider))
                .child(cell(0.38).pr(size::S8).child(name))
                .child(cell(0.32).child(given))
                .child(cell(0.3).justify_end().children(earns))
        };
        let words = |says: &'static str| div().child(says).into_any_element();
        let earns = pays.then(|| words("Can Still Earn"));
        let head = cells(words("Name"), words("Contributed"), earns)
            .h(size::TABLE_ROW)
            .text_size(text::DETAIL)
            .text_color(quiet);
        let limit = one.terms.participation_limit.filter(|l| *l > 0);
        let ring = color(t.card(false, 0., false).ring);
        let name = |id: &u64| self.names.get(id).cloned().unwrap_or_default();
        let mut members: Vec<(&u64, String)> = of.members.iter().map(|id| (id, name(id))).collect();
        (self.shared.lineup.read(cx).order).sort(&mut members, |(_, name)| name);
        let rows = members.into_iter().map(|(id, name)| {
            let who = div()
                .flex()
                .items_center()
                .w_full()
                .min_w_0()
                .gap(size::S8)
                .child(face(self.face_of(*id, cx), size::ROW_PICTURE, t))
                .child(Truncated::new(("who", *id as usize), name));
            let given = one.given.get(id).copied();
            let says = match (given, limit) {
                // EVE hasn't said yet.
                (None, _) => "…".to_string(),
                (Some(given), Some(limit)) => format!("{} / {}", number(given), number(limit)),
                (Some(given), None) => number(given),
            };
            let says = match wide {
                true => says,
                false => format!("Contributed {says}"),
            };
            let meter = given.zip(limit).filter(|_| wide).map(|(given, limit)| {
                let share = given as f32 / limit as f32;
                let meter = div().flex().flex_none().w(size::PROJECT_METER);
                meter.child(thin_meter(share.min(1.) * filled, ring, *t))
            });
            let gave = div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .when(wide, |d| d.pr(size::S24))
                .gap(size::S8)
                .whitespace_nowrap()
                .child(says)
                .children(meter);
            let earns = given.and_then(|_| one.can_earn(*id));
            let earns = earns
                .filter(|_| pays)
                .map(|earns| match one.is_at_limit(*id) {
                    true => div()
                        .text_color(quiet)
                        .child("Limit Reached")
                        .into_any_element(),
                    false => {
                        let earns = match wide {
                            true => isk(earns),
                            false => format!("Can still earn {}", isk(earns)),
                        };
                        div().whitespace_nowrap().child(earns).into_any_element()
                    }
                });
            if !wide {
                // Large numbers have no room beside each other: each goes on
                // a line of its own where it has to.
                let numbers = div()
                    .flex()
                    .flex_wrap()
                    .gap_x(size::S16)
                    .pl(size::S24 + size::S4);
                let numbers = numbers.text_size(text::DETAIL).text_color(quiet);
                return div()
                    .flex()
                    .flex_col()
                    .gap(size::S4)
                    .py(size::S8)
                    .border_b_1()
                    .border_color(color(t.divider))
                    .text_size(text::BODY)
                    .child(who)
                    .child(numbers.child(div().child(gave.w_auto())).children(earns));
            }
            cells(who.into_any_element(), gave.into_any_element(), earns)
                .h(size::PROJECT_ROW)
                .text_size(text::BODY)
        });
        let table = div().flex().flex_col().when(wide, |d| d.child(head));
        let table = table.children(rows);
        Some(part("Your Characters", t).child(table))
    }

    fn intel(
        &self,
        one: &One,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let says = |says: String| div().child(says).into_any_element();
        let method = match one.kind {
            None => Some(("Asking EVE…", Mark::Other)),
            // One that's new to EVE has no name here.
            Some(kind) => Some((kind.name, kind.mark)).filter(|(name, _)| !name.is_empty()),
        };
        let method = method
            .map(|(name, mark)| field("Contribution Method", of_mark(mark), says(name.into()), t));
        let mut fields: Vec<Div> = Vec::new();
        let place = |label: &'static str, inside| field(label, art::PLACE, inside, t);
        for (i, spot) in one.spots.iter().take(PLACES).enumerate() {
            let spot = self.spot(i, spot, t, window, cx);
            fields.extend(spot.map(|spot| place("Location", spot)));
        }
        let more = one.spots.len().saturating_sub(PLACES);
        if more > 0 {
            fields.push(place("More Locations", says(more.to_string())));
        }
        // Not of a kind whose places aren't known here.
        let is_known = one.kind.is_some_and(|k| k.mark != Mark::Other);
        if one.spots.is_empty() && is_known {
            fields.push(place("Location", says("Anywhere".into())));
        }
        let facts = one
            .facts
            .iter()
            .map(|fact: &Fact| field(fact.label, of_mark(fact.icon), says(fact.says.clone()), t));
        let mut all = facts.chain(fields).peekable();
        if method.is_none() && all.peek().is_none() {
            return None;
        }
        let all = all.map(|field| match self.narrow {
            true => field.w_full(),
            // Two beside each other.
            false => field.flex_1().min_w(relative(0.45)),
        });
        let all = div().flex().flex_wrap().gap(size::S12).children(all);
        let both = div().flex().flex_col().gap(size::S12);
        Some(part("Operational Intel", t).child(both.children(method).child(all)))
    }

    /// A place, with the menu of its system. None for what isn't a place that
    /// has a name here.
    fn spot(
        &self,
        i: usize,
        spot: &Spot,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Only a structure can be one to go to that EVE doesn't name.
        let unknown = || spot.goal.map(|_| "Unknown Structure".to_string());
        let name = spot.name.clone().or_else(unknown)?;
        let system = match spot.systems[..] {
            [system] => Some(system),
            _ => None,
        };
        let words = Truncated::new(("place", i), name.clone());
        let spot_id = ("spot", i);
        let Some(system) = system else {
            let spot = div().id(spot_id).min_w_0().w_full().child(words);
            return Some(spot.into_any_element());
        };
        let focus = window.use_keyed_state(("spot-focus", i), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        });
        let focus = focus.read(cx).clone();
        let ring = frame::shows_ring(&focus, window);
        let drawn: Rc<Cell<Bounds<Pixels>>> = Rc::default();
        let shown = SharedString::from(format!("spot-{i}-shown"));
        let reveal = reveal(shown, ring, &self.page_scroll, &drawn, window, cx);
        let menu = self.does().menu;
        let at_pointer = menu.clone();
        // Under it.
        let open = Rc::new(move |window: &mut Window, cx: &mut App| {
            let drawn = drawn.get();
            let high = drawn.size.height;
            menu(system, drawn.bottom_left(), Some(high), window, cx);
        });
        let by_key = open.clone();
        let spot = div()
            .id(spot_id)
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            // As large as its field.
            .min_h(size::CONTROL)
            .mx(-size::S8)
            .my(-size::S4)
            .px(size::S8)
            .role(Role::Button)
            .aria_label(SharedString::from(name))
            .track_focus(&focus)
            .cursor_pointer()
            .hover(|s| s.bg(color(t.hover)).text_color(color(t.on_fill().text)))
            .active(|s| s.bg(color(t.pressed)))
            .on_click(move |_, window, cx| open(window, cx))
            .on_key_down(move |ev, window, cx| {
                if frame::is_menu(ev) {
                    cx.stop_propagation();
                    by_key(window, cx);
                }
            })
            .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                cx.stop_propagation();
                at_pointer(system, ev.position, None, window, cx);
            })
            .child(words)
            .child(reveal)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
        Some(spot.into_any_element())
    }
}

/// A part of the page, under its title.
fn part(title: &'static str, t: &Tokens) -> Div {
    let title = div()
        .text_size(text::PART)
        .text_color(color(t.text))
        .child(title);
    div().flex().flex_col().gap(size::S8).child(title)
}

/// An icon on its own ground.
fn tile(icon: &'static str, t: &Tokens) -> Div {
    square(size::CONTROL)
        .bg(color(t.control_fill_neutral))
        .child(
            art::icon(icon)
                .size(size::CHECKBOX)
                .text_color(color(t.text)),
        )
}

fn field(label: &'static str, icon: &'static str, inside: AnyElement, t: &Tokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(size::S4)
        .text_size(text::DETAIL)
        .child(div().text_color(color(t.text_secondary)).child(label))
        .child(
            div().flex().gap(size::S4).child(tile(icon, t)).child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .min_h(size::CONTROL)
                    .px(size::S8)
                    .py(size::S4)
                    .bg(color(t.control_fill_neutral))
                    .text_size(text::BODY)
                    .text_color(color(t.text))
                    .child(inside),
            ),
        )
}

fn rewards(one: &One, t: &Tokens) -> Div {
    let quiet = color(t.text_secondary);
    let line = |icon, pays: f64, says: &'static str| {
        let words = div()
            .min_w_0()
            .text_size(text::BODY)
            .text_color(color(t.text_strong))
            .child(isk(pays))
            .child(div().text_size(text::DETAIL).text_color(quiet).child(says));
        div()
            .flex()
            .items_center()
            .gap(size::S12)
            .child(tile(icon, t))
            .child(words)
    };
    let rewards = part("Rewards", t);
    let Some(reward) = one.reward else {
        let nothing = div().text_size(text::BODY).text_color(quiet);
        return rewards.child(nothing.child("This project pays no ISK."));
    };
    let each = one.terms.reward_per_contribution.zip(one.kind);
    let each = each.map(|(pays, kind)| line(of_mark(kind.mark), pays, kind.per));
    let rest = line(art::ISK, reward.remaining, "Available in Project");
    rewards.child(rest).children(each)
}
