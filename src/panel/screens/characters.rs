//! The Characters screen: the cycle order, the main character, and a
//! hotkey per character that jumps to its client, and Find Characters
//! (`super::find_characters`) to add those this computer knows. Below
//! them, the logins with EVE (`super::logins`).
//!
//! [`Characters`] (the state) changes the config through the store, one
//! character at a time, by name: an edit runs again on the file as it is
//! when written, and a name still means the same character there when
//! an index may not. The changes themselves are plain functions on a
//! `Config` (`edit`), tested below. [`CharactersView`] holds a name field
//! and a modifier dropdown per row, and draws the list.
//!
//! The main character matters beyond this screen: the Sync page copies
//! from it, and the panel takes its EVE colour theme (`theme::init`
//! follows `main_character` in the store).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, Render,
    SharedString, Subscription, Window,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::find_characters::{self, Found, Nothing};
use super::{Screen, Shared};
use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::keys::ModifierChoice;
use crate::panel::kit::{
    commit_typing, icons, modifier_items, set_text, Button, ButtonRow, Checkbox, Choices, Dropdown,
    InputEvent, InputState, KeyRecorder, Link, Note, Section, Spinner, TextInput, Tone, Truncated,
};
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel_bridge::{self, UiRequest};

pub struct Characters {
    shared: Shared,
    /// Who is on which account, read when the screen is shown, for the
    /// note at the end of each row.
    accounts: Result<Accounts, String>,
    /// Why the last rename or add was refused, and where.
    problem: Option<(Problem, SharedString)>,
    /// Find Characters: whether it's looking.
    looking: Looking,
    /// What it found last: the characters to offer, or why there are
    /// none. Shown until a search that's slow to come says it's looking.
    found: Option<Result<Vec<Found>, Nothing>>,
    /// Counts the searches, so that one forgotten meanwhile shows nothing.
    search: u64,
}

/// A search that's slower than this shows that it's looking.
const BUSY_AFTER: std::time::Duration = std::time::Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Looking {
    No,
    /// For less than `BUSY_AFTER`: nothing shows it yet.
    Quietly,
    /// The button is greyed out and a spinner shows.
    Shown,
}

/// Which field a refusal is about, to show it under that field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Problem {
    /// The name of the character at this index.
    Rename(usize),
    Add,
}

impl Screen for Characters {
    const TITLE: &'static str = "Characters";
    const ICON: IconName = icons::CHARACTERS;
    type View = CharactersView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        Characters {
            accounts: shared.accounts(cx),
            shared: shared.clone(),
            problem: None,
            looking: Looking::No,
            found: None,
            search: 0,
        }
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<CharactersView>,
    ) -> CharactersView {
        CharactersView::new(state, shared, window, cx)
    }

    fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible {
            // The Sync page, or Detect, may have changed them since.
            self.accounts = self.shared.accounts(cx);
            cx.notify();
        } else {
            // A client logged in then may be gone the next time.
            self.search += 1;
            self.looking = Looking::No;
            self.found = None;
        }
    }
}

impl Characters {
    fn config<'a>(&self, cx: &'a App) -> &'a Config {
        self.shared.config(cx)
    }

    fn edit(&mut self, cx: &mut Context<Self>, f: impl Fn(&mut Config) + Send + 'static) {
        self.problem = None;
        self.shared.edit(cx, f);
        cx.notify();
    }

    /// Rename the character `old`, carrying its hotkey, the main and its
    /// account along. False, changing nothing, when the name can't be
    /// taken: the field then shows the old one again.
    fn rename(&mut self, old: &str, new: &str, cx: &mut Context<Self>) -> bool {
        let characters = &self.config(cx).characters;
        let Some(index) = characters.iter().position(|n| n == old) else {
            return false;
        };
        let old = old.to_string();
        let new = new.trim().to_string();
        if new == old {
            return true;
        }
        if let Err(why) = edit::check_name(self.config(cx), &new, Some(&old)) {
            self.problem = Some((Problem::Rename(index), why.into()));
            cx.notify();
            return false;
        }
        let (o, n) = (old.clone(), new.clone());
        self.edit(cx, move |c| edit::rename(c, &o, &n));
        // The account mapping is in its own file, written now.
        if self.accounts.as_ref().is_ok_and(|a| a.of(&old).is_some()) {
            let written = self.shared.store.update(cx, |s, _| {
                s.edit_accounts(|a| edit::rename_in(a, &old, &new))
            });
            match written {
                Ok(accounts) => self.accounts = Ok(accounts),
                Err(e) => {
                    let why = format!("{new}'s account couldn't be saved: {e}");
                    self.problem = Some((Problem::Rename(index), why.into()));
                }
            }
        }
        true
    }

    /// Add a character at the end. False when the name can't be taken.
    fn add(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let name = name.trim().to_string();
        if let Err(why) = edit::check_name(self.config(cx), &name, None) {
            self.problem = Some((Problem::Add, why.into()));
            cx.notify();
            return false;
        }
        self.edit(cx, move |c| edit::add(c, &name));
        true
    }

    /// Look for characters to add, in the background.
    fn find(&mut self, cx: &mut Context<Self>) {
        if self.looking != Looking::No {
            return;
        }
        self.search += 1;
        let search = self.search;
        self.looking = Looking::Quietly;
        let dir = self.config(cx).eve_settings_dir.clone();
        let task = cx.background_spawn(async move { find_characters::look(dir) });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let _ = this.update(cx, |s, cx| {
                if s.search == search && s.looking == Looking::Quietly {
                    s.looking = Looking::Shown;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let looked = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.search == search {
                    s.found = Some(find_characters::sort(&looked, &s.config(cx).characters));
                    s.looking = Looking::No;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Put away what was found.
    fn dismiss_found(&mut self, cx: &mut Context<Self>) {
        self.found = None;
        cx.notify();
    }

    /// What was found and isn't on the list yet: those added since go.
    fn to_add(&self, cx: &App) -> Vec<Found> {
        let Some(Ok(found)) = &self.found else {
            return Vec::new();
        };
        let listed = &self.config(cx).characters;
        let listed = |f: &&Found| listed.iter().any(|n| n.eq_ignore_ascii_case(&f.name));
        found.iter().filter(|f| !listed(f)).cloned().collect()
    }

    fn add_found(&mut self, name: String, cx: &mut Context<Self>) {
        self.add(&name, cx);
    }

    /// Add every character found, in the order shown.
    fn add_all_found(&mut self, cx: &mut Context<Self>) {
        for found in self.to_add(cx) {
            self.add(&found.name, cx);
        }
    }

    /// Move the character at `from` to `to`.
    fn move_to(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Some(name) = self.config(cx).characters.get(from).cloned() else {
            return;
        };
        if from != to {
            self.edit(cx, move |c| edit::move_to(c, &name, to));
        }
    }

    fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit(cx, move |c| edit::remove(c, &name));
    }

    fn set_main(&mut self, name: String, on: bool, cx: &mut Context<Self>) {
        self.edit(cx, move |c| edit::set_main(c, &name, on));
    }

    fn set_modifier(&mut self, name: String, code: Option<u16>, cx: &mut Context<Self>) {
        self.edit(cx, move |c| edit::set_modifier(c, &name, code));
    }

    fn set_key(&mut self, name: String, vk: u16, cx: &mut Context<Self>) {
        self.edit(cx, move |c| edit::set_key(c, &name, vk));
    }

    fn clear_hotkey(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit(cx, move |c| {
            c.character_hotkeys.remove(&name);
        });
    }
}

/// The changes to the config, one character at a time, by name.
mod edit {
    use crate::config::{CharacterHotkey, Config};
    use crate::eve_settings::accounts::Accounts;

    /// Why `name` can't be added, or taken by renaming `from`, if it
    /// can't. EVE names don't tell case apart: neither does the list.
    pub fn check_name(config: &Config, name: &str, from: Option<&str>) -> Result<(), String> {
        if name.is_empty() {
            return Err("A character needs a name. Remove it to take it off the list.".into());
        }
        let taken = config
            .characters
            .iter()
            .any(|c| c.eq_ignore_ascii_case(name) && Some(c.as_str()) != from);
        if taken {
            return Err(format!("{name} is already on the list."));
        }
        Ok(())
    }

    pub fn rename(c: &mut Config, old: &str, new: &str) {
        let Some(slot) = c.characters.iter_mut().find(|n| *n == old) else {
            return;
        };
        *slot = new.to_string();
        if let Some(hotkey) = c.character_hotkeys.remove(old) {
            c.character_hotkeys.insert(new.to_string(), hotkey);
        }
        if c.main_character.as_deref() == Some(old) {
            c.main_character = Some(new.to_string());
        }
    }

    /// Move `old`'s account mapping to `new`.
    pub fn rename_in(accounts: &mut Accounts, old: &str, new: &str) {
        if !old.eq_ignore_ascii_case(new) {
            accounts.unassign(new);
        }
        for a in &mut accounts.list {
            for c in &mut a.characters {
                if c.eq_ignore_ascii_case(old) {
                    *c = new.to_string();
                }
            }
        }
    }

    pub fn add(c: &mut Config, name: &str) {
        if !c.characters.iter().any(|n| n == name) {
            c.characters.push(name.to_string());
        }
    }

    /// Put `name` at `to` (clamped to the list).
    pub fn move_to(c: &mut Config, name: &str, to: usize) {
        let Some(from) = c.characters.iter().position(|n| n == name) else {
            return;
        };
        let item = c.characters.remove(from);
        let to = to.min(c.characters.len());
        c.characters.insert(to, item);
    }

    pub fn remove(c: &mut Config, name: &str) {
        c.characters.retain(|n| n != name);
        c.character_hotkeys.remove(name);
        if c.main_character.as_deref() == Some(name) {
            c.main_character = None;
        }
    }

    /// Tick or untick `name` as the main: one main at most, so ticking
    /// one unticks the other.
    pub fn set_main(c: &mut Config, name: &str, on: bool) {
        if on {
            c.main_character = Some(name.to_string());
        } else if c.main_character.as_deref() == Some(name) {
            c.main_character = None;
        }
    }

    pub fn set_modifier(c: &mut Config, name: &str, modifier: Option<u16>) {
        c.character_hotkeys
            .entry(name.to_string())
            .or_insert(CharacterHotkey { vk: 0, modifier })
            .modifier = modifier;
    }

    pub fn set_key(c: &mut Config, name: &str, vk: u16) {
        c.character_hotkeys
            .entry(name.to_string())
            .or_insert(CharacterHotkey { vk, modifier: None })
            .vk = vk;
    }
}

/// A row's widgets that keep state of their own.
struct Row {
    name: Entity<InputState>,
    /// The character whose name the field shows or is changing: the list
    /// may be reordered while it's typed.
    of: String,
    modifier: Choices<ModifierChoice>,
    _subs: [Subscription; 2],
}

pub struct CharactersView {
    state: Entity<Characters>,
    shared: Shared,
    rows: Vec<Row>,
    new_name: Entity<InputState>,
    /// Find Characters' button, and the Add buttons of what it found, by
    /// row: the focus moves on as rows go.
    find_focus: FocusHandle,
    found_focus: Vec<FocusHandle>,
    _subs: Vec<Subscription>,
}

impl CharactersView {
    fn new(
        state: Entity<Characters>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let new_name = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            cx.subscribe_in(
                &new_name,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.add(input.clone(), window, cx);
                    }
                },
            ),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync_widgets(window, cx)
            }),
        ];
        let mut view = CharactersView {
            state,
            shared: shared.clone(),
            rows: Vec::new(),
            new_name,
            find_focus: cx.focus_handle(),
            found_focus: Vec::new(),
            _subs: subs,
        };
        view.sync_widgets(window, cx);
        view
    }

    fn add(&mut self, input: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let name = input.read(cx).value().to_string();
        if self.state.update(cx, |s, cx| s.add(&name, cx)) {
            set_text(&input, "", window, cx);
        }
    }

    /// One row of widgets per character, showing the config. A name field
    /// being typed in is left alone: it's read on Enter or blur.
    fn sync_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        let names = config.characters.clone();
        let mods: Vec<Option<u16>> = names
            .iter()
            .map(|n| config.character_hotkeys.get(n).and_then(|h| h.modifier))
            .collect();
        while self.rows.len() < names.len() {
            let row = self.row(self.rows.len(), window, cx);
            self.rows.push(row);
        }
        self.rows.truncate(names.len());
        for ((row, name), m) in self.rows.iter_mut().zip(&names).zip(mods) {
            if !row.name.read(cx).focus_handle(cx).is_focused(window) {
                set_text(&row.name, name, window, cx);
                row.of = name.clone();
            }
            row.modifier.set(modifier_items(), Some(&m), window, cx);
        }
    }

    fn row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let name = cx.new(|cx| InputState::new(window, cx));
        let s1 = cx.subscribe_in(
            &name,
            window,
            move |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    let value = input.read(cx).value().to_string();
                    let of = this.rows[index].of.clone();
                    if this.state.update(cx, |s, cx| s.rename(&of, &value, cx)) {
                        this.rows[index].of = value.trim().to_string();
                    } else {
                        let old = this.shared.config(cx).characters.get(index).cloned();
                        let old = old.unwrap_or_default();
                        set_text(input, &old, window, cx);
                        this.rows[index].of = old;
                    }
                }
            },
        );
        let (modifier, s2) = Choices::new(window, cx, move |this: &mut Self, code, _, cx| {
            let Some(name) = this.shared.config(cx).characters.get(index).cloned() else {
                return;
            };
            this.state
                .update(cx, |s, cx| s.set_modifier(name, code, cx));
        });
        Row {
            name,
            of: String::new(),
            modifier,
            _subs: [s1, s2],
        }
    }
}

/// What's dragged when a row is moved by its handle.
#[derive(Clone)]
struct Dragged {
    from: usize,
    name: SharedString,
}

/// The row's name under the pointer while it's dragged.
pub struct DragGhost(pub SharedString);

impl Render for DragGhost {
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
            .border_color(color(t.border_popup))
            .text_size(text::BODY)
            .text_color(color(t.text))
            .child(self.0.clone())
    }
}

/// An element id for `what` of the character `name`, so that focus
/// stays with the character when the list is reordered.
fn id(what: &str, name: &str) -> gpui::ElementId {
    gpui::ElementId::Name(format!("{what}-{name}").into())
}

/// The width of a row's lead (handle and number), which the hotkey line
/// lines up under.
fn lead_width() -> gpui::Pixels {
    size::S12 + size::S8 + size::S24
}

/// Drawing: reads the config and the state, builds kit widgets. Clicks
/// and drops call the state.
impl CharactersView {
    fn character(&self, i: usize, last: usize, window: &Window, cx: &App) -> AnyElement {
        let t = tokens(window, cx);
        let config = self.shared.config(cx);
        let s = self.state.read(cx);
        let name = config.characters[i].clone();
        let row = &self.rows[i];
        let hotkey = config.character_hotkeys.get(&name);
        let key = hotkey.map(|h| h.vk).filter(|vk| *vk != 0);
        let is_main = config.main_character.as_deref() == Some(name.as_str());
        let problem = match &s.problem {
            Some((Problem::Rename(at), why)) if *at == i => Some(why.clone()),
            _ => None,
        };
        let account = match &s.accounts {
            Ok(a) => match a.of(&name) {
                Some(a) => format!("Account {}, profile {}", a.label(), a.profile_name()),
                None => "No account".into(),
            },
            Err(_) => String::new(),
        };

        let state = self.state.clone();
        let on = |f: fn(&mut Characters, String, &mut Context<Characters>)| {
            let (state, name) = (state.clone(), name.clone());
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                let name = name.clone();
                state.update(cx, |s, cx| f(s, name, cx))
            }
        };
        let step = |to: usize| {
            let state = state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| s.move_to(i, to, cx))
            }
        };

        let grip = div()
            .id(id("grip", &name))
            .flex_none()
            .w(size::S12)
            .h(size::CONTROL)
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .text_color(color(t.text_secondary))
            .hover(|s| s.text_color(color(t.text_strong)))
            .child(Icon::new(icons::GRIP).size(size::ICON))
            .on_drag(
                Dragged {
                    from: i,
                    name: name.clone().into(),
                },
                |d, _, window, cx| {
                    commit_typing(window, cx);
                    let name = d.name.clone();
                    cx.new(|_| DragGhost(name))
                },
            );
        let number = div()
            .flex_none()
            .w(size::S24)
            .text_size(text::BODY)
            .text_color(color(t.text_secondary))
            .child(format!("{}.", i + 1));

        let main_state = state.clone();
        let main_name = name.clone();
        let first_line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S8)
            .min_h(size::FORM_ROW)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .child(grip)
                    .child(number),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(size::FIELD_MIN)
                    .child(TextInput::new(&row.name).placeholder("Character name")),
            )
            .child(
                Checkbox::new(id("main", &name))
                    .label("Main")
                    .checked(is_main)
                    .on_change(move |on, _, cx| {
                        let name = main_name.clone();
                        main_state.update(cx, |s, cx| s.set_main(name, on, cx))
                    }),
            )
            .child(
                ButtonRow::new()
                    .button(
                        Button::icon_only(
                            id("up", &name),
                            icons::MOVE_UP,
                            format!("Move {name} Up"),
                        )
                        .disabled(i == 0)
                        .on_click(step(i.saturating_sub(1))),
                    )
                    .button(
                        Button::icon_only(
                            id("down", &name),
                            icons::MOVE_DOWN,
                            format!("Move {name} Down"),
                        )
                        .disabled(i == last)
                        .on_click(step(i + 1)),
                    )
                    .button(
                        Button::icon_only(
                            id("remove", &name),
                            icons::REMOVE,
                            format!("Remove {name}"),
                        )
                        .on_click(on(Characters::remove)),
                    ),
            );

        let (key_state, key_name) = (state.clone(), name.clone());
        let (clear_state, clear_name) = (state.clone(), name.clone());
        let second_line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S8)
            // As a form row's: lines that wrap keep clear of the next row.
            .py(size::S4)
            .min_h(size::FORM_ROW)
            .child(div().flex_none().w(lead_width()))
            .child(
                div()
                    .flex_none()
                    .w(size::NUMBER_FIELD)
                    .child(Dropdown::new(&row.modifier)),
            )
            .child(
                div().w(size::KEY_FIELD).min_w(size::NUMBER_FIELD).child(
                    KeyRecorder::new(id("key", &name), key)
                        .accessibility_label(format!("Jump to {name}"))
                        .on_record(move |vk, _, cx| {
                            let name = key_name.clone();
                            key_state.update(cx, |s, cx| s.set_key(name, vk, cx))
                        })
                        .on_clear(move |_, cx| {
                            let name = clear_name.clone();
                            clear_state.update(cx, |s, cx| s.clear_hotkey(name, cx))
                        }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text::BODY)
                    .text_color(color(t.text_secondary))
                    .child(Truncated::new(id("account", &name), account)),
            );

        let drop_state = state.clone();
        // Where a dropped row goes: a line on the edge it lands at, below
        // this one when it comes from above, above it when from below.
        let mark = color(t.border_primary);
        div()
            .id(id("character", &name))
            .flex()
            .flex_col()
            // A little space between characters, each two lines high.
            .when(i > 0, |d| d.pt(size::S8))
            .drag_over::<Dragged>(move |s, d, _, _| match d.from.cmp(&i) {
                std::cmp::Ordering::Less => s.border_b_1().mb(-size::LINE).border_color(mark),
                std::cmp::Ordering::Greater => s.border_t_1().mt(-size::LINE).border_color(mark),
                std::cmp::Ordering::Equal => s,
            })
            .on_drop(move |d: &Dragged, _, cx| {
                let from = d.from;
                drop_state.update(cx, |s, cx| s.move_to(from, i, cx))
            })
            .child(first_line)
            .when_some(problem, |d, p| {
                d.child(indented(Note::new(p, Tone::Negative)))
            })
            .child(second_line)
            .into_any_element()
    }
}

impl CharactersView {
    /// What Find Characters is doing, or what it found: a row for each
    /// character to add, with its button, or why there's none.
    fn found(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let t = tokens(window, cx);
        let s = self.state.read(cx);
        let lead = || div().flex_none().w(lead_width());
        let line = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(size::S8)
                .min_h(size::FORM_ROW)
                .child(lead())
        };
        let state = self.state.clone();
        let find = self.find_focus.clone();
        let dismiss = move |id: &'static str| {
            let (state, find) = (state.clone(), find.clone());
            Button::new(id, "Dismiss").on_click(move |_, window, cx| {
                find.focus(window, cx);
                state.update(cx, |s, cx| s.dismiss_found(cx))
            })
        };
        if s.looking == Looking::Shown {
            let looking = line()
                .child(Spinner::new())
                .child(Note::new("Looking for characters…", Tone::Normal));
            return Some(looking.into_any_element());
        }
        // Buttons under what they're about, at the right.
        let ending = |before: Option<gpui::Div>, buttons: ButtonRow| {
            div()
                .flex()
                .justify_end()
                .items_center()
                .gap(size::S12)
                .min_h(size::FORM_ROW)
                .children(before)
                .child(buttons)
        };
        if let Err(nothing) = s.found.as_ref()? {
            let sync = nothing.no_logs.then(|| {
                let link = Link::to("find-in-sync", "Change in Sync Settings", |_| {
                    panel_bridge::request(UiRequest::ShowSync);
                })
                .tip("EVE's logs are found from its Settings Folder, in Settings > EVE > Sync.");
                div().text_size(text::BODY).child(link)
            });
            let says = div()
                .flex()
                .flex_col()
                .child(indented(Note::new(nothing.says.clone(), Tone::Secondary)))
                .child(ending(
                    sync,
                    ButtonRow::new().button(dismiss("dismiss-nothing")),
                ));
            return Some(says.into_any_element());
        }
        let to_add = s.to_add(cx);
        if to_add.is_empty() {
            return None;
        }
        let mut list = div().flex().flex_col();
        for (i, found) in to_add.iter().enumerate() {
            let (state, name) = (self.state.clone(), found.name.clone());
            // The row goes: the focus goes to the next one, the one before
            // when it was the last, or back to Find Characters.
            let next = match to_add.len() - 1 {
                0 => self.find_focus.clone(),
                left => self.found_focus[i.min(left - 1)].clone(),
            };
            let what = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(size::S12)
                .text_size(text::BODY)
                .child(
                    div()
                        .flex_none()
                        .text_color(color(t.text))
                        .child(found.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(color(t.text_secondary))
                        .child(Truncated::new(
                            id("found-when", &found.name),
                            found.when.label(),
                        )),
                );
            let add = Button::new(id("add-found", &found.name), "Add Character")
                .accessibility_label(format!("Add Character: {}", found.name))
                .focus(&self.found_focus[i])
                .on_click(move |_, window, cx| {
                    next.focus(window, cx);
                    let name = name.clone();
                    state.update(cx, |s, cx| s.add_found(name, cx))
                });
            list = list.child(line().child(what).child(add));
        }
        let state = self.state.clone();
        let find = self.find_focus.clone();
        let add_all = (to_add.len() > 1).then(|| {
            Button::new("add-all-found", "Add All").on_click(move |_, window, cx| {
                find.focus(window, cx);
                state.update(cx, |s, cx| s.add_all_found(cx))
            })
        });
        let buttons = ButtonRow::new()
            .buttons(add_all)
            .button(dismiss("dismiss-found"));
        list = list.child(ending(None, buttons));
        Some(list.into_any_element())
    }
}

/// `note` lined up with the names.
fn indented(note: Note) -> impl IntoElement {
    div()
        .flex()
        .child(div().flex_none().w(lead_width() + size::S8))
        .child(note)
}

impl Render for CharactersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = self.shared.config(cx);
        let count = config.characters.len().min(self.rows.len());
        let s = self.state.read(cx);
        let add_problem = match &s.problem {
            Some((Problem::Add, why)) => Some(why.clone()),
            _ => None,
        };
        let accounts_error = s.accounts.as_ref().err().cloned();
        let looking = s.looking == Looking::Shown;
        let found = s.to_add(cx).len();
        while self.found_focus.len() < found {
            self.found_focus.push(cx.focus_handle());
        }
        let state = self.state.clone();

        let mut sec = Section::new("Cycle Order")
            .subtitle("Forward and Backward go through the characters in this order.")
            .help(
                "Names must match the EVE window title exactly (the part after \"EVE - \"). \
                 Drag a row by its handle, or use the arrows, to reorder. Main is the \
                 character Settings > EVE > Sync copies from, and whose EVE colour theme \
                 Dopamisk takes: one at most, so ticking it unticks the other. A hotkey, \
                 with its modifier, jumps straight to that character's client: click the \
                 key, then press the new one (Esc keeps the old one).",
            );
        if count == 0 {
            sec = sec.child(Note::new(
                "No characters yet: cycling follows the order the window manager gives.",
                Tone::Secondary,
            ));
        }
        for i in 0..count {
            sec = sec.child(self.character(i, count - 1, window, cx));
        }

        // Under the names, so the new one lines up with them.
        let input = self.new_name.clone();
        let view = cx.entity();
        sec =
            sec.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(size::S8)
                    .min_h(size::FORM_ROW)
                    .child(div().flex_none().w(lead_width()))
                    .child(div().flex_1().min_w(size::FIELD_MIN).child(
                        TextInput::new(&self.new_name).placeholder("Name in its EVE window"),
                    ))
                    .child(
                        ButtonRow::new()
                            .button(Button::new("add", "Add Character").on_click(
                                move |_, window, cx| {
                                    let input = input.clone();
                                    view.update(cx, |v, cx| v.add(input, window, cx))
                                },
                            ))
                            .button(
                                Button::new("find", "Find Characters")
                                    .tip(format!(
                                        "Characters logged in now, or seen in EVE's logs of \
                                         the last {} days, that aren't on the list",
                                        find_characters::DAYS
                                    ))
                                    .disabled(looking)
                                    .focus(&self.find_focus)
                                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.find(cx))),
                            ),
                    ),
            );
        if let Some(p) = add_problem {
            sec = sec.child(indented(Note::new(p, Tone::Negative)));
        }
        if let Some(found) = self.found(window, cx) {
            sec = sec.child(found);
        }
        if let Some(e) = accounts_error {
            sec = sec.child(indented(Note::new(
                format!("The accounts can't be read: {e}"),
                Tone::Negative,
            )));
        }
        sec
    }
}

#[cfg(test)]
mod tests {
    use super::edit;
    use crate::config::{CharacterHotkey, Config};
    use crate::eve_settings::accounts::Accounts;

    fn config(names: &[&str]) -> Config {
        let mut c = Config::build_default(1920, 1080);
        c.characters = names.iter().map(|n| n.to_string()).collect();
        c
    }

    #[test]
    fn rename_carries_the_hotkey_and_the_main() {
        let mut c = config(&["A", "B"]);
        c.main_character = Some("B".into());
        c.character_hotkeys.insert(
            "B".into(),
            CharacterHotkey {
                vk: 30,
                modifier: Some(42),
            },
        );
        edit::rename(&mut c, "B", "Bee");
        assert_eq!(c.characters, ["A", "Bee"]);
        assert_eq!(c.main_character.as_deref(), Some("Bee"));
        assert_eq!(c.character_hotkeys["Bee"].vk, 30);
        assert!(!c.character_hotkeys.contains_key("B"));
    }

    #[test]
    fn rename_moves_the_account_mapping() {
        let mut a = Accounts::default();
        a.add(7);
        a.assign(7, "B");
        edit::rename_in(&mut a, "B", "Bee");
        assert_eq!(a.get(7).unwrap().characters, ["Bee"]);
    }

    #[test]
    fn names_must_be_new_and_not_empty() {
        let c = config(&["A"]);
        assert!(edit::check_name(&c, "", None).is_err());
        assert!(edit::check_name(&c, "A", None).is_err());
        assert!(edit::check_name(&c, "a", None).is_err());
        assert!(edit::check_name(&c, "B", None).is_ok());
        // Its own name in another case.
        assert!(edit::check_name(&c, "a", Some("A")).is_ok());
    }

    #[test]
    fn move_to_by_name() {
        let mut c = config(&["A", "B", "C"]);
        edit::move_to(&mut c, "A", 2);
        assert_eq!(c.characters, ["B", "C", "A"]);
        edit::move_to(&mut c, "A", 0);
        assert_eq!(c.characters, ["A", "B", "C"]);
        // Past the end: last.
        edit::move_to(&mut c, "B", 9);
        assert_eq!(c.characters, ["A", "C", "B"]);
        // Someone else removed it meanwhile: nothing.
        edit::move_to(&mut c, "Z", 0);
        assert_eq!(c.characters, ["A", "C", "B"]);
    }

    #[test]
    fn remove_drops_the_hotkey_and_the_main() {
        let mut c = config(&["A", "B"]);
        c.main_character = Some("A".into());
        c.character_hotkeys.insert(
            "A".into(),
            CharacterHotkey {
                vk: 30,
                modifier: None,
            },
        );
        edit::remove(&mut c, "A");
        assert_eq!(c.characters, ["B"]);
        assert!(c.main_character.is_none());
        assert!(c.character_hotkeys.is_empty());
    }

    #[test]
    fn one_main_at_most() {
        let mut c = config(&["A", "B"]);
        edit::set_main(&mut c, "A", true);
        edit::set_main(&mut c, "B", true);
        assert_eq!(c.main_character.as_deref(), Some("B"));
        // Unticking another one leaves the main alone.
        edit::set_main(&mut c, "A", false);
        assert_eq!(c.main_character.as_deref(), Some("B"));
        edit::set_main(&mut c, "B", false);
        assert!(c.main_character.is_none());
    }

    #[test]
    fn modifier_and_key_keep_each_other() {
        let mut c = config(&["A"]);
        edit::set_modifier(&mut c, "A", Some(29));
        edit::set_key(&mut c, "A", 30);
        assert_eq!(
            c.character_hotkeys["A"],
            CharacterHotkey {
                vk: 30,
                modifier: Some(29)
            }
        );
        edit::set_modifier(&mut c, "A", None);
        assert_eq!(c.character_hotkeys["A"].vk, 30);
    }

    #[test]
    fn add_skips_a_name_already_there() {
        let mut c = config(&["A"]);
        edit::add(&mut c, "B");
        edit::add(&mut c, "B");
        assert_eq!(c.characters, ["A", "B"]);
    }
}
