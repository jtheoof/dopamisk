//! What picks a sound: one of Dopamisk's, one that's installed, or the
//! user's own file. Who has one says what's kept, and is told of what's
//! picked.

use std::path::PathBuf;

use gpui::{
    prelude::*, App, Context, Entity, EventEmitter, PathPromptOptions, Subscription, Window,
};

use crate::alerts::installed::{self, Theme};
use crate::alerts::rules::{BuiltIn, Sound};
use crate::panel::kit::{
    set_text, Button, Choice, Choices, Dropdown, Group, InputEvent, InputState, Note, TextInput,
    Tone,
};

#[derive(Debug, Clone, PartialEq)]
enum Played {
    Nothing,
    BuiltIn(BuiltIn),
    /// One that's installed.
    Installed(PathBuf),
    /// The user's own.
    File,
}

pub enum Picked {
    /// To keep, and to play for them to hear what it is.
    Chosen(Option<Sound>),
    /// The path of their own file, as it's typed.
    Typed(Sound),
    /// They're done typing.
    Left,
}

pub struct SoundPicker {
    choices: Choices<Choice<Played>>,
    file: Entity<InputState>,
    /// Whether no sound is one of them.
    or_none: bool,
    sound: Option<Sound>,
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
    pub fn new(
        sound: Option<Sound>,
        or_none: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (choices, pick) = Choices::new(window, cx, |this: &mut Self, played, window, cx| {
            this.own_file = played == Played::File;
            let sound = match played {
                Played::Nothing => None,
                Played::BuiltIn(sound) => Some(Sound::BuiltIn(sound)),
                Played::Installed(path) => Some(Sound::File(path)),
                Played::File => {
                    let typed = this.typed(cx);
                    this.sound = Some(typed.clone());
                    cx.emit(Picked::Typed(typed));
                    return this.sync(window, cx);
                }
            };
            this.sound.clone_from(&sound);
            cx.emit(Picked::Chosen(sound));
            cx.notify();
        });
        let file = cx.new(|cx| InputState::new(window, cx));
        let typing = cx.subscribe(&file, |this: &mut Self, _, ev: &InputEvent, cx| match ev {
            InputEvent::Change if this.own_file => {
                let typed = this.typed(cx);
                if this.sound.as_ref() != Some(&typed) {
                    this.sound = Some(typed.clone());
                    cx.emit(Picked::Typed(typed));
                }
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => cx.emit(Picked::Left),
            _ => {}
        });
        let own_file = matches!(&sound, Some(Sound::File(p)) if installed::locate(p).is_none());
        if let Some(Sound::File(path)) = sound.as_ref().filter(|_| own_file) {
            set_text(&file, &path.to_string_lossy(), window, cx);
        }
        let mut picker = SoundPicker {
            choices,
            file,
            or_none,
            sound,
            installed: Vec::new(),
            own_file,
            no_dialog: false,
            _subs: vec![pick, typing],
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
    pub fn show(&mut self, sound: Option<Sound>, window: &mut Window, cx: &mut Context<Self>) {
        if self.sound != sound {
            self.sound = sound;
            self.sync(window, cx);
        }
    }

    fn typed(&self, cx: &App) -> Sound {
        Sound::File(self.file.read(cx).value().trim().into())
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let played = match &self.sound {
            None => Played::Nothing,
            Some(Sound::BuiltIn(b)) => Played::BuiltIn(*b),
            Some(Sound::File(_)) if self.own_file => Played::File,
            Some(Sound::File(path)) => Played::Installed(path.clone()),
        };
        let groups = sounds(&self.installed, &played, self.or_none);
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
                        this.sound = Some(Sound::File(path.clone()));
                        set_text(&this.file, &path.to_string_lossy(), window, cx);
                        cx.emit(Picked::Chosen(this.sound.clone()));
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
                        this.sound = Some(typed.clone());
                        cx.emit(Picked::Typed(typed));
                    }
                    this.sync(window, cx);
                }
            });
        })
        .detach();
    }

    pub fn dropdown(&self) -> impl IntoElement {
        Dropdown::new(&self.choices).accessibility_label("Sound")
    }

    /// What asks for a file. `picker`: this one.
    pub fn button(picker: &Entity<Self>) -> Button {
        let picker = picker.clone();
        Button::new("pick", "Choose Another File")
            .on_click(move |_, window, cx| picker.update(cx, |p, cx| p.pick_file(window, cx)))
    }

    /// The field for the path of their own file, if it's one.
    pub fn field(&self) -> Option<TextInput> {
        let field = || TextInput::new(&self.file).placeholder("The file's whole path");
        self.own_file.then(field)
    }

    pub fn trouble(&self) -> Option<Note> {
        let says = "The desktop's file dialog couldn't be opened: type the file's path.";
        (self.own_file && self.no_dialog).then(|| Note::new(says, Tone::Negative))
    }
}

/// The sounds there are to choose from, with the one that's `chosen` even
/// if it's gone.
fn sounds(installed: &[Theme], chosen: &Played, or_none: bool) -> Vec<Group<Choice<Played>>> {
    let ours = BuiltIn::ALL.map(|b| Choice::new(Played::BuiltIn(b), b.label()));
    let none = or_none.then(|| Choice::new(Played::Nothing, "No Sound"));
    let own = Choice::new(Played::File, "Chosen File");
    let mut groups = vec![
        Group::new("General", none.into_iter().chain([own]).collect()),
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
        let groups = sounds(&installed, &chosen, true);
        let titles: Vec<_> = groups.iter().map(Group::title).collect();
        assert_eq!(titles, ["General", "Dopamisk", "Ocean"]);
        assert_eq!(groups[2].items.len(), 1);
        // Gone, or not found yet.
        let groups = sounds(&[], &chosen, true);
        assert_eq!(groups[2].items[0].value, chosen);
        assert_eq!(sounds(&[], &Played::File, true).len(), 2);
        assert_eq!(sounds(&[], &Played::File, false)[0].items.len(), 1);
    }
}
