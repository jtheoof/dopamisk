//! What picks a sound, one of Dopamisk's, one that's installed, or the
//! user's own file, and how loud it is. Who has one says what's kept, and is
//! told of what's picked.

use std::path::PathBuf;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EventEmitter, FocusHandle,
    PathPromptOptions, Subscription, Window,
};

use crate::alerts::installed::{self, Theme};
use crate::alerts::rules::{BuiltIn, Sound};
use crate::panel::kit::{
    icons, section_room, set_text, Button, Choice, Choices, Dropdown, FormRow, Group, InputEvent,
    InputState, Note, Slider, SliderEvent, SliderState, TextInput, Tip as _, Tone,
};
use crate::panel::theme::{color, size, text, tokens};

#[derive(Debug, Clone, PartialEq)]
enum Played {
    Nothing,
    BuiltIn(BuiltIn),
    /// One that's installed.
    Installed(PathBuf),
    /// The user's own.
    File,
}

#[derive(Debug, Clone)]
pub enum Picked {
    /// To keep, and to play for them to hear what it is.
    Chosen(Option<Sound>),
    /// The path of their own file, as it's typed.
    Typed(Sound),
    /// They're done typing.
    Left,
    /// How loud it is; None for as loud as all alerts.
    Volume(Option<u8>),
    /// Play it.
    Try,
}

/// What's kept of one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub sound: Option<Sound>,
    /// None: as loud as all alerts, which is `shared`.
    pub volume: Option<u8>,
    pub shared: u8,
}

impl Kept {
    fn loud(&self) -> f32 {
        self.volume.unwrap_or(self.shared).into()
    }
}

pub struct SoundPicker {
    choices: Choices<Choice<Played>>,
    file: Entity<InputState>,
    kept: Kept,
    volume: Entity<SliderState>,
    /// Of the button that plays it.
    play: FocusHandle,
    /// The sounds installed, once they're found.
    installed: Vec<Theme>,
    /// The sound is the user's own file, with a field for its path.
    own_file: bool,
    /// The desktop can't show a file dialog.
    no_dialog: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Picked> for SoundPicker {}

impl SoundPicker {
    pub fn new(kept: Kept, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let volume = cx.new(|_| {
            let volume = SliderState::new().min(0.).max(100.).step(1.);
            volume.default_value(kept.loud())
        });
        let loud = cx.subscribe(&volume, |this: &mut Self, _, ev: &SliderEvent, cx| {
            if let SliderEvent::Change(v) = ev {
                this.kept.volume = Some(v.end().round().clamp(0., 100.) as u8);
                cx.emit(Picked::Volume(this.kept.volume));
                cx.notify();
            }
        });
        let (choices, pick) =
            Choices::searched(window, cx, |this: &mut Self, played, window, cx| {
                this.own_file = played == Played::File;
                let sound = match played {
                    Played::Nothing => None,
                    Played::BuiltIn(sound) => Some(Sound::BuiltIn(sound)),
                    Played::Installed(path) => Some(Sound::File(path)),
                    Played::File => {
                        let typed = this.typed(cx);
                        this.kept.sound = Some(typed.clone());
                        cx.emit(Picked::Typed(typed));
                        return this.sync(window, cx);
                    }
                };
                this.kept.sound.clone_from(&sound);
                cx.emit(Picked::Chosen(sound));
                cx.notify();
            });
        let file = cx.new(|cx| InputState::new(window, cx));
        let typing = cx.subscribe(&file, |this: &mut Self, _, ev: &InputEvent, cx| match ev {
            InputEvent::Change if this.own_file => {
                let typed = this.typed(cx);
                if this.kept.sound.as_ref() != Some(&typed) {
                    this.kept.sound = Some(typed.clone());
                    cx.emit(Picked::Typed(typed));
                }
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => cx.emit(Picked::Left),
            _ => {}
        });
        let own_file =
            matches!(&kept.sound, Some(Sound::File(p)) if installed::locate(p).is_none());
        if let Some(Sound::File(path)) = kept.sound.as_ref().filter(|_| own_file) {
            set_text(&file, &path.to_string_lossy(), window, cx);
        }
        let mut picker = SoundPicker {
            choices,
            file,
            kept,
            volume,
            play: cx.focus_handle(),
            installed: Vec::new(),
            own_file,
            no_dialog: false,
            _subs: vec![pick, typing, loud],
        };
        picker.sync(window, cx);
        // Each time it's there: a theme may be new.
        let themes = cx.background_spawn(async { installed::themes() });
        cx.spawn_in(window, async move |this, cx| {
            let themes = themes.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installed = themes;
                this.sync(window, cx);
            });
        })
        .detach();
        picker
    }

    /// The one that's kept.
    pub fn show(&mut self, kept: Kept, window: &mut Window, cx: &mut Context<Self>) {
        if self.kept == kept {
            return;
        }
        let is_new = self.kept.sound != kept.sound;
        self.kept = kept;
        let loud = self.kept.loud();
        self.volume.update(cx, |s, cx| {
            if s.value().end().round() != loud {
                s.set_value(loud, window, cx);
            }
        });
        match is_new {
            true => self.sync(window, cx),
            false => cx.notify(),
        }
    }

    fn typed(&self, cx: &App) -> Sound {
        Sound::File(self.file.read(cx).value().trim().into())
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let played = match &self.kept.sound {
            None => Played::Nothing,
            Some(Sound::BuiltIn(b)) => Played::BuiltIn(*b),
            Some(Sound::File(_)) if self.own_file => Played::File,
            Some(Sound::File(path)) => Played::Installed(path.clone()),
        };
        let groups = sounds(&self.installed, &played);
        self.choices.set_groups(groups, Some(&played), window, cx);
        cx.notify();
    }

    /// Ask for a file with the desktop's dialog.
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
                        this.own_file = true;
                        this.kept.sound = Some(Sound::File(path.clone()));
                        set_text(&this.file, &path.to_string_lossy(), window, cx);
                        cx.emit(Picked::Chosen(this.kept.sound.clone()));
                        this.sync(window, cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => {
                    eprintln!("Sounds: couldn't open the file dialog: {e:#}");
                    this.no_dialog = true;
                    // With the field to type its path in.
                    if !this.own_file {
                        this.own_file = true;
                        let typed = this.typed(cx);
                        this.kept.sound = Some(typed.clone());
                        cx.emit(Picked::Typed(typed));
                    }
                    this.sync(window, cx);
                }
            });
        })
        .detach();
    }

    /// Whether its row doesn't fit beside its label, in one of two columns.
    pub fn is_narrow(window: &Window) -> bool {
        let volume = size::NUMBER_FIELD + size::PERCENT + size::S24;
        let row = size::FIELD_MIN + volume + size::CONTROL + size::S8 * 3.;
        section_room(window) < size::LABEL_COLUMN + row
    }

    /// Its row, called `label`: the sound, its volume, and a button to hear it.
    /// Then the path of their own file, if it's one, and what's wrong with it
    /// (`gone`).
    pub fn rows(
        picker: &Entity<Self>,
        label: &'static str,
        narrow: bool,
        gone: Option<String>,
        window: &Window,
        cx: &App,
    ) -> Vec<AnyElement> {
        let t = tokens(window, cx);
        let (this, id) = (picker.read(cx), picker.entity_id());
        let row = |label| match narrow {
            true => FormRow::new(label).stacked(),
            false => FormRow::new(label),
        };
        let filling = || div().flex_1().min_w(size::FIELD_MIN);
        let named = |says: &str| match label {
            "Sound" => says.to_string(),
            _ => format!("{says}: {label}"),
        };
        let is_silent = this.kept.sound.is_none();
        let is_own = this.kept.volume.is_some() && !is_silent;
        let slider = Slider::new(&this.volume, named("Volume")).disabled(is_silent);
        let ink = match (is_silent, is_own) {
            (true, _) => t.text_disabled,
            (_, true) => t.text,
            _ => t.text_secondary,
        };
        let follows = !is_own && !is_silent;
        let volume = div()
            .id(("volume", id))
            .flex()
            .flex_none()
            .items_center()
            .when(follows, |d| d.tip("As loud as all alerts"))
            .child(div().flex().w(size::NUMBER_FIELD).child(slider))
            .child(
                div()
                    .w(size::PERCENT)
                    .flex_none()
                    .text_right()
                    .whitespace_nowrap()
                    .text_size(text::BODY)
                    .text_color(color(ink))
                    .child(format!("{}%", this.kept.loud())),
            );
        let to = picker.clone();
        let reset = Button::icon_only(
            ("shared-volume", id),
            icons::RESET,
            named("Use the Shared Volume"),
        )
        .tip("Use the Shared Volume")
        .bare()
        .on_click(move |_, window, cx| {
            to.update(cx, |p, cx| {
                // The arrow goes: the focus is on what comes after it.
                p.play.focus(window, cx);
                let shared = Kept {
                    volume: None,
                    ..p.kept.clone()
                };
                p.show(shared, window, cx);
                cx.emit(Picked::Volume(None));
            })
        });
        // Its place is there also without it: nothing moves as it comes.
        let reset = div()
            .flex()
            .flex_none()
            .justify_center()
            .w(size::S24)
            .children(is_own.then_some(reset));
        let to = picker.clone();
        let play = Button::icon_only(("play", id), icons::TRY, named("Try It"))
            .tip("Try It")
            .disabled(is_silent)
            .focus(&this.play)
            .on_click(move |_, _, cx| to.update(cx, |_, cx| cx.emit(Picked::Try)));
        let sound = Dropdown::new(&this.choices).accessibility_label(named("Sound"));
        let first = row(label)
            .child(filling().child(sound))
            .child(volume)
            .child(reset)
            .child(play);
        let to = picker.clone();
        let file = this.own_file.then(|| {
            let field = TextInput::new(&this.file)
                .placeholder("The file's whole path")
                .accessibility_label(named("Sound File"));
            let pick = Button::new(("pick", id), "Choose Another File")
                .accessibility_label(named("Choose Another File"))
                .on_click(move |_, window, cx| to.update(cx, |p, cx| p.pick_file(window, cx)));
            row("Sound File").child(filling().child(field)).child(pick)
        });
        let says = "The desktop's file dialog couldn't be opened: type the file's path.";
        let trouble = (this.own_file && this.no_dialog).then(|| says.to_string());
        let notes = gone.into_iter().chain(trouble);
        std::iter::once(first.into_any_element())
            .chain(file.map(IntoElement::into_any_element))
            .chain(notes.map(|says| Note::new(says, Tone::Negative).into_any_element()))
            .collect()
    }
}

/// The sounds there are to choose from, with the one that's `chosen` even
/// if it's gone.
fn sounds(installed: &[Theme], chosen: &Played) -> Vec<Group<Choice<Played>>> {
    let ours = BuiltIn::ALL.map(|b| Choice::new(Played::BuiltIn(b), b.label()));
    let none = Choice::new(Played::Nothing, "No Sound");
    let own = Choice::new(Played::File, "Chosen File");
    let mut groups = vec![
        Group::new("General", vec![none, own]),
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
