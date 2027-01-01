//! Display's Theme section: the colours of Dopamisk's windows. A character's
//! EVE theme, one of EVE's presets, or a custom one, edited under them. The windows are
//! the preview: each change shows in all of them at once, and Cancel goes back
//! to what it was before.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, ClipboardItem, Context, Entity, FocusHandle, Focusable, IntoElement,
    Pixels, Render, ScrollHandle, SharedString, Subscription, Window,
};

use crate::config::{theme_name, Config, CustomTheme, WindowTheme, THEME_NAME_MAX};
use crate::panel::kit::{
    colors, column, row, set_text, Act, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown,
    FormRow, InputEvent, InputState, Note, Radios, Section, TextInput, Tip as _, Tone,
};
use crate::panel::lineup::Order;
use crate::panel::screens::Shared;
use crate::panel::theme::{self, size, tokens, InGame};
use crate::panel::tokens::{Rgb, Seeds, PRESETS};

/// A theme's colours, as EVE calls them and in its order.
const COLOURS: [&str; 4] = ["Primary", "Accent", "Background Tint", "Alert"];

/// The choice of a character's theme: its name comes next, on the same line.
const USE_IN_GAME: &str = "Use In-Game Theme of";

/// Where EVE's presets begin among the choices: after the character's.
const FIRST: usize = 1;

/// The custom theme that's edited.
struct Editing {
    /// Which one, in the config.
    index: usize,
    /// What there was before, for Cancel.
    before: WindowTheme,
    /// Made just now: Cancel takes it out.
    is_new: bool,
}

/// Why what's typed or pasted isn't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    /// It may only not be all there yet.
    Unfinished(&'static str),
    Wrong(&'static str),
}

const COLOUR: &str = "A colour is # and six digits, 0 to 9 or A to F.";
const LINE: &str = "Four colours are needed, each as #RRGGBB, with commas between.";

pub struct ThemePage {
    shared: Shared,
    /// Who can be followed: None for the main.
    who: Choices<Choice<Option<String>>>,
    name: Entity<InputState>,
    inks: [Entity<InputState>; 4],
    /// All four in one line.
    line: Entity<InputState>,
    editing: Option<Editing>,
    /// The name of a theme that was removed, and what there was before.
    removed: Option<(String, WindowTheme)>,
    problem: Option<Problem>,
    /// How far the button is that copies all four.
    copied: Act,
    /// The page's, which is scrolled to the form when it opens.
    scroll: ScrollHandle,
    /// The form is to be scrolled to once it's laid out.
    reveal: Rc<Cell<bool>>,
    /// Those of the buttons that get the focus when a form closes: each
    /// custom theme's Edit, New Theme, and Undo.
    edits: Vec<FocusHandle>,
    new_theme: FocusHandle,
    undo: FocusHandle,
    _subs: Vec<Subscription>,
}

impl ThemePage {
    pub fn new(
        shared: &Shared,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (who, pick) = Choices::searched(window, cx, |this: &mut Self, name, window, cx| {
            this.finish(window, cx);
            this.change(cx, |theme| {
                theme.follow = name;
                theme.name = None;
            })
        });
        let mut input = || cx.new(|cx| InputState::new(window, cx));
        let (name, line) = (input(), input());
        let inks = [input(), input(), input(), input()];
        let mut subs = vec![
            pick,
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            cx.observe_in(&shared.lineup, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            cx.subscribe_in(&name, window, |this, _, ev: &InputEvent, window, cx| {
                this.typed(ev, window, cx, Self::take_name)
            }),
            cx.subscribe_in(&line, window, |this, _, ev: &InputEvent, window, cx| {
                this.typed(ev, window, cx, Self::take_line)
            }),
        ];
        for (i, ink) in inks.iter().enumerate() {
            let take = move |this: &mut Self, cx: &mut Context<Self>| this.take_ink(i, cx);
            subs.push(
                cx.subscribe_in(ink, window, move |this, _, ev: &InputEvent, window, cx| {
                    this.typed(ev, window, cx, take)
                }),
            );
        }
        let mut page = ThemePage {
            shared: shared.clone(),
            who,
            name,
            inks,
            line,
            editing: None,
            removed: None,
            problem: None,
            copied: Act::default(),
            scroll: scroll.clone(),
            reveal: Rc::default(),
            edits: Vec::new(),
            new_theme: cx.focus_handle(),
            undo: cx.focus_handle(),
            _subs: subs,
        };
        page.show(window, cx);
        page
    }

    /// Change the theme's settings.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut WindowTheme)) {
        let mut theme = self.shared.config(cx).window_theme.clone();
        change(&mut theme);
        self.removed = None;
        self.put(theme, cx);
    }

    fn put(&mut self, theme: WindowTheme, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| c.window_theme = theme.clone());
        cx.notify();
    }

    /// Pick one of the choices, in their order.
    fn pick(&mut self, choice: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(window, cx);
        self.change(cx, |theme| {
            let preset = choice.checked_sub(FIRST);
            theme.name = preset.and_then(|i| match PRESETS.get(i) {
                Some(preset) => Some(preset.name.to_string()),
                None => (theme.custom.get(i - PRESETS.len())).map(|c| c.name.clone()),
            });
        });
    }

    /// Edit a custom theme, which is shown then.
    fn edit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Again: what there was before stays, for Cancel.
        if self.editing.as_ref().is_none_or(|e| e.index != index) {
            self.finish(window, cx);
            let before = self.shared.config(cx).window_theme.clone();
            self.editing = Some(Editing {
                index,
                before,
                is_new: false,
            });
            self.change(cx, |theme| {
                theme.name = theme.custom.get(index).map(|c| c.name.clone())
            });
        }
        self.open_form(window, cx);
    }

    /// Fill the form and scroll to it, with the cursor in Name.
    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(window, cx);
        self.reveal.set(true);
        let name = self.name.read(cx).focus_handle(cx);
        window.focus(&name, cx);
    }

    /// A new one, that begins as the one that's shown.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.shared.config(cx).window_theme.clone();
        let shown = theme::shown(cx);
        let (colors, only_tint_active) = (shown.seeds.line(), shown.only_tint_active);
        self.finish(window, cx);
        self.editing = Some(Editing {
            index: before.custom.len(),
            before,
            is_new: true,
        });
        self.change(cx, |theme| {
            let name = theme.new_name();
            theme.name = Some(name.clone());
            theme.only_tint_active = only_tint_active;
            theme.custom.push(CustomTheme { name, colors });
        });
        self.open_form(window, cx);
    }

    /// Editing is over by its button: the focus goes to the one that began it.
    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.editing.as_ref().map(|e| e.index);
        self.finish(window, cx);
        self.focus_edit(index, window, cx);
    }

    /// Focus the Edit of a theme, or New Theme if it's gone.
    fn focus_edit(&self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let edit = index.and_then(|i| self.edits.get(i));
        window.focus(edit.unwrap_or(&self.new_theme), cx);
    }

    /// Editing is over, with what was changed.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inputs = self.inks.iter().chain([&self.name, &self.line]);
        if inputs
            .into_iter()
            .any(|i| i.read(cx).focus_handle(cx).is_focused(window))
        {
            window.blur(cx);
        }
        self.editing = None;
        self.problem = None;
        self.copied = Act::default();
        cx.notify();
    }

    /// Go back to what there was before editing.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        self.finish(window, cx);
        self.put(editing.before, cx);
        self.show(window, cx);
        let index = (!editing.is_new).then_some(editing.index);
        self.focus_edit(index, window, cx);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let index = editing.index;
        let before = self.shared.config(cx).window_theme.clone();
        self.finish(window, cx);
        let Some(gone) = before.custom.get(index).map(|c| c.name.clone()) else {
            return;
        };
        self.put(without(&before, index, &editing.before), cx);
        self.removed = Some((gone, before));
        window.focus(&self.undo, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((name, before)) = self.removed.take() {
            let index = before.custom.iter().position(|c| c.name == name);
            self.put(before, cx);
            self.show(window, cx);
            self.focus_edit(index, window, cx);
        }
    }

    /// Something was typed in a field: `take` it if it can be, at once. Left,
    /// the field has what was taken.
    fn typed(
        &mut self,
        ev: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
        take: impl Fn(&mut Self, &mut Context<Self>) -> Option<Problem>,
    ) {
        if self.editing.is_none() {
            return;
        }
        match ev {
            InputEvent::Change => self.problem = take(self, cx),
            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                self.problem = None;
                self.fill(true, window, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    /// The custom theme that's edited.
    fn edited<'a>(&self, config: &'a Config) -> Option<&'a CustomTheme> {
        config.window_theme.custom.get(self.editing.as_ref()?.index)
    }

    fn take_name(&mut self, cx: &mut Context<Self>) -> Option<Problem> {
        let name = theme_name(&self.name.read(cx).value());
        let index = self.editing.as_ref()?.index;
        let themes = &self.shared.config(cx).window_theme;
        if themes.custom.get(index)?.name == name {
            return None;
        }
        if name.is_empty() {
            return Some(Problem::Unfinished("A theme needs a name."));
        }
        if name.chars().count() > THEME_NAME_MAX {
            return Some(Problem::Wrong("A name has 40 characters at most."));
        }
        if !themes.is_free(&name, Some(index)) {
            return Some(Problem::Wrong("Another theme has this name."));
        }
        self.change(cx, |theme| {
            theme.name = Some(name.clone());
            theme.custom[index].name = name;
        });
        None
    }

    fn take_ink(&mut self, which: usize, cx: &mut Context<Self>) -> Option<Problem> {
        let text = self.inks[which].read(cx).value();
        let Some(ink) = Rgb::parse(text.trim()) else {
            return Some(match begins_colour(&text) {
                true => Problem::Unfinished(COLOUR),
                false => Problem::Wrong(COLOUR),
            });
        };
        let mut all = self.seeds(cx)?.all();
        all[which] = ink;
        self.take_seeds(Seeds::of(all), cx);
        None
    }

    fn take_line(&mut self, cx: &mut Context<Self>) -> Option<Problem> {
        let line = self.line.read(cx).value();
        match Seeds::parse(&line) {
            Some(seeds) => self.take_seeds(seeds, cx),
            None if begins_line(&line) => return Some(Problem::Unfinished(LINE)),
            None => return Some(Problem::Wrong(LINE)),
        }
        None
    }

    fn take_seeds(&mut self, seeds: Seeds, cx: &mut Context<Self>) {
        let Some(index) = self.editing.as_ref().map(|e| e.index) else {
            return;
        };
        if self.seeds(cx) != Some(seeds) {
            self.change(cx, |theme| theme.custom[index].colors = seeds.line());
        }
    }

    /// The colours of the theme that's edited: what's shown, if they can't be
    /// read.
    fn seeds(&self, cx: &Context<Self>) -> Option<Seeds> {
        let edited = self.edited(self.shared.config(cx))?;
        Some(Seeds::parse(&edited.colors).unwrap_or(theme::shown(cx).seeds))
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let seeds = Seeds::parse(&text.unwrap_or_default());
        self.problem = seeds.is_none().then_some(Problem::Wrong(LINE));
        if let Some(seeds) = seeds {
            self.take_seeds(seeds, cx);
        }
        self.fill(false, window, cx);
        cx.notify();
    }

    /// Bring the widgets in line with the config.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.shared.config(cx).clone();
        if self.edited(&config).is_none() {
            // It was taken out of config.toml.
            self.editing = None;
        }
        while self.edits.len() < config.window_theme.custom.len() {
            self.edits.push(cx.focus_handle());
        }
        let who = who(&config, &self.shared.lineup.read(cx).order);
        self.who.set(who, Some(&followed(&config)), window, cx);
        self.fill(false, window, cx);
        cx.notify();
    }

    /// Fill the fields. `all`: the one with the cursor too, which otherwise
    /// keeps what's being typed.
    fn fill(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        let (Some(edited), Some(seeds)) = (self.edited(config), self.seeds(cx)) else {
            return;
        };
        let mut fields = vec![
            (&self.name, edited.name.clone()),
            (&self.line, seeds.line()),
        ];
        fields.extend(self.inks.iter().zip(seeds.all().map(Rgb::hex)));
        for (input, value) in fields {
            if all || !input.read(cx).focus_handle(cx).is_focused(window) {
                set_text(input, &value, window, cx);
            }
        }
    }

    fn choices(&self, config: &Config, cx: &mut Context<Self>) -> Section {
        let themes = &config.window_theme;
        let chosen = themes.chosen().map(|(name, _)| name);
        let customs = FIRST + PRESETS.len();
        let presets = PRESETS.iter().map(|p| p.name);
        let custom = themes.custom.iter().map(|c| c.name.as_str());
        let names: Vec<&str> = presets.chain(custom).collect();
        let selected = chosen.map_or(Some(0), |name| {
            names.iter().position(|n| *n == name).map(|i| i + FIRST)
        });
        let labels = [USE_IN_GAME].into_iter().chain(names);
        let labels = labels.map(|l| SharedString::from(l.to_string()));
        let whose = followed(config).or(config.main_character.clone());
        let in_game = theme::in_game(config, cx);
        let of = whose.as_deref().unwrap_or("the Main");
        let pick = cx.entity();
        let set = pick.clone();
        let mut radios = Radios::new("window-theme", labels)
            .vertical()
            .selected(selected)
            .beside(
                0,
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(size::CHANNEL_MAX)
                    .child(Dropdown::new(&self.who).accessibility_label("Character")),
            )
            .spoken(0, format!("{USE_IN_GAME} {of}"))
            .help(0, says(in_game, whose.as_deref()))
            .heading(FIRST, "EVE's Presets")
            .on_select(move |i, window, cx| pick.update(cx, |this, cx| this.pick(i, window, cx)));
        for (i, preset) in PRESETS.iter().enumerate() {
            radios = radios.swatches(FIRST + i, preset.seeds.all());
        }
        for (i, custom) in themes.custom.iter().enumerate() {
            if i == 0 {
                radios = radios.heading(customs, "Custom Themes");
            }
            if let Some(seeds) = Seeds::parse(&custom.colors) {
                radios = radios.swatches(customs + i, seeds.all());
            }
            let edit = Button::new(("edit-theme", i), "Edit")
                .small()
                .focus(&self.edits[i])
                .accessibility_label(format!("Edit {}", custom.name))
                .on_click(cx.listener(move |this, _, window, cx| this.edit(i, window, cx)));
            radios = radios.beside(customs + i, div().flex_none().child(edit));
        }
        let shown = theme::shown(cx);
        let own = chosen.is_some();
        let tint = Checkbox::new("only-tint-active")
            .label("Only Tint the Active Window's Background")
            .checked(shown.only_tint_active)
            .disabled(!own)
            .on_change(move |on, _, cx| {
                set.update(cx, |this, cx| {
                    this.change(cx, |theme| theme.only_tint_active = on)
                })
            });
        let tint = div().id("only-tint-active-why").child(tint);
        let tint = match (own, in_game) {
            (true, _) => tint,
            (false, InGame::NotFound) => tint.tip(says(in_game, whose.as_deref())),
            (false, _) => tint.tip("As the character has it in EVE."),
        };
        let removed = self.removed.as_ref().map(|(name, _)| {
            row()
                .child(Note::new(format!("{name} removed."), Tone::Secondary))
                .child(
                    Button::new("undo-remove", "Undo")
                        .small()
                        .focus(&self.undo)
                        .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
                )
        });
        Section::new("Theme")
            .subtitle("The colours of Dopamisk's windows.")
            .help(
                "On Hyprland, the previews and the client list have these colours too, unless \
                 config.toml has a \"theme\" for them.",
            )
            .child(radios)
            .child(
                div().py(size::S8).child(
                    ButtonRow::new().button(
                        Button::new("create-theme", "New Theme")
                            .focus(&self.new_theme)
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    ),
                ),
            )
            .children(removed)
            .child(tint)
    }

    fn editor(
        &self,
        config: &Config,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Section> {
        let t = tokens(window, cx);
        let edited = self.edited(config)?;
        let seeds = self.seeds(cx)?;
        let mut section = Section::new("Edit Theme")
            .subtitle("Every window has the colours as they're typed.")
            .child(
                FormRow::new("Name")
                    .child(TextInput::new(&self.name).accessibility_label("Name of the Theme")),
            );
        for ((label, input), ink) in COLOURS.iter().zip(&self.inks).zip(seeds.all()) {
            let field = TextInput::new(input).accessibility_label(format!("{label}, as #RRGGBB"));
            section = section.child(
                FormRow::new(*label)
                    .child(colors::swatch(ink, &t))
                    .child(div().w(size::COLOR_FIELD).child(field)),
            );
        }
        let line = seeds.line();
        let all = column(size::S4)
            .py(size::S8)
            .child(Note::new(
                "All four in one line, as EVE's own Edit Theme copies and pastes them.",
                Tone::Secondary,
            ))
            .child(TextInput::new(&self.line).accessibility_label("All Four Colours"))
            .child(
                ButtonRow::new()
                    .button(
                        Button::new("copy-theme", "Copy")
                            .act(self.copied, "Copying…", "Copied")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
                                this.copied = Act::done();
                                cx.notify();
                            })),
                    )
                    .button(
                        Button::new("paste-theme", "Paste")
                            .on_click(cx.listener(|this, _, window, cx| this.paste(window, cx))),
                    ),
            );
        let notes = column(size::S4)
            .pt(size::S8)
            .children(self.problem.map(|p| match p {
                Problem::Unfinished(says) => Note::new(says, Tone::Secondary),
                Problem::Wrong(says) => Note::new(says, Tone::Negative),
            }))
            .children(adjusted(&seeds).map(|says| Note::new(says, Tone::Secondary)));
        let gone = format!("Remove {}", edited.name);
        let buttons = ButtonRow::new()
            .button(
                Button::new("remove-theme", "Remove")
                    .accessibility_label(gone)
                    .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
            )
            .button(
                Button::new("cancel-theme", "Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            )
            .button(
                Button::new("theme-done", "Done")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.done(window, cx))),
            );
        Some(
            section
                .child(all)
                .child(div().pt(size::S8).child(buttons))
                // Last: what comes and goes doesn't move the buttons.
                .child(notes),
        )
    }
}

/// What to say under the choice of a character's theme. `whose`: None if
/// there's no main.
fn says(in_game: InGame, whose: Option<&str>) -> String {
    match (in_game, whose) {
        (InGame::Looking | InGame::Known, _) => {
            "The colours this character has in EVE, also when they change there.".into()
        }
        (_, None) => "There's no main character yet: shown as Photon.".into(),
        (InGame::NotFound, Some(name)) => {
            format!("{name}'s EVE settings aren't found: shown as Photon.")
        }
        (InGame::Unknown, Some(name)) => format!("{name}'s theme isn't known: shown as Photon."),
    }
}

/// `now` without the custom theme at `index`, and with what was in use
/// `before` it was edited: the character's, if that was itself.
fn without(now: &WindowTheme, index: usize, before: &WindowTheme) -> WindowTheme {
    let itself = before.custom.get(index).map(|c| &c.name);
    let mut theme = now.clone();
    theme.custom.remove(index);
    theme.name = before.name.clone().filter(|name| Some(name) != itself);
    theme.only_tint_active = before.only_tint_active;
    theme
}

/// Whether `text` could still become a colour, with more typed.
fn begins_colour(text: &str) -> bool {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    digits.len() < 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The same of the line of four.
fn begins_line(text: &str) -> bool {
    let mut each: Vec<&str> = text.split(',').collect();
    let last = each.pop().unwrap_or_default();
    let whole = |c: &str| Rgb::parse(c.trim()).is_some();
    each.len() < 4 && each.iter().all(|c| whole(c)) && (begins_colour(last) || whole(last))
}

/// In a form: scrolls to it once it's laid out, if `reveal` is set and not
/// all of it is seen.
fn revealed(reveal: Rc<Cell<bool>>, scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |form, window, _| {
            if !reveal.take() {
                return;
            }
            let view = scroll.bounds();
            let by = if form.top() < view.top() || form.size.height > view.size.height {
                view.top() - form.top()
            } else {
                (view.bottom() - form.bottom()).min(Pixels::ZERO)
            };
            if by != Pixels::ZERO {
                let mut offset = scroll.offset();
                offset.y += by;
                scroll.set_offset(offset);
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Who can be followed: the main, and the others Dopamisk knows, in the order
/// of the Characters page.
fn who(config: &Config, order: &Order) -> Vec<Choice<Option<String>>> {
    let is_main = |name: &str| {
        (config.main_character.as_deref()).is_some_and(|main| main.eq_ignore_ascii_case(name))
    };
    let mut names: Vec<&String> = config.characters.iter().filter(|n| !is_main(n)).collect();
    // Kept as a choice, also if it's no longer in the cycle order.
    names.extend(followed(config).is_some().then_some(()).and_then(|()| {
        let other = config.window_theme.follow.as_ref()?;
        (!config.characters.contains(other)).then_some(other)
    }));
    names.extend(&config.main_character);
    order.sort(&mut names, |name| name);
    // Whoever that will be.
    let nobody = config.main_character.is_none();
    let main = nobody.then(|| Choice::new(None, "Main"));
    let names = names.into_iter().map(|name| match is_main(name) {
        true => Choice::new(None, format!("{name} (Main)")),
        false => Choice::new(Some(name.clone()), name.clone()),
    });
    main.into_iter().chain(names).collect()
}

/// The one that's followed or would be, as [`who`] has it: None for the main.
fn followed(config: &Config) -> Option<String> {
    theme::other_followed(config).map(String::from)
}

/// Which colours aren't shown as they were picked, and why.
fn adjusted(seeds: &Seeds) -> Option<String> {
    let shown = seeds.readable();
    let changed = COLOURS.iter().zip(seeds.all().into_iter().zip(shown.all()));
    let changed: Vec<_> = changed
        .filter(|(_, (picked, shown))| picked != shown)
        .map(|(label, (_, shown))| format!("{label} as {}", shown.hex()))
        .collect();
    (!changed.is_empty()).then(|| {
        format!(
            "Shown so that everything can be read: {}.",
            changed.join(", ")
        )
    })
}

impl Render for ThemePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = self.shared.config(cx).clone();
        let editor = self.editor(&config, window, cx).map(|form| {
            let reveal = revealed(self.reveal.clone(), self.scroll.clone());
            div().relative().child(form).child(reveal)
        });
        column(size::SECTION_GAP)
            .child(self.choices(&config, cx))
            .children(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_can_be_followed() {
        let mut config = Config::build_default(1920, 1080);
        config.main_character = Some("Ana Prime".into());
        config.characters = vec!["Ana Prime".into(), "Bram Testpilot".into()];
        let order = ["Bram Testpilot", "Ana Prime", "Cleo Prime"].map(String::from);
        let order = Order::from(order.to_vec());
        let labels = |config: &Config| -> Vec<String> {
            let all = who(config, &order).into_iter();
            all.map(|c| c.label.to_string()).collect()
        };
        assert_eq!(labels(&config), ["Bram Testpilot", "Ana Prime (Main)"]);
        config.window_theme.follow = Some("Cleo Prime".into());
        assert_eq!(labels(&config)[2], "Cleo Prime");
        assert_eq!(followed(&config).as_deref(), Some("Cleo Prime"));
        // Whoever is followed became the main.
        config.window_theme.follow = Some("ana prime".into());
        assert_eq!(followed(&config), None);
        assert_eq!(labels(&config).len(), 2);
        config.main_character = None;
        assert_eq!(labels(&config)[0], "Main");
    }

    #[test]
    fn what_could_become_a_colour_is_no_mistake() {
        for text in ["", "#", "#5", " #58a7B", "58A7B"] {
            assert!(begins_colour(text), "{text}");
        }
        for text in ["#5G", "##", "#58A7BF0", "red"] {
            assert!(!begins_colour(text), "{text}");
        }
        for text in ["", "#58A7BF", "#58A7BF,", "#58A7BF, #0"] {
            assert!(begins_line(text), "{text}");
        }
        let five = ["#58A7BF"; 5].join(",");
        for text in ["#58A7,#0", "#58A7BF,x", &five] {
            assert!(!begins_line(text), "{text}");
        }
    }

    #[test]
    fn removing_one_goes_back_to_what_was_in_use() {
        let theme = |name: &str| CustomTheme {
            name: name.into(),
            colors: String::new(),
        };
        let mut before = WindowTheme {
            name: Some("ORE".into()),
            only_tint_active: true,
            custom: vec![theme("Hauling"), theme("Mining")],
            ..WindowTheme::default()
        };
        let mut now = before.clone();
        now.name = Some("Renamed".into());
        now.custom[0].name = "Renamed".into();
        let left = without(&now, 0, &before);
        assert_eq!(left.name.as_deref(), Some("ORE"));
        assert!(left.only_tint_active && left.custom == [theme("Mining")]);
        // It was in use itself: a character's then.
        before.name = Some("Hauling".into());
        assert_eq!(without(&now, 0, &before).name, None);
        // A new one, never there before.
        before.custom.clear();
        before.name = Some("ORE".into());
        assert_eq!(without(&now, 1, &before).name.as_deref(), Some("ORE"));
    }

    #[test]
    fn says_which_colours_are_adjusted() {
        assert!(PRESETS.iter().all(|p| adjusted(&p.seeds).is_none()));
        let white = Seeds::parse("#58A7BF,#58A7BF,#FFFFFF,#F39058").unwrap();
        let says = adjusted(&white).unwrap();
        assert!(says.contains("Background Tint as #") && !says.contains("Primary"));
    }
}
