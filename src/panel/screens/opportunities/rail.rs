//! The rail at the left: the shelves, as icons, with their names once the
//! pointer or the keyboard is on it.

use std::rc::Rc;
use std::time::Instant;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, FocusHandle, Hsla, Role, ScrollHandle,
    SharedString, Window,
};

use super::moves::{Glide, RAIL};
use super::view::OpportunitiesView;
use super::{card, At, Shelf};
use crate::panel::app::show_screen;
use crate::panel::kit::{frame, icons, opportunity_art as art, Button};
use crate::panel::motion;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;

/// Its names begin to show here, on its way, and are there soon after.
const NAMES: (f32, f32) = (0.35, 0.6);

/// A row, for what changes in it under the pointer.
const SHELF: &str = "shelf";

pub struct Rail {
    pub over: bool,
    glide: Glide,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Rail {
    pub fn new(cx: &mut App) -> Rail {
        Rail {
            over: false,
            glide: Glide::default(),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl Shelf {
    pub fn name(self) -> &'static str {
        match self {
            Shelf::All => "All",
            Shelf::Projects => "Corporation Projects",
            Shelf::Career(career) => career.name(),
            Shelf::Tag(tag) => tag,
        }
    }

    pub fn icon(self) -> Option<&'static str> {
        match self {
            Shelf::All => Some(art::ALL),
            Shelf::Projects => Some(art::PROJECTS),
            Shelf::Career(career) => Some(card::of_career(career)),
            Shelf::Tag(_) => None,
        }
    }
}

impl OpportunitiesView {
    pub(super) fn rail(
        &mut self,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (now, still) = (Instant::now(), motion::is_less(cx));
        let by_key = window.last_input_was_keyboard() && window.is_window_active();
        let within = by_key && self.rail.focus.contains_focused(window, cx);
        // gpui keeps the pointer's last place once it left.
        let open = within || self.rail.over && window.is_window_hovered();
        let glide = &mut self.rail.glide;
        glide.head(if open { 1. } else { 0. }, RAIL, still, now);
        let far = glide.at(now);
        if glide.moves(now) {
            window.request_animation_frame();
        }
        let names = ((far - NAMES.0) / NAMES.1).clamp(0., 1.);
        let wide = size::RAIL + (size::RAIL_OPEN - size::RAIL) * far;

        let title = |says: &'static str| {
            div()
                .flex_none()
                .flex()
                .items_end()
                .h(size::RAIL_PART)
                .pl(size::S16)
                .pb(size::S4)
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .whitespace_nowrap()
                .child(div().opacity(names).child(says))
        };
        let shelves = self.listed.shelves.clone();
        let mut careers = false;
        let mut tags = false;
        let mut list: Vec<AnyElement> =
            vec![title("Features").h(size::RAIL_ROW).into_any_element()];
        for (shelf, count) in shelves {
            match shelf {
                Shelf::Career(_) if !careers => {
                    careers = true;
                    list.push(title("Career Paths").into_any_element());
                }
                Shelf::Tag(_) if !tags => {
                    tags = true;
                    list.push(title("Other Tags").into_any_element());
                }
                _ => {}
            }
            list.push(self.shelf(shelf, count, names, t, window, cx));
        }
        let gear = Button::icon_only("characters", icons::GEAR, "Open Characters")
            .bare()
            .on_click(|_, _, cx| show_screen("EVE Logins", cx));
        div()
            .id("rail")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(wide)
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .track_focus(&self.rail.focus)
            .bg(color(t.surface_raised))
            .border_r_1()
            .border_color(color(t.divider))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.rail.over = *over;
                cx.notify();
            }))
            .child(
                div()
                    .id("shelves")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.rail.scroll)
                    .children(list),
            )
            .child(div().flex_none().px(size::S12).py(size::S8).child(gear))
            .into_any_element()
    }

    fn shelf(
        &self,
        shelf: Shelf,
        count: usize,
        names: f32,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = SharedString::from(format!("shelf-{}", shelf.name()));
        let focus =
            window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        let ring = frame::shows_ring(&focus, window);
        let shown = SharedString::from(format!("{id}-shown"));
        let scroll = self.rail.scroll.clone();
        let reveal = card::reveal(shown, ring, &scroll, &Rc::default(), window, cx);
        let on = match self.state.read(cx).at {
            At::Browse(at) => at == shelf,
            At::Project(..) => shelf == Shelf::Projects,
        };
        let ink = if on { t.text_strong } else { t.text };
        let quiet = if on { t.text_strong } else { t.text_secondary };
        // Under the pointer there's too little left of a quiet one.
        let lit = if on { t.text_strong } else { t.text };
        let here = window.is_window_hovered();
        let (state, by_key) = (self.state.clone(), self.state.clone());
        let icon = shelf.icon().map(|drawing| {
            let icon = art::icon(drawing).size(size::CHECKBOX);
            div()
                .absolute()
                .left(size::S12)
                .child(icon.text_color(color(ink)))
        });
        let name = match icon {
            Some(_) => size::RAIL_NAME,
            None => size::S16,
        };
        let edge = on.then(|| {
            let line = div().absolute().left_0().top_0().bottom_0().w(size::LINE);
            line.bg(color(t.border_primary))
        });
        div()
            .id(id)
            .group(SHELF)
            .role(Role::Link)
            .aria_label(SharedString::from(format!("{}, {count}", shelf.name())))
            .aria_selected(on)
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(size::RAIL_ROW)
            .ml(size::RAIL_INSET)
            .text_size(text::BODY)
            .text_color(color(ink))
            .cursor_pointer()
            .when(on, |d| d.bg(color(t.selected)))
            .when(here && !on, |d| d.hover(|s| s.bg(color(t.hover))))
            .active(|s| s.bg(color(t.pressed)))
            .on_click(move |ev, _, cx| {
                if frame::is_follow(ev) {
                    state.update(cx, |s, cx| s.show(At::Browse(shelf), cx));
                }
            })
            .on_key_down(move |ev, _, cx| {
                if frame::follows(ev) {
                    cx.stop_propagation();
                    by_key.update(cx, |s, cx| s.show(At::Browse(shelf), cx));
                }
            })
            .children(edge)
            .children(icon)
            .child(named(shelf.name(), count, color(quiet), color(lit), names).pl(name))
            .child(reveal)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .into_any_element()
    }
}

/// As wide as in the open rail: nothing moves in it while that opens.
fn named(name: &'static str, count: usize, quiet: Hsla, lit: Hsla, shows: f32) -> Div {
    let count = div().text_color(quiet).child(count.to_string());
    div()
        .flex()
        .flex_none()
        .w(size::RAIL_OPEN - size::RAIL_INSET)
        .pr(size::S16)
        .opacity(shows)
        .whitespace_nowrap()
        .child(div().flex_1().child(name))
        .child(count.group_hover(SHELF, move |s| s.text_color(lit)))
}
