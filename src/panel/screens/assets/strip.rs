//! The strip of filters under the toolbar, and its button. A filter is a
//! checkbox with a menu; while one is made or changed, the [`Form`] is in the
//! strip's place.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Bounds, ClickEvent, Context, Div, Entity,
    FocusHandle, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollHandle,
    Window,
};
use gpui_component::Icon;

use super::form::Form;
use super::{Assets, AssetsView};
use crate::assets::filter::{Filter, JOINED, SEVERAL};
use crate::feed::News;
use crate::panel::chrome::over_corner;
use crate::panel::kit::{
    column, content_size, icons, Button, Checkbox, HelpIcon, MenuItem, Note, Tip as _, Tone,
};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// A scrollbar that doesn't fade: nothing else says there's more.
pub fn always_there(id: &'static str, scroll: &ScrollHandle) -> impl IntoElement {
    gpui_base::Scrollbar::vertical(scroll)
        .id(id)
        .mode(gpui_base::ScrollbarMode::Always)
}

/// What the view keeps for it.
pub struct Strip {
    pub form: Option<Entity<Form>>,
    /// The filter whose menu is open.
    menu_of: Option<String>,
    focuses: HashMap<String, FocusHandle>,
    new: FocusHandle,
    /// Where each was drawn, for its menu to open there by the keyboard.
    places: Rc<RefCell<HashMap<String, Place>>>,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy)]
struct Place {
    bounds: Bounds<Pixels>,
    /// There's no room for its whole name.
    cut: bool,
}

impl Strip {
    pub fn new(cx: &mut App) -> Strip {
        Strip {
            form: None,
            menu_of: None,
            focuses: HashMap::new(),
            new: cx.focus_handle(),
            places: Rc::default(),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn menu_closed(&mut self) {
        self.menu_of = None;
    }
}

impl AssetsView {
    /// Open the form, or leave it, as the state says.
    pub(super) fn follow_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.draft.is_none() {
            self.strip.form = None;
        } else if self.strip.form.is_none() {
            let (state, shared) = (self.state.clone(), self.shared.clone());
            self.strip.form = Some(cx.new(|cx| Form::new(state, &shared, window, cx)));
        }
        let left = self.state.update(cx, |s, _| s.left.take());
        if let Some(left) = left {
            let focus = match left {
                Some(name) => {
                    // It may be past the lines that are in sight.
                    let filters = self.state.read(cx).settings(cx).in_order();
                    let at = filters.iter().position(|f| f.name == name);
                    if let Some(at) = at {
                        self.strip.scroll.scroll_to_item(at);
                    }
                    self.focus_of(&name, cx)
                }
                None => self.strip.new.clone(),
            };
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
    }

    fn focus_of(&mut self, name: &str, cx: &mut App) -> FocusHandle {
        let focus = self.strip.focuses.entry(name.into());
        focus.or_insert_with(|| cx.focus_handle()).clone()
    }

    /// Shows or hides the strip, with how many are on.
    pub(super) fn filters_button(&self, nobody: bool, t: &Tokens, cx: &App) -> Div {
        let state = self.state.read(cx);
        let shown = !nobody && (state.settings(cx).show_filters || state.draft.is_some());
        let label = if shown {
            "Hide Filters"
        } else {
            "Show Filters"
        };
        let on = match state.draft {
            // The list goes by the one in the form.
            Some(_) => Vec::new(),
            None => state.names_on(cx),
        };
        let tip = match on.is_empty() {
            true => label.to_string(),
            false => format!("{label}. On: {}", on.join(JOINED)),
        };
        let toggle = self.state.clone();
        let button = Button::icon_only("filters", icons::FILTER, label)
            .accessibility_label(tip.clone())
            .tip(tip)
            .selected(shown)
            .disabled(nobody)
            .on_click(move |_, _, cx| toggle.update(cx, |s, cx| s.toggle_filters(cx)));
        let news = News {
            asked: on.len(),
            others: 0,
        };
        over_corner(button, news, t)
    }

    /// The filters, or the one being made.
    pub(super) fn filters(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(form) = &self.strip.form {
            return Some(div().flex().flex_none().child(form.clone()));
        }
        let state = self.state.read(cx);
        let settings = state.settings(cx);
        if !settings.show_filters {
            return None;
        }
        let filters: Vec<Filter> = settings.in_order().into_iter().cloned().collect();
        let troubles = settings.troubles();
        let removed = state.removed.is_some();
        let t = tokens(window, cx);
        let boxes: Vec<AnyElement> = filters.iter().map(|f| self.filter(f, &t, cx)).collect();
        let none = boxes.is_empty().then(|| {
            let note = Note::new("There are no filters.", Tone::Secondary).dense();
            div().flex().items_center().h(size::CHECK_ROW).child(note)
        });
        let short = content_size(window).height < size::SHORT;
        let lines = if short { 2. } else { 4. };
        let boxes = div()
            .id("filters-on")
            .role(Role::Group)
            .aria_label("Filters")
            .flex()
            .flex_wrap()
            .gap_x(size::S8)
            // For the ring around what has the keyboard.
            .p(size::S4)
            .pr(size::SCROLLBAR)
            .max_h(size::CHECK_ROW * lines + size::S8)
            .overflow_y_scroll()
            .track_scroll(&self.strip.scroll)
            .children(boxes)
            .children(none);
        let boxes = div()
            .relative()
            // With none, New Filter is next to the line that says so.
            .when(!filters.is_empty(), |d| {
                d.flex_1().min_w(size::FILTER_STRIP)
            })
            .child(boxes)
            .child(always_there("filters-down", &self.strip.scroll));
        let state = self.state.clone();
        let new = Button::new("new-filter", "New Filter")
            .focus(&self.strip.new)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.new_filter(cx)));
        let new = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .ml(size::S4)
            .py(size::S2)
            .child(new)
            .child(HelpIcon::new("several", SEVERAL));
        let removed = removed.then(|| {
            let state = self.state.clone();
            let undo = Button::new("undo", "Undo")
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.undo_remove(cx)));
            div()
                .flex()
                .items_center()
                .gap(size::S12)
                .child(Note::new("Filter removed.", Tone::Secondary))
                .child(undo)
        });
        let troubles = troubles.into_iter();
        let troubles = troubles.map(|says| Note::new(says, Tone::Negative).dense());
        let strip = div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_x(size::S12)
            // In line with the toolbar, past the room for the ring.
            .ml(-size::S4)
            .child(boxes)
            .child(new);
        let all = column(size::S4)
            .flex_none()
            .px(size::S12)
            .pb(size::S4)
            .child(strip)
            .children(removed)
            .children(troubles);
        Some(all)
    }

    fn filter(&mut self, filter: &Filter, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = filter.name.clone();
        let focus = self.focus_of(&name, cx);
        let (state, switched) = (self.state.clone(), name.clone());
        let checkbox = Checkbox::new(gpui::SharedString::from(format!("filter-{name}")))
            .label(name.clone())
            .truncate()
            .checked(state.read(cx).on.contains(&name))
            .focus(&focus)
            .on_change(move |on, _, cx| {
                let name = switched.clone();
                state.update(cx, |s, cx| s.switch(name, on, cx))
            });
        let cut = self.strip.places.borrow().get(&name).is_some_and(|p| p.cut);
        let says = match cut {
            true => format!("{name}\n{}", filter.says()),
            false => filter.says(),
        };
        let lit = self.strip.menu_of.as_ref() == Some(&name);
        let (pressed, clicked, keyed) = (name.clone(), name.clone(), name.clone());
        let menu = div()
            .id(gpui::SharedString::from(format!("menu-of-{name}")))
            .role(Role::Button)
            .aria_label(format!("Menu of {name}"))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(size::ROW_MENU)
            .h(size::CHECK_ROW)
            .text_color(color(if lit { t.text_strong } else { t.text }))
            .when(lit, |d| d.bg(color(t.selected)))
            .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                this.open_filter_menu(&clicked, ev.position(), None, window, cx);
            }))
            .child(Icon::new(icons::MENU).size(size::ICON));
        let (places, placed) = (self.strip.places.clone(), name.clone());
        let place = canvas(
            move |bounds, window, _| {
                let run = window.text_style().to_run(placed.len());
                let name = gpui::SharedString::from(placed.clone());
                let system = window.text_system();
                let name = system.shape_line(name, text::BODY, &[run], None);
                let around = size::CHECKBOX + size::S8 + size::S4 + size::ROW_MENU;
                let cut = name.width > bounds.size.width - around;
                places.borrow_mut().insert(placed, Place { bounds, cut });
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .flex()
            .flex_none()
            .max_w_full()
            .items_center()
            .child(place.absolute().inset_0())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.open_filter_menu(&pressed, ev.position, None, window, cx);
                }),
            )
            .on_key_down(
                cx.listener(move |this, ev: &gpui::KeyDownEvent, window, cx| {
                    let keys = &ev.keystroke;
                    if keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift) {
                        cx.stop_propagation();
                        let place = this.strip.places.borrow().get(&keyed).copied();
                        if let Some(Place { bounds: place, .. }) = place {
                            let height = Some(place.size.height);
                            this.open_filter_menu(&keyed, place.bottom_left(), height, window, cx);
                        }
                    }
                }),
            )
            .child(
                div()
                    .id(gpui::SharedString::from(format!("says-{name}")))
                    .min_w_0()
                    .tip(says)
                    .child(checkbox),
            )
            .child(menu)
            .into_any_element()
    }

    fn open_filter_menu(
        &mut self,
        name: &str,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let does = |does: fn(&mut Assets, &str, &mut Context<Assets>)| {
            let (state, name) = (self.state.clone(), name.to_string());
            move |_: &mut Window, cx: &mut App| state.update(cx, |s, cx| does(s, &name, cx))
        };
        let groups = vec![vec![
            MenuItem::new("Edit", does(Assets::edit_filter)).icon(icons::EDIT),
            MenuItem::new("Remove", does(Assets::remove_filter)).icon(icons::REMOVE),
        ]];
        self.menu_of = None;
        self.strip.menu_of = Some(name.into());
        self.menu
            .update(cx, |m, cx| m.open(groups, at, by_key, window, cx));
        cx.notify();
    }
}
