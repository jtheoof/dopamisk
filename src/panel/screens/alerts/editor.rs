//! The form for one rule. What's chosen goes to the draft in the state at
//! once, and the sentence above the buttons says what it means: there it
//! moves nothing when it takes another line.

use std::path::PathBuf;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, IntoElement, PathPromptOptions, Render,
    SharedString, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::draft::{split, typed, Draft, Kind};
use super::{is_narrow, Alerts, Page};
use crate::alerts::installed::{self, Theme};
use crate::alerts::rules::{duration, BuiltIn, Happening, Near, Reported, Sound};
use crate::alerts::sound;
use crate::eve_data;
use crate::eve_login::{Known, Use};
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, row, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, FormRow, Group,
    InputEvent, InputState, Link, Note, Section, Tabs, TextInput, Tone,
};
use crate::panel::screens::{logins::without, Shared};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// Jumps to choose from.
const JUMPS: [u32; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 30, 50];
/// Pauses between two alerts, in seconds.
const PAUSES: [u32; 9] = [0, 10, 30, 60, 120, 300, 600, 1800, 3600];
/// How long without combat until it's over, in seconds.
const OVER: [u32; 6] = [10, 20, 30, 60, 120, 300];

/// `Near`, with any system for the one being typed.
#[derive(Debug, Clone, PartialEq)]
enum Place {
    AnyCharacter,
    System,
    Character(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Played {
    Nothing,
    BuiltIn(BuiltIn),
    /// One that's installed.
    Installed(PathBuf),
    /// The user's own.
    File,
}

pub struct Editor {
    /// Its draft's.
    pub id: usize,
    state: Entity<Alerts>,
    shared: Shared,
    near: Choices<Choice<Place>>,
    from: Choices<Choice<u32>>,
    to: Choices<Choice<u32>>,
    class: Choices<Choice<String>>,
    channel: Choices<Choice<Option<String>>>,
    over: Choices<Choice<u32>>,
    pause: Choices<Choice<u32>>,
    sound: Choices<Choice<Played>>,
    pilots: Entity<InputState>,
    system: Entity<InputState>,
    opponent: Entity<InputState>,
    decloaked: Entity<InputState>,
    sender: Entity<InputState>,
    words: Entity<InputState>,
    file: Entity<InputState>,
    group: Entity<InputState>,
    /// The sounds installed, once they're found.
    installed: Vec<Theme>,
    /// The sound is the user's own file, with a field for its path.
    own_file: bool,
    /// The desktop can't show a file dialog.
    no_picker: bool,
    _subs: Vec<Subscription>,
}

impl Editor {
    pub fn new(
        id: usize,
        state: Entity<Alerts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = vec![
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            // Characters and channels come and go.
            cx.observe_in(&shared.intel, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
        ];
        // For who can be told to be docked.
        shared.logins.update(cx, |l, cx| l.look(cx));
        // A dropdown that sets a value of the draft.
        macro_rules! choices {
            ($set:expr) => {{
                let (choices, sub) = Choices::new(window, cx, |this: &mut Self, v, _, cx| {
                    this.change(cx, |draft| $set(draft, v));
                });
                subs.push(sub);
                choices
            }};
        }
        let (near, sub) = Choices::new(window, cx, |this: &mut Self, place, _, cx| {
            let near = match place {
                Place::AnyCharacter => Near::AnyCharacter,
                Place::Character(name) => Near::Character(name),
                // Its field keeps what was typed while it isn't shown.
                Place::System => Near::System(this.system.read(cx).value().trim().to_string()),
            };
            this.change(cx, |d| d.intel.near = near);
        });
        subs.push(sub);
        let from = choices!(|d: &mut Draft, n: u32| {
            d.intel.from = n;
            d.intel.to = d.intel.to.max(n);
        });
        let to = choices!(|d: &mut Draft, n: u32| {
            d.intel.to = n;
            d.intel.from = d.intel.from.min(n);
        });
        let class = choices!(|d: &mut Draft, class: String| d.intel.ship_classes.push(class));
        let channel = choices!(|d: &mut Draft, channel| d.chat.channel = channel);
        let over = choices!(|d: &mut Draft, secs| d.game.over_secs = secs);
        let pause = choices!(|d: &mut Draft, secs| d.does_mut().repeat_secs = secs);
        let (sound, sub) = Choices::new(window, cx, |this: &mut Self, played, _, cx| {
            let sound = match played {
                Played::Nothing => None,
                Played::BuiltIn(sound) => Some(Sound::BuiltIn(sound)),
                Played::Installed(path) => Some(Sound::File(path)),
                Played::File => {
                    let typed = this.file.read(cx).value();
                    this.own_file = true;
                    this.change(cx, |d| {
                        d.does_mut().sound = Some(Sound::File(typed.trim().into()))
                    });
                    sound::hush();
                    return;
                }
            };
            this.own_file = false;
            this.choose(sound, cx);
        });
        subs.push(sub);
        // A field whose text goes to the draft as it's typed.
        macro_rules! input {
            ($set:expr) => {{
                let input = cx.new(|cx| InputState::new(window, cx));
                subs.push(
                    cx.subscribe(&input, |this: &mut Self, input, ev: &InputEvent, cx| {
                        if let InputEvent::Change = ev {
                            let text = input.read(cx).value().to_string();
                            this.change(cx, |draft| $set(draft, text.as_str()));
                        }
                    }),
                );
                input
            }};
        }
        let pilots = input!(|d: &mut Draft, text| d.intel.pilots = split(text));
        let system = input!(|d: &mut Draft, text: &str| {
            if let Near::System(name) = &mut d.intel.near {
                *name = text.trim().to_string();
            }
        });
        let opponent = input!(|d: &mut Draft, text| d.game.name = typed(text));
        let decloaked = input!(|d: &mut Draft, text| d.game.decloaked_not_by = split(text));
        let sender = input!(|d: &mut Draft, text| d.chat.sender = typed(text));
        let words = input!(|d: &mut Draft, text| d.chat.text = split(text));
        let file = input!(|d: &mut Draft, text: &str| {
            if let Some(Sound::File(path)) = &mut d.does_mut().sound {
                *path = text.trim().into();
            }
        });
        subs.push(cx.subscribe(&file, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                this.state.update(cx, |s, cx| s.find_gone(cx));
            }
        }));
        let group = input!(|d: &mut Draft, text| d.does_mut().group = typed(text));
        let mut editor = Editor {
            id,
            state,
            shared: shared.clone(),
            near,
            from,
            to,
            class,
            channel,
            over,
            pause,
            sound,
            pilots,
            system,
            opponent,
            decloaked,
            sender,
            words,
            file,
            group,
            installed: Vec::new(),
            own_file: false,
            no_picker: false,
            _subs: subs,
        };
        editor.fill(window, cx);
        editor.sync(window, cx);
        // Each time the form opens: a theme may be new.
        let themes = cx.background_spawn(async { installed::themes() });
        cx.spawn_in(window, async move |this, cx| {
            let themes = themes.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installed = themes;
                this.sync(window, cx);
            });
        })
        .detach();
        editor
    }

    /// Set the sound, and play it to hear what was picked.
    fn choose(&self, sound: Option<Sound>, cx: &mut Context<Self>) {
        self.change(cx, |d| d.does_mut().sound.clone_from(&sound));
        self.state.update(cx, |s, cx| {
            match &sound {
                Some(sound) => s.try_sound(sound, cx),
                None => sound::hush(),
            }
            s.find_gone(cx);
        });
    }

    fn draft<'a>(&self, cx: &'a App) -> Option<&'a Draft> {
        match &self.state.read(cx).page {
            Page::Edit(draft) if draft.id == self.id => Some(draft),
            _ => None,
        }
    }

    fn change(&self, cx: &mut App, change: impl FnOnce(&mut Draft)) {
        self.state.update(cx, |s, cx| s.change(change, cx));
    }

    /// The fields' text, once: after that it goes the other way.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft(cx).cloned() else {
            return;
        };
        let some = |text: &Option<String>| text.clone().unwrap_or_default();
        self.own_file = match &d.does().sound {
            Some(Sound::File(path)) => installed::locate(path).is_none(),
            _ => false,
        };
        let file = if self.own_file {
            path_of(&d)
        } else {
            String::new()
        };
        let system = match &d.intel.near {
            Near::System(name) => name.clone(),
            _ => String::new(),
        };
        for (input, text) in [
            (&self.pilots, d.intel.pilots.join(", ")),
            (&self.system, system),
            (&self.opponent, some(&d.game.name)),
            (&self.decloaked, d.game.decloaked_not_by.join(", ")),
            (&self.sender, some(&d.chat.sender)),
            (&self.words, d.chat.text.join(", ")),
            (&self.file, file),
            (&self.group, some(&d.does().group)),
        ] {
            set_text(input, &text, window, cx);
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft(cx).cloned() else {
            return;
        };
        // Places: you, a system, then each character.
        let intel = self.shared.intel.read(cx);
        let (positions, channels) = (intel.positions.clone(), intel.channels.clone());
        let mut names: Vec<String> = positions.iter().map(|(name, _)| name.clone()).collect();
        let config = self.shared.config(cx);
        names.extend(config.characters.iter().cloned());
        let place = match &d.intel.near {
            Near::AnyCharacter => Place::AnyCharacter,
            Near::System(_) => Place::System,
            Near::Character(name) => {
                names.push(name.clone());
                Place::Character(name.clone())
            }
        };
        names.sort();
        names.dedup();
        let mut places = vec![
            Choice::new(Place::AnyCharacter, "Any of Your Characters"),
            Choice::new(Place::System, "A System"),
        ];
        let name = |n: String| Choice::new(Place::Character(n.clone()), n);
        places.extend(names.into_iter().map(name));
        self.near.set(places, Some(&place), window, cx);
        self.from
            .set(jumps(d.intel.from), Some(&d.intel.from), window, cx);
        self.to
            .set(jumps(d.intel.to), Some(&d.intel.to), window, cx);

        let classes = eve_data::types().ship_classes();
        let left = classes
            .into_iter()
            .filter(|c| !d.intel.ship_classes.iter().any(|chosen| chosen == c));
        let left = left.map(|c| Choice::new(c.to_string(), c.to_string()));
        self.class.set(left.collect(), None, window, cx);

        let mut found: Vec<String> = channels.iter().cloned().collect();
        if let Some(chosen) = d.chat.channel.clone().filter(|c| !found.contains(c)) {
            found.push(chosen);
        }
        let mut channels = vec![Choice::new(None, "Any Channel")];
        channels.extend(found.into_iter().map(|c| Choice::new(Some(c.clone()), c)));
        self.channel
            .set(channels, Some(&d.chat.channel), window, cx);

        let secs = d.game.over_secs;
        self.over
            .set(durations(&OVER, secs), Some(&secs), window, cx);
        let secs = d.does().repeat_secs;
        self.pause
            .set(durations(&PAUSES, secs), Some(&secs), window, cx);

        let played = match &d.does().sound {
            None => Played::Nothing,
            Some(Sound::BuiltIn(b)) => Played::BuiltIn(*b),
            Some(Sound::File(_)) if self.own_file => Played::File,
            Some(Sound::File(path)) => Played::Installed(path.clone()),
        };
        self.sound
            .set_groups(sounds(&self.installed, &played), Some(&played), window, cx);
        cx.notify();
    }

    /// Ask for a sound file with the desktop's dialog.
    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a Sound".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        let text = path.to_string_lossy().into_owned();
                        set_text(&this.file, &text, window, cx);
                        this.own_file = true;
                        this.choose(Some(Sound::File(path.clone())), cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => {
                    eprintln!("Alerts: couldn't open the file dialog: {e:#}");
                    this.no_picker = true;
                    // With the field to type its path in.
                    if !this.own_file {
                        this.own_file = true;
                        let typed = this.file.read(cx).value();
                        this.change(cx, |d| {
                            d.does_mut().sound = Some(Sound::File(typed.trim().into()))
                        });
                    }
                    this.sync(window, cx);
                }
            });
        })
        .detach();
    }

    /// A checkbox that puts `item` in a list of the draft, or out of it.
    fn check<T: Copy + PartialEq + 'static>(
        &self,
        label: &'static str,
        item: T,
        chosen: &[T],
        list: fn(&mut Draft) -> &mut Vec<T>,
    ) -> AnyElement {
        let state = self.state.clone();
        Checkbox::new(label)
            .label(label)
            .checked(chosen.contains(&item))
            .on_change(move |on, _, cx| {
                state.update(cx, |s, cx| {
                    s.change(
                        |d| {
                            let list = list(d);
                            list.retain(|i| *i != item);
                            if on {
                                list.push(item);
                            }
                        },
                        cx,
                    )
                })
            })
            .into_any_element()
    }

    /// A checkbox for something that's on or off.
    fn flag(&self, label: &'static str, on: bool, set: fn(&mut Draft, bool)) -> Checkbox {
        let state = self.state.clone();
        Checkbox::new(label)
            .label(label)
            .checked(on)
            .on_change(move |on, _, cx| state.update(cx, |s, cx| s.change(|d| set(d, on), cx)))
    }

    fn intel(&self, d: &Draft, narrow: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let boxes =
            Reported::ALL.map(|r| self.check(r.label(), r, &d.intel.of, |d| &mut d.intel.of));
        let classes = d.intel.ship_classes.iter().map(|class| {
            let (state, gone) = (self.state.clone(), class.clone());
            Button::new(SharedString::from(format!("class-{class}")), class.clone())
                .icon(crate::panel::kit::icons::REMOVE)
                .accessibility_label(format!("Remove {class}"))
                .on_click(move |_, _, cx| {
                    let change = |d: &mut Draft| d.intel.ship_classes.retain(|c| *c != gone);
                    state.update(cx, |s, cx| s.change(change, cx))
                })
        });
        let what = Section::new("What Is Reported")
            .subtitle("Any one of these sets it off.")
            .child(several(boxes))
            .child(line("Pilots", narrow).child(filling(
                TextInput::new(&self.pilots).placeholder("Names, with commas between them"),
            )))
            .child(
                line("Ship Classes", narrow)
                    .child(filling(
                        Dropdown::new(&self.class).placeholder("Add a class"),
                    ))
                    .children(classes),
            );
        let kills = self.shared.config(cx).intel.kills;
        let system = matches!(d.intel.near, Near::System(_));
        let place = Section::new("Where")
            .child(
                line("Near", narrow)
                    .child(filling(Dropdown::new(&self.near)))
                    .when(system, |r| {
                        r.child(filling(
                            TextInput::new(&self.system)
                                .placeholder("System")
                                .accessibility_label("System"),
                        ))
                    }),
            )
            .child(
                line("Distance", narrow)
                    .child(words("From"))
                    .child(amount(
                        Dropdown::new(&self.from).accessibility_label("Nearest, in Jumps"),
                    ))
                    .child(words("to"))
                    .child(amount(
                        Dropdown::new(&self.to).accessibility_label("Farthest, in Jumps"),
                    )),
            )
            .when(!system, |s| {
                s.child(
                    self.flag("Only Undocked Characters", d.intel.undocked, |d, on| {
                        d.intel.undocked = on
                    }),
                )
            })
            .when(d.intel.asks_docked(), |s| s.children(self.unknown(d, cx)))
            .child(
                self.flag("Kills on zKillboard Count Too", d.intel.kills, |d, on| {
                    d.intel.kills = on
                })
                .disabled(!kills),
            )
            .when(!kills, |s| {
                s.child(Note::new(
                    "Kills are switched off on the Intel screen.",
                    Tone::Secondary,
                ))
            });
        // First where, which a small window would have out of sight.
        vec![place.into_any_element(), what.into_any_element()]
    }

    /// Which of the rule's characters EVE doesn't tell about, and what to do.
    fn unknown(&self, d: &Draft, cx: &Context<Self>) -> Option<AnyElement> {
        let (says, tone) = match &self.shared.logins.read(cx).known {
            Known::Unread => return None,
            Known::Trouble(problem) => (
                format!("{problem} Every character counts as undocked meanwhile."),
                Tone::Negative,
            ),
            Known::Read(logins) => {
                let characters = match &d.intel.near {
                    Near::Character(name) => vec![name.clone()],
                    _ => self.shared.config(cx).characters.clone(),
                };
                let able = logins.iter().filter(|l| l.allows(Use::Docked));
                let able: Vec<&str> = able.map(|l| l.name.as_str()).collect();
                let without = without(&able, &characters);
                let says = match &without[..] {
                    [] if !characters.is_empty() => return None,
                    [] => "A character without an EVE login counts as undocked.".to_string(),
                    [one] => {
                        format!("{one} has no working EVE login, so it always counts as undocked.")
                    }
                    several => format!(
                        "These have no working EVE login, so they always count as undocked: {}.",
                        several.join(", ")
                    ),
                };
                (says, Tone::Secondary)
            }
        };
        let link = Link::to("eve-logins", "EVE Logins on the Characters screen", |cx| {
            show_screen("Characters", cx)
        });
        Some(
            column(size::S2)
                .pb(size::S4)
                .child(Note::new(says, tone))
                .child(div().flex().text_size(text::BODY).child(link))
                .into_any_element(),
        )
    }

    fn game(&self, d: &Draft, narrow: bool) -> Vec<AnyElement> {
        let boxes =
            Happening::ALL.map(|h| self.check(h.label(), h, &d.game.of, |d| &mut d.game.of));
        let of = &d.game.of;
        let section = Section::new("What Happens")
            .subtitle("Any one of these sets it off, for any of your characters.")
            .help(
                "Dopamisk reads them from EVE's game logs, so \"Log Game Info to File\" has to \
                 be on in the game's settings, and the game in English.",
            )
            .child(several(boxes))
            .when(of.contains(&Happening::CombatOver), |s| {
                s.child(
                    line("Combat Is Over After", narrow).child(filling(Dropdown::new(&self.over))),
                )
            })
            .when(of.iter().any(|h| h.is_combat()), |s| {
                s.child(
                    line("Only With", narrow).child(filling(
                        TextInput::new(&self.opponent)
                            .placeholder("Part of a name, or empty for anyone"),
                    )),
                )
            })
            .when(of.contains(&Happening::Decloaked), |s| {
                s.child(line("Except Decloaked By", narrow).child(filling(
                    TextInput::new(&self.decloaked).placeholder("Stargate, Wreck"),
                )))
            });
        vec![section.into_any_element()]
    }

    fn chat(&self, narrow: bool) -> Vec<AnyElement> {
        let section = Section::new("Which Messages")
            .subtitle("All that you fill in has to fit.")
            .child(line("Channel", narrow).child(filling(Dropdown::new(&self.channel))))
            .child(
                line("Sender", narrow).child(filling(
                    TextInput::new(&self.sender)
                        .placeholder("A pilot's whole name, or empty for anyone"),
                )),
            )
            .child(line("Has One of", narrow).child(filling(
                TextInput::new(&self.words).placeholder("Words, with commas between them"),
            )));
        vec![section.into_any_element()]
    }

    fn does(&self, d: &Draft, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let gone = self.state.read(cx).gone(d.does().sound.as_ref());
        let groups = self.shared.config(cx).alerts.groups();
        let groups: Vec<String> = groups.into_iter().map(str::to_string).collect();
        let chosen = d.does().group.clone();
        let others = groups.into_iter().filter(|g| Some(g) != chosen.as_ref());
        let others = others.map(|name| {
            let label = SharedString::from(name.clone());
            let says = format!("Use Group {name}");
            Button::new(SharedString::from(format!("group-{name}")), label)
                .tip(says.clone())
                .accessibility_label(says)
                .on_click(cx.listener(move |this, _, window, cx| {
                    set_text(&this.group, &name, window, cx);
                    this.change(cx, |d| d.does_mut().group = Some(name.clone()));
                }))
        });
        let (state, trying) = (self.state.clone(), d.rule());
        let nothing = !(trying.popup || trying.desktop || trying.sound.is_some());
        let try_it = Button::new("try", "Try It")
            .disabled(nothing)
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.try_rule(&trying, cx)));
        Section::new("What to Do")
            .action(try_it)
            .child(self.flag("Show a Notification", d.does().popup, |d, on| {
                d.does_mut().popup = on
            }))
            .child(
                self.flag("Send a Desktop Notification", d.does().desktop, |d, on| {
                    d.does_mut().desktop = on
                }),
            )
            .child(
                line("Sound", narrow)
                    .child(filling(Dropdown::new(&self.sound)))
                    .child(
                        Button::new("pick", "Use Your Own File").on_click(
                            cx.listener(|this, _, window, cx| this.pick_file(window, cx)),
                        ),
                    ),
            )
            .when(self.own_file, |s| {
                s.child(line("Sound File", narrow).child(filling(
                    TextInput::new(&self.file).placeholder("The file's whole path"),
                )))
            })
            .children(gone.map(|gone| Note::new(gone, Tone::Negative)))
            .when(self.own_file && self.no_picker, |s| {
                s.child(Note::new(
                    "The desktop's file dialog couldn't be opened: type the file's path.",
                    Tone::Negative,
                ))
            })
            .child(line("Don't Repeat For", narrow).child(filling(Dropdown::new(&self.pause))))
            .child(
                line("Group", narrow)
                    .child(filling(
                        TextInput::new(&self.group).placeholder("None, or a name"),
                    ))
                    .children(others),
            )
            .child(Note::new(
                "The alerts of a group are switched on and off together.",
                Tone::Secondary,
            ))
            .into_any_element()
    }
}

/// What the alert is, as it's written now.
fn sentence(d: &Draft, t: &Tokens) -> Div {
    let rule = d.rule();
    column(size::S2)
        .child(
            div()
                .text_size(text::BODY)
                .text_color(color(t.text_strong))
                .child(rule.when.sentence()),
        )
        .child(
            div()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(rule.then()),
        )
}

/// A row of the form, its label above where there's no room beside.
pub fn line(label: &'static str, narrow: bool) -> FormRow {
    let row = FormRow::new(label);
    if narrow {
        row.stacked()
    } else {
        row
    }
}

pub fn filling(control: impl IntoElement) -> Div {
    div().flex_1().min_w(size::FIELD_MIN).child(control)
}

fn amount(control: impl IntoElement) -> Div {
    div().flex_none().w(size::FIELD_MIN).child(control)
}

fn words(words: &'static str) -> Div {
    div().text_size(text::DETAIL).child(words)
}

/// Checkboxes next to each other, as many as fit.
fn several(boxes: impl IntoIterator<Item = AnyElement>) -> Div {
    let boxes = boxes
        .into_iter()
        .map(|b| div().w(size::LABEL_COLUMN).child(b));
    div().flex().flex_wrap().pb(size::S4).children(boxes)
}

/// The sounds there are to choose from, with the one that's `chosen` even
/// if it's gone.
fn sounds(installed: &[Theme], chosen: &Played) -> Vec<Group<Choice<Played>>> {
    let ours = BuiltIn::ALL.map(|b| Choice::new(Played::BuiltIn(b), b.label()));
    let mut groups = vec![
        Group::new(
            "General",
            vec![
                Choice::new(Played::Nothing, "No Sound"),
                Choice::new(Played::File, "Your Own File"),
            ],
        ),
        Group::new("Dopamisk", ours.into()),
    ];
    groups.extend(installed.iter().map(|theme| {
        let sounds = theme.sounds.iter();
        let sounds = sounds.map(|(p, n)| Choice::new(Played::Installed(p.clone()), n.clone()));
        Group::new(theme.name.clone(), sounds.collect())
    }));
    let listed = groups
        .iter()
        .any(|g| g.items.iter().any(|c| c.value == *chosen));
    if let (Played::Installed(path), false) = (chosen, listed) {
        let (theme, name) = installed::locate(path).unwrap_or_default();
        let choice = Choice::new(chosen.clone(), name);
        match installed.iter().position(|t| t.name == theme) {
            // After the two groups of our own.
            Some(at) => groups[at + 2].items.push(choice),
            None => groups.push(Group::new(theme, vec![choice])),
        }
    }
    groups
}

fn path_of(d: &Draft) -> String {
    match &d.does().sound {
        Some(Sound::File(path)) => path.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

/// `choices` with the one that's set, even if it isn't among them.
fn with(choices: &[u32], set: u32) -> Vec<u32> {
    let mut all = choices.to_vec();
    if !all.contains(&set) {
        all.push(set);
        all.sort_unstable();
    }
    all
}

fn jumps(set: u32) -> Vec<Choice<u32>> {
    let label = |n: u32| {
        if n == 1 {
            "1 Jump".into()
        } else {
            format!("{n} Jumps")
        }
    };
    with(&JUMPS, set)
        .into_iter()
        .map(|n| Choice::new(n, label(n)))
        .collect()
}

pub fn durations(choices: &[u32], set: u32) -> Vec<Choice<u32>> {
    let label = |secs: u32| match secs {
        0 => "Alert Each Time".to_string(),
        secs => {
            let words = duration(secs);
            // "5 minutes" in Title Case.
            let (n, unit) = words.split_once(' ').unwrap_or((&words, ""));
            let (first, rest) = unit.split_at(unit.len().min(1));
            format!("{n} {}{rest}", first.to_uppercase())
        }
    };
    let all = with(choices, set).into_iter();
    all.map(|secs| Choice::new(secs, label(secs))).collect()
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let Some(d) = self.draft(cx).cloned() else {
            return div();
        };
        let narrow = is_narrow(window);
        // Then the sentence goes with the rest, for some of it to be in sight.
        let short = window.viewport_size().height < size::SHORT;
        let state = self.state.clone();
        let kinds = Tabs::new("kind", Kind::ALL.map(Kind::label))
            .selected(Kind::ALL.iter().position(|k| *k == d.kind).unwrap_or(0))
            .on_select(move |i, _, cx| {
                state.update(cx, |s, cx| s.change(|d| d.kind = Kind::ALL[i], cx))
            });
        let when = match d.kind {
            Kind::Intel => self.intel(&d, narrow, cx),
            Kind::Game => self.game(&d, narrow),
            Kind::Chat => self.chat(narrow),
        };
        let form = column(size::SECTION_GAP)
            .px(size::S24)
            .py(size::S16)
            .child(kinds)
            .children(when)
            .child(self.does(&d, narrow, cx))
            .when(short, |form| form.child(sentence(&d, &t)));
        let problem = d.problem();
        let act = |act: fn(&mut Alerts, &mut Context<Alerts>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, act)
        };
        let buttons = ButtonRow::new()
            .button(
                Button::new("cancel", "Cancel")
                    .tall()
                    .on_click(act(|s, cx| s.show(Page::Rules, cx))),
            )
            .button(
                Button::new("save", "Save")
                    .tall()
                    .primary()
                    .disabled(problem.is_some())
                    .on_click(act(|s, cx| s.save(cx))),
            );
        let trouble = self.state.read(cx).trouble.clone();
        let note = match (trouble, problem) {
            (Some(trouble), _) => Some(Note::new(trouble, Tone::Negative)),
            (None, Some(problem)) => Some(Note::new(problem, Tone::Secondary)),
            (None, None) => None,
        };
        let rule_off = || div().flex_none().h(size::LINE).bg(color(t.divider));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(div().size_full().child(form).overflow_y_scrollbar()),
            )
            .child(rule_off())
            .when(!short, |form| {
                let says = sentence(&d, &t).flex_none().px(size::S24).pt(size::S12);
                form.child(says.bg(color(t.surface_header)))
            })
            .child(
                row()
                    .flex_none()
                    .gap(size::S12)
                    .px(size::S12)
                    .py(size::S8)
                    .bg(color(t.surface_header))
                    .child(div().flex_1().min_w_0().children(note))
                    .child(div().flex_none().child(buttons)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_in_groups_with_the_chosen_one() {
        let theme = |name: &str, path: &str, sound: &str| Theme {
            name: name.into(),
            sounds: vec![(path.into(), sound.into())],
        };
        let installed = [theme("Ocean", "/sounds/ocean/bell.oga", "Bell")];
        let chosen = Played::Installed("/sounds/ocean/bell.oga".into());
        let groups = sounds(&installed, &chosen);
        let titles: Vec<_> = groups.iter().map(Group::title).collect();
        assert_eq!(titles, ["General", "Dopamisk", "Ocean"]);
        assert_eq!(groups[2].items.len(), 1);
        // Gone, or not found yet.
        let groups = sounds(&[], &chosen);
        assert_eq!(groups[2].items[0].value, chosen);
        assert_eq!(sounds(&[], &Played::File).len(), 2);
    }
}
