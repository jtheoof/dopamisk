//! The reminder to compress, a section of Settings' Mining tab: it works
//! without the Mining window.

use gpui::{
    div, prelude::*, App, Context, Entity, Focusable as _, IntoElement, Subscription, Window,
};

use super::display::parse_number;
use crate::alerts::sound;
use crate::eve_login::{Reach, Use};
use crate::mining::reminder::{Reminder, When, EVERY, PERCENT};
use crate::panel::kit::{
    column, row, set_text, Button, Checkbox, FormRow, HelpIcon, InputEvent, InputState, Note,
    Radios, Section, Slider, SliderEvent, SliderState, StepAction, TextInput, Tone,
};
use crate::panel::screens::eve_settings::files::Owner;
use crate::panel::screens::eve_settings::picker::picker_in_form;
use crate::panel::screens::eve_settings::{Files, Who};
use crate::panel::screens::logins::lacks;
use crate::panel::screens::sound_picker::{Picked, SoundPicker};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};

const WHENS: [When; 3] = [When::Off, When::NearlyFull, When::Every];

const NEARLY_HELP: &str =
    "Counts what each character mines, by the game log. It stays silent while it isn't known \
     what's in a hold: the first compression or full hold tells, or you do in the Mining window. \
     How much a hold takes depends on the ship, which EVE says once a login allows it.";
const EVERY_HELP: &str = "Only the time your characters mine counts, for all of them together. It \
     starts over when one of them compresses, also for others.";
const CARD_HELP: &str = "Says whose hold it is, how full and what's in it, for as long as the \
     notifications stay.";

/// A whole number to type or to step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Percent,
    Every,
}

impl Field {
    fn of(self, kept: &Reminder) -> u32 {
        match self {
            Field::Percent => kept.percent,
            Field::Every => kept.every,
        }
    }

    fn set(self, kept: &mut Reminder, to: u32) {
        let (range, value) = match self {
            Field::Percent => (PERCENT, &mut kept.percent),
            Field::Every => (EVERY, &mut kept.every),
        };
        *value = to.clamp(*range.start(), *range.end());
    }
}

pub struct Settings {
    shared: Shared,
    /// Who my characters are, by account.
    files: Entity<Files>,
    /// At how many percent, and every how many minutes.
    numbers: [(Field, Entity<InputState>); 2],
    volume: Entity<SliderState>,
    sound: Entity<SoundPicker>,
    /// Why the sound couldn't be played.
    trouble: Option<String>,
    _subs: Vec<Subscription>,
}

impl Settings {
    pub fn new(
        shared: &Shared,
        files: &Entity<Files>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let kept = shared.config(cx).mining.hold_reminder.clone();
        let numbers = [Field::Percent, Field::Every]
            .map(|field| (field, cx.new(|cx| InputState::new(window, cx))));
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(kept.volume))
        });
        let sound = cx.new(|cx| SoundPicker::new(Some(kept.sound), false, window, cx));
        let mut subs = vec![
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.show(window, cx)
            }),
            cx.observe(&sound, |_, _, cx| cx.notify()),
            cx.subscribe(&sound, |this: &mut Self, _, ev: &Picked, cx| match ev {
                Picked::Chosen(Some(sound)) => {
                    let sound = sound.clone();
                    this.edit(cx, move |c| c.sound = sound.clone());
                    this.hear(cx);
                }
                Picked::Typed(sound) => {
                    let sound = sound.clone();
                    this.trouble = None;
                    this.edit(cx, move |c| c.sound = sound.clone());
                    sound::hush();
                }
                Picked::Chosen(None) | Picked::Left => {}
            }),
            cx.subscribe(&volume, |this: &mut Self, _, ev: &SliderEvent, cx| {
                if let SliderEvent::Change(v) = ev {
                    let volume = v.end().round().clamp(0., 100.) as u8;
                    this.edit(cx, move |c| c.volume = volume);
                }
            }),
            cx.observe(files, |_, _, cx| cx.notify()),
            // Their portraits.
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
            // Whether EVE may say what I fly.
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
        ];
        for (field, input) in &numbers {
            let field = *field;
            subs.push(cx.subscribe_in(
                input,
                window,
                move |this, input, ev: &InputEvent, window, cx| {
                    if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                        if let Some(typed) = parse_number(&input.read(cx).value()) {
                            this.edit(cx, move |c| field.set(c, typed));
                        }
                        // The value kept, or the old one.
                        let kept = field.of(this.kept(cx)).to_string();
                        set_text(input, &kept, window, cx);
                    }
                },
            ));
        }
        let mut settings = Settings {
            shared: shared.clone(),
            files: files.clone(),
            numbers,
            volume,
            sound,
            trouble: None,
            _subs: subs,
        };
        settings.show(window, cx);
        settings
    }

    fn kept<'a>(&self, cx: &'a Context<Self>) -> &'a Reminder {
        &self.shared.config(cx).mining.hold_reminder
    }

    fn edit(&self, cx: &mut Context<Self>, f: impl Fn(&mut Reminder) + Send + 'static) {
        let mut after = self.kept(cx).clone();
        f(&mut after);
        if after != *self.kept(cx) {
            self.shared
                .edit(cx, move |c| f(&mut c.mining.hold_reminder));
        }
        cx.notify();
    }

    fn hear(&mut self, cx: &mut Context<Self>) {
        self.trouble = None;
        let kept = self.kept(cx);
        let problem = sound::try_out(&kept.sound, kept.volume);
        cx.spawn(async move |this, cx| {
            if let Ok(problem) = problem.await {
                let _ = this.update(cx, |this, cx| {
                    this.trouble = Some(problem);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// As it's kept, touching each only where it differs.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.kept(cx).clone();
        for (field, input) in &self.numbers {
            if !input.read(cx).focus_handle(cx).is_focused(window) {
                set_text(input, &field.of(&kept).to_string(), window, cx);
            }
        }
        self.volume.update(cx, |s, cx| {
            if s.value().end().round() as u8 != kept.volume {
                s.set_value(f32::from(kept.volume), window, cx);
            }
        });
        let sound = kept.sound;
        (self.sound).update(cx, |p, cx| p.show(Some(sound), window, cx));
        cx.notify();
    }
}

impl Settings {
    fn number(&self, field: Field, label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        let (_, input) = &self.numbers[usize::from(field == Field::Every)];
        let (typed, this) = (input.clone(), cx.entity());
        let number = TextInput::new(input).accessibility_label(label);
        let number = number.number(move |action, window, cx| {
            let now = this.update(cx, |s, cx| {
                let now = field.of(s.kept(cx));
                let next = match action {
                    StepAction::Increment => now + 1,
                    StepAction::Decrement => now.saturating_sub(1),
                };
                s.edit(cx, move |c| field.set(c, next));
                field.of(s.kept(cx))
            });
            set_text(&typed, &now.to_string(), window, cx);
        });
        div().w(size::NUMBER_FIELD).child(number)
    }

    /// Whose holds it's for.
    fn who(
        &self,
        kept: &Reminder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mine = self.shared.config(cx).characters.clone();
        let is_mine = move |o: &Owner| mine.contains(&o.name);
        let owners = self.files.read(cx).owners(Who::Character).iter();
        let ticked = owners.filter(|o| kept.is_for(&o.name)).map(|o| o.id);
        let ticked: Vec<u64> = ticked.collect();
        let this = cx.entity();
        let toggle = move |id: u64, _: &mut Window, cx: &mut App| {
            this.update(cx, |s, cx| {
                let owners = s.files.read(cx).owners(Who::Character);
                let Some(name) = owners.iter().find(|o| o.id == id).map(|o| o.name.clone()) else {
                    return;
                };
                let on = !s.kept(cx).is_for(&name);
                s.edit(cx, move |c| {
                    c.left_out.retain(|left| *left != name);
                    c.left_out.extend((!on).then(|| name.clone()));
                })
            })
        };
        let list = picker_in_form(
            "hold-of",
            is_mine,
            &self.files,
            &ticked,
            toggle,
            &self.shared,
            window,
            cx,
        );
        column(size::S4)
            .child(Note::new("For", Tone::Secondary))
            .child(list)
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let kept = self.kept(cx).clone();
        let unit = |says: &str| {
            div()
                .flex_none()
                .text_size(text::BODY)
                .text_color(color(t.text_secondary))
                .child(says.to_string())
        };
        let this = cx.entity();
        let when = Radios::new(
            "remind",
            ["Off", "When a Hold Is Nearly Full", "Every N Minutes"],
        )
        .vertical()
        .selected(WHENS.iter().position(|w| *w == kept.when))
        .on_select(move |i, _, cx| this.update(cx, |s, cx| s.edit(cx, move |c| c.when = WHENS[i])));
        let how = match kept.when {
            When::Off => None,
            When::NearlyFull => Some(
                FormRow::new("Full to")
                    .child(self.number(Field::Percent, "How full, in percent", cx))
                    .child(unit("%"))
                    .child(HelpIcon::new("nearly-full-help", NEARLY_HELP)),
            ),
            When::Every => Some(
                FormRow::new("Every")
                    .child(self.number(Field::Every, "Every how many minutes", cx))
                    .child(unit(if kept.every == 1 { "minute" } else { "minutes" }))
                    .child(HelpIcon::new("every-help", EVERY_HELP)),
            ),
        };
        let is_near = kept.when == When::NearlyFull;
        let reach = Reach::of(&self.shared.logins.read(cx).known, Use::Ship);
        let why = is_near.then(|| lacks("hold", &reach)).flatten();
        let who = is_near.then(|| self.who(&kept, window, cx).into_any_element());
        let filling = || div().flex_1().min_w_0();
        let picker = self.sound.read(cx);
        let field = picker.field();
        let field = field.map(|f| FormRow::new("Sound File").child(filling().child(f)));
        let this = cx.entity();
        Section::new("Hold Reminder")
            .subtitle("A reminder to compress, with a sound. Also without the Mining window.")
            .action(
                Button::new("try-reminder", "Try It")
                    .tip("Play the sound and show the notification")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hear(cx);
                        if this.kept(cx).card {
                            this.shared.crew.update(cx, |c, cx| c.try_card(cx));
                        }
                    })),
            )
            .child(Note::new("When", Tone::Secondary))
            .child(when)
            .children(how)
            .children(why)
            .child(
                FormRow::new("Sound")
                    .child(filling().child(picker.dropdown()))
                    .child(SoundPicker::button(&self.sound)),
            )
            .children(field)
            .children(picker.trouble())
            .children((self.trouble.clone()).map(|trouble| Note::new(trouble, Tone::Negative)))
            .child(
                FormRow::new("Volume")
                    .child(filling().flex().child(Slider::new(&self.volume, "Volume")))
                    .child(unit(&format!("{}%", kept.volume))),
            )
            .child(
                row()
                    .child(
                        Checkbox::new("reminder-card")
                            .label("Show a Small Notification")
                            .checked(kept.card)
                            .on_change(move |on, _, cx| {
                                this.update(cx, |s, cx| s.edit(cx, move |c| c.card = on))
                            }),
                    )
                    .child(HelpIcon::new("reminder-card-help", CARD_HELP)),
            )
            .children(who)
    }
}
