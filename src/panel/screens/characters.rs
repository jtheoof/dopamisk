//! The Characters screen: every character Dopamisk knows, by account at the
//! left, and what there is to set of the one picked: whether it's the main,
//! its place in the cycle order, the shortcut that jumps to its client, and
//! its login with EVE (`super::logins`). Below it, adding one, by name or
//! with Find Characters (`super::find_characters`).
//!
//! The list is EVE Settings' (`eve_settings::picker`), with those that have
//! no EVE settings on this computer as well: the cycle order or a login has
//! them.
//!
//! [`Characters`] (the state) changes the config through the store, one
//! character at a time, by name: an edit runs again on the file as it is
//! when written, and a name still means the same character there when
//! an index may not. The changes themselves are plain functions on a
//! `Config` (`edit`), tested below.
//!
//! The main character matters beyond this screen: the Sync page copies
//! from it, and the panel takes its EVE colour theme (`theme::init`
//! follows `main_character` in the store).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, IntoElement, Render,
    SharedString, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_kit_assets::IconName;

use super::eve_settings::files::{Files, Owner, Who};
use super::eve_settings::picker::{self, face_of, face_side};
use super::find_characters::{self, Found, Nothing};
use super::{logins, Screen, Shared};
use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::keys::ModifierChoice;
use crate::panel::kit::{
    column, frame, icons, modifier_items, picture, set_text, Button, ButtonRow, Checkbox, Choices,
    Cut, Dropdown, InputEvent, InputState, KeyRecorder, Link, Note, Section, Spinner, TextInput,
    Tip as _, Tone, Truncated,
};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::theme::{color, font, size, text, tokens};
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;

pub struct Characters {
    shared: Shared,
    /// All characters, and which one is picked.
    files: Entity<Files>,
    /// The one of `files` that `accounts` was read at.
    revision: u64,
    /// Who is on which account.
    accounts: Result<Accounts, String>,
    /// Those in the cycle order and those logged in, when `files` read them.
    known: Vec<String>,
    /// The one just added, to pick once it's in the list.
    added: Option<String>,
    visible: bool,
    /// Why the last add was refused.
    problem: Option<SharedString>,
    /// Find Characters: whether it's looking.
    looking: Looking,
    /// What it found last: the characters to offer, or why there are
    /// none. Shown until a search that's slow to come says it's looking.
    found: Option<Result<Vec<Found>, Nothing>>,
    /// Counts the searches, so that one forgotten meanwhile shows nothing.
    search: u64,
    /// Whether EVE Login shows what it's for.
    details: bool,
    _subs: Vec<Subscription>,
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

impl Screen for Characters {
    const TITLE: &'static str = "Characters";
    const ALSO: &'static [&'static str] = &["EVE Logins"];
    const ICON: IconName = icons::CHARACTERS;
    const FILLS: bool = true;
    type View = CharactersView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let files = cx.new(|_| Files::of_everyone(shared));
        let subs = vec![
            cx.observe(&files, |this: &mut Self, _, cx| this.follow(cx)),
            cx.observe(&shared.store, |this, _, cx| this.look_again(cx)),
            cx.observe(&shared.logins, |this, _, cx| this.look_again(cx)),
        ];
        Characters {
            accounts: shared.accounts(cx),
            shared: shared.clone(),
            files,
            revision: 0,
            known: Vec::new(),
            added: None,
            visible: false,
            problem: None,
            looking: Looking::No,
            found: None,
            search: 0,
            details: false,
            _subs: subs,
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
        self.visible = visible;
        if visible {
            self.known = self.known(cx);
            self.shared.logins.update(cx, |l, cx| l.look(cx));
        } else {
            // A client logged in then may be gone the next time.
            self.search += 1;
            self.looking = Looking::No;
            self.found = None;
            (self.shared.pilots).update(cx, |p, _| p.close(Viewer::Characters));
        }
        self.files.update(cx, |f, cx| f.shown(visible, cx));
        cx.notify();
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

    /// Those in the cycle order and those logged in, whatever their order.
    fn known(&self, cx: &App) -> Vec<String> {
        let logins = self.shared.logins.read(cx).known.logins().iter();
        let cycled = self.config(cx).characters.iter().cloned();
        let mut known: Vec<String> = cycled.chain(logins.map(|l| l.name.clone())).collect();
        known.sort();
        known
    }

    /// Read the list again if there's somebody new, or somebody less.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let known = self.known(cx);
        if self.visible && known != self.known {
            self.known = known;
            self.files.update(cx, |f, cx| f.load(cx));
        }
    }

    /// The list changed, or another one was picked.
    fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let revision = self.files.read(cx).revision;
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        self.accounts = self.shared.accounts(cx);
        if let Some(added) = self.added.take() {
            self.pick(&added, cx);
        }
    }

    fn pick(&self, name: &str, cx: &mut Context<Self>) {
        self.files.update(cx, |files, cx| {
            let mut all = files.owners(Who::Character).iter();
            if let Some(id) = all
                .find(|o| o.name.eq_ignore_ascii_case(name))
                .map(|o| o.id)
            {
                files.pick(Who::Character, id, cx);
            }
        });
    }

    /// Add a character at the end of the cycle order, and pick it. False when
    /// the name can't be taken.
    fn add(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let name = name.trim().to_string();
        if let Err(why) = edit::check_name(self.config(cx), &name) {
            self.problem = Some(why.into());
            cx.notify();
            return false;
        }
        self.pick(&name, cx);
        self.added = Some(name.clone());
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

    /// Give `name` the place `to` in the cycle order.
    fn move_to(&mut self, name: String, to: usize, cx: &mut Context<Self>) {
        self.edit(cx, move |c| edit::move_to(c, &name, to));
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

    fn clear_shortcut(&mut self, name: String, cx: &mut Context<Self>) {
        self.edit(cx, move |c| {
            c.character_hotkeys.remove(&name);
        });
    }
}

/// The changes to the config, one character at a time, by name.
mod edit {
    use crate::config::{CharacterHotkey, Config};

    /// Why `name` can't be added, if it can't. EVE names don't tell case
    /// apart: neither does the list.
    pub fn check_name(config: &Config, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("A character needs a name.".into());
        }
        let taken = config
            .characters
            .iter()
            .any(|c| c.eq_ignore_ascii_case(name));
        if taken {
            return Err(format!("{name} is in the cycle order already."));
        }
        Ok(())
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

pub struct CharactersView {
    state: Entity<Characters>,
    shared: Shared,
    modifier: Choices<ModifierChoice>,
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
        let (modifier, picks) = Choices::new(window, cx, |this: &mut Self, code, _, cx| {
            if let Some((_, name)) = this.cycled(cx) {
                this.state
                    .update(cx, |s, cx| s.set_modifier(name, code, cx));
            }
        });
        let subs = vec![
            picks,
            cx.subscribe_in(
                &new_name,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.add(input.clone(), window, cx);
                    }
                },
            ),
            cx.observe(&state, |_, _, cx| cx.notify()),
            // The portraits.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
        ];
        CharactersView {
            state,
            shared: shared.clone(),
            modifier,
            new_name,
            find_focus: cx.focus_handle(),
            found_focus: Vec::new(),
            _subs: subs,
        }
    }

    fn add(&mut self, input: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let name = input.read(cx).value().to_string();
        if self.state.update(cx, |s, cx| s.add(&name, cx)) {
            set_text(&input, "", window, cx);
        }
    }

    fn picked<'a>(&self, cx: &'a App) -> Option<&'a Owner> {
        let files = &self.state.read(cx).files;
        files.read(cx).picked(Who::Character)
    }

    /// The place in the cycle order of the one picked, and its name there.
    fn cycled(&self, cx: &App) -> Option<(usize, String)> {
        let name = &self.picked(cx)?.name;
        let mut all = self.shared.config(cx).characters.iter().enumerate();
        let (at, name) = all.find(|(_, n)| n.eq_ignore_ascii_case(name))?;
        Some((at, name.clone()))
    }

    /// Who it is: its portrait, name and account, and whether it's the main.
    fn who(&self, owner: &Owner, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let cycled = self.cycled(cx).map(|(_, name)| name);
        let main = self.shared.config(cx).main_character.as_deref();
        let is_main = main.is_some() && main == cycled.as_deref();
        let account = match &self.state.read(cx).accounts {
            Ok(a) => match a.of(&owner.name) {
                Some(a) => format!("Account {}, profile {}", a.label(), a.profile_name()),
                None => "No account".into(),
            },
            Err(_) => String::new(),
        };
        let state = self.state.clone();
        let can = cycled.is_some();
        let main = Checkbox::new("main")
            .label("Main")
            .checked(is_main)
            .disabled(!can)
            .on_change(move |on, _, cx| {
                if let Some(name) = cycled.clone() {
                    state.update(cx, |s, cx| s.set_main(name, on, cx))
                }
            });
        let main = div().id("main-tip").flex_none().child(main).tip(match can {
            true => "Settings > EVE > Sync copies from it, and Dopamisk takes its EVE colours: one at most",
            false => "Only one in the cycle order can be the main",
        });
        let line = |says: String| {
            div()
                .text_size(text::BODY)
                .text_color(color(t.text_secondary))
                .child(Truncated::new(SharedString::from(says.clone()), says))
        };
        let nothing = "No EVE settings on this computer yet";
        div()
            .flex()
            .items_center()
            .gap(size::S12)
            .child(self.portrait(owner, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text::HEADER)
                            .text_color(color(t.text_strong))
                            .child(Truncated::new("name", owner.name.clone())),
                    )
                    .child(line(account))
                    .when(!owner.has_settings(), |d| d.child(line(nothing.into()))),
            )
            .child(main)
    }

    /// The big portrait: the small one until it's there.
    fn portrait(&self, owner: &Owner, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let side = (f32::from(size::PORTRAIT) * window.scale_factor()).round() as u32;
        let pilots = self.shared.pilots.read(cx);
        let small = face_of(owner, face_side(window), pilots);
        let big = owner.face.map(|id| (Picture::Pilot(id), side));
        let face = big.and_then(|(picture, side)| match pilots.drawn(picture, side) {
            Drawn::There(face) => Some(face),
            _ => None,
        });
        let missing = pilots.missing_pictures(Viewer::Characters, big.into_iter().collect());
        if let Some(missing) = missing {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::Characters, cx);
                    p.want(Viewer::Characters, missing, cx);
                })
            });
        }
        let ink = color(tokens(window, cx).text_secondary);
        picture(face.or(small), size::PORTRAIT, icons::portrait(), ink)
    }

    fn cycling(&mut self, owner: &Owner, window: &mut Window, cx: &mut Context<Self>) -> Section {
        let section = Section::new("Cycling").help(
            "Pick a portrait to see that character, and move this one with the arrows. Its \
                 shortcut, with its modifier, jumps straight to its client: click the key, then \
                 press the new one (Esc keeps the old one). The keys for Forward and Backward \
                 are in Shortcuts. A character that isn't in the cycle order is skipped.",
        );
        let Some((at, name)) = self.cycled(cx) else {
            if !owner.is_named() {
                let says = "Its name isn't known yet: log in with it once, or in EVE Login.";
                return section.child(Note::new(says, Tone::Secondary));
            }
            let (state, name) = (self.state.clone(), owner.name.clone());
            let add =
                Button::new("add-to-cycle", "Add to Cycle Order").on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| s.add(&name, cx));
                });
            return section
                .child(Note::new(
                    "It isn't in the cycle order: Forward and Backward skip it.",
                    Tone::Secondary,
                ))
                .child(div().flex().py(size::S4).child(add));
        };
        let config = self.shared.config(cx);
        let last = config.characters.len() - 1;
        let shortcut = config.character_hotkeys.get(&name);
        let key = shortcut.map(|h| h.vk).filter(|vk| *vk != 0);
        let modifier = shortcut.and_then(|h| h.modifier);
        let places: Vec<_> = (0..=last)
            .map(|i| self.place(i, i == at, window, cx))
            .collect();
        (self.modifier).set(modifier_items(), Some(&modifier), window, cx);

        let step = |id: &'static str, icon, says: String, to: Option<usize>| {
            let (state, name) = (self.state.clone(), name.clone());
            Button::icon_only(id, icon, says)
                .disabled(to.is_none())
                .on_click(move |_, _, cx| {
                    let name = name.clone();
                    if let Some(to) = to {
                        state.update(cx, |s, cx| s.move_to(name, to, cx));
                    }
                })
        };
        let earlier = at.checked_sub(1);
        let later = (at < last).then_some(at + 1);
        let arrows = ButtonRow::new()
            .button(step(
                "earlier",
                icons::MOVE_LEFT,
                format!("Move {name} Earlier"),
                earlier,
            ))
            .button(step(
                "later",
                icons::MOVE_RIGHT,
                format!("Move {name} Later"),
                later,
            ));

        let (record, clear, remove) = (self.state.clone(), self.state.clone(), self.state.clone());
        let (to_record, to_clear, gone) = (name.clone(), name.clone(), name.clone());
        let recorder = KeyRecorder::new("shortcut", key)
            .accessibility_label(format!("Jump to {name}"))
            .on_record(move |vk, _, cx| {
                let name = to_record.clone();
                record.update(cx, |s, cx| s.set_key(name, vk, cx))
            })
            .on_clear(move |_, cx| {
                let name = to_clear.clone();
                clear.update(cx, |s, cx| s.clear_shortcut(name, cx))
            });
        let remove = Button::new("remove", "Remove from Cycle Order")
            .on_click(move |_, _, cx| remove.update(cx, |s, cx| s.remove(gone.clone(), cx)));
        let strip = div().flex().flex_wrap().gap(size::S4).children(places);
        section
            .subtitle("Forward and Backward go through the characters in this order.")
            .child(labelled("Place").child(strip).child(arrows))
            .child(
                labelled("Shortcut")
                    .child(
                        div()
                            .flex_none()
                            .w(size::NUMBER_FIELD)
                            .child(Dropdown::new(&self.modifier)),
                    )
                    .child(
                        div()
                            .w(size::KEY_FIELD)
                            .min_w(size::NUMBER_FIELD)
                            .child(recorder),
                    ),
            )
            .child(labelled("").child(remove))
    }

    /// One in the cycle order: its portrait over its number, to pick it.
    fn place(
        &self,
        i: usize,
        is_picked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(window, cx);
        let name = self.shared.config(cx).characters[i].clone();
        let files = self.state.read(cx).files.read(cx);
        let mut all = files.owners(Who::Character).iter();
        let owner = all.find(|o| o.name.eq_ignore_ascii_case(&name));
        let face = owner.and_then(|o| face_of(o, face_side(window), self.shared.pilots.read(cx)));
        let side = match window.viewport_size().width < size::PLACES_NARROW {
            true => size::PLACE_PICTURE_SMALL,
            false => size::PLACE_PICTURE,
        };
        let id = id("place", &name);
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = frame::KeyPress::new(&id, &focus, window, cx);
        let (state, to_pick) = (self.state.clone(), name.clone());
        gpui_base::Button::new(id)
            .track_focus(&focus)
            .accessibility_label(format!("{}, {name}", i + 1))
            .aria_selected(is_picked)
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .flex_none()
            .p(size::S2)
            .border(size::LINE)
            .cursor_pointer()
            .text_size(text::DETAIL)
            .map(|b| match is_picked {
                true => b
                    .border_color(color(t.border_primary))
                    .bg(color(t.selected))
                    .text_color(color(t.text_strong)),
                false => b
                    .border_color(gpui::transparent_black())
                    .text_color(color(t.text_secondary))
                    .hover(|s| s.bg(color(t.hover)).text_color(color(t.text))),
            })
            .map(|b| keys.listen(b))
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            })
            .child(picture(
                face,
                side,
                icons::portrait(),
                color(t.text_secondary),
            ))
            .child(format!("{}", i + 1))
            .tip(name)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.pick(&to_pick, cx)))
    }

    /// Adding one, by name or from those found.
    fn adding(&self, window: &Window, cx: &mut Context<Self>) -> Section {
        let s = self.state.read(cx);
        let looking = s.looking == Looking::Shown;
        let (problem, state) = (s.problem.clone(), self.state.clone());
        let accounts_error = s.accounts.as_ref().err().cloned();
        let (input, view) = (self.new_name.clone(), cx.entity());
        let buttons = ButtonRow::new()
            .button(
                Button::new("add", "Add Character").on_click(move |_, window, cx| {
                    let input = input.clone();
                    view.update(cx, |v, cx| v.add(input, window, cx))
                }),
            )
            .button(
                Button::new("find", "Find Characters")
                    .tip(format!(
                        "Characters logged in now, or seen in EVE's logs of the last {} days, \
                         that aren't in the cycle order",
                        find_characters::DAYS
                    ))
                    .disabled(looking)
                    .focus(&self.find_focus)
                    .on_click(move |_, _, cx| state.update(cx, |s, cx| s.find(cx))),
            );
        let name = TextInput::new(&self.new_name).placeholder("Name in its EVE window");
        Section::new("Add Characters")
            .help(
                "Adds it at the end of the cycle order. The name must match the EVE window title \
                 exactly (the part after \"EVE - \").",
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(size::S8)
                    .min_h(size::FORM_ROW)
                    .child(div().flex_1().min_w(size::FIELD_MIN).child(name))
                    .child(buttons),
            )
            .children(problem.map(|p| Note::new(p, Tone::Negative)))
            .children(self.found(window, cx))
            .children(
                accounts_error
                    .map(|e| Note::new(format!("The accounts can't be read: {e}"), Tone::Negative)),
            )
    }

    /// What Find Characters is doing, or what it found: a row for each
    /// character to add, with its button, or why there's none.
    fn found(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let t = tokens(window, cx);
        let s = self.state.read(cx);
        let line = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(size::S8)
                .min_h(size::FORM_ROW)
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
                .child(Note::new(nothing.says.clone(), Tone::Secondary))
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

/// A row of Cycling: what it's about, then its controls.
fn labelled(label: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(size::S8)
        .py(size::S4)
        .min_h(size::FORM_ROW)
        .relative()
        .pl(size::NUMBER_FIELD)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .text_size(text::DETAIL)
                .child(label),
        )
}

impl Render for CharactersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let s = self.state.read(cx);
        let found = s.to_add(cx).len();
        let files = s.files.clone();
        while self.found_focus.len() < found {
            self.found_focus.push(cx.focus_handle());
        }
        let owner = self.picked(cx).cloned();
        let picked: Vec<u64> = owner.iter().map(|o| o.id).collect();
        let list = files.clone();
        let picker = picker::picker(
            "characters",
            Who::Character,
            &files,
            &picked,
            false,
            move |id, _, cx| list.update(cx, |f, cx| f.pick(Who::Character, id, cx)),
            &self.shared,
            window,
            cx,
        );
        let loaded = files.read(cx).loaded();
        // Moving one to another account may have failed.
        let failed = files.read(cx).result.clone().and_then(Result::err);
        let page = column(size::SECTION_GAP)
            .p(size::S16)
            .children(failed.map(|e| Note::new(e, Tone::Negative)))
            .children(owner.map(|owner| {
                let (open, state) = (self.state.read(cx).details, self.state.clone());
                let toggle = move |cx: &mut App| {
                    state.update(cx, |s, cx| {
                        s.details = !s.details;
                        cx.notify();
                    })
                };
                let login = logins::section(&owner.name, open, toggle, &self.shared, window, cx);
                column(size::SECTION_GAP)
                    .child(
                        column(size::S12)
                            .child(self.who(&owner, window, cx))
                            .child(self.cycling(&owner, window, cx)),
                    )
                    .child(login)
            }))
            .when(loaded, |page| page.child(self.adding(window, cx)));
        div()
            .flex()
            .size_full()
            .child(
                div()
                    .flex_none()
                    .w(size::PICKER)
                    .h_full()
                    .border_r(size::LINE)
                    .border_color(color(t.divider))
                    .child(picker),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(page.size_full().overflow_y_scrollbar()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::edit;
    use crate::config::{CharacterHotkey, Config};

    fn config(names: &[&str]) -> Config {
        let mut c = Config::build_default(1920, 1080);
        c.characters = names.iter().map(|n| n.to_string()).collect();
        c
    }

    #[test]
    fn names_must_be_new_and_not_empty() {
        let c = config(&["A"]);
        assert!(edit::check_name(&c, "").is_err());
        assert!(edit::check_name(&c, "A").is_err());
        assert!(edit::check_name(&c, "a").is_err());
        assert!(edit::check_name(&c, "B").is_ok());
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
