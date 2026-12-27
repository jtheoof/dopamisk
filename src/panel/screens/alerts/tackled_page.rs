//! The page of the alert that's there from the start, Tackled: what it does, the two
//! texts it copies, and what to do. What's changed counts at once.

use gpui::{
    div, prelude::*, AnyElement, Context, Div, Entity, IntoElement, ScrollHandle, Subscription,
    Window,
};
use gpui_component::input::TextareaState;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::popup::Popups;
use super::{is_narrow, Alerts};

use crate::alerts::sound;
use crate::eve_login::{Reach, Use};
use crate::panel::kit::{
    column, columns, icons, row, set_text, Button, Checkbox, Choice, Choices, Dropdown, FormRow,
    HelpIcon, InputEvent, InputState, Note, Section, TextArea, TextInput, Tone,
};
use crate::panel::screens::logins::lacks;
use crate::panel::screens::sound_picker::{Picked, SoundPicker};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::tackled::message::{DISCORD, FLEET};
use crate::tackled::settings::{first_steps, NamedText, STEPS as MOST};
use crate::tackled::{Ship, Tackled};

/// What the text for Discord that's always there is called.
const MAIN: &str = "Main";
/// How many lines there's room for in the message for Discord.
const LINES: usize = 5;

pub struct TackledPage {
    state: Entity<Alerts>,
    shared: Shared,
    fleet: Entity<InputState>,
    discord: Entity<TextareaState>,
    /// The text for Discord that's picked, by its name: the main one has none.
    text: Option<String>,
    /// The one in the field.
    text_shown: Option<String>,
    texts: Choices<Choice<Option<String>>>,
    /// The name of the one to add, while it's being typed.
    text_name: Entity<InputState>,
    naming: bool,
    /// There's one of that name.
    taken: bool,
    steps: Entity<TextareaState>,
    /// Whose steps are to be seen: a ship's, or those for all others.
    picked: Option<String>,
    /// Whose are in the field.
    shown: Option<String>,
    ships: Choices<Choice<Option<String>>>,
    /// The ship to add, while one is being typed.
    ship: Entity<InputState>,
    adding: bool,
    /// What was typed isn't a ship.
    unknown: bool,
    sound: Entity<SoundPicker>,
    /// What was reset last, and what it was before.
    was: Option<(Part, String)>,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

/// A line each, without the empty ones.
fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(str::to_string).collect()
}

fn set_steps(settings: &mut Tackled, ship: Option<&str>, steps: Vec<String>) {
    match ship {
        Some(ship) => {
            settings.ship_steps.insert(ship.into(), steps);
        }
        None => settings.steps = steps,
    }
}

/// The text for Discord of that name, or the main one.
fn discord<'a>(settings: &'a Tackled, name: Option<&str>) -> &'a str {
    let named = name.and_then(|n| settings.more_discord.iter().find(|t| t.name == n));
    named.map_or(&settings.discord_message, |t| &t.text)
}

fn set_discord(settings: &mut Tackled, name: Option<&str>, text: &str) {
    match name {
        Some(name) => {
            let mut all = settings.more_discord.iter_mut();
            if let Some(named) = all.find(|t| t.name == name) {
                named.text = text.into();
            }
        }
        None => settings.discord_message = text.into(),
    }
}

/// One of the texts, each with its own way back.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Fleet,
    /// The main one, or the one by that name.
    Discord(Option<String>),
    /// In any other ship, or in this one.
    Steps(Option<String>),
}

impl Part {
    fn of(&self, settings: &Tackled) -> String {
        match self {
            Part::Fleet => settings.fleet_message.clone(),
            Part::Discord(name) => discord(settings, name.as_deref()).to_string(),
            Part::Steps(ship) => settings.steps_in(ship.as_deref()).join("\n"),
        }
    }

    fn first(&self) -> String {
        match self {
            Part::Fleet => FLEET.into(),
            Part::Discord(_) => DISCORD.into(),
            Part::Steps(ship) => first_steps(ship.as_deref()).join("\n"),
        }
    }

    fn set(&self, settings: &mut Tackled, text: &str) {
        match self {
            Part::Fleet => settings.fleet_message = text.into(),
            Part::Discord(name) => set_discord(settings, name.as_deref(), text),
            Part::Steps(ship) => set_steps(settings, ship.as_deref(), lines(text)),
        }
    }
}

impl TackledPage {
    pub fn new(
        state: Entity<Alerts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fleet = cx.new(|cx| InputState::new(window, cx));
        let discord = cx.new(|cx| TextareaState::new(window, cx));
        let steps = cx.new(|cx| TextareaState::new(window, cx));
        let ship = cx.new(|cx| InputState::new(window, cx));
        let (ships, pick) = Choices::new(
            window,
            cx,
            |this: &mut Self, ship: Option<String>, window, cx| {
                this.picked = ship;
                this.show(window, cx);
            },
        );
        let text_name = cx.new(|cx| InputState::new(window, cx));
        let (texts, pick_text) = Choices::new(
            window,
            cx,
            |this: &mut Self, text: Option<String>, window, cx| {
                this.text = text;
                this.show(window, cx);
            },
        );
        let now = shared.config(cx).alerts.tackled.sound.clone();
        let sound = cx.new(|cx| SoundPicker::new(now, true, window, cx));
        let subs = vec![
            pick,
            pick_text,
            cx.subscribe_in(
                &text_name,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.add_text(window, cx),
                    InputEvent::Change if this.taken => {
                        this.taken = false;
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&sound, |_, _, cx| cx.notify()),
            cx.subscribe(&sound, |this, _, picked: &Picked, cx| {
                this.pick_sound(picked, cx)
            }),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                let now = this.shared.config(cx).alerts.tackled.sound.clone();
                this.sound.update(cx, |s, cx| s.show(now, window, cx));
                cx.notify();
            }),
            // Whether EVE may say what I fly.
            cx.observe_in(&shared.logins, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            cx.subscribe_in(
                &ship,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.add(window, cx),
                    InputEvent::Change if this.unknown => {
                        this.unknown = false;
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &fleet,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                        let text = input.read(cx).value().trim().to_string();
                        this.edit(cx, move |o| o.fleet_message = text.clone());
                        this.show(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &discord,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur = ev {
                        let text = input.read(cx).value().trim().to_string();
                        let which = this.text_shown.clone();
                        this.edit(cx, move |o| set_discord(o, which.as_deref(), &text));
                        this.show(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &steps,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur = ev {
                        let steps = lines(&input.read(cx).value());
                        let ship = this.shown.clone();
                        this.edit(cx, move |o| set_steps(o, ship.as_deref(), steps.clone()));
                        this.show(window, cx);
                    }
                },
            ),
        ];
        let picked = shared
            .config(cx)
            .alerts
            .tackled
            .ship_steps
            .keys()
            .next()
            .cloned();
        let mut page = TackledPage {
            state,
            shared: shared.clone(),
            fleet,
            discord,
            text: None,
            text_shown: None,
            texts,
            text_name,
            naming: false,
            taken: false,
            steps,
            picked,
            shown: None,
            ships,
            ship,
            adding: false,
            unknown: false,
            sound,
            was: None,
            scroll: ScrollHandle::new(),
            _subs: subs,
        };
        page.show(window, cx);
        page
    }

    fn edit(&self, cx: &mut Context<Self>, f: impl Fn(&mut Tackled) + Send + 'static) {
        let mut after = self.shared.config(cx).alerts.tackled.clone();
        f(&mut after);
        if after != self.shared.config(cx).alerts.tackled {
            self.shared.edit(cx, move |c| f(&mut c.alerts.tackled));
        }
        cx.notify();
    }

    fn pick_sound(&mut self, picked: &Picked, cx: &mut Context<Self>) {
        match picked {
            Picked::Chosen(sound) => {
                let kept = sound.clone();
                self.edit(cx, move |t| t.sound.clone_from(&kept));
                self.state.update(cx, |s, cx| match sound {
                    Some(sound) => s.try_sound(sound, cx),
                    None => sound::hush(),
                });
            }
            Picked::Typed(sound) => {
                let sound = Some(sound.clone());
                self.edit(cx, move |t| t.sound.clone_from(&sound));
            }
            Picked::Left => {}
        }
        self.state.update(cx, |s, cx| s.find_gone(cx));
    }

    fn reach(&self, cx: &Context<Self>) -> Reach {
        Reach::of(&self.shared.logins.read(cx).known, Use::Ship)
    }

    /// Add the ship that was typed, with the steps for all others to begin
    /// with, or its own from Dopamisk.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ship) = Ship::named(self.ship.read(cx).value().trim()) else {
            self.unknown = true;
            return cx.notify();
        };
        let settings = &self.shared.config(cx).alerts.tackled;
        if !settings.ship_steps.contains_key(&ship.name) {
            let own = Tackled::default().ship_steps.remove(&ship.name);
            let steps = own.unwrap_or_else(|| settings.steps.clone());
            let name = ship.name.clone();
            self.edit(cx, move |o| set_steps(o, Some(&name), steps.clone()));
        }
        self.picked = Some(ship.name);
        self.adding = false;
        self.show(window, cx);
    }

    /// Add a text for Discord by the name that was typed, with the main one's
    /// words to begin with.
    fn add_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.text_name.read(cx).value().trim().to_string();
        let settings = &self.shared.config(cx).alerts.tackled;
        let same = |t: &NamedText| t.name.to_lowercase() == name.to_lowercase();
        if name.is_empty() {
            return;
        }
        if name.eq_ignore_ascii_case(MAIN) || settings.more_discord.iter().any(same) {
            self.taken = true;
            return cx.notify();
        }
        let new = NamedText {
            name: name.clone(),
            text: settings.discord_message.clone(),
        };
        self.edit(cx, move |o| o.more_discord.push(new.clone()));
        self.text = Some(name);
        self.naming = false;
        self.show(window, cx);
    }

    fn remove_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.text.take() {
            self.edit(cx, move |o| o.more_discord.retain(|t| t.name != name));
        }
        self.show(window, cx);
    }

    /// Which text for Discord is in the field, and to add another.
    fn pick_text(&self, cx: &mut Context<Self>) -> Div {
        let add =
            Button::new("new-text", "New Text").on_click(cx.listener(|this, _, window, cx| {
                (this.naming, this.taken) = (true, false);
                set_text(&this.text_name, "", window, cx);
                this.text_name.update(cx, |s, cx| s.focus(window, cx));
                cx.notify();
            }));
        let pick = row()
            .child(Note::new("Text for Discord", Tone::Secondary))
            .child(
                div()
                    .w(size::SHIP_FIELD)
                    .child(Dropdown::new(&self.texts).accessibility_label("Text for Discord")),
            )
            .child(HelpIcon::new(
                "text-for-discord-help",
                "Copy for Discord copies the main one. The others are behind the arrow at its \
                 right, by the names you give them.",
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .children((!self.naming).then_some(add)),
            );
        let naming = self.naming.then(|| {
            let field = TextInput::new(&self.text_name)
                .placeholder("Name")
                .accessibility_label("Name of the text to add");
            row()
                .child(div().w(size::SHIP_FIELD).child(field))
                .child(
                    Button::new("add-this-text", "Add Text")
                        .on_click(cx.listener(|this, _, window, cx| this.add_text(window, cx))),
                )
                .child(Button::new("add-no-text", "Cancel").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.naming = false;
                        cx.notify();
                    },
                )))
        });
        let taken = self.taken && self.naming;
        column(size::S4).child(pick).children(naming).children(
            taken.then(|| Note::new("There's a text called that already.", Tone::Negative)),
        )
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ship) = self.picked.take() {
            self.edit(cx, move |o| {
                o.ship_steps.remove(&ship);
            });
        }
        self.show(window, cx);
    }

    /// As they're kept.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.shared.config(cx).alerts.tackled.clone();
        let can = self.reach(cx).anybody();
        let is_there = |ship: &String| can && settings.ship_steps.contains_key(ship);
        self.shown = self.picked.clone().filter(is_there);
        let others = match can {
            true => "Any Other Ship",
            false => "Any Ship",
        };
        let each = settings.ship_steps.keys().filter(|_| can);
        let mut ships: Vec<_> = each
            .map(|s| Choice::new(Some(s.clone()), s.clone()))
            .collect();
        ships.push(Choice::new(None, others));
        self.ships.set(ships, Some(&self.shown), window, cx);
        cx.notify();
        set_text(&self.fleet, &settings.fleet_message, window, cx);
        let is_there = |name: &String| settings.more_discord.iter().any(|t| t.name == *name);
        self.text_shown = self.text.clone().filter(is_there);
        let names = settings.more_discord.iter().map(|t| t.name.clone());
        let names = names.map(|name| Choice::new(Some(name.clone()), name));
        let texts = std::iter::once(Choice::new(None, MAIN))
            .chain(names)
            .collect();
        self.texts.set(texts, Some(&self.text_shown), window, cx);
        let discord = discord(&settings, self.text_shown.as_deref()).to_string();
        let steps = settings.steps_in(self.shown.as_deref()).join("\n");
        for (state, text) in [(&self.discord, discord), (&self.steps, steps)] {
            if state.read(cx).value() != text {
                state.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
    }
}

impl TackledPage {
    /// What it does.
    fn does(&self, narrow: bool, cx: &mut Context<Self>) -> Section {
        let settings = self.shared.config(cx).alerts.tackled.clone();
        let supported = Popups::supported(cx) != Some(false);
        let check =
            |id: &'static str, label: &'static str, on: bool, set: fn(&mut Tackled, bool)| {
                Checkbox::new(id).label(label).checked(on).on_change({
                    let page = cx.entity();
                    move |on, _, cx| page.update(cx, |page, cx| page.edit(cx, move |t| set(t, on)))
                })
            };
        let state = self.state.clone();
        let nothing = !settings.popup && !settings.desktop && settings.sound.is_none();
        let try_it = Button::new("try", "Try It")
            .disabled(nothing && !settings.red_edge)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.try_tackled(cx)));
        let (field, trouble) = {
            let picker = self.sound.read(cx);
            (picker.field(), picker.trouble())
        };
        let gone = self.state.read(cx).gone(settings.sound.as_ref());
        let said = self.state.read(cx).trouble.clone();
        let line = |label: &'static str| {
            let line = FormRow::new(label);
            if narrow {
                line.stacked()
            } else {
                line
            }
        };
        let filling = |field: AnyElement| div().flex_1().min_w_0().child(field);
        Section::new("What to Do")
            .subtitle(
                "When a player scrambles or disrupts one of your characters. It's there until it \
                 ends or you close it, above all other notifications.",
            )
            .help(
                "EVE's game log tells of it, so \"Log Game Info to File\" has to be on in the \
                 game's settings, and the game in English. It doesn't tell of a bubble, nor when \
                 it ends: a minute after the last attempt the notification turns quiet, and two \
                 minutes later it goes. What isn't surely a rat counts as a player.",
            )
            .action(try_it)
            .children(said.map(|said| Note::new(said, Tone::Negative)))
            .child(check("on", "On", settings.on, |t, on| t.on = on))
            .child(check(
                "popup",
                "Show a Notification",
                settings.popup,
                |t, on| t.popup = on,
            ))
            .child(check(
                "red-edge",
                "Red Edge of the Screen",
                settings.red_edge,
                |t, on| t.red_edge = on,
            ))
            .when(!supported, |s| {
                s.child(Note::new(
                    "Neither can show over the game on this desktop: a desktop notification is \
                     sent instead, and the texts are copied on the map, from the system's card.",
                    Tone::Secondary,
                ))
            })
            .child(check(
                "desktop",
                "Send a Desktop Notification",
                settings.desktop,
                |t, on| t.desktop = on,
            ))
            .child(check(
                "only-players",
                "Only by Players",
                settings.only_players,
                |t, on| t.only_players = on,
            ))
            .when(!settings.only_players, |s| {
                s.child(Note::new(
                    "A rat's is a small one without a sound, and goes after 10 seconds.",
                    Tone::Secondary,
                ))
            })
            .child(
                line("Sound")
                    .child(filling(self.sound.read(cx).dropdown().into_any_element()))
                    .child(SoundPicker::button(&self.sound)),
            )
            .children(field.map(|f| line("Sound File").child(filling(f.into_any_element()))))
            .children(gone.map(|gone| Note::new(gone, Tone::Negative)))
            .children(trouble)
    }

    /// Back to how `part` was at first, and once it was, to how it was
    /// before that.
    fn reset(&self, id: &'static str, part: Part, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let is_first = part.of(&self.shared.config(cx).alerts.tackled) == part.first();
        let was = self.was.as_ref().filter(|(p, _)| *p == part && is_first);
        let undo = was.map(|(_, was)| was.clone());
        let mut all = Vec::new();
        if undo.is_some() {
            all.push(Note::new("Reset.", Tone::Secondary).into_any_element());
        }
        let button = match undo {
            Some(_) => Button::new(id, "Undo"),
            None => Button::new(id, "Reset to Default").disabled(is_first),
        };
        let button = button.on_click(cx.listener(move |this, _, window, cx| {
            let before = part.of(&this.shared.config(cx).alerts.tackled);
            let next = undo.clone().unwrap_or_else(|| part.first());
            this.was = undo.is_none().then(|| (part.clone(), before));
            let part = part.clone();
            this.edit(cx, move |t| part.set(t, &next));
            this.show(window, cx);
        }));
        all.push(button.into_any_element());
        all
    }

    /// What's copied, and what to do.
    fn words(&self, cx: &mut Context<Self>) -> Section {
        let pick_text = self.pick_text(cx);
        let reset_fleet = self.reset("reset-fleet", Part::Fleet, cx);
        let reset_discord = self.reset("reset-discord", Part::Discord(self.text_shown.clone()), cx);
        let reset_steps = self.reset("reset-steps", Part::Steps(self.shown.clone()), cx);
        let named = self.text_shown.is_some();
        let ship = self.shown.clone();
        let reach = self.reach(cx);
        let can = reach.anybody();
        let why = lacks("ship", &reach).map(|lacks| {
            column(size::S2)
                .child(Note::new(
                    "A list for a ship needs EVE to say what you fly.",
                    Tone::Secondary,
                ))
                .child(lacks)
        });
        let pick = row()
            .child(Note::new("Steps in", Tone::Secondary))
            .child(
                div().w(size::SHIP_FIELD).child(
                    Dropdown::new(&self.ships)
                        .accessibility_label("Steps in")
                        .disabled(!can),
                ),
            )
            .child(HelpIcon::new(
                "what-to-do-help",
                format!(
                    "A line each. The notification has room for {MOST}. A ship can have a list of its \
                     own, for when you're held in one."
                ),
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .children((!can || !self.adding).then(|| {
                        Button::new("new-ship", "New Ship")
                            .disabled(!can)
                            .on_click(cx.listener(|this, _, window, cx| {
                                (this.adding, this.unknown) = (true, false);
                                set_text(&this.ship, "", window, cx);
                                this.ship.update(cx, |s, cx| s.focus(window, cx));
                                cx.notify();
                            }))
                    })),
            );
        let add = (can && self.adding).then(|| {
            let field = TextInput::new(&self.ship)
                .placeholder("Ship")
                .accessibility_label("Ship to add");
            column(size::S4)
                .child(
                    row()
                        .child(div().w(size::SHIP_FIELD).child(field))
                        .child(
                            Button::new("add-this-ship", "Add Ship")
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        )
                        .child(Button::new("add-no-ship", "Cancel").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.adding = false;
                                cx.notify();
                            },
                        ))),
                )
                .children(
                    self.unknown
                        .then(|| Note::new("There's no ship called that.", Tone::Negative)),
                )
        });
        let field = |label: &'static str| column(size::S4).child(Note::new(label, Tone::Secondary));
        let fleet = field("Text for Fleet")
            .child(TextInput::new(&self.fleet).accessibility_label("Text for fleet"));
        let discord = pick_text.child(TextArea::new(&self.discord, "Text for Discord", LINES));
        let discord_buttons = row()
            .children(named.then(|| {
                Button::new("remove-text", "Remove Text")
                    .on_click(cx.listener(|this, _, window, cx| this.remove_text(window, cx)))
            }))
            .children(reset_discord);
        let steps = column(size::S4)
            .child(pick)
            .children(add)
            .child(TextArea::new(&self.steps, "Steps", MOST));
        let steps_buttons = row()
            .children(ship.is_some().then(|| {
                Button::new("remove-ship", "Remove Ship")
                    .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx)))
            }))
            .children(reset_steps);
        Section::new("Texts and Steps")
            .subtitle("What its buttons copy, and what to do.")
            .help(
                "Nothing is sent: a button puts the message on the clipboard, and you paste it. \
                 {pilot}, {ship}, {system}, {tackler}, {tackler ship}, {tickers} and {dscan} \
                 stand for what is known. What isn't is left out, and a line with nothing known in it too. The \
                 game log doesn't say what ship you fly, EVE does, once a login allows it. {dscan} \
                 is the link to a D-Scan you copied while held and shared from the Intel \
                 Scanner in the last 10 minutes. That scan has both buttons over it, too, and \
                 there it's always the link to that one. A text copied once it's over says so: \"last \
                 held 4m ago\".",
            )
            .child(
                column(size::S16)
                    .child(with_buttons(fleet, row().children(reset_fleet)))
                    .child(with_buttons(discord, discord_buttons))
                    .child(with_buttons(steps, steps_buttons)),
            )
            .children(why)
    }
}

/// A field, and right under it what to do with what's in it.
fn with_buttons(field: Div, buttons: Div) -> Div {
    column(size::S8).child(field).child(buttons.justify_end())
}

impl Render for TackledPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let state = self.state.clone();
        let back = Button::icon_only("back", icons::MOVE_LEFT, "All Alerts")
            .bare()
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.close(cx)));
        let head = row()
            .flex_none()
            .px(size::S16)
            .h(size::WINDOW_HEADER)
            .text_size(text::HEADER)
            .text_color(color(t.text_strong))
            .child(back)
            .child(Icon::new(icons::ALERT).size(size::ICON_BARE))
            .child("Tackled");
        let does = self.does(is_narrow(window), cx).into_any_element();
        let words = self.words(cx).into_any_element();
        let body = div()
            .id("tackled")
            .size_full()
            .p(size::S16)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(columns([does, words]));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(head)
            .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_text_goes_back_alone() {
        let mut settings = Tackled {
            fleet_message: "Help {pilot}".into(),
            discord_message: "@here {pilot}".into(),
            steps: vec!["Align out.".into()],
            ..Tackled::default()
        };
        let parts = [Part::Fleet, Part::Discord(None), Part::Steps(None)];
        for part in &parts {
            let before: Vec<String> = parts.iter().map(|p| p.of(&settings)).collect();
            part.set(&mut settings, &part.first());
            for (other, was) in parts.iter().zip(&before) {
                let is_same = other.of(&settings) == *was;
                assert_eq!(is_same, other != part, "{part:?}, {other:?}");
            }
            // And back again.
            let was = &before[parts.iter().position(|p| p == part).unwrap()];
            part.set(&mut settings, was);
            assert_eq!(part.of(&settings), *was);
        }
    }

    #[test]
    fn a_step_a_line() {
        assert_eq!(
            lines(" Align out. \n\n Overheat.\n"),
            ["Align out.", "Overheat."]
        );
        assert!(lines("\n \n").is_empty());
    }
}
