//! The tabs, those of each overview window in a card: named, coloured, given
//! another filter, and dragged from one place to another.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, point, Bounds, FocusHandle, Focusable as _, KeyDownEvent, MouseButton, MouseDownEvent,
};
use gpui_component::select::SelectItem;

use super::blink::Places;
use super::*;
use crate::eve_settings::overview_setup::{label_room, relabel, restyle, ALL_BRACKETS, TAB_COLORS};
use crate::panel::kit::{
    commit_typing, search, set_text, Choices, Colors, Dropdown, InputEvent, InputState, TextInput,
};
use crate::panel::theme::font;

/// A filter in a dropdown, in its colour.
#[derive(Clone, PartialEq)]
pub(super) struct FilterChoice {
    name: String,
    says: SharedString,
}

impl FilterChoice {
    fn new(name: &str, says: impl Into<SharedString>) -> Self {
        let (name, says) = (name.to_string(), says.into());
        FilterChoice { name, says }
    }

    /// Its name, and what tells it from another of that name.
    fn parts(&self) -> (SharedString, Option<SharedString>) {
        let name = match self.name == ALL_BRACKETS {
            true => self.says.to_string(),
            false => filter_label(&self.name),
        };
        let rest = self.says.strip_prefix(&*name).unwrap_or_default().trim();
        let rest = (!rest.is_empty()).then(|| rest.to_string().into());
        (name.into(), rest)
    }

    /// `rest`: with what tells it from another, which is never cut off.
    fn drawn(&self, rest: bool, says: impl Fn(SharedString) -> AnyElement) -> gpui::Div {
        let (name, more) = self.parts();
        div()
            .flex()
            .gap(size::S4)
            .when_some(color_in(&self.name), |d, c| d.text_color(color(ink(c))))
            .child(div().min_w_0().truncate().child(says(name)))
            .children((more.filter(|_| rest)).map(|more| div().flex_none().child(says(more))))
    }
}

impl SelectItem for FilterChoice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.says.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        // There's little room, and its colour says which it is.
        Some(
            self.drawn(false, |s| s.into_any_element())
                .into_any_element(),
        )
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.drawn(true, |s| s.into_any_element())
    }

    fn value(&self) -> &String {
        &self.name
    }

    fn matches(&self, typed: &str) -> bool {
        search::finds(&[&self.says], typed)
    }

    fn render_highlighted(
        &self,
        typed: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        // All in its colour but what was typed.
        let t = tokens(window, cx);
        self.drawn(true, |s| search::marked(&s, typed, &t).into_any_element())
    }
}

/// The fields of a tab.
pub(super) struct Fields {
    name: Entity<InputState>,
    /// Its colour as #RRGGBB.
    ink: Entity<InputState>,
    filter: Choices<FilterChoice>,
    brackets: Choices<FilterChoice>,
    grip: FocusHandle,
    _subs: Vec<Subscription>,
}

/// A name being typed: the tab, and what it was before.
pub(super) struct Typing {
    tab: usize,
    was: String,
}

/// A tab that's dragged.
#[derive(Clone)]
struct Dragged {
    account: u64,
    id: usize,
}

/// What's under the pointer meanwhile.
struct Ghost(Tab);

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            .font_family(font(cx))
            .flex()
            .items_center()
            .h(size::CONTROL)
            .px(size::S12)
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_primary))
            .text_size(text::BODY)
            .child(tab_name(&self.0, t.text))
    }
}

/// "#FF6666" as the overview's colour.
pub(super) fn parse(text: &str) -> Option<setup::Color> {
    let digits = text.trim().trim_start_matches('#');
    let all_hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let n = u32::from_str_radix(digits, 16).ok().filter(|_| all_hex)?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b].map(|c| f64::from(c) / 255.0))
}

pub(super) fn hex(c: setup::Color) -> String {
    let [r, g, b] = ink(c).channels();
    format!("#{r:02X}{g:02X}{b:02X}")
}

impl Fields {
    /// Whether one that takes text has the focus.
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        types_in(&self.name, window, cx) || types_in(&self.ink, window, cx)
    }
}

/// Whether a field is being typed in: not once another window is used.
pub(super) fn types_in(field: &Entity<InputState>, window: &Window, cx: &App) -> bool {
    window.is_window_active() && field.read(cx).focus_handle(cx).is_focused(window)
}

/// What the player does.
impl Overview {
    fn fields(id: usize, window: &mut Window, cx: &mut Context<Self>) -> Fields {
        let name = cx.new(|cx| InputState::new(window, cx));
        let hex_field = cx.new(|cx| InputState::new(window, cx));
        let (filter, on_filter) =
            Choices::searched(window, cx, move |this: &mut Self, to, _, cx| {
                this.change_tab(id, cx, |tab| tab.filter = to);
            });
        let (brackets, on_brackets) =
            Choices::searched(window, cx, move |this: &mut Self, to, _, cx| {
                this.change_tab(id, cx, |tab| tab.brackets = Some(to));
            });
        let on_name = cx.subscribe_in(&name, window, move |this, _, ev, _, cx| {
            this.typed(id, ev, cx);
        });
        let on_ink = cx.subscribe(&hex_field, move |this, field, ev, cx| {
            if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                match parse(&field.read(cx).value()) {
                    Some(c) => this.change_tab(id, cx, |tab| {
                        // Written the same: it stays exactly as it was.
                        if tab.color.map(hex) != Some(hex(c)) {
                            tab.color = Some(c);
                        }
                    }),
                    // Back to what it was.
                    None => cx.notify(),
                }
            }
        });
        Fields {
            name,
            ink: hex_field,
            filter,
            brackets,
            grip: cx.focus_handle().tab_stop(true),
            _subs: vec![on_filter, on_brackets, on_name, on_ink],
        }
    }

    /// Change one of the tabs of the account shown.
    fn change_tab(&mut self, id: usize, cx: &mut Context<Self>, f: impl FnOnce(&mut Tab)) {
        let Some(account) = self.account(cx) else {
            return;
        };
        self.picked.insert(account, id);
        self.change(account, cx, |setup| {
            if let Some(tab) = setup.tab_mut(id) {
                f(tab);
            }
            Ok(())
        });
    }

    fn typed(&mut self, id: usize, ev: &InputEvent, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx) else {
            return;
        };
        let tab = self.draft(account).and_then(|d| d.now.tab(id));
        let (Some(tab), Some(fields)) = (tab, self.fields.get(&id)) else {
            return;
        };
        let typed = fields.name.read(cx).value().trim().to_string();
        match ev {
            InputEvent::Focus => {
                let was = tab.name.clone();
                self.typing = Some(Typing { tab: id, was });
                self.pick(account, id, cx);
            }
            InputEvent::Change => {
                // A new tab's field has the focus before it can say so.
                if self.typing.as_ref().is_none_or(|t| t.tab != id) {
                    let was = tab.name.clone();
                    self.typing = Some(Typing { tab: id, was });
                }
                let Some(typing) = &self.typing else { return };
                // The markup and the spaces are of the name it had.
                let was = typing.was.clone();
                let name = match typed.is_empty() {
                    true => was.clone(),
                    false => relabel(&was, &typed),
                };
                self.change_tab(id, cx, |tab| tab.name = name);
                let room = label_room(&was);
                self.problem = (typed.chars().count() > room)
                    .then(|| format!("EVE keeps {room} characters of this name."));
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                if let InputEvent::Blur = ev {
                    self.typing = None;
                }
                self.problem = None;
                cx.notify();
            }
        }
    }

    fn add_tab(&mut self, account: u64, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        commit_typing(window, cx);
        let added = self.change(account, cx, |setup| {
            let filter = setup.windows.get(at).and_then(|w| w.last());
            let filter = filter.map(|t| t.filter.clone()).unwrap_or_default();
            setup.add_tab(at, "New", &filter).ok_or(String::new())
        });
        if let Some(id) = added {
            self.pick(account, id, cx);
            // It has no field yet.
            self.to_name = Some(id);
        }
    }

    fn remove_tab(&mut self, account: u64, id: usize, cx: &mut Context<Self>) {
        self.change(account, cx, |setup| {
            setup.remove_tab(id);
            Ok(())
        });
    }

    /// Put a tab where another is, or at the end of a window.
    fn dropped(&mut self, d: &Dragged, window: usize, on: Option<usize>, cx: &mut Context<Self>) {
        let (account, id) = (d.account, d.id);
        self.pick(account, id, cx);
        self.change(account, cx, |setup| {
            let from = setup.window_of(id);
            let tabs = setup.windows.get(window).ok_or("")?;
            let place = |id: usize| tabs.iter().position(|t| t.id == id);
            let before = match on {
                // Down in its own window: after the one it's dropped on.
                Some(on) if from == Some(window) && place(id) < place(on) => {
                    let next = place(on).and_then(|at| tabs.get(at + 1));
                    next.map(|t| t.id)
                }
                on => on,
            };
            let alone = from.is_some_and(|w| w != window && setup.windows[w].len() == 1);
            if alone {
                let name = window_name(from.unwrap_or(0));
                return Err(format!("{name} keeps its last tab."));
            }
            setup.move_tab(id, window, before);
            Ok(())
        });
    }

    /// Up or down by one, by the keyboard: also to the window beside it.
    fn step(&mut self, account: u64, id: usize, down: bool, cx: &mut Context<Self>) {
        let Some(draft) = self.draft(account) else {
            return;
        };
        let windows = &draft.now.windows;
        let Some(window) = draft.now.window_of(id) else {
            return;
        };
        let at = windows[window].iter().position(|t| t.id == id).unwrap_or(0);
        let (to, on) = match down {
            true => match windows[window].get(at + 1) {
                Some(next) => (window, Some(next.id)),
                None => (
                    window + 1,
                    windows
                        .get(window + 1)
                        .and_then(|w| w.first())
                        .map(|t| t.id),
                ),
            },
            false if at > 0 => (window, Some(windows[window][at - 1].id)),
            false if window > 0 => (window - 1, None),
            false => return,
        };
        if to < windows.len() {
            self.dropped(&Dragged { account, id }, to, on, cx);
        }
    }
}

/// To the filters and back.
impl Overview {
    /// Show a filter of a tab, to change it.
    fn edit_filter(&mut self, account: u64, tab: usize, name: &str, cx: &mut Context<Self>) {
        self.pick(account, tab, cx);
        self.part = Part::Filters;
        self.filters.picked = Some(name.into());
        self.filters.came_from = Some(tab);
    }

    fn open_menu(
        &mut self,
        account: u64,
        id: usize,
        at: gpui::Point<gpui::Pixels>,
        by_key: Option<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((setup, tab)) = self
            .draft(account)
            .and_then(|d| Some((&d.now, d.now.tab(id)?)))
        else {
            return;
        };
        let item = |says: &'static str, of: Option<&str>| {
            let of = of.filter(|of| setup.filter(of).is_some());
            let (page, name) = (cx.entity(), of.unwrap_or_default().to_string());
            let why = match (says, tab.brackets.as_deref()) {
                ("Edit Brackets Filter", None | Some(ALL_BRACKETS)) => "Shows Everything",
                _ => "Isn't in This Account",
            };
            MenuItem::new(says, move |window, cx| {
                commit_typing(window, cx);
                page.update(cx, |this, cx| this.edit_filter(account, id, &name, cx))
            })
            .icon(icons::EDIT)
            .blocked(of.is_none().then_some(why))
        };
        let items = vec![
            item("Edit Filter", Some(&tab.filter)),
            item("Edit Brackets Filter", tab.brackets.as_deref()),
        ];
        (self.menu).update(cx, |m, cx| m.open(vec![items], at, by_key, window, cx));
    }
}

/// Drawing.
impl Overview {
    /// Have the fields of the tabs shown say what they are.
    pub(super) fn fill_fields(
        &mut self,
        setup: &Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fields.retain(|id, _| setup.tab(*id).is_some());
        let labels = setup.filter_labels().into_iter();
        let mut filters: Vec<FilterChoice> = labels
            .map(|(name, says)| FilterChoice::new(name, says))
            .collect();
        filters.sort_by_key(|c| (c.says.to_lowercase(), c.name.clone()));
        for tab in setup.tabs() {
            let fields = match self.fields.remove(&tab.id) {
                Some(fields) => fields,
                None => Self::fields(tab.id, window, cx),
            };
            let fields = self.fields.entry(tab.id).or_insert(fields);
            if !types_in(&fields.name, window, cx) {
                set_text(&fields.name, &label(&tab.name), window, cx);
            }
            if !types_in(&fields.ink, window, cx) {
                let says = tab.color.map(hex).unwrap_or_default();
                set_text(&fields.ink, &says, window, cx);
            }
            // One that isn't in the settings is still what it is.
            let with = |mut all: Vec<FilterChoice>, name: &str| {
                if !name.is_empty() && !all.iter().any(|c| c.name == name) {
                    all.push(FilterChoice::new(name, filter_label(name)));
                }
                all
            };
            let its = with(filters.clone(), &tab.filter);
            fields.filter.set(its, Some(&tab.filter), window, cx);
            let its = tab.brackets.clone().unwrap_or(ALL_BRACKETS.into());
            let mut all = vec![FilterChoice::new(ALL_BRACKETS, "Everything")];
            all.extend(filters.iter().cloned());
            fields.brackets.set(with(all, &its), Some(&its), window, cx);
        }
        if let Some(fields) = self.to_name.take().and_then(|id| self.fields.get(&id)) {
            fields.name.read(cx).focus_handle(cx).focus(window, cx);
            fields.name.update(cx, |s, cx| s.select_all(window, cx));
        }
    }

    /// The colours to pick from, under the tab.
    fn colors(&self, tab: &Tab, fields: &Fields, cx: &Context<Self>) -> gpui::Div {
        let id = tab.id;
        let selected = TAB_COLORS
            .iter()
            .position(|(_, c)| tab.color.map(hex) == Some(hex(*c)));
        let page = cx.entity();
        let options = TAB_COLORS.iter().map(|(name, c)| (*name, ink(*c)));
        let choice = Colors::new(format!("tab-colors-{id}"), options)
            .selected(selected)
            .on_select(move |i, _, cx| {
                page.update(cx, |this, cx| {
                    this.change_tab(id, cx, |tab| tab.color = Some(TAB_COLORS[i].1))
                })
            });
        row()
            .px(size::S24)
            .pb(size::S8)
            .gap(size::S8)
            .child(choice)
            .child(
                div().w(size::COLOR_FIELD).child(
                    TextInput::new(&fields.ink)
                        .placeholder("#RRGGBB")
                        .accessibility_label("Tab colour, as #RRGGBB"),
                ),
            )
            .child(
                Button::new(("no-color", id), "No Colour")
                    .disabled(tab.color.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_tab(id, cx, |tab| tab.color = None)
                    })),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn tab_row(
        &self,
        account: u64,
        setup: &Setup,
        window: usize,
        tab: &Tab,
        alone: bool,
        shown: bool,
        wide: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let id = tab.id;
        let fields = self.fields.get(&id)?;
        let said = label(&tab.name);
        let ghost = tab.clone();
        let grip = div()
            .id(("grip", id))
            .track_focus(&fields.grip)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(size::GRIP)
            .h(size::CONTROL)
            .cursor_grab()
            .role(gpui::Role::Button)
            .aria_label(format!("Move {said}"))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(color(match shown {
                true => t.text,
                false => t.text_secondary,
            }))
            .hover(|s| s.text_color(color(t.text_strong)))
            .focus_visible(|s| {
                s.border_color(color(t.border_primary))
                    .text_color(color(t.text_strong))
            })
            .tip("Drag it, or press Up or Down.")
            .child(Icon::new(icons::GRIP).size(size::ICON))
            .on_drag(Dragged { account, id }, move |_, _, window, cx| {
                commit_typing(window, cx);
                let ghost = ghost.clone();
                cx.new(|_| Ghost(ghost))
            })
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let down = match ev.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                cx.stop_propagation();
                this.step(account, id, down, cx);
            }));
        let open = self.coloring == Some(id);
        let swatch = SwatchButton::new(
            ("tab-color", id),
            format!("Colour of {said}"),
            open,
            tab.color.map(ink),
            {
                let page = cx.entity();
                move |cx| {
                    page.update(cx, |this, cx| {
                        this.coloring = (!open).then_some(id);
                        this.pick(account, id, cx);
                    })
                }
            },
        );
        let name = div().flex_1().min_w_0().child(
            TextInput::new(&fields.name).accessibility_label(format!("Name of the tab {said}")),
        );
        let styles = Style::ALL.map(|style| {
            let (key, letter, says) = match style {
                Style::Bold => ("bold", "B", "Bold"),
                Style::Italic => ("italic", "I", "Italic"),
                Style::Underlined => ("underlined", "U", "Underlined"),
            };
            let on = style.is_in(&tab.name);
            let fits = restyle(&tab.name, style, !on).is_some();
            Button::new((key, id), letter)
                .pressed(on)
                .disabled(!fits)
                .accessibility_label(format!("{says}: {said}"))
                .tip(match fits {
                    true => says.to_string(),
                    false => format!("{says}: no room. EVE keeps 15 characters; this takes 3."),
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    commit_typing(window, cx);
                    this.change_tab(id, cx, |tab| {
                        let on = !style.is_in(&tab.name);
                        if let Some(name) = restyle(&tab.name, style, on) {
                            tab.name = name;
                        }
                    })
                }))
        });
        let styles = div()
            .flex()
            .flex_none()
            .w(size::TAB_STYLES)
            .children(styles);
        let remove = Button::icon_only(("remove-tab", id), icons::REMOVE, format!("Remove {said}"))
            .bare()
            .small()
            .disabled(alone)
            .on_click(cx.listener(move |this, _, _, cx| this.remove_tab(account, id, cx)));
        let remove = match alone {
            true => remove.tip("A window keeps at least one tab."),
            false => remove,
        };
        let choice = |choices,
                      says: &'static str,
                      (which, what): (&'static str, &'static str),
                      of: Option<&str>| {
            let its = Dropdown::new(choices).accessibility_label(format!("{says}: {said}"));
            let its = match self.wide_lists {
                true => its.menu_width(size::FILTER_MENU),
                false => its,
            };
            let edit = of.map(|of| {
                let there = setup.filter(of).is_some();
                let name = of.to_string();
                Button::icon_only((which, id), icons::EDIT, what)
                    .accessibility_label(format!("{what}: {said}"))
                    .bare()
                    .small()
                    .disabled(!there)
                    .tip(match there {
                        true => what,
                        false => "It isn't in this account's settings.",
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // The row would go to the tab.
                        cx.stop_propagation();
                        commit_typing(window, cx);
                        this.edit_filter(account, id, &name, cx)
                    }))
            });
            // As wide without the button.
            let edit = div().flex_none().w(size::TABLE_ROW).children(edit);
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(size::S4)
                .child(div().flex_1().min_w_0().child(its))
                .child(edit)
        };
        let own = tab.brackets.as_deref().filter(|b| *b != ALL_BRACKETS);
        let filter = choice(
            &fields.filter,
            "Filter",
            ("edit-filter", "Edit Filter"),
            Some(&tab.filter),
        );
        let brackets = choice(
            &fields.brackets,
            "Brackets in space",
            ("edit-brackets", "Edit Brackets Filter"),
            own,
        );
        let line = || div().flex().items_center().gap(size::S8).px(size::S8);
        let first = line().py(size::S4).child(grip).child(swatch).child(name);
        let first = first.child(styles);
        let lines = match wide {
            true => vec![first.child(filter).child(brackets).child(remove)],
            false => vec![
                first.child(remove),
                line()
                    .pb(size::S4)
                    .pl(size::S24 + size::S8)
                    .child(filter)
                    .child(brackets),
            ],
        };
        let (over, on) = (color(t.selected), color(t.border_primary));
        let place = Rc::new(Cell::new(Bounds::default()));
        let measured = place.clone();
        let measure = canvas(move |b, _, _| measured.set(b), |_, _, _, _| {});
        Some(
            div()
                .id(("tab", id))
                .relative()
                .child(measure.absolute().inset_0())
                .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                    let keys = &ev.keystroke;
                    if keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift) {
                        cx.stop_propagation();
                        let row: Bounds<gpui::Pixels> = place.get();
                        let at = row.bottom_left() + point(size::S24, gpui::Pixels::ZERO);
                        let high = Some(row.size.height);
                        this.pick(account, id, cx);
                        this.open_menu(account, id, at, high, window, cx);
                    }
                }))
                .when(!shown, |d| d.hover(|s| s.bg(color(t.hover))))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(shown, |d| d.bg(color(t.selected)))
                .drag_over::<Dragged>(move |s, d, _, _| match d.account == account && d.id != id {
                    true => s.bg(over).border_color(on),
                    false => s,
                })
                .on_drop(cx.listener(move |this, d: &Dragged, _, cx| {
                    this.dropped(d, window, Some(id), cx)
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(account, id, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.pick(account, id, cx);
                        this.open_menu(account, id, ev.position, None, window, cx);
                    }),
                )
                .children(lines)
                .children(open.then(|| self.colors(tab, fields, cx))),
        )
    }

    /// The tabs of a window.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(
        &self,
        account: u64,
        setup: &Setup,
        window: usize,
        shown: Option<usize>,
        wide: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let tabs = &setup.windows[window];
        let count = match tabs.len() {
            1 => "1 tab".to_string(),
            n => format!("{n} tabs"),
        };
        let head = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::CONTROL)
            .px(size::S8)
            .bg(color(t.surface_raised))
            .text_color(color(t.text_strong))
            .child(window_name(window))
            .child(Note::new(count, Tone::Normal).dense());
        let alone = tabs.len() == 1;
        let rows = tabs.iter().filter_map(|tab| {
            let is_shown = shown == Some(tab.id);
            self.tab_row(account, setup, window, tab, alone, is_shown, wide, t, cx)
        });
        let over = color(t.selected);
        let add = Button::new(("add-tab", window), "Add Tab").icon(IconName::Plus);
        let add = div()
            .id(("end", window))
            .flex()
            .p(size::S8)
            .drag_over::<Dragged>(move |s, d, _, _| match d.account == account {
                true => s.bg(over),
                false => s,
            })
            .on_drop(cx.listener(move |this, d: &Dragged, _, cx| this.dropped(d, window, None, cx)))
            .child(
                add.small().on_click(
                    cx.listener(move |this, _, w, cx| this.add_tab(account, window, w, cx)),
                ),
            );
        column(size::LINE)
            .flex_none()
            .border_1()
            .border_color(color(t.divider))
            .text_size(text::BODY)
            .child(head)
            .children(rows)
            .child(add)
    }
}

type OnClick = Box<dyn Fn(&mut App)>;

/// A colour, which opens those to pick from.
#[derive(IntoElement)]
pub(super) struct SwatchButton {
    id: ElementId,
    says: SharedString,
    open: bool,
    ink: Option<Rgb>,
    blinks: Option<Places>,
    on_click: OnClick,
}

impl SwatchButton {
    pub fn new(
        id: impl Into<ElementId>,
        says: impl Into<SharedString>,
        open: bool,
        ink: Option<Rgb>,
        on_click: impl Fn(&mut App) + 'static,
    ) -> Self {
        SwatchButton {
            id: id.into(),
            says: says.into(),
            open,
            ink,
            blinks: None,
            on_click: Box::new(on_click),
        }
    }

    /// It blinks, among those of `places`.
    pub fn blinks(mut self, places: Option<Places>) -> Self {
        self.blinks = places;
        self
    }
}

impl RenderOnce for SwatchButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let on_click = self.on_click;
        let color_of_it = div()
            .size(size::CHECKBOX)
            .border(size::LINE)
            .border_color(color(t.checkbox_border))
            .when_some(self.ink, |d, c| match &self.blinks {
                Some(places) => d.child(places.mark(c)),
                None => d.bg(color(c)),
            });
        let button = gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(self.says.clone())
            .aria_expanded(self.open)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size::CHECK_ROW)
            .cursor_pointer()
            .hover(|s| s.bg(color(t.hover)))
            .active(|s| s.bg(color(t.pressed)))
            .when(self.open, |b| b.bg(color(t.hover)));
        keys.listen(button)
            .when(keys.down, |b| b.bg(color(t.pressed)))
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::edge_ring(color(t.border_primary)))
            })
            .child(color_of_it)
            .tip(self.says)
            .on_click(move |_, _, cx| on_click(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_typed_and_said() {
        assert_eq!(parse("#FF6666").map(hex).as_deref(), Some("#FF6666"));
        assert_eq!(parse(" 00a191 ").map(hex).as_deref(), Some("#00A191"));
        for odd in ["", "#FFF", "red", "+12345", "#GG0000"] {
            assert_eq!(parse(odd), None, "{odd}");
        }
    }

    #[test]
    fn what_tells_two_filters_apart_stays_whole() {
        let parts = |name: &str, says: &str| {
            let (name, rest) = FilterChoice::new(name, says.to_string()).parts();
            (name.to_string(), rest.map(|rest| rest.to_string()))
        };
        let (name, blue) = ("Fleet Fight", Some("(Blue)".to_string()));
        assert_eq!(parts(name, "Fleet Fight (Blue)"), (name.into(), blue));
        assert_eq!(parts(name, name), (name.into(), None));
        let all = ("Everything".to_string(), None);
        assert_eq!(parts(ALL_BRACKETS, "Everything"), all);
    }
}
