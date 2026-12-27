//! Where a link to a part of a page leads (docs/design.md, Settings): the page
//! scrolls to the part and marks it, and Tab goes on from its start.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, App, Bounds, Div, FocusHandle, IntoElement, Pixels, ScrollHandle,
    Window,
};

use crate::panel::theme::{color, size, tokens};

/// A part of a page that links lead to.
pub struct Landing {
    /// At its top, without anything to see: where Tab goes on from.
    pub start: FocusHandle,
    /// Where it was drawn last.
    drawn: Rc<Cell<Bounds<Pixels>>>,
    /// A link led here, and nothing was pressed since.
    marked: bool,
}

impl Landing {
    pub fn new(cx: &App) -> Self {
        Landing {
            start: cx.focus_handle(),
            drawn: Rc::default(),
            marked: false,
        }
    }

    /// Mark it, scroll its page to it and put the keyboard at its start, once
    /// it's drawn.
    pub fn go_to(&mut self, scroll: &ScrollHandle, window: &mut Window) {
        self.marked = true;
        let (start, drawn, scroll) = (self.start.clone(), self.drawn.clone(), scroll.clone());
        window.on_next_frame(move |window, cx| {
            let mut offset = scroll.offset();
            let from_top = drawn.get().top() - scroll.bounds().top() - size::S16;
            offset.y = (offset.y - from_top).clamp(-scroll.max_offset().y, Pixels::ZERO);
            scroll.set_offset(offset);
            start.focus(window, cx);
            window.refresh();
        });
    }

    /// Something was pressed: it's marked no more. Whether it was.
    pub fn unmark(&mut self) -> bool {
        std::mem::take(&mut self.marked)
    }

    /// The part, with its mark while the keyboard is at its start.
    pub fn around(&self, part: impl IntoElement, window: &Window, cx: &App) -> Div {
        let drawn = self.drawn.clone();
        let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
        let marked = self.marked && self.start.is_focused(window);
        div()
            .relative()
            .child(measure.absolute().inset_0())
            .child(div().absolute().track_focus(&self.start))
            .child(part)
            .when(marked, |d| {
                let bar = div().absolute().top_0().bottom_0().w(size::LINE);
                let ink = color(tokens(window, cx).selected_bar);
                d.child(bar.left(-size::S8).bg(ink))
            })
    }
}
