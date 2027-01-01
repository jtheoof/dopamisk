//! The form a filter is made in, in the place of the strip: a line for each
//! condition, then how many of them have to be so, its name, and the buttons.
//! The filter itself is the state's [`Draft`]: the widgets here follow it.

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable as _,
    IntoElement, KeystrokeEvent, Render, Role, ScrollHandle, Subscription, Window,
};

use super::draft::{Draft, Line};
use super::Assets;
use crate::assets::filter::{How, Match, What};
use crate::assets::tree::Tree;
use crate::eve_data;
use crate::panel::kit::{
    always_there, column, content_size, icons, set_text, Button, ButtonRow, Choice, Choices,
    Dropdown, Group, InputEvent, InputState, Note, Radios, TextInput, Tone,
};
use crate::panel::lineup::Lineup;
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};

/// The radio buttons, in their order.
const MATCHES: [Match; 2] = [Match::All, Match::Any];

type Names = Choices<Choice<String>>;

pub struct Form {
    state: Entity<Assets>,
    lineup: Entity<Lineup>,
    lines: Vec<Widgets>,
    /// Adds a condition about what's picked.
    add: Choices<Choice<What>>,
    name: Entity<InputState>,
    /// What's offered first.
    have: Have,
    of: Arc<Tree>,
    root: FocusHandle,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

/// Those of one [`Line`].
struct Widgets {
    id: usize,
    what: Choices<Choice<What>>,
    how: Choices<Choice<How>>,
    category: Names,
    value: Names,
    typed: Entity<InputState>,
    remove: FocusHandle,
    _subs: Vec<Subscription>,
}

/// What there is of each among the assets, by name.
#[derive(Default)]
struct Have {
    categories: BTreeSet<String>,
    groups: BTreeSet<String>,
    systems: BTreeSet<String>,
    regions: BTreeSet<String>,
}

impl Have {
    fn of(tree: &Tree) -> Have {
        let universe = eve_data::universe();
        let mut kinds = BTreeSet::new();
        kinds.extend(tree.things.iter().map(|t| (t.category, t.group)));
        let systems = tree.places.iter().filter_map(|p| p.system);
        let systems: BTreeSet<usize> = systems.collect();
        let mut have = Have::default();
        for (category, group) in kinds.into_iter().filter(|(c, _)| !c.is_empty()) {
            have.categories.insert(category.into());
            have.groups.insert(group.into());
        }
        for system in systems.into_iter().map(|i| &universe.systems[i]) {
            have.systems.insert(system.name.clone());
            let region = universe.region(system.region).map(|r| r.name.clone());
            have.regions.extend(region);
        }
        have
    }
}

/// `all` with those the player has first. `chosen` is there even if it's
/// gone, and then says so.
fn offered(
    all: impl IntoIterator<Item = String>,
    have: &BTreeSet<String>,
    chosen: &str,
) -> Vec<Group<Choice<String>>> {
    let (first, others): (Vec<String>, Vec<String>) =
        all.into_iter().partition(|name| have.contains(name));
    let choice = |name: String| Choice::new(name.clone(), name);
    let gone = !chosen.is_empty() && !first.iter().chain(&others).any(|n| n == chosen);
    let gone = gone.then(|| Choice::new(chosen.to_string(), format!("{chosen} (not found)")));
    let gone = gone.into_iter().collect();
    let first: Vec<_> = first.into_iter().map(choice).collect();
    let others: Vec<_> = others.into_iter().map(choice).collect();
    let groups = [
        ("Not Found", gone),
        ("In Your Assets", first),
        ("Others", others),
    ];
    groups
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(title, names)| Group::new(title, names))
        .collect()
}

fn whats() -> Vec<Group<Choice<What>>> {
    let group = |(title, whats): (&'static str, &[What])| {
        let whats = whats.iter().map(|w| Choice::new(*w, w.label()));
        Group::new(title, whats.collect())
    };
    What::GROUPS.into_iter().map(group).collect()
}

impl Form {
    pub fn new(
        state: Entity<Assets>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (add, added) = Choices::searched(window, cx, |this: &mut Self, what, window, cx| {
            let mut id = None;
            this.change(cx, |d| id = Some(d.add(what)));
            this.sync(window, cx);
            let at = this.lines.iter().position(|l| Some(l.id) == id);
            if let Some(at) = at {
                // With the form alone, Match and the name are under it.
                match alone(window) {
                    true => this.scroll.scroll_to_item(at),
                    false => this.scroll.scroll_to_bottom(),
                }
                let line = &this.lines[at];
                // After the dropdown, which takes it back as it closes.
                let focus = line.value_focus(what, cx);
                window.defer(cx, move |window, cx| focus.focus(window, cx));
            }
        });
        let name = cx.new(|cx| InputState::new(window, cx));
        let mut subs = vec![
            added,
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe_in(&shared.lineup, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe(&shared.store, |_, _, cx| cx.notify()),
            cx.subscribe(&name, |this: &mut Self, name, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    let typed = name.read(cx).value().to_string();
                    this.change(cx, |d| d.name = typed);
                }
            }),
        ];
        // Before the fields and the dropdowns, which have it for themselves.
        let (form, here) = (cx.weak_entity(), window.window_handle());
        subs.push(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle() == here {
                let taken = form.update(cx, |form, cx| form.key(ev, window, cx));
                if matches!(taken, Ok(true)) {
                    cx.stop_propagation();
                }
            }
        }));
        let mut form = Form {
            state,
            lineup: shared.lineup.clone(),
            lines: Vec::new(),
            add,
            name,
            have: Have::default(),
            of: Arc::default(),
            root: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _subs: subs,
        };
        form.sync(window, cx);
        // The first thing to do, once it's drawn.
        form.scroll.scroll_to_item(form.lines.len());
        let first = form.add.focus_handle(cx);
        window.defer(cx, move |window, cx| first.focus(window, cx));
        form
    }

    fn draft<'a>(&self, cx: &'a App) -> Option<&'a Draft> {
        self.state.read(cx).draft.as_ref()
    }

    fn change(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Draft)) {
        self.state.update(cx, |s, cx| s.change(change, cx));
    }

    fn change_line(&self, id: usize, cx: &mut Context<Self>, change: impl FnOnce(&mut Line)) {
        self.change(cx, |d| {
            if let Some(line) = d.line(id) {
                change(line);
            }
        });
    }

    /// Ctrl+Enter saves, from anywhere in the form. Whether `ev` was that.
    fn key(&mut self, ev: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = ev.keystroke.modifiers;
        let saves = ev.keystroke.key == "enter" && m.control && m.number_of_modifiers() == 1;
        // In an open dropdown it picks, as Enter.
        let picks = ev.context_stack.iter().any(|c| c.contains("List"));
        if !saves || picks || !self.root.contains_focused(window, cx) {
            return false;
        }
        self.state.update(cx, |s, cx| s.save(cx));
        true
    }

    /// Have the widgets show the draft.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.draft(cx).cloned() else {
            return;
        };
        let tree = self.state.read(cx).tree.clone();
        if !Arc::ptr_eq(&tree, &self.of) {
            self.have = Have::of(&tree);
            self.of = tree;
        }
        self.lines
            .retain(|widgets| draft.lines.iter().any(|line| line.id == widgets.id));
        let mut owners = self.of.owners.clone();
        self.lineup.read(cx).order.sort(&mut owners, |n| n);
        for line in &draft.lines {
            let at = self.lines.iter().position(|w| w.id == line.id);
            let at = at.unwrap_or_else(|| {
                self.lines.push(Widgets::new(line.id, window, cx));
                self.lines.len() - 1
            });
            self.lines[at].show(line, &self.have, &owners, window, cx);
        }
        self.add.set_groups(whats(), None, window, cx);
        set_text(&self.name, &draft.name, window, cx);
        cx.notify();
    }

    fn remove(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.lines.iter().position(|l| l.id == id);
        self.change(cx, |d| d.remove(id));
        self.sync(window, cx);
        let next = at.and_then(|at| self.lines.get(at));
        let next = next.map_or_else(|| self.add.focus_handle(cx), |l| l.remove.clone());
        next.focus(window, cx);
    }

    /// The `n`th of them.
    fn line(&self, n: usize, line: &Line, widgets: &Widgets, cx: &mut Context<Self>) -> Div {
        let (id, what) = (line.id, line.condition.what);
        let field = |field: AnyElement| div().flex_1().min_w(size::FIELD_MIN).child(field);
        let label = what.label();
        let category = (what == What::Group).then(|| {
            let category = Dropdown::new(&widgets.category)
                .placeholder("Pick a category")
                .accessibility_label("Category of the Group");
            field(category.into_any_element())
        });

        let value = match what {
            What::Name => TextInput::new(&widgets.typed)
                .placeholder("Part of a name")
                .accessibility_label(label)
                .into_any_element(),
            _ if what.is_number() => {
                let such_as = match what {
                    What::Value | What::ValueOfOne => "Such as 1.5b or 20m",
                    What::Jumps => "Such as 5",
                    _ => "Such as 500 or 20k",
                };
                TextInput::new(&widgets.typed)
                    .placeholder(such_as)
                    .accessibility_label(label)
                    .into_any_element()
            }
            _ => Dropdown::new(&widgets.value)
                .placeholder(what.asks())
                .disabled(what == What::Group && line.category.is_empty())
                .accessibility_label(label)
                .into_any_element(),
        };
        let value = match what.is_number() {
            false => field(value),
            true => {
                // What was understood, in a place it always has.
                let number = line.condition.number();
                let says = number.map(|_| line.condition.amount());
                let note = says.map(|says| Note::new(says, Tone::Secondary).dense());
                // They go to the next line together, and are only apart
                // where there's no room for both.
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(size::FIELD_MIN + size::S8 + size::FILTER_AMOUNT)
                    .min_w_0()
                    .max_w_full()
                    .gap_x(size::S8)
                    .gap_y(size::S4)
                    .child(field(value))
                    .child(div().flex_none().w(size::FILTER_AMOUNT).children(note))
            }
        };
        let how = (what.hows().len() > 1).then(|| {
            let how = Dropdown::new(&widgets.how).accessibility_label(format!("{label}: How"));
            div().flex_none().w(size::FILTER_HOW).child(how)
        });
        let compared = Dropdown::new(&widgets.what).accessibility_label(format!("Condition {n}"));
        let controls = div()
            .flex()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_x(size::S8)
            .gap_y(size::S4)
            .child(div().flex_none().w(size::FILTER_WHAT).child(compared))
            .children(how)
            .children(category)
            .child(value);
        let about = match line.condition.problem() {
            None => line.condition.says(),
            Some(_) => label.to_string(),
        };
        let remove = Button::icon_only(("remove", id), icons::REMOVE, "Remove")
            .accessibility_label(format!("Remove: {about}"))
            .tip("Remove")
            .focus(&widgets.remove)
            .on_click(cx.listener(move |this, _, window, cx| this.remove(id, window, cx)));
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap(size::S8)
            .max_w(size::FILTER_FORM)
            .child(controls)
            .child(remove)
    }

    /// Match and Filter Name.
    fn fields(&self, draft: &Draft) -> Div {
        let state = self.state.clone();
        let matches = Radios::new("match", ["All", "Any"])
            .selected(MATCHES.iter().position(|m| *m == draft.matches))
            .on_select(move |i, _, cx| {
                state.update(cx, |s, cx| s.change(|d| d.matches = MATCHES[i], cx))
            });
        let name = TextInput::new(&self.name).accessibility_label("Filter Name");
        let label = |label: &'static str| div().flex_none().text_size(text::DETAIL).child(label);
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap_x(size::S16)
            .gap_y(size::S4)
            .child(
                div()
                    .id("match-of")
                    .role(Role::Group)
                    .aria_label("Match")
                    .flex()
                    .items_center()
                    .gap(size::S12)
                    .child(label("Match"))
                    .child(matches),
            )
            .child(
                (div().flex().items_center().gap(size::S8))
                    .child(label("Filter Name"))
                    .child(div().w(size::FILTER_WHAT).child(name)),
            )
    }

    /// What's missing, and the buttons: side by side, or with the note on a
    /// line of its own that stays there.
    fn end(&self, draft: &Draft, note_over: bool, cx: &App) -> Div {
        let state = self.state.read(cx);
        let problem = draft.problem(state.settings(cx));
        let can_save = problem.is_none();
        let keeps = if draft.is_new() { "Add" } else { "Save" };
        let note = match draft.in_the_way {
            true => {
                let first = format!("{keeps} or cancel this filter first.");
                let says = match problem {
                    Some(problem) => format!("{first} {problem}"),
                    None => first,
                };
                Some(Note::new(says, Tone::Negative))
            }
            false => problem.map(|p| Note::new(p, Tone::Secondary)),
        };
        let act = |act: fn(&mut Assets, &mut Context<Assets>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, act)
        };
        let label = if draft.is_new() { "Add Filter" } else { "Save" };
        let buttons = ButtonRow::new()
            .button(Button::new("cancel", "Cancel").on_click(act(Assets::cancel)))
            .button(
                Button::new("save", label)
                    .primary()
                    .tip("Ctrl+Enter")
                    .disabled(!can_save)
                    .on_click(act(Assets::save)),
            );
        let buttons = div().flex_none().child(buttons);
        if note_over {
            return column(size::S4)
                .child(div().min_h(size::S24).children(note))
                .child(buttons.self_end());
        }
        div()
            .flex()
            .items_center()
            .gap(size::S12)
            .child(div().flex().flex_1().min_w_0().justify_end().children(note))
            .child(buttons)
    }
}

impl Widgets {
    fn new(id: usize, window: &mut Window, cx: &mut Context<Form>) -> Widgets {
        let (what, whats) = Choices::searched(window, cx, move |form: &mut Form, what, _, cx| {
            form.change_line(id, cx, |line| line.set_what(what));
        });
        let (how, hows) = Choices::new(window, cx, move |form: &mut Form, how, _, cx| {
            form.change_line(id, cx, |line| line.condition.how = how);
        });
        let (category, categories) =
            Choices::searched(window, cx, move |form: &mut Form, category, _, cx| {
                form.change_line(id, cx, |line| line.set_category(category));
            });
        let (value, values) =
            Choices::searched(window, cx, move |form: &mut Form, value, _, cx| {
                form.change_line(id, cx, |line| line.condition.value = value);
            });
        let typed = cx.new(|cx| InputState::new(window, cx));
        let typing = cx.subscribe(
            &typed,
            move |form: &mut Form, typed, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    let typed = typed.read(cx).value().to_string();
                    form.change_line(id, cx, |line| line.condition.value = typed);
                }
            },
        );
        Widgets {
            id,
            what,
            how,
            category,
            value,
            typed,
            remove: cx.focus_handle(),
            _subs: vec![whats, hows, categories, values, typing],
        }
    }

    /// Where the keyboard goes for the value of a condition about `what`.
    fn value_focus(&self, what: What, cx: &App) -> FocusHandle {
        match what {
            What::Group => self.category.focus_handle(cx),
            What::Name => self.typed.read(cx).focus_handle(cx),
            _ if what.is_number() => self.typed.read(cx).focus_handle(cx),
            _ => self.value.focus_handle(cx),
        }
    }

    fn show(
        &mut self,
        line: &Line,
        have: &Have,
        owners: &[String],
        window: &mut Window,
        cx: &mut Context<Form>,
    ) {
        let condition = &line.condition;
        let (what, value) = (condition.what, condition.value.as_str());
        self.what.set_groups(whats(), Some(&what), window, cx);
        let hows = what.hows().iter().map(|h| Choice::new(*h, h.label()));
        self.how
            .set(hows.collect(), Some(&condition.how), window, cx);
        if what == What::Name || what.is_number() {
            return set_text(&self.typed, value, window, cx);
        }
        let universe = eve_data::universe();
        let kinds = eve_data::kinds();
        let category = line.category.as_str();
        if what == What::Group {
            let all = kinds.keys().map(|c| c.to_string());
            let all = offered(all, &have.categories, category);
            let picked = Some(line.category.clone()).filter(|c| !c.is_empty());
            self.category.set_groups(all, picked.as_ref(), window, cx);
        }
        let offered = match what {
            What::Category => {
                let all = kinds.keys().map(|c| c.to_string());
                offered(all, &have.categories, value)
            }
            What::Group => {
                let all = kinds.get(category).into_iter().flatten();
                offered(all.map(|g| g.to_string()), &have.groups, value)
            }
            What::Character => {
                let all = owners.iter().cloned().collect();
                offered(owners.to_vec(), &all, value)
            }
            // One where there's nothing any more is still a system.
            What::System => {
                let known = universe
                    .find(value)
                    .map(|i| universe.systems[i].name.clone());
                let all = have.systems.iter().cloned().chain(known);
                let all: BTreeSet<String> = all.collect();
                offered(all, &have.systems, value)
            }
            What::Region => {
                let known = universe.regions.iter().find(|r| r.name == value);
                let all = have.regions.iter().cloned();
                let all: BTreeSet<String> = all.chain(known.map(|r| r.name.clone())).collect();
                offered(all, &have.regions, value)
            }
            _ => {
                let values = what.values().unwrap_or_default().into_iter();
                let values = values.map(|v| Choice::new(v.to_string(), v)).collect();
                let picked = Some(value.to_string()).filter(|v| !v.is_empty());
                return self.value.set(values, picked.as_ref(), window, cx);
            }
        };
        let picked = Some(value.to_string()).filter(|v| !v.is_empty());
        self.value.set_groups(offered, picked.as_ref(), window, cx);
    }
}

/// Whether the form has the window for itself.
pub fn alone(window: &Window) -> bool {
    let room = content_size(window);
    // The narrower, the more lines the toolbar takes.
    let narrow = room.width < size::FILTER_WHAT * 2.;
    room.height < size::SHORT * if narrow { 1.5 } else { 1. }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let Some(draft) = self.draft(cx).cloned() else {
            return div();
        };
        let (room, alone) = (content_size(window), alone(window));
        let lines = draft.lines.iter().filter_map(|line| {
            let widgets = self.lines.iter().find(|w| w.id == line.id)?;
            Some((line, widgets))
        });
        let lines: Vec<Div> = lines
            .enumerate()
            .map(|(i, (line, widgets))| self.line(i + 1, line, widgets, cx))
            .collect();
        let add = Dropdown::new(&self.add).placeholder("Add a condition");
        let fields = self.fields(&draft);
        let (inside, beside) = match alone {
            true => (Some(fields), None),
            false => (None, Some(fields)),
        };
        let conditions = div()
            .id("conditions")
            .flex()
            .flex_col()
            .gap(size::S12)
            .px(size::S12)
            // For the ring around what has the keyboard.
            .pt(size::S4)
            .pb(size::S12)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .map(|d| match alone {
                true => d.size_full(),
                false => d.max_h(room.height / 2. - size::FORM_ROW * 2.),
            })
            .children(lines)
            .child(div().flex_none().w(size::FILTER_WHAT).child(add))
            .children(inside);
        let conditions = div()
            .relative()
            .min_h_0()
            .when(alone, |d| d.flex_1().pt(size::S4))
            .child(conditions)
            .child(always_there("conditions-down", &self.scroll));
        let one_line = room.width >= size::FILTER_WIDE;
        let end = self.end(&draft, room.width < size::NOTE_BESIDE, cx);
        let foot = div()
            .flex()
            .flex_none()
            .gap_x(size::S16)
            .px(size::S12)
            .py(size::S4)
            .border_t_1()
            .border_color(color(t.divider))
            .bg(color(t.surface_header))
            .map(|d| match one_line {
                true => d.items_center(),
                false => d.flex_col(),
            })
            .children(beside.map(|fields| fields.py(size::S4)))
            .child(match one_line {
                true => end.flex_1().min_w_0(),
                false => end,
            });
        div()
            .track_focus(&self.root)
            .flex()
            .flex_col()
            .flex_none()
            .when(alone, |d| d.flex_1().min_h_0())
            .w_full()
            .text_size(text::BODY)
            .child(conditions)
            .child(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_one_has_are_first_and_one_that_is_gone_says_so() {
        let have = BTreeSet::from(["Ice".to_string()]);
        let all = || ["Arkonor", "Ice"].map(String::from);
        let says = |chosen: &str| {
            let groups = offered(all(), &have, chosen);
            let labels = |g: &Group<Choice<String>>| {
                let labels = g.items.iter().map(|c| c.label.to_string());
                (g.title().to_string(), labels.collect::<Vec<_>>())
            };
            groups.iter().map(labels).collect::<Vec<_>>()
        };
        let group = |title: &str, labels: &[&str]| {
            let labels = labels.iter().map(|l| l.to_string()).collect();
            (title.to_string(), labels)
        };
        let others = group("Others", &["Arkonor"]);
        assert_eq!(
            says("Ice"),
            [group("In Your Assets", &["Ice"]), others.clone()]
        );
        let gone = group("Not Found", &["Gone (not found)"]);
        let have = group("In Your Assets", &["Ice"]);
        assert_eq!(says("Gone"), [gone, have, others]);
    }
}
