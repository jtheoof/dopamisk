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
//! A long list can be in named [`Group`]s, and have a search field
//! ([`Choices::searched`]).

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, DismissEvent, Entity, FocusHandle, Focusable,
    HighlightStyle, IntoElement, Pixels, RenderOnce, SharedString, StyledText, Subscription, Task,
    UnderlineStyle, WeakEntity, Window,
};
use gpui_base::actions::Cancel;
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
pub struct Groups<T: SelectItem + 'static> {
    all: Vec<Group<T>>,
    /// Those with what's typed in the search field.
    found: Vec<Group<T>>,
    typed: Rc<Typed<T>>,
}

/// What's in the search field, and the dropdown it's of.
struct Typed<T: SelectItem + 'static> {
    text: RefCell<String>,
    state: RefCell<Option<WeakEntity<SelectState<Groups<T>>>>>,
}

impl<T: SelectItem + 'static> Typed<T> {
    fn none() -> Rc<Self> {
        Rc::new(Typed {
            text: RefCell::default(),
            state: RefCell::new(None),
        })
    }

    /// Once it's emptied: GPUI Kit lights the first choice, and Enter would
    /// pick that instead of the current one.
    fn light_current(&self, window: &mut Window, cx: &mut App) {
        let Some(state) = self.state.borrow().clone() else {
            return;
        };
        window.defer(cx, move |window, cx| {
            let _ = state.update(cx, |s, cx| {
                if let Some(current) = s.selected_value().cloned() {
                    s.set_selected_value(&current, window, cx);
                }
            });
        });
    }
}

impl<T: SelectItem + 'static> Groups<T> {
    fn new(all: Vec<Group<T>>, typed: Rc<Typed<T>>) -> Self {
        let mut groups = Groups {
            all,
            found: Vec::new(),
            typed,
        };
        groups.find();
        groups
    }

    /// The list shrinks to what's found, and a group without any goes. This
    /// is the only place that says so: GPUI Kit makes the list as high as
    /// what it has.
    fn find(&mut self) {
        let typed = self.typed.text.borrow();
        let found = self.all.iter().map(|group| Group {
            title: group.title.clone(),
            items: (group.items.iter())
                .filter(|item| typed.is_empty() || item.matches(&typed))
                .cloned()
                .collect(),
        });
        self.found = match typed.is_empty() {
            true => found.collect(),
            false => found.filter(|group| !group.items.is_empty()).collect(),
        };
    }
}

impl<T: SelectItem + 'static> SelectDelegate for Groups<T> {
    type Item = T;

    fn sections_count(&self, _: &App) -> usize {
        self.found.len()
    }

    fn items_count(&self, section: usize) -> usize {
        self.found.get(section).map_or(0, |g| g.items.len())
    }

    fn item(&self, ix: IndexPath) -> Option<&T> {
        self.found.get(ix.section)?.items.get(ix.row)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        T: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.found.iter().enumerate().find_map(|(section, group)| {
            let row = group.items.iter().position(|i| i.value() == value)?;
            Some(IndexPath::default().section(section).row(row))
        })
    }

    fn perform_search(&mut self, typed: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        let typed = typed.trim().to_string();
        let emptied = typed.is_empty();
        let before = self.typed.text.replace(typed);
        self.find();
        if emptied && !before.is_empty() {
            self.typed.light_current(window, cx);
        }
        Task::ready(())
    }

    fn render_section_header(
        &self,
        section: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let title = self.found.get(section)?.title.clone()?;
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
    searched: bool,
    typed: Rc<Typed<T>>,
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
            searched: choices.searched,
            typed: choices.typed.clone(),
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
    T::Value: PartialEq + Clone,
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
        let (state, typed) = (self.state.clone(), self.typed);
        frame
            .when(self.searched, |d| {
                // Before the list, which closes: Esc clears the field first.
                d.capture_action(move |_: &Cancel, window, cx| {
                    let current = state.read(cx).selected_value().cloned();
                    let Some(current) = current.filter(|_| !typed.text.borrow().is_empty()) else {
                        return;
                    };
                    cx.stop_propagation();
                    // It empties the field.
                    state.update(cx, |s, cx| s.set_selected_value(&current, window, cx));
                })
            })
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
                    .when(self.searched, |s| {
                        s.search_placeholder("Search")
                            .highlight_matches(true)
                            .menu_max_h(size::SEARCHED_LIST)
                            .empty(|window, cx| {
                                let t = tokens(window, cx);
                                div()
                                    .p(size::S8)
                                    .text_color(color(t.text_secondary))
                                    .child("Nothing matches.")
                            })
                    })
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
    /// Other words a search finds it by, unsaid.
    finds: SharedString,
}

impl<V> Choice<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Choice {
            value,
            label: label.into(),
            finds: SharedString::default(),
        }
    }

    /// Words players use for it that its name doesn't have.
    pub fn finds(mut self, words: impl Into<SharedString>) -> Self {
        self.finds = words.into();
        self
    }
}

/// The words of `text`, and where.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let apart = |c: char| !c.is_alphanumeric();
    let words = text.split(apart).filter(|word| !word.is_empty());
    words.map(move |word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

/// How much of `word` is `typed`, in any case, if it starts with it.
fn starts(word: &str, typed: &str) -> Option<usize> {
    let mut letters = word.char_indices();
    for typed in typed.chars() {
        let (_, letter) = letters.next()?;
        if !letter.to_lowercase().eq(typed.to_lowercase()) {
            return None;
        }
    }
    Some(letters.next().map_or(word.len(), |(at, _)| at))
}

/// Where the words of `label` start with one of those typed.
fn matched(label: &str, typed: &str) -> Vec<Range<usize>> {
    let longest = |(at, word): (usize, &str)| {
        let found = words(typed).filter_map(|(_, typed)| starts(word, typed));
        found.max().map(|len| at..at + len)
    };
    words(label).filter_map(longest).collect()
}

impl<V: Clone + PartialEq + 'static> SelectItem for Choice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &V {
        &self.value
    }

    fn matches(&self, typed: &str) -> bool {
        let found = |typed: &str| {
            let mut own = words(&self.label).chain(words(&self.finds));
            own.any(|(_, word)| starts(word, typed).is_some())
        };
        words(typed).all(|(_, typed)| found(typed))
    }

    fn render_highlighted(
        &self,
        typed: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let ink = color(tokens(window, cx).found());
        let style = HighlightStyle {
            color: Some(ink),
            underline: Some(UnderlineStyle {
                thickness: size::LINE,
                ..Default::default()
            }),
            ..Default::default()
        };
        let found = matched(&self.label, typed).into_iter();
        StyledText::new(self.label.clone()).with_highlights(found.map(|at| (at, style)))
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
    /// Whether its list has a search field, and what's in that.
    searched: bool,
    typed: Rc<Typed<T>>,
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
        Self::with(false, window, cx, on_pick)
    }

    /// The same with a search field over its list (docs/design.md, Search in
    /// a dropdown).
    pub fn searched<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, T::Value, &mut Window, &mut Context<V>) + 'static,
    ) -> (Self, Subscription)
    where
        T::Value: Clone,
    {
        Self::with(true, window, cx, on_pick)
    }

    fn with<V: 'static>(
        searched: bool,
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, T::Value, &mut Window, &mut Context<V>) + 'static,
    ) -> (Self, Subscription)
    where
        T::Value: Clone,
    {
        let typed = Typed::none();
        let none = Groups::new(Vec::new(), typed.clone());
        let state = cx.new(|cx| SelectState::new(none, None, window, cx).searchable(searched));
        typed.state.replace(Some(state.downgrade()));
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
        let typed_then = typed.clone();
        let closed = cx.subscribe_in(
            &state,
            window,
            move |_, state, _: &DismissEvent, window, cx| {
                if let Some(groups) = put.take() {
                    let groups = Groups::new(groups, typed_then.clone());
                    state.update(cx, |s, cx| s.set_items(groups, window, cx));
                }
            },
        );
        (
            Choices {
                field: state.read(cx).focus_handle(cx),
                state,
                groups: Vec::new(),
                waiting,
                searched,
                typed,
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
                let groups = Groups::new(groups, self.typed.clone());
                self.state
                    .update(cx, |s, cx| s.set_items(groups, window, cx));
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

    #[test]
    fn a_search_finds_the_start_of_words() {
        let typed = Typed::none();
        let of = |title: &str, items: &[&'static str]| {
            let items = items.iter().map(|&name| match name {
                "NPC Kills" => Choice::new(name, name).finds("rats"),
                _ => Choice::new(name, name),
            });
            Group::new(title.to_string(), items.collect())
        };
        let all = vec![
            of("Combat", &["Ships Destroyed (Last Hour)", "NPC Kills"]),
            of("Industry", &["Station Services"]),
        ];
        let found = |said: &str| {
            typed.text.replace(said.into());
            let found = Groups::new(all.clone(), typed.clone()).found;
            let names = found.iter().flat_map(|g| g.items.iter().map(|i| i.value));
            (found.len(), names.collect::<Vec<_>>())
        };
        assert_eq!(found("").1.len(), 3);
        assert_eq!(found("DES"), (1, vec!["Ships Destroyed (Last Hour)"]));
        assert_eq!(found("hour shi"), found("des"));
        assert_eq!(found("rat"), (1, vec!["NPC Kills"]));
        assert_eq!(found("ice"), (0, vec![]));
        assert_eq!(found("s").0, 2);
    }

    #[test]
    fn what_matches_is_marked() {
        assert_eq!(
            matched("Ships Destroyed (Last Hour)", "des hour"),
            [6..9, 22..26]
        );
        assert_eq!(matched("Séance Élan (Élan)", "él"), [8..11, 15..18]);
        assert!(matched("NPC Kills", "rats").is_empty());
    }
}
