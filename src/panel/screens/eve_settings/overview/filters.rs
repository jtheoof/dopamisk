//! The filters: which tabs use each, the types it shows, and the pilots who
//! are always or never shown whatever they fly.

use std::collections::BTreeSet;

use gpui::Focusable as _;

use super::colours::says;
use super::preview::sign;
use super::tabs::{hex, parse, types_in, SwatchButton};
use super::*;
use crate::eve_settings::overview_setup::groups::{
    self, parts, Count, Listed, Part as Category, NPC,
};
use crate::eve_settings::overview_setup::{
    is_eves, name_like, state_name, Exception, Filter, TAB_COLORS, WRECKS,
};
use crate::panel::kit::{set_text, Checkbox, Colors, InputEvent, InputState, TextInput, Tip as _};
use crate::panel::tokens::WHITE;

/// What the name being typed is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Naming {
    Rename,
    Duplicate,
}

pub(super) struct Filters {
    /// The one picked, by its name. The tab's until then.
    pub picked: Option<String>,
    /// The tab whose filter it is, to go back to.
    pub came_from: Option<usize>,
    search: Entity<InputState>,
    types: Entity<InputState>,
    name: Entity<InputState>,
    naming: Option<Naming>,
    /// Its colour as #RRGGBB, while its colours are open.
    ink: Entity<InputState>,
    coloring: bool,
    /// Exceptions are shown, not types.
    exceptions: bool,
    only_selected: bool,
    /// Those that were unticked meanwhile: they stay in their place, to be
    /// ticked again.
    still_listed: BTreeSet<i128>,
    /// EVE's own are listed.
    own_open: bool,
    /// The categories whose types are listed.
    open: BTreeSet<u32>,
    /// The rows of several groups that show them.
    open_rows: BTreeSet<String>,
    /// What's found is open by itself, but for these, until something else is
    /// searched for.
    shut: BTreeSet<u32>,
    shut_rows: BTreeSet<String>,
    _subs: Vec<Subscription>,
}

impl Filters {
    pub fn new(window: &mut Window, cx: &mut Context<Overview>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let types = cx.new(|cx| InputState::new(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx));
        let ink = cx.new(|cx| InputState::new(window, cx));
        let changed = |_: &mut Overview, _, ev: &InputEvent, cx: &mut Context<Overview>| {
            if let InputEvent::Change = ev {
                cx.notify();
            }
        };
        let _subs = vec![
            cx.subscribe(&ink, |this, field, ev, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    match parse(&field.read(cx).value()) {
                        Some(c) => this.color_filter(Some(c), cx),
                        // Back to what it was.
                        None => cx.notify(),
                    }
                }
            }),
            cx.subscribe(&search, changed),
            cx.subscribe(&types, |this, _, ev, cx| {
                if let InputEvent::Change = ev {
                    this.filters.still_listed.clear();
                    this.filters.shut.clear();
                    this.filters.shut_rows.clear();
                    cx.notify();
                }
            }),
            cx.subscribe(&name, |this, _, ev, cx| match ev {
                InputEvent::PressEnter { .. } => this.named(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
        ];
        Filters {
            picked: None,
            came_from: None,
            search,
            types,
            name,
            naming: None,
            ink,
            coloring: false,
            exceptions: false,
            only_selected: false,
            still_listed: BTreeSet::new(),
            own_open: false,
            open: BTreeSet::new(),
            open_rows: BTreeSet::new(),
            shut: BTreeSet::new(),
            shut_rows: BTreeSet::new(),
            _subs,
        }
    }

    /// Whether a name or a colour is being typed.
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        let naming = self.naming.is_some() && types_in(&self.name, window, cx);
        naming || (self.coloring && types_in(&self.ink, window, cx))
    }

    /// Another account is shown, or the file is another.
    pub fn forget(&mut self) {
        self.picked = None;
        self.came_from = None;
        self.naming = None;
        self.coloring = false;
        self.still_listed.clear();
    }
}

/// What the player does.
impl Overview {
    /// The filter shown: the one picked in the list, or the tab's.
    pub(super) fn shown_filter<'a>(&'a self, tab: &'a Tab, setup: &Setup) -> &'a str {
        let picked = self.filters.picked.as_deref();
        let picked = picked.filter(|p| self.part == Part::Filters && setup.filter(p).is_some());
        picked.unwrap_or(&tab.filter)
    }

    fn pick_filter(&mut self, account: u64, name: &str, cx: &mut Context<Self>) {
        // With its tab, if it has one.
        let tab = self.draft(account).and_then(|d| {
            let shown = self.shown(account, &d.now).filter(|t| t.filter == name);
            shown.or_else(|| d.now.tabs().find(|t| t.filter == name))
        });
        if let Some(id) = tab.map(|t| t.id) {
            self.picked.insert(account, id);
        }
        self.filters.picked = Some(name.into());
        self.filters.still_listed.clear();
        self.filters.naming = None;
        self.filters.coloring = false;
        self.problem = None;
        cx.notify();
    }

    fn change_filter(
        &mut self,
        account: u64,
        name: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Filter),
    ) {
        self.change(account, cx, |setup| {
            if let Some(filter) = setup.filters.iter_mut().find(|f| f.name == name) {
                f(filter);
            }
            Ok(())
        });
    }

    fn tick(
        &mut self,
        account: u64,
        name: &str,
        groups: &[i128],
        on: bool,
        cx: &mut Context<Self>,
    ) {
        if !on {
            self.filters.still_listed.extend(groups);
        }
        self.change_filter(account, name, cx, |filter| match on {
            true => filter.groups.extend(groups),
            false => filter.groups.retain(|g| !groups.contains(g)),
        });
    }

    fn ask_name(&mut self, naming: Naming, of: &str, window: &mut Window, cx: &mut Context<Self>) {
        let says = match naming {
            Naming::Rename => filter_label(of),
            Naming::Duplicate => format!("{} 2", filter_label(of)),
        };
        self.filters.picked = Some(of.into());
        self.filters.naming = Some(naming);
        let field = &self.filters.name;
        set_text(field, &says, window, cx);
        field.read(cx).focus_handle(cx).focus(window, cx);
        field.update(cx, |s, cx| s.select_all(window, cx));
        self.problem = None;
        cx.notify();
    }

    fn named(&mut self, cx: &mut Context<Self>) {
        let typed = self.filters.name.read(cx).value().to_string();
        let (Some(naming), Some(of), Some(account)) = (
            self.filters.naming,
            self.filters.picked.clone(),
            self.account(cx),
        ) else {
            return;
        };
        let to = name_like(&of, &typed);
        let done = self.change(account, cx, |setup| match naming {
            Naming::Rename => setup.rename_filter(&of, &to),
            Naming::Duplicate => setup.copy_filter(&of, &to),
        });
        if done.is_some() {
            self.filters.naming = None;
            self.filters.picked = Some(to);
        }
    }

    /// Write the name of the filter shown in another colour.
    fn color_filter(&mut self, to: Option<setup::Color>, cx: &mut Context<Self>) {
        let Some(account) = self.account(cx).filter(|_| self.filters.coloring) else {
            return;
        };
        let Some(draft) = self.draft(account) else {
            return;
        };
        let tab = self.shown(account, &draft.now);
        let Some(of) = tab.map(|t| self.shown_filter(t, &draft.now).to_string()) else {
            return;
        };
        // The same: it stays exactly as it was.
        if is_eves(&of) || color_in(&of).map(hex) == to.map(hex) {
            return;
        }
        if let Some(new) = self.change(account, cx, |setup| setup.color_filter(&of, to)) {
            self.filters.picked = Some(new);
        }
    }

    /// Have the field of its colour say what it is.
    pub(super) fn fill_filter_ink(
        &mut self,
        tab: &Tab,
        setup: &Setup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let says = color_in(self.shown_filter(tab, setup)).map(hex);
        let field = &self.filters.ink;
        if !types_in(field, window, cx) {
            set_text(field, &says.unwrap_or_default(), window, cx);
        }
    }

    fn remove_filter(&mut self, account: u64, name: &str, cx: &mut Context<Self>) {
        if (self.change(account, cx, |setup| setup.remove_filter(name))).is_some() {
            self.filters.forget();
        }
    }
}

/// "Combat, All" for the tabs that use a filter.
fn used_by(setup: &Setup, name: &str) -> String {
    let tabs = setup.tabs().filter(|t| t.filter == name);
    tabs.map(|t| label(&t.name)).collect::<Vec<_>>().join(", ")
}

/// Drawing.
impl Overview {
    /// All of them, at the left.
    fn filter_list(
        &self,
        account: u64,
        setup: &Setup,
        picked: &str,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let search = self.filters.search.read(cx).value().trim().to_lowercase();
        let labels = setup.filter_labels();
        let mut all: Vec<(String, &Filter)> = (setup.filters.iter())
            .map(|f| (labels[f.name.as_str()].clone(), f))
            .filter(|(says, _)| says.to_lowercase().contains(&search))
            .collect();
        all.sort_by_key(|(says, _)| says.to_lowercase());
        let used = |f: &Filter| setup.tabs().any(|t| t.filter == f.name);
        let row_of = |(says, filter): &(String, &Filter)| {
            let name = filter.name.clone();
            let line = div()
                .flex()
                .items_center()
                .gap(size::S8)
                .min_h(size::CHECK_ROW)
                .px(size::S8)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(filter_ink(&name, t))
                        .child(Truncated::new(
                            SharedString::from(format!("name of {name}")),
                            says.clone(),
                        )),
                )
                .child(
                    div().max_w(size::OPTIONS_LABEL * 2.0).truncate().child(
                        Note::new(
                            used_by(setup, &name),
                            match name == picked {
                                true => Tone::Normal,
                                false => Tone::Secondary,
                            },
                        )
                        .dense(),
                    ),
                );
            let id = SharedString::from(format!("filter {name}"));
            let page = cx.entity();
            Pick::new(id, says.clone(), name == picked, line).on_pick(move |_, cx| {
                page.update(cx, |this, cx| this.pick_filter(account, &name, cx))
            })
        };
        let head = |says: &'static str| {
            div()
                .px(size::S8)
                .pt(size::S8)
                .child(Note::new(says, Tone::Secondary).dense())
        };
        let on_tab: Vec<_> = all.iter().filter(|(_, f)| used(f)).map(row_of).collect();
        let others = all.iter().filter(|(_, f)| !used(f) && !is_eves(&f.name));
        let others: Vec<_> = others.map(row_of).collect();
        let own = all.iter().filter(|(_, f)| !used(f) && is_eves(&f.name));
        let own: Vec<_> = own.map(row_of).collect();
        let own_open = self.filters.own_open || !search.is_empty();
        let own_head = (!own.is_empty()).then(|| {
            let caret = match own_open {
                true => icons::caret_down(),
                false => icons::caret_right(),
            };
            let says = format!("EVE's Own ({})", own.len());
            div().p(size::S4).flex().child(
                Button::new("eves-own", says)
                    .expanded(own_open)
                    .icon(caret)
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.own_open = !this.filters.own_open;
                        cx.notify();
                    })),
            )
        });
        let none = all.is_empty().then(|| head("No filter is called that."));
        column(size::LINE)
            .border_1()
            .border_color(color(t.divider))
            .child(
                div().p(size::S8).child(
                    TextInput::new(&self.filters.search)
                        .placeholder("Search filters")
                        .search(),
                ),
            )
            .children(none)
            .children((!on_tab.is_empty()).then(|| head("On a Tab")))
            .children(on_tab)
            .children((!others.is_empty()).then(|| head("Not on a Tab")))
            .children(others)
            .children(own_head)
            .children(own_open.then_some(own).into_iter().flatten())
    }

    /// The name of the filter, and what can be done with it.
    fn filter_head(
        &self,
        account: u64,
        setup: &Setup,
        name: &str,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        if let Some(naming) = self.filters.naming {
            let (says, button) = match naming {
                Naming::Rename => ("New name of the filter", "Rename"),
                Naming::Duplicate => ("Name of the copy", "Duplicate"),
            };
            let empty = self.filters.name.read(cx).value().trim().is_empty();
            return row()
                .flex_nowrap()
                .gap(size::S8)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(TextInput::new(&self.filters.name).accessibility_label(says)),
                )
                .child(
                    Button::new("name-filter", button)
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, _, cx| this.named(cx))),
                )
                .child(Button::new("keep-name", "Cancel").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.filters.naming = None;
                        this.problem = None;
                        cx.notify();
                    },
                )));
        }
        let own = is_eves(name);
        let uses = |t: &&Tab| t.filter == name || t.brackets.as_deref() == Some(name);
        let user = setup.tabs().find(uses).map(|t| label(&t.name));
        let ask = |naming| {
            let of = name.to_string();
            cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                this.ask_name(naming, &of, window, cx)
            })
        };
        let rename = Button::new("rename-filter", "Rename")
            .disabled(own)
            .on_click(ask(Naming::Rename));
        let duplicate = Button::new("copy-filter", "Duplicate").on_click(ask(Naming::Duplicate));
        let of = name.to_string();
        let remove = Button::new("remove-filter", "Remove")
            .disabled(own || user.is_some())
            .on_click(cx.listener(move |this, _, _, cx| this.remove_filter(account, &of, cx)));
        let remove = match user {
            Some(tab) => remove.tip(format!("The tab {tab} uses it.")),
            None => remove,
        };
        let open = self.filters.coloring;
        let swatch = (!own).then(|| {
            let page = cx.entity();
            SwatchButton::new(
                "filter-color",
                "Name Colour",
                open,
                color_in(name).map(ink),
                move |cx| {
                    page.update(cx, |this, cx| {
                        this.filters.coloring = !open;
                        cx.notify();
                    })
                },
            )
        });
        let head = row()
            .gap(size::S8)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(size::S4)
                    .min_w(size::FIELD_MIN)
                    .children(swatch)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(filter_ink(name, t))
                            .child(Truncated::new("filter-name", filter_label(name))),
                    ),
            )
            .child(rename)
            .child(duplicate)
            .child(remove);
        column(size::S4)
            .child(head)
            .children((open && !own).then(|| self.filter_colors(name, cx)))
    }

    /// The colours to pick from, for the name of a filter.
    fn filter_colors(&self, name: &str, cx: &Context<Self>) -> gpui::Div {
        let now = color_in(name).map(hex);
        let its = TAB_COLORS.iter().position(|(_, c)| now == Some(hex(*c)));
        let options = TAB_COLORS.iter().map(|(name, c)| (*name, ink(*c)));
        let page = cx.entity();
        let choice = Colors::new("filter-colors", options)
            .selected(its)
            .on_select(move |i, _, cx| {
                page.update(cx, |this, cx| this.color_filter(Some(TAB_COLORS[i].1), cx))
            });
        row()
            .gap(size::S8)
            .child(choice)
            .child(
                div().w(size::COLOR_FIELD).child(
                    TextInput::new(&self.filters.ink)
                        .placeholder("#RRGGBB")
                        .accessibility_label("Colour of the name, as #RRGGBB"),
                ),
            )
            .child(
                Button::new("no-filter-color", "No Colour")
                    .disabled(now.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.color_filter(None, cx))),
            )
    }

    fn category(
        &self,
        account: u64,
        name: &str,
        category: &Category,
        (few, locked): (bool, bool),
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let key = category.id;
        // What's found is open until it's closed.
        let open = match few {
            true => !self.filters.shut.contains(&key),
            false => self.filters.open.contains(&key),
        };
        let (on, all) = (category.rows_on, category.rows_all);
        let new = category.groups().filter(|g| g.is_new).count();
        let listed: Vec<&Listed> = category.groups().collect();
        let ids = listed.iter().map(|g| g.id).collect();
        let tick = self.on_tick(account, name, ids, cx);
        let check = Checkbox::new(("category", u64::from(key))).label(category.name.clone());
        let check = div()
            .id(("category-tip", u64::from(key)))
            .child(box_of(check, &listed, category.count, tick).disabled(locked))
            .when_some(only_listed(&listed, category.count), |d, tip| d.tip(tip));
        let caret = match open {
            true => icons::caret_down(),
            false => icons::caret_right(),
        };
        let says = format!("Types of {}", category.name);
        let mut counts = format!("{on} of {all} selected");
        if new > 0 {
            counts = format!("{counts}, {new} new");
        }
        let head = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::CONTROL)
            .px(size::S8)
            .bg(color(t.surface_raised))
            .child(
                Button::icon_only(("category-open", u64::from(key)), caret, says)
                    .expanded(open)
                    .bare()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let set = match few {
                            true => &mut this.filters.shut,
                            false => &mut this.filters.open,
                        };
                        if !set.remove(&key) {
                            set.insert(key);
                        }
                        cx.notify();
                    })),
            )
            .child(check)
            .child(Note::new(counts, Tone::Normal).dense());
        let groups = open.then(|| {
            let rows = div().py(size::S4);
            if category.id == NPC {
                let each = category.rows.iter();
                let each = each.map(|r| self.several(account, name, r, locked, t, cx));
                return rows.pl(size::S8).children(each);
            }
            let groups = self.group_rows(account, name, &listed, locked, t, cx);
            rows.pl(size::CONTROL).child(groups)
        });
        column(size::LINE).child(head).children(groups)
    }

    fn on_tick(
        &self,
        account: u64,
        name: &str,
        ids: Vec<i128>,
        cx: &Context<Self>,
    ) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let (page, name) = (cx.entity(), name.to_string());
        move |on, _, cx| page.update(cx, |this, cx| this.tick(account, &name, &ids, on, cx))
    }

    /// A row of EVE's list that's several groups, and those if it's open.
    fn several(
        &self,
        account: u64,
        name: &str,
        row: &groups::Row,
        locked: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let found = row.found;
        let open = match found {
            true => !self.filters.shut_rows.contains(&row.name),
            false => self.filters.open_rows.contains(&row.name),
        };
        let its = row.name.clone();
        let all = row.count.all;
        let caret = (all > 1).then(|| {
            let caret = match open {
                true => icons::caret_down(),
                false => icons::caret_right(),
            };
            let id = SharedString::from(format!("open {}", row.name));
            Button::icon_only(id, caret, format!("Groups of {}", row.name))
                .expanded(open)
                .bare()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let set = match found {
                        true => &mut this.filters.shut_rows,
                        false => &mut this.filters.open_rows,
                    };
                    if !set.remove(&its) {
                        set.insert(its.clone());
                    }
                    cx.notify();
                }))
        });
        let listed: Vec<&Listed> = row.groups.iter().collect();
        let ids = listed.iter().map(|g| g.id).collect();
        let tick = self.on_tick(account, name, ids, cx);
        let check = Checkbox::new(SharedString::from(format!("row {}", row.name)));
        let check = check.label(row.name.clone());
        let check = div()
            .id(SharedString::from(format!("holds {}", row.name)))
            .child(box_of(check, &listed, row.count, tick).disabled(locked))
            .tip(only_listed(&listed, row.count).unwrap_or_else(|| holds(&listed)));
        let counts = (all > 1).then(|| {
            let says = match (row.count.on, all) {
                (on, all) if on > 0 && on < all => format!("{on} of {all} groups"),
                (_, all) => format!("{all} groups"),
            };
            Note::new(says, Tone::Secondary).dense()
        });
        let head = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .child(div().flex_none().w(size::ICON_BARE).children(caret))
            .child(check)
            .children(counts);
        let inside = (open && all > 1).then(|| {
            self.group_rows(account, name, &listed, locked, t, cx)
                .pl(size::CONTROL * 2.0)
        });
        div().child(head).children(inside)
    }

    /// Groups, two in a line where there's room.
    fn group_rows(
        &self,
        account: u64,
        name: &str,
        groups: &[&Listed],
        locked: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let ink = color(match locked {
            true => t.text_disabled_label,
            false => t.text,
        });
        let each = groups.iter().map(|group| {
            let says = match group.is_new {
                true => format!("{} (New)", group.name),
                false => group.name.clone(),
            };
            let holds = u32::try_from(group.id).ok();
            let holds = holds.and_then(|id| crate::eve_data::listed().examples(id));
            let holds = match group.unseen {
                true => holds
                    .into_iter()
                    .chain(Some(UNSEEN.into()))
                    .reduce(|a, b| a + ". " + &b),
                false => holds,
            };
            let check = Checkbox::new(("group", group.id as u64))
                .label(says)
                .truncate_told(holds)
                .checked(group.on)
                .disabled(locked)
                .on_change(self.on_tick(account, name, vec![group.id], cx));
            // The tooltip is by the name, not by the empty rest.
            div()
                .w(gpui::relative(0.5))
                .min_w(size::FILTER_PART)
                .pr(size::S16)
                .flex()
                .items_center()
                .gap(size::S8)
                .child(div().flex_1().min_w_0().child(check))
                .child(pictures::signs(group.id, ink))
        });
        div().flex().flex_wrap().children(each)
    }

    fn types(
        &self,
        account: u64,
        filter: &Filter,
        locked: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let search = self.filters.types.read(cx).value().trim().to_lowercase();
        let only = self.filters.only_selected;
        let (mut all, unknown) = parts(filter, &self.known);
        let still = &self.filters.still_listed;
        let listed = |g: &Listed| (!only && !g.unseen) || g.on || still.contains(&g.id);
        groups::search(&mut all, &search, listed);
        let ids: Vec<i128> = all
            .iter()
            .flat_map(Category::groups)
            .map(|g| g.id)
            .collect();
        let every = |on: bool| {
            let (name, ids) = (filter.name.clone(), ids.clone());
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                this.tick(account, &name, &ids, on, cx)
            })
        };
        let of = "Of the types shown.";
        let page = cx.entity();
        let bar = row()
            .gap(size::S8)
            .child(
                div().flex_1().min_w(size::FIELD_MIN).child(
                    TextInput::new(&self.filters.types)
                        .placeholder("Search types")
                        .search(),
                ),
            )
            .child(
                Checkbox::new("only-selected")
                    .label("Only Selected")
                    .checked(only)
                    .on_change(move |on, _, cx| {
                        page.update(cx, |this, cx| {
                            this.filters.only_selected = on;
                            this.filters.still_listed.clear();
                            cx.notify();
                        })
                    }),
            )
            .child(
                Button::new("tick-all", "All")
                    .disabled(locked)
                    .tip(of)
                    .on_click(every(true)),
            )
            .child(
                Button::new("tick-none", "None")
                    .disabled(locked)
                    .tip(of)
                    .on_click(every(false)),
            );
        let none = match only && search.is_empty() {
            true => "No types are selected.",
            false => "There are no such types.",
        };
        let none = (all.is_empty()).then(|| Note::new(none, Tone::Secondary));
        let few = ids.len() <= FEW && !search.is_empty();
        let categories = all
            .iter()
            .map(|c| self.category(account, &filter.name, c, (few, locked), t, cx));
        let unknown = (!unknown.is_empty()).then(|| {
            let says: Vec<_> = unknown
                .iter()
                .map(|id| format!("Unknown group {id}"))
                .collect();
            Note::new(
                format!("Kept as they are: {}.", says.join(", ")),
                Tone::Secondary,
            )
        });
        column(size::S4)
            .child(bar)
            .children(none)
            .children(categories)
            .children(unknown)
    }

    fn exceptions(
        &self,
        account: u64,
        setup: &Setup,
        filter: &Filter,
        locked: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let states = setup.tags.iter().map(|l| l.state).chain(WRECKS);
        // One that nobody knows only where it's set: that counts all the same.
        let states = states.filter(|s| state_name(*s).is_some());
        let more = filter.exceptions.keys().copied();
        let mut all: Vec<i128> = Vec::new();
        for state in states.chain(more) {
            if !all.contains(&state) {
                all.push(state);
            }
        }
        let rows = all.into_iter().map(|state| {
            let key = state as u64;
            let look = setup.tags.iter().find(|l| l.state == state);
            let its = filter.exceptions.get(&state).copied();
            let unknown = state_name(state).is_none();
            let choice = |id: &'static str, says: &'static str, to: Option<Exception>| {
                let name = filter.name.clone();
                Button::new((id, key), says)
                    .small()
                    .pressed(its == to)
                    .accessibility_label(format!("{says}: {}", self::says(state)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_filter(account, &name, cx, |filter| {
                            match to {
                                Some(e) => filter.exceptions.insert(state, e),
                                None => filter.exceptions.remove(&state),
                            };
                        })
                    }))
            };
            let choices = match (locked || unknown, its) {
                (true, Some(Exception::Always)) => div().child("Always"),
                (true, Some(Exception::Never)) => div().child("Never"),
                (true, None) => div().child(Note::new("By Type", Tone::Secondary)),
                (false, _) => div()
                    .flex()
                    .child(choice("always", "Always", Some(Exception::Always)))
                    .child(choice("by-type", "By Type", None))
                    .child(choice("never", "Never", Some(Exception::Never))),
            };
            let sample = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(size::CHECKBOX)
                .when_some(look, |d, l| {
                    let sign = sign(state).size(size::FLAG).text_color(color(WHITE));
                    d.bg(color(ink(l.color))).child(sign)
                });
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .min_h(size::CONTROL)
                .child(sample)
                .child(
                    div()
                        .id(("exception-of", key))
                        .flex_1()
                        .min_w_0()
                        .text_color(color(t.text))
                        .child(Truncated::new(("exception", key), says(state)))
                        .when(unknown, |d| d.tip(UNKNOWN)),
                )
                .child(choices.flex_none())
        });
        let help = "Always and Never count whatever the pilot flies. By Type: no exception.";
        column(size::LINE)
            .child(Note::new(help, Tone::Secondary))
            .children(rows)
    }

    pub(super) fn filters(
        &self,
        account: u64,
        setup: &Setup,
        tab: &Tab,
        wide: bool,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let name = self.shown_filter(tab, setup);
        let list = self.filter_list(account, setup, name, t, cx);
        let shown = match setup.filter(name) {
            Some(filter) => {
                let locked = is_eves(name);
                let page = cx.entity();
                let (types, unknown) = parts(filter, &self.known);
                let types = types.iter().map(|p| p.rows_on).sum::<usize>() + unknown.len();
                let kinds = [
                    format!("Types ({types})"),
                    format!("Exceptions ({})", filter.exceptions.len()),
                ];
                let kinds = Tabs::new("filter-kinds", kinds)
                    .selected(usize::from(self.filters.exceptions))
                    .on_select(move |i, _, cx| {
                        page.update(cx, |this, cx| {
                            this.filters.exceptions = i == 1;
                            cx.notify();
                        })
                    });
                let own = "EVE's own filter. Duplicate makes a copy that can be changed.";
                column(size::S8)
                    .child(self.filter_head(account, setup, name, t, cx))
                    .children(locked.then(|| Note::new(own, Tone::Secondary)))
                    .child(kinds)
                    .child(match self.filters.exceptions {
                        true => self.exceptions(account, setup, filter, locked, t, cx),
                        false => self.types(account, filter, locked, t, cx),
                    })
            }
            None => {
                let say = format!(
                    "What {} shows isn't in this account's settings.",
                    filter_label(name)
                );
                column(size::S8).child(Note::new(say, Tone::Secondary))
            }
        };
        let from = self.filters.came_from.and_then(|id| setup.tab(id));
        let back = from.map(|tab| {
            let id = tab.id;
            let says = format!("Back to {}", label(&tab.name));
            div().flex().child(
                Button::new("back-to-tab", says)
                    .icon(IconName::ArrowLeft)
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick(account, id, cx);
                        this.part = Part::Tabs;
                    })),
            )
        });
        let page = div().flex().gap(size::S16).text_size(text::BODY);
        let page = match wide {
            true => page
                .items_start()
                .child(list.flex_none().w(size::FILTER_LIST))
                .child(shown.flex_1().min_w_0()),
            // What was asked for first.
            false if from.is_some() => page.flex_col().child(shown).child(list),
            false => page.flex_col().child(list).child(shown),
        };
        column(size::S8).children(back).child(page)
    }
}

/// The box of several groups, `listed` those of them that are shown: it says
/// how all of them are, and a click changes what's shown.
fn box_of(
    check: Checkbox,
    listed: &[&Listed],
    count: Count,
    tick: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    // All that's shown may be in the filter, though not all there is.
    let to = !listed.iter().all(|g| g.on);
    check
        .checked(count.is_every())
        .some(count.is_some() && !count.is_every())
        .on_change(move |_, window, cx| tick(to, window, cx))
}

/// What a click on the box changes, if that's not all that it's for.
fn only_listed(listed: &[&Listed], count: Count) -> Option<String> {
    let is_part = listed.len() < count.all;
    is_part.then(|| format!("Changes only what's listed: {}.", holds(listed)))
}

/// "Mission Drone, Mission Generic Battle Cruisers, Mission Generic
/// Battleships and 15 more".
fn holds(groups: &[&Listed]) -> String {
    let first: Vec<_> = groups.iter().take(3).map(|g| &*g.name).collect();
    match groups.len() - first.len() {
        0 => first.join(", "),
        more => format!("{} and {more} more", first.join(", ")),
    }
}

const UNSEEN: &str = "EVE's own list doesn't have it";

/// So many types that are found are listed without opening their categories.
const FEW: usize = 60;

const UNKNOWN: &str = "EVE's own list has no name for it. Dopamisk leaves it as it is.";
