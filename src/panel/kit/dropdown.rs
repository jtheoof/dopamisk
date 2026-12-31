//! Dropdown (docs/design.md, Dropdown): the field frame (`surface-sunken`
//! fill, 1 px `border-field`, the corner cut), the value in `text`; open,
//! a `surface-popup` list with the current item on `selected-item`.
//! Focus turns the border to the accent; hover fills it with `hover`.
//! The arrow is a small filled `▾`. Disabled: the value in
//! `text-disabled`, no focus.
//!
//! GPUI Kit's `Select` does the work (keyboard, the popup list), drawn
//! without its own frame and restyled through the kit theme (see
//! `theme::restyle_kit`). Its value lives in a `SelectState` entity: use
//! [`Choices`] to hold one and keep it in step with the screen's state.
//! A long list can be in named [`Group`]s.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, DismissEvent, Entity, FocusHandle, Focusable,
    IntoElement, Pixels, RenderOnce, SharedString, Subscription, Window,
};
use gpui_component::select::{Select, SelectDelegate, SelectEvent, SelectItem, SelectState};
use gpui_component::{Icon, IndexPath, Sizable};

use super::frame::{self, Cut};
use super::icons;
use crate::panel::theme::{color, kit_size, size, text, tokens};

/// The group of a dropdown's frame, for its placeholder.
const GROUP: &str = "dropdown";

/// Items of a dropdown under a name of their own.
#[derive(Debug, Clone, PartialEq)]
pub struct Group<T> {
    /// `None` only in a list without groups: GPUI Kit gives all names the
    /// height of the first.
    title: Option<SharedString>,
    pub items: Vec<T>,
}

impl<T> Group<T> {
    pub fn new(title: impl Into<SharedString>, items: Vec<T>) -> Self {
        Group {
            title: Some(title.into()),
            items,
        }
    }

    pub fn title(&self) -> &str {
        self.title.as_deref().unwrap_or_default()
    }
}

/// What GPUI Kit's list asks for what it shows.
pub struct Groups<T>(Vec<Group<T>>);

impl<T: SelectItem + 'static> SelectDelegate for Groups<T> {
    type Item = T;

    fn sections_count(&self, _: &App) -> usize {
        self.0.len()
    }

    fn items_count(&self, section: usize) -> usize {
        self.0.get(section).map_or(0, |g| g.items.len())
    }

    fn item(&self, ix: IndexPath) -> Option<&T> {
        self.0.get(ix.section)?.items.get(ix.row)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        T: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.0.iter().enumerate().find_map(|(section, group)| {
            let row = group.items.iter().position(|i| i.value() == value)?;
            Some(IndexPath::default().section(section).row(row))
        })
    }

    fn render_section_header(
        &self,
        section: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let title = self.0.get(section)?.title.clone()?;
        let t = tokens(window, cx);
        let header = div()
            // In line with the items' text.
            .px(size::S4)
            .pt(size::S8)
            .pb(size::S4)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .child(title);
        Some(header.into_any_element())
    }
}

#[derive(IntoElement)]
pub struct Dropdown<T: SelectItem + 'static> {
    state: Entity<SelectState<Groups<T>>>,
    items: Vec<T>,
    placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    menu_width: Option<Pixels>,
    disabled: bool,
}

impl<T: SelectItem + Clone + 'static> Dropdown<T> {
    pub fn new(choices: &Choices<T>) -> Self {
        Dropdown {
            state: choices.state.clone(),
            items: choices.items().cloned().collect(),
            placeholder: None,
            accessibility_label: None,
            menu_width: None,
            disabled: false,
        }
    }

    /// Shown while nothing is picked: sentence case, capital first.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// What a screen reader calls it ("Forward Key Modifier"): its form
    /// row's label, when the row isn't enough.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// How wide its list is, where the field is too narrow for the names
    /// in it.
    pub fn menu_width(mut self, width: Pixels) -> Self {
        self.menu_width = Some(width);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: SelectItem + 'static> RenderOnce for Dropdown<T>
where
    T::Value: PartialEq,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let disabled = self.disabled;
        let focused = !disabled
            && window.is_window_active()
            && self.state.read(cx).focus_handle(cx).is_focused(window);
        let border = if focused {
            t.border_primary
        } else {
            t.border_field
        };
        let frame = div()
            // The hover fill needs an id (see `frame::backdrop`).
            .id(("dropdown", self.state.entity_id()))
            .group(GROUP)
            .relative()
            .flex()
            .items_center()
            .h(size::CONTROL)
            .w_full()
            .min_w_0()
            .text_size(text::BODY)
            .child(frame::backdrop(
                Cut::BottomRight,
                Some(color(t.surface_sunken)),
                (!disabled).then(|| color(t.hover)),
                (!disabled).then(|| color(t.pressed)),
                color(border),
            ));
        if disabled {
            // GPUI Kit draws a disabled value in its placeholder colour:
            // draw it ourselves, in `text-disabled`, and take no focus.
            let current = self.state.read(cx).selected_value();
            let title = self
                .items
                .iter()
                .find(|i| Some(i.value()) == current)
                .map(|i| i.title())
                .or(self.placeholder)
                .unwrap_or_default();
            return frame
                .text_color(color(t.text_disabled))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .px(size::S8)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .relative()
                        .pr(size::S8)
                        .child(Icon::new(icons::caret_down()).size(size::ICON_SMALL)),
                );
        }
        // The placeholder drawn by us, for its colour: `text-secondary` is
        // too faint on `hover` and `pressed`. GPUI Kit gets a blank one,
        // and a screen reader ours with the name.
        let empty = self.state.read(cx).selected_value().is_none();
        let placeholder = self.placeholder.filter(|_| empty);
        let name = match (self.accessibility_label, &placeholder) {
            (Some(label), Some(p)) => Some(format!("{label}: {p}").into()),
            (label, p) => label.or(p.clone()),
        };
        frame
            .cursor_pointer()
            .hover(|s| s)
            .text_color(color(t.text))
            .when_some(placeholder.clone(), |d, p| {
                d.child(
                    div()
                        // For the hover colour, as the frame's fill.
                        .id("placeholder")
                        .absolute()
                        .left_0()
                        .right(size::CONTROL)
                        .px(size::S8)
                        .truncate()
                        .text_color(color(t.text_secondary))
                        .group_hover(GROUP, |s| s.text_color(color(t.text)))
                        .child(p),
                )
            })
            .child(
                Select::new(&self.state)
                    .appearance(false)
                    .with_size(kit_size())
                    .icon(icons::caret_down())
                    .when(placeholder.is_some(), |s| s.placeholder(" "))
                    .when_some(self.menu_width, |s, width| s.menu_width(width))
                    .when_some(name, |s, l: SharedString| s.accessibility_label(l))
                    .w_full()
                    .h_full(),
            )
    }
}

/// An item of a dropdown: a value and what it's called.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice<V> {
    pub value: V,
    pub label: SharedString,
}

impl<V> Choice<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Choice {
            value,
            label: label.into(),
        }
    }
}

impl<V: Clone + PartialEq + 'static> SelectItem for Choice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &V {
        &self.value
    }
}

/// A dropdown's state and the items it was last given, so they're only
/// replaced when they change (replacing them closes an open list).
pub struct Choices<T: SelectItem + 'static> {
    state: Entity<SelectState<Groups<T>>>,
    groups: Vec<Group<T>>,
    /// What has the keyboard while the list is closed.
    field: FocusHandle,
    /// The same items in another order, for once the list is closed.
    waiting: Rc<RefCell<Option<Vec<Group<T>>>>>,
}

/// Whether all that differs is the order of the items.
fn only_moved<T: PartialEq>(before: &[Group<T>], now: &[Group<T>]) -> bool {
    let same = |a: &Group<T>, b: &Group<T>| {
        a.title == b.title
            && a.items.len() == b.items.len()
            && a.items.iter().all(|item| b.items.contains(item))
    };
    before.len() == now.len() && before.iter().zip(now).all(|(a, b)| same(a, b))
}

impl<T: SelectItem + 'static> Choices<T> {
    /// The items last given.
    pub fn items(&self) -> impl Iterator<Item = &T> {
        self.groups.iter().flat_map(|g| &g.items)
    }

    /// For the keyboard to go to the dropdown.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl<T: SelectItem + PartialEq + Clone + 'static> Choices<T> {
    /// A dropdown calling `on_pick` with the value picked. Keep the
    /// subscription in the view.
    pub fn new<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, T::Value, &mut Window, &mut Context<V>) + 'static,
    ) -> (Self, Subscription)
    where
        T::Value: Clone,
    {
        let state = cx.new(|cx| SelectState::new(Groups(Vec::new()), None, window, cx));
        let sub = cx.subscribe_in(
            &state,
            window,
            move |this, _, ev: &SelectEvent<Groups<T>>, window, cx| {
                if let SelectEvent::Confirm(Some(v)) = ev {
                    on_pick(this, v.clone(), window, cx);
                }
            },
        );
        let waiting: Rc<RefCell<Option<Vec<Group<T>>>>> = Rc::default();
        let put = waiting.clone();
        let closed = cx.subscribe_in(
            &state,
            window,
            move |_, state, _: &DismissEvent, window, cx| {
                if let Some(groups) = put.take() {
                    state.update(cx, |s, cx| s.set_items(Groups(groups), window, cx));
                }
            },
        );
        (
            Choices {
                field: state.read(cx).focus_handle(cx),
                state,
                groups: Vec::new(),
                waiting,
            },
            Subscription::join(sub, closed),
        )
    }

    /// Show `items` with `selected` picked, touching the widget only
    /// where it differs.
    pub fn set(
        &mut self,
        items: Vec<T>,
        selected: Option<&T::Value>,
        window: &mut Window,
        cx: &mut App,
    ) where
        T::Value: PartialEq,
    {
        let group = Group { title: None, items };
        self.set_groups(vec![group], selected, window, cx);
    }

    /// [`Choices::set`] with the items in groups.
    pub fn set_groups(
        &mut self,
        groups: Vec<Group<T>>,
        selected: Option<&T::Value>,
        window: &mut Window,
        cx: &mut App,
    ) where
        T::Value: PartialEq,
    {
        if self.groups != groups {
            let is_open = self.focus_handle(cx) != self.field;
            // No row moves under the pointer.
            let waits = is_open && only_moved(&self.groups, &groups);
            self.groups = groups.clone();
            self.waiting.replace(waits.then(|| groups.clone()));
            if !waits {
                self.state
                    .update(cx, |s, cx| s.set_items(Groups(groups), window, cx));
            }
        }
        let current = self.state.read(cx).selected_value().cloned();
        if current.as_ref() != selected {
            self.state.update(cx, |s, cx| match selected {
                Some(v) => s.set_selected_value(v, window, cx),
                None => s.set_selected_index(None, window, cx),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_new_order_from_new_items() {
        let of =
            |title: &str, items: &[&'static str]| Group::new(title.to_string(), items.to_vec());
        let before = [of("General", &["Main"]), of("Characters", &["Ana", "Bram"])];
        let moved = [of("General", &["Main"]), of("Characters", &["Bram", "Ana"])];
        assert!(only_moved(&before, &moved));
        let new = [
            of("General", &["Main"]),
            of("Characters", &["Bram", "Cleo"]),
        ];
        assert!(!only_moved(&before, &new));
        assert!(!only_moved(&before, &moved[..1]));
    }
}
