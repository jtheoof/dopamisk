//! A tab of Settings with several screens: they're columns beside each
//! other, or under each other in a narrow window. It's a screen like them, so
//! the window, its history and its requests needn't know.
//!
//! A link says the screen it leads to, not the tab: that part is scrolled to
//! and marked, and Tab goes on from its start.
//!
//! A form of one of them has the whole tab while it's open.

use gpui::{canvas, div, AnyElement, AnyView, Bounds, Div, FocusHandle, Pixels, ScrollHandle};
use gpui_component::scroll::ScrollableElement as _;

use super::*;
use crate::panel::kit::{column, columns};
use crate::panel::theme::{color, size, tokens};

pub struct Group {
    title: &'static str,
    parts: Vec<Rc<dyn AnyScreen>>,
    seen: Rc<Seen>,
    /// The column of each.
    column_of: Vec<usize>,
    /// The part that a link led to, until it's shown.
    led: Entity<Option<usize>>,
}

/// Which parts are seen: all while the tab is, but for those behind a form.
struct Seen {
    parts: Vec<Rc<dyn AnyScreen>>,
    tab: Cell<bool>,
    form: Cell<Option<usize>>,
}

impl Seen {
    fn is(&self, part: usize) -> bool {
        self.tab.get() && self.form.get().is_none_or(|form| form == part)
    }

    /// Tell those that are seen from now on, or not any more.
    fn look(&self, tab: bool, cx: &mut App) {
        let was: Vec<bool> = (0..self.parts.len()).map(|i| self.is(i)).collect();
        self.tab.set(tab);
        self.form.set(form_of(&self.parts, cx));
        for (i, was) in was.into_iter().enumerate() {
            if self.is(i) != was {
                self.parts[i].shown(!was, cx);
            }
        }
    }
}

/// The part with a form that has the tab.
fn form_of(parts: &[Rc<dyn AnyScreen>], cx: &App) -> Option<usize> {
    parts.iter().position(|s| s.has_the_tab(cx))
}

impl Group {
    pub fn tab(
        title: &'static str,
        columns: Vec<Vec<Rc<dyn AnyScreen>>>,
        cx: &mut App,
    ) -> Rc<dyn AnyScreen> {
        let led = cx.new(|_| None);
        let numbered = columns.into_iter().enumerate();
        let (column_of, parts) = numbered
            .flat_map(|(i, parts)| parts.into_iter().map(move |part| (i, part)))
            .unzip();
        let parts: Vec<Rc<dyn AnyScreen>> = parts;
        let seen = Rc::new(Seen {
            parts: parts.clone(),
            tab: Cell::default(),
            form: Cell::default(),
        });
        for part in &parts {
            let seen = seen.clone();
            let changed = move |cx: &mut App| {
                if seen.form.get() != form_of(&seen.parts, cx) {
                    seen.look(seen.tab.get(), cx);
                }
            };
            part.observe(Box::new(changed), cx).detach();
        }
        Rc::new(Group {
            title,
            parts,
            seen,
            column_of,
            led,
        })
    }

    fn part(&self, title: &str, cx: &App) -> Option<usize> {
        self.parts.iter().position(|s| s.holds(title, cx))
    }
}

impl AnyScreen for Group {
    fn title(&self, _: &App) -> SharedString {
        self.title.into()
    }

    fn holds(&self, title: &str, cx: &App) -> bool {
        self.title == title || self.part(title, cx).is_some()
    }

    fn lead_to(&self, title: &str, cx: &mut App) {
        // The tab itself is no part of it, even one that's called the same.
        let part = (title != self.title).then(|| self.part(title, cx));
        let part = part.flatten();
        // A form is in the way: it waits, with what's in it, unless it's busy.
        let form = form_of(&self.parts, cx).filter(|_| part.is_some());
        if let Some(form) = form {
            if self.parts[form].go(&Place::default(), cx) != Arrival::There {
                return;
            }
        }
        self.led.update(cx, |led, cx| {
            *led = part;
            cx.notify();
        });
    }

    fn icon(&self) -> Icon {
        self.parts[0].icon()
    }

    fn news(&self, _: &App) -> News {
        News::default()
    }

    fn above(&self, _: &App) -> Option<AnyElement> {
        None
    }

    fn has_the_tab(&self, _: &App) -> bool {
        false
    }

    fn unsaved(&self, _: &App) -> Option<AnyElement> {
        None
    }

    fn default_size(&self) -> (u32, u32) {
        self.parts[0].default_size()
    }

    fn fills(&self) -> bool {
        true
    }

    fn view(&self, shared: &Shared, window: &mut Window, cx: &mut App) -> AnyView {
        let parts = self.parts.iter().zip(&self.column_of);
        let parts = parts.map(|(screen, column)| Part {
            screen: screen.clone(),
            column: *column,
            view: screen.view(shared, window, cx),
            start: cx.focus_handle(),
            drawn: Rc::default(),
        });
        let parts: Vec<Part> = parts.collect();
        let led = self.led.clone();
        let view = cx.new(|cx| GroupView {
            _subs: vec![cx.observe(&led, |_, _, cx| cx.notify())],
            parts,
            led,
            marked: None,
            form: None,
            form_start: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        });
        // What's over the columns is of the parts.
        for screen in &self.parts {
            let weak = view.downgrade();
            let changed = move |cx: &mut App| {
                let _ = weak.update(cx, |_, cx| cx.notify());
            };
            let sub = screen.observe(Box::new(changed), cx);
            view.update(cx, |view, _| view._subs.push(sub));
        }
        view.into()
    }

    fn shown(&self, visible: bool, cx: &mut App) {
        self.seen.look(visible, cx);
    }

    fn request(&self, request: &UiRequest, cx: &mut App) {
        self.parts.iter().for_each(|s| s.request(request, cx));
    }

    fn opens_for(&self, request: &UiRequest) -> bool {
        self.parts.iter().any(|s| s.opens_for(request))
    }

    fn busy(&self, cx: &App) -> Option<&'static str> {
        self.parts.iter().find_map(|s| s.busy(cx))
    }

    fn menu(&self, _: &App) -> Groups {
        Groups::new()
    }

    /// One place, but for the forms: all of it is in sight, or a scroll away.
    fn place(&self, cx: &App) -> Place {
        Place::of_all(self.parts.iter().map(|s| s.place(cx)).collect())
    }

    fn go(&self, to: &Place, cx: &mut App) -> Arrival {
        let Some(each) = to.get::<Vec<Place>>() else {
            return Arrival::There;
        };
        let arrivals = self.parts.iter().zip(each).map(|(s, to)| s.go(to, cx));
        let short = arrivals.into_iter().find(|a| *a != Arrival::There);
        short.unwrap_or(Arrival::There)
    }

    fn left(&self, last: &Place, cx: &App) -> Place {
        let Some(each) = last.get::<Vec<Place>>() else {
            return last.clone();
        };
        let left = self
            .parts
            .iter()
            .zip(each)
            .map(|(s, last)| s.left(last, cx));
        Place::of_all(left.collect())
    }

    fn observe(&self, changed: Box<dyn Fn(&mut App)>, cx: &mut App) -> Subscription {
        let changed: Rc<dyn Fn(&mut App)> = changed.into();
        let mut subs = self.parts.iter().map(|screen| {
            let changed = changed.clone();
            screen.observe(Box::new(move |cx| changed(cx)), cx)
        });
        let first = subs.next().expect("a tab has a screen");
        subs.fold(first, Subscription::join)
    }
}

struct Part {
    screen: Rc<dyn AnyScreen>,
    column: usize,
    view: AnyView,
    /// At its top, without anything to see: where Tab goes on from.
    start: FocusHandle,
    /// Where it was drawn last.
    drawn: Rc<Cell<Bounds<Pixels>>>,
}

struct GroupView {
    parts: Vec<Part>,
    led: Entity<Option<usize>>,
    /// The part that a link led to, for as long as the keyboard is at its
    /// start and nothing was pressed.
    marked: Option<usize>,
    /// The part whose form was drawn last, and the start of the form.
    form: Option<usize>,
    form_start: FocusHandle,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl GroupView {
    /// What opened the form, or closed it, is gone: Tab goes on from the start
    /// of what's there now, unless something else took the keyboard.
    fn follow_form(&mut self, form: Option<usize>, window: &mut Window) {
        let was = std::mem::replace(&mut self.form, form);
        if was == form {
            return;
        }
        let start = match (form, was) {
            (None, Some(was)) => self.parts[was].start.clone(),
            _ => self.form_start.clone(),
        };
        window.on_next_frame(move |window, cx| {
            let taken = window.focused(cx).is_some_and(|f| f.is_rendered(window));
            if !taken {
                start.focus(window, cx);
            }
        });
    }

    /// Scroll to a part and put the keyboard at its start, once it's drawn.
    fn go_to(&mut self, part: usize, window: &mut Window) {
        let Some(Part { start, drawn, .. }) = self.parts.get(part) else {
            return;
        };
        self.marked = Some(part);
        let (start, drawn, scroll) = (start.clone(), drawn.clone(), self.scroll.clone());
        window.on_next_frame(move |window, cx| {
            let mut offset = scroll.offset();
            let from_top = drawn.get().top() - scroll.bounds().top() - size::S16;
            offset.y = (offset.y - from_top).clamp(-scroll.max_offset().y, Pixels::ZERO);
            scroll.set_offset(offset);
            start.focus(window, cx);
            window.refresh();
        });
    }
}

impl Render for GroupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(part) = self.led.update(cx, |led, _| led.take()) {
            self.go_to(part, window);
        }
        let form = self.parts.iter().position(|p| p.screen.has_the_tab(cx));
        self.follow_form(form, window);
        if let Some(form) = form {
            return div()
                .size_full()
                .child(div().absolute().track_focus(&self.form_start))
                .child(self.parts[form].view.clone())
                .into_any_element();
        }
        let unsaved: Vec<AnyElement> = (self.parts.iter())
            .filter_map(|p| p.screen.unsaved(cx))
            .collect();
        let t = tokens(window, cx);
        let above: Vec<AnyElement> = (self.parts.iter())
            .filter_map(|p| p.screen.above(cx))
            .collect();
        let mut each: Vec<Div> = Vec::new();
        for (i, part) in self.parts.iter().enumerate() {
            let drawn = part.drawn.clone();
            let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
            let marked = self.marked == Some(i) && part.start.is_focused(window);
            let part_view = div()
                .relative()
                .child(measure.absolute().inset_0())
                .child(div().absolute().track_focus(&part.start))
                .child(part.view.clone())
                .when(marked, |d| {
                    let bar = div().absolute().top_0().bottom_0().w(size::LINE);
                    d.child(bar.left(-size::S8).bg(color(t.selected_bar)))
                });
            each.resize_with(each.len().max(part.column + 1), || {
                column(size::SECTION_GAP)
            });
            let last = each.pop().expect("its column");
            each.push(last.child(part_view));
        }
        let page = column(size::SECTION_GAP)
            .p(size::S16)
            .children((!above.is_empty()).then(|| column(size::S8).px(size::S8).children(above)))
            .child(columns(each));
        let page = div()
            .id("parts")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(page);
        let page = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(page)
            .vertical_scrollbar(&self.scroll);
        div()
            .flex()
            .flex_col()
            .size_full()
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.marked.take().is_some() {
                    cx.notify();
                }
            }))
            .children(unsaved)
            .child(page)
            .into_any_element()
    }
}
