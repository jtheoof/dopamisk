//! The list of rules, each a sentence, under what kind it is.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable as _,
    IntoElement, Render, ScrollHandle, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::draft::{self, Draft, Kind, Step};
use super::editor::{
    durations, filling, icon, kinds, line, needs_channels, needs_watchers, Editor, PICK,
};
use super::tackled_page::TackledPage;
use super::{Alerts, Page};
use crate::alerts::rules::{unread_because, AlertSettings, PopupSettings, Rule, Spot, When};
use crate::local_scan;
use crate::panel::eve_notifications::Lacks;
use crate::panel::kit::{
    column, columns, icons, row, section_room, set_text, unsaved_line, Button, ButtonRow, Checkbox,
    Choice, Choices, Dropdown, FormRow, GroupHeader, InputEvent, InputState, Note, Section, Slider,
    SliderEvent, SliderState, StepAction, TextInput, Tone,
};
use crate::panel::layer;
use crate::panel::screens::sound_picker::{Kept, Picked, SoundPicker};
use crate::panel::screens::threats::model;
use crate::panel::screens::{intel_rows, Shared};
use crate::panel::theme::{color, size, text, tokens};

/// How long they can stay, in seconds.
const STAYS: [u32; 6] = [3, 5, 10, 20, 30, 60];

/// The most of a distance while the monitor isn't known.
const ANY: u32 = 9999;

/// The settings that are numbers, in the order of `AlertsView::amounts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Amount {
    Volume,
    Side,
    Edge,
}

impl Amount {
    const ALL: [Amount; 3] = [Amount::Volume, Amount::Side, Amount::Edge];

    /// What a screen reader says: "Side" alone doesn't tell of what.
    fn in_words(self) -> &'static str {
        match self {
            Amount::Volume => "Volume",
            Amount::Side => "Distance from the Side",
            Amount::Edge => "Distance from the Edge",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Amount::Volume => "Volume",
            Amount::Side => "Side",
            Amount::Edge => "Edge",
        }
    }

    /// The most it can be: the distances, what the monitor has room for.
    fn max(self, state: &Entity<Alerts>, cx: &App) -> u32 {
        let most = || state.read(cx).on_screen.read(cx).most(cx);
        match self {
            Amount::Volume => 100,
            Amount::Side => most().map_or(ANY, |m| m.0),
            Amount::Edge => most().map_or(ANY, |m| m.1),
        }
    }

    fn of(self, alerts: &AlertSettings) -> u32 {
        match self {
            Amount::Volume => alerts.volume.into(),
            Amount::Side => alerts.popup.side,
            Amount::Edge => alerts.popup.edge,
        }
    }

    /// Set it, as far as it goes. A notification shows its new place.
    fn change(self, state: &Entity<Alerts>, value: u32, cx: &mut App) -> u32 {
        let now = self.of(&state.read(cx).shared.config(cx).alerts);
        let value = as_far(value, now, self.max(state, cx));
        if value == now {
            return now;
        }
        state.update(cx, |s, cx| {
            let set = move |a: &mut AlertSettings| match self {
                Amount::Volume => a.volume = value as u8,
                Amount::Side => a.popup.side = value,
                Amount::Edge => a.popup.edge = value,
            };
            s.set_alerts(set, cx);
            if self != Amount::Volume {
                s.show_sample(cx);
            }
        });
        value
    }
}

/// `value`, but `most` at most. What it is `now` may be more than that, set for
/// a bigger monitor: passing through its field leaves it.
fn as_far(value: u32, now: u32, most: u32) -> u32 {
    if value == now {
        now
    } else {
        value.min(most)
    }
}

struct AmountWidgets {
    amount: Amount,
    /// The volume's: the others are dragged.
    slider: Option<Entity<SliderState>>,
    input: Entity<InputState>,
}

impl AmountWidgets {
    fn new(
        amount: Amount,
        shared: &Shared,
        subs: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<AlertsView>,
    ) -> Self {
        let value = amount.of(&shared.config(cx).alerts);
        let slider = (amount == Amount::Volume).then(|| {
            let slider = SliderState::new().min(0.).max(100.).step(1.);
            cx.new(|_| slider.default_value(value as f32))
        });
        let input = cx.new(|cx| InputState::new(window, cx));
        subs.extend(slider.as_ref().map(|slider| {
            cx.subscribe(slider, move |this, _, ev: &SliderEvent, cx| {
                let (SliderEvent::Change(v) | SliderEvent::Release(v)) = ev;
                amount.change(&this.state, v.end().round().max(0.) as u32, cx);
            })
        }));
        subs.push(cx.subscribe_in(
            &input,
            window,
            move |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    if let Ok(v) = input.read(cx).value().trim().parse() {
                        amount.change(&this.state, v, cx);
                    }
                    // The value kept, or the old one.
                    let now = amount.of(&this.shared.config(cx).alerts);
                    set_text(input, &now.to_string(), window, cx);
                }
            },
        ));
        AmountWidgets {
            amount,
            slider,
            input,
        }
    }
}

/// What's kept of good news' sound.
fn good_kept(alerts: &AlertSettings) -> Kept {
    Kept {
        sound: alerts.good_news.sound.clone(),
        volume: alerts.good_news.volume,
        shared: alerts.volume,
    }
}

pub struct AlertsView {
    state: Entity<Alerts>,
    shared: Shared,
    /// Where the page starts: Tab goes on from there once the button that
    /// changed it is gone, and not from the window's first.
    start: FocusHandle,
    /// What's on the page, to tell when it changes: the form's ID, or how
    /// many alerts there are.
    page: (Option<usize>, usize),
    /// The form, while it's open.
    editor: Option<Entity<Editor>>,
    /// The one left last, if one may come back to it: it's scrolled as it was.
    left: Option<Entity<Editor>>,
    /// The page of Tackled, while it's open.
    tackled: Option<Entity<TackledPage>>,
    /// How far the list is.
    scroll: ScrollHandle,
    amounts: Vec<AmountWidgets>,
    screen: Choices<Choice<Option<String>>>,
    spot: Choices<Choice<Spot>>,
    stays: Choices<Choice<u32>>,
    /// Good news'.
    sound: Entity<SoundPicker>,
    _subs: Vec<Subscription>,
}

impl AlertsView {
    pub(super) fn new(
        state: Entity<Alerts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (screen, pick_screen) = Choices::new(window, cx, |this: &mut Self, screen, _, cx| {
            this.place(cx, move |p| p.screen.clone_from(&screen));
        });
        let (spot, pick_spot) = Choices::new(window, cx, |this: &mut Self, spot, _, cx| {
            this.place(cx, move |p| p.spot = spot);
        });
        let (stays, pick_stays) = Choices::new(window, cx, |this: &mut Self, secs, _, cx| {
            this.state
                .update(cx, |s, cx| s.set_alerts(move |a| a.popup.secs = secs, cx));
        });
        let now = good_kept(&shared.config(cx).alerts);
        let sound = cx.new(|cx| SoundPicker::new(now, window, cx));
        let mut subs = vec![
            cx.observe(&sound, |_, _, cx| cx.notify()),
            cx.subscribe(&sound, |this, _, picked: &Picked, cx| {
                this.pick_sound(picked, cx)
            }),
            pick_screen,
            pick_spot,
            pick_stays,
            cx.observe_in(&layer::screens(cx), window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe(&state.read(cx).popups.clone(), |_, _, cx| cx.notify()),
            cx.observe_in(
                &state.read(cx).on_screen.clone(),
                window,
                |this, _, window, cx| this.sync(window, cx),
            ),
            cx.observe(&shared.regions, |_, _, cx| cx.notify()),
            cx.observe(&shared.logins, |_, _, cx| cx.notify()),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
        ];
        let amounts = Amount::ALL
            .map(|amount| AmountWidgets::new(amount, shared, &mut subs, window, cx))
            .into();
        let mut view = AlertsView {
            page: Self::page(&state, shared, cx),
            start: cx.focus_handle(),
            state,
            shared: shared.clone(),
            editor: None,
            left: None,
            tackled: None,
            scroll: ScrollHandle::new(),
            amounts,
            screen,
            spot,
            stays,
            sound,
            _subs: subs,
        };
        view.sync(window, cx);
        view
    }

    fn page(state: &Entity<Alerts>, shared: &Shared, cx: &App) -> (Option<usize>, usize) {
        let rules = shared.config(cx).alerts.rules.len();
        match &state.read(cx).page {
            Page::Form(draft) => (Some(draft.id), 0),
            Page::Rules => (None, rules),
            Page::Tackled => (Some(0), 0),
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = Self::page(&self.state, &self.shared, cx);
        if std::mem::replace(&mut self.page, page) != page {
            self.start.focus(window, cx);
        }
        let draft = match &self.state.read(cx).page {
            Page::Form(draft) => Some(draft.id),
            Page::Rules | Page::Tackled => None,
        };
        if self.state.read(cx).page != Page::Tackled {
            self.tackled = None;
        } else if self.tackled.is_none() {
            let (state, shared) = (self.state.clone(), self.shared.clone());
            self.tackled = Some(cx.new(|cx| TackledPage::new(state, &shared, window, cx)));
        }
        let shown = self.editor.as_ref().map(|e| e.read(cx).id);
        if draft != shown {
            let (state, shared) = (self.state.clone(), self.shared.clone());
            let of = |e: &mut Entity<Editor>| draft == Some(e.read(cx).id);
            let again = self.left.take_if(of);
            let new = |id| cx.new(|cx| Editor::new(id, state, &shared, window, cx));
            let editor = again.or_else(|| draft.map(new));
            self.left = std::mem::replace(&mut self.editor, editor);
        }
        let mut alerts = self.shared.config(cx).alerts.clone();
        // They follow while it's dragged.
        alerts.popup = self.state.read(cx).on_screen.read(cx).popup(cx).clone();
        for w in &self.amounts {
            let value = w.amount.of(&alerts);
            if let Some(slider) = &w.slider {
                slider.update(cx, |s, cx| {
                    if s.value().end().round() != value as f32 {
                        s.set_value(value as f32, window, cx);
                    }
                });
            }
            // Not while it's being typed in: it's read on Enter or blur.
            if !w.input.read(cx).focus_handle(cx).is_focused(window) {
                set_text(&w.input, &value.to_string(), window, cx);
            }
        }
        let good = good_kept(&alerts);
        self.sound.update(cx, |s, cx| s.show(good, window, cx));
        let popup = &alerts.popup;
        let mut screens = vec![Choice::new(None, "EVE's Monitor")];
        let connected = layer::screens(cx).read(cx).choices().to_vec();
        let gone = (popup.screen.iter()).filter(|s| !connected.iter().any(|c| c.name == **s));
        let gone = gone.map(|s| Choice::new(Some(s.clone()), format!("{s} (Not Connected)")));
        let there = connected.iter();
        screens.extend(there.map(|c| Choice::new(Some(c.name.clone()), c.label.clone())));
        screens.extend(gone);
        self.screen.set(screens, Some(&popup.screen), window, cx);
        let spots = Spot::ALL.map(|s| Choice::new(s, s.label()));
        self.spot.set(spots.into(), Some(&popup.spot), window, cx);
        self.stays
            .set(durations(&STAYS, popup.secs), Some(&popup.secs), window, cx);
        cx.notify();
    }

    /// Change where the notifications are, and show one there.
    fn place(&self, cx: &mut Context<Self>, set: impl Fn(&mut PopupSettings) + Send + 'static) {
        self.state.update(cx, |s, cx| {
            s.set_alerts(move |a| set(&mut a.popup), cx);
            s.show_sample(cx);
        });
    }

    fn pick_sound(&self, picked: &Picked, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            let picked = picked.clone();
            match picked.clone() {
                Picked::Chosen(sound) => {
                    s.set_alerts(move |a| a.good_news.sound.clone_from(&sound), cx)
                }
                Picked::Typed(sound) => {
                    s.set_alerts(move |a| a.good_news.sound = Some(sound.clone()), cx)
                }
                Picked::Volume(volume) => {
                    return s.set_alerts(move |a| a.good_news.volume = volume, cx);
                }
                Picked::Left | Picked::Try => {}
            }
            s.hear(&picked, |a| a.good_news.cue(), cx);
        });
    }

    /// What's done once what an alert told of is over.
    fn good_news(&self, narrow: bool, window: &Window, cx: &Context<Self>) -> Section {
        let good = &self.shared.config(cx).alerts.good_news;
        let gone = self.state.read(cx).gone(good.sound.as_ref());
        let state = self.state.clone();
        Section::new("Good News")
            .subtitle("A system is clear again, or a character got away.")
            .help(
                "Only for what an alert told you of. An alert without a notification or a \
                 sound has none for its good news either.",
            )
            .child(
                Checkbox::new("good-news")
                    .label("Show a Notification")
                    .checked(good.show)
                    .on_change(move |on, _, cx| {
                        state.update(cx, |s, cx| {
                            s.set_alerts(move |a| a.good_news.show = on, cx);
                        })
                    }),
            )
            .children(SoundPicker::rows(
                &self.sound,
                "Sound",
                narrow || SoundPicker::is_narrow(window),
                gone,
                window,
                cx,
            ))
    }

    /// A number, to type or to step.
    fn number(&self, amount: Amount) -> Div {
        let w = &self.amounts[amount as usize];
        let (state, input) = (self.state.clone(), w.input.clone());
        let number = TextInput::new(&w.input)
            .accessibility_label(amount.in_words())
            .number(move |action, window, cx| {
                let alerts = &state.read(cx).shared.config(cx).alerts;
                let now = amount.of(alerts);
                let next = match action {
                    StepAction::Increment => now.saturating_add(1),
                    StepAction::Decrement => now.saturating_sub(1),
                };
                let next = amount.change(&state, next, cx);
                set_text(&input, &next.to_string(), window, cx);
            });
        div().flex_none().w(size::NUMBER_FIELD).child(number)
    }

    /// The volume, its slider, and what it's in.
    fn volume(&self, narrow: bool, window: &Window, cx: &Context<Self>) -> FormRow {
        let t = tokens(window, cx);
        let slider = self.amounts[Amount::Volume as usize].slider.as_ref();
        let slider = slider.map(|s| Slider::new(s, Amount::Volume.label()));
        line(Amount::Volume.label(), narrow)
            .child(div().flex_1().min_w(size::NUMBER_FIELD).children(slider))
            .child(self.number(Amount::Volume))
            .child(
                div()
                    .flex_none()
                    .w(size::S24)
                    .text_size(text::BODY)
                    .text_color(color(t.text_secondary))
                    .child("%"),
            )
    }

    /// How far they are from the edges of the monitor.
    fn distances(&self, centered: bool, window: &Window, cx: &Context<Self>) -> FormRow {
        let t = tokens(window, cx);
        let word = |says: &'static str| {
            div()
                .flex_none()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(says)
        };
        let of = |amount: Amount| {
            row()
                .gap(size::S8)
                .child(word(amount.label()))
                .child(self.number(amount))
        };
        // Both on one line, or under their label.
        let room = size::LABEL_COLUMN + (size::NUMBER_FIELD + size::S24 * 2.) * 2. + size::S24;
        line("Distance", section_room(window) < room)
            .children((!centered).then(|| of(Amount::Side)))
            .child(of(Amount::Edge).child(word("px")))
    }

    /// Where our own notifications are.
    fn notifications(&self, narrow: bool, window: &Window, cx: &Context<Self>) -> Section {
        let section = Section::new("On Screen");
        if layer::screens(cx).read(cx).supported() == Some(false) {
            return section.child(Note::new(
                "They can't show over the game on this desktop, so desktop notifications are \
                 sent instead.",
                Tone::Secondary,
            ));
        }
        let popup = &self.shared.config(cx).alerts.popup;
        let on_eves = popup.screen.is_none();
        let on_screen = self.state.read(cx).on_screen.clone();
        // Where it's dragged to, not where it was.
        let centered = on_screen.read(cx).popup(cx).spot.is_centered();
        let state = self.state.clone();
        let trouble = self.state.read(cx).popups.read(cx).trouble.clone();
        let try_it = Button::new("sample", "Try It")
            .tip("Shows one where they'd be")
            .on_click(move |_, _, cx| state.update(cx, |s, cx| s.show_sample(cx)));
        section
            .subtitle("Click one for its details, or its cross to dismiss it.")
            .help("They show over the game, and never take the keyboard from it.")
            .action(try_it)
            .children(trouble.map(|t| Note::new(t, Tone::Negative)))
            .child(line("Monitor", narrow).child(filling(Dropdown::new(&self.screen))))
            .when(on_eves, |s| {
                s.child(Note::new(
                    "Where the EVE client you used last is, or else the first one from the left.",
                    Tone::Secondary,
                ))
            })
            .child(on_screen)
            .child(line("Place", narrow).child(filling(Dropdown::new(&self.spot))))
            .child(self.distances(centered, window, cx))
            .child(line("Stays For", narrow).child(filling(Dropdown::new(&self.stays))))
    }

    /// A rule: whether it's on, what it says, and what can be done to it.
    /// `off`: its group is switched off.
    fn rule(
        &self,
        index: usize,
        rule: &Rule,
        off: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let sentence = rule.when.sentence();
        let on = {
            let (state, rule) = (self.state.clone(), rule.clone());
            move |on: bool, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |s, cx| s.switch(rule.clone(), on, cx));
            }
        };
        let act = |act: fn(&mut Alerts, Rule, &mut Context<Alerts>)| {
            let (state, rule) = (self.state.clone(), rule.clone());
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |s, cx| act(s, rule.clone(), cx));
            }
        };
        let kind = Kind::of(&rule.when);
        let kind_off = !self.shared.config(cx).alerts.is_kind_on(kind);
        let usable = |button| unless_off(button, kind, kind_off);
        let quiet = off || kind_off || !rule.enabled;
        let (ink, detail) = if quiet {
            // Not as if it were disabled: it's read to switch it on.
            (t.text_secondary, t.text_secondary)
        } else {
            (t.text_strong, t.text_secondary)
        };
        let alerts = self.state.read(cx);
        let mut causes = rule.when.causes().into_iter();
        let gone = causes.find_map(|cause| alerts.gone(rule.sound_of(cause)));
        let lacking = match &rule.when {
            When::Threat(t) if !quiet => {
                model::cant_go_off(self.shared.config(cx), &t.of, local_scan::blocked())
            }
            When::Eve(_) if !quiet => {
                let lacks = Lacks::of(&self.shared.logins.read(cx).known);
                // For some characters only, it goes off for the others.
                lacks.filter(Lacks::is_all).map(|lacks| match lacks {
                    Lacks::Leave => {
                        "EVE's notifications can't be read: log in again on Characters.".into()
                    }
                    lacks => lacks.says(),
                })
            }
            _ => None,
        };
        let says = column(size::S2)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(text::BODY)
                    .text_color(color(ink))
                    .child(sentence.clone()),
            )
            .child(
                div()
                    .text_size(text::DETAIL)
                    .text_color(color(detail))
                    .child(match &rule.group {
                        Some(group) if off => format!("{}. Group: {group}, off", rule.then()),
                        Some(group) => format!("{}. Group: {group}", rule.then()),
                        None => rule.then(),
                    }),
            )
            .children(lacking.map(|l| Note::new(l, Tone::Negative).dense()))
            .children(gone.map(|g| Note::new(g, Tone::Negative).dense()));
        let buttons = ButtonRow::new()
            .button(usable(
                Button::icon_only(("try", index), icons::TRY, format!("Try It: {sentence}"))
                    .tip("Try It")
                    .on_click(act(|s, rule, cx| s.try_rule(&rule, cx))),
            ))
            .button(usable(
                Button::icon_only(("edit", index), icons::EDIT, format!("Edit: {sentence}"))
                    .tip("Edit")
                    .on_click(act(|s, rule, cx| s.open(Draft::change(0, rule), cx))),
            ))
            .button(usable(
                Button::icon_only(
                    ("remove", index),
                    icons::REMOVE,
                    format!("Remove: {sentence}"),
                )
                .tip("Remove")
                .on_click(act(|s, rule, cx| s.remove(rule, cx))),
            ));
        // Ticked, it still doesn't go off.
        let said = match &rule.group {
            Some(group) if off => format!("{sentence}. Group: {group}, off"),
            _ => sentence,
        };
        let said = match kind_off {
            true => format!("{said}. {}, off", kind.label()),
            false => said,
        };
        div()
            .flex()
            .items_start()
            .gap(size::S4)
            .py(size::S8)
            .child(
                Checkbox::new(("rule", index))
                    .accessibility_label(said)
                    .checked(rule.enabled)
                    .on_change(on),
            )
            .child(says.pt(size::S4))
            .child(div().flex_none().child(buttons))
            .into_any_element()
    }

    /// The one that has a page of its own.
    fn tackled(&self, window: &Window, cx: &Context<Self>) -> Div {
        let t = tokens(window, cx);
        let alerts = &self.shared.config(cx).alerts;
        let settings = &alerts.tackled;
        let sentence = settings.sentence();
        let shared = self.shared.clone();
        let act = |act: fn(&mut Alerts, &mut Context<Alerts>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| state.update(cx, act)
        };
        let ink = match alerts.is_tackled_on() {
            true => t.text_strong,
            false => t.text_secondary,
        };
        let kind_off = !alerts.is_kind_on(Kind::Threat);
        let usable = |button| unless_off(button, Kind::Threat, kind_off);
        let said = match kind_off {
            false => sentence.to_string(),
            true => format!("{sentence}. {}, off", Kind::Threat.label()),
        };
        let gone = self.state.read(cx).gone(settings.sound.as_ref());
        let says = column(size::S2)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(text::BODY)
                    .text_color(color(ink))
                    .child(sentence),
            )
            .child(
                div()
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .child(settings.then()),
            )
            .children(gone.map(|g| Note::new(g, Tone::Negative).dense()));
        let buttons = ButtonRow::new()
            .button(usable(
                Button::icon_only("try-tackled", icons::TRY, "Try It: Tackled")
                    .tip("Try It")
                    .on_click(act(Alerts::try_tackled)),
            ))
            .button(usable(
                Button::icon_only("edit-tackled", icons::EDIT, "Edit: Tackled")
                    .tip("Edit")
                    .on_click(act(Alerts::show_tackled)),
            ))
            .button(usable(
                Button::icon_only("remove-tackled", icons::REMOVE, "Remove: Tackled")
                    .tip("Remove")
                    .on_click(act(Alerts::remove_tackled)),
            ));
        div()
            .flex()
            .items_start()
            .gap(size::S4)
            .py(size::S8)
            .child(
                Checkbox::new("tackled-on")
                    .accessibility_label(said)
                    .checked(settings.on)
                    .on_change(move |on, _, cx| {
                        shared.edit(cx, move |c| c.alerts.tackled.on = on);
                    }),
            )
            .child(says.pt(size::S4))
            .child(div().flex_none().child(buttons))
    }

    /// Above the alerts of a kind, with a bell that switches them all.
    fn header(&self, kind: Kind, cx: &Context<Self>) -> GroupHeader {
        let on = self.shared.config(cx).alerts.is_kind_on(kind);
        let label = kind.label();
        let (says, bell, does) = match on {
            true => (label.into(), icons::ALERTS, "Turn Off Alerts"),
            false => (format!("{label}, off"), icons::NO_ALERTS, "Turn On Alerts"),
        };
        let shared = self.shared.clone();
        let bell = Button::icon_only(("kind", kind as usize), bell, does)
            .about(label)
            .bare()
            .small()
            .on_click(move |_, _, cx| {
                shared.edit(cx, move |c| c.alerts.switch_kind(kind, !on));
            });
        GroupHeader::new(says).icon(icon(kind)).switch(bell)
    }

    fn rules(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let alerts = self.shared.config(cx).alerts.clone();
        let tackled = alerts.tackled.is_there();
        let is_off = |group: &str| alerts.groups_off.iter().any(|off| off == group);
        let mut list = Section::new("Your Alerts");
        for kind in Kind::ALL {
            let of_kind = alerts.rules.iter().enumerate();
            let of_kind = of_kind.filter(|(_, r)| Kind::of(&r.when) == kind);
            let own = (kind == Kind::Threat && tackled)
                .then(|| self.tackled(window, cx).into_any_element());
            let rows = own.into_iter().chain(of_kind.map(|(i, rule)| {
                let off = rule.group.as_deref().is_some_and(is_off);
                self.rule(i, rule, off, window, cx)
            }));
            let rows: Vec<AnyElement> = rows.collect();
            if !rows.is_empty() {
                list = list.child(self.header(kind, cx)).children(rows);
            }
        }
        let groups = alerts.groups();
        if !groups.is_empty() {
            list = list.child(GroupHeader::new("Groups"));
        }
        for (g, group) in groups.into_iter().enumerate() {
            let on = !is_off(group);
            let (state, name) = (self.state.clone(), group.to_string());
            list = list.child(
                Checkbox::new(("group", g))
                    .label(group.to_string())
                    .accessibility_label(format!("Group: {group}"))
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        state.update(cx, |s, cx| s.switch_group(name.clone(), on, cx))
                    }),
            );
        }
        let unread = alerts.unread.iter().map(|rule| {
            let why = unread_because(rule);
            Note::new(
                format!("An alert in config.toml can't be read, so it's off: {why}"),
                Tone::Negative,
            )
        });
        // Of all alerts: over both columns.
        let above = [
            (!alerts.unread.is_empty())
                .then(|| column(size::S4).children(unread).into_any_element()),
            self.problem(cx),
        ];
        let above = above
            .into_iter()
            .flatten()
            .map(|d| div().px(size::S8).child(d));
        let own = alerts.rules.is_empty().then(|| {
            let own = Section::new("Or Make Your Own").subtitle(PICK);
            own.child(div().children(kinds(&self.state, None, None)))
        });
        let list = (tackled || own.is_none()).then_some(list);
        // A slider, its number and its unit are the widest.
        let widest = size::NUMBER_FIELD * 2. + size::S24 + size::S8 * 3.;
        let narrow = section_room(window) < size::LABEL_COLUMN + widest;
        let how = column(size::SECTION_GAP)
            .child(self.notifications(narrow, window, cx))
            .child(
                Section::new("Sound")
                    .subtitle("For alerts without a volume of their own.")
                    .child(self.volume(narrow, window, cx)),
            )
            .child(self.good_news(narrow, window, cx));
        column(size::SECTION_GAP)
            .p(size::S16)
            .children(above)
            .child(columns([
                column(size::SECTION_GAP)
                    .children(list)
                    .children(own)
                    .into_any_element(),
                how.into_any_element(),
            ]))
            .into_any_element()
    }

    /// What keeps alerts from working.
    fn problem(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let config = self.shared.config(cx);
        if config.alerts.rules.is_empty() {
            let state = self.state.clone();
            let note = match config.alerts.is_tackled_on() {
                true => {
                    "Only Tackled is on: nothing else will tell you about threats, intel or chat."
                }
                false => {
                    "No alert is on: nothing will tell you about threats, intel, chat or your \
                     characters."
                }
            };
            let offer = "Most useful: hostiles reported within 5 jumps of your characters, with a \
                         notification and a sound.";
            let add = Button::new("useful", "Add This Alert").on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.add_most_useful(cx));
            });
            // "New Alert" is, in the toolbar, next to "Undo".
            let alone = self.state.read(cx).removed.is_none();
            let add = if alone { add.primary() } else { add };
            let state = self.state.clone();
            let change = Button::new("change", "Change It First").on_click(move |_, _, cx| {
                let draft = Draft::filled(0, draft::most_useful(), Step::Details);
                state.update(cx, |s, cx| s.open(draft, cx));
            });
            return Some(
                column(size::S8)
                    .items_start()
                    .child(Note::new(note, Tone::Negative))
                    .child(Note::new(offer, Tone::Normal))
                    .child(ButtonRow::new().button(add).button(change))
                    .into_any_element(),
            );
        }
        let intel = |r: &Rule| matches!(r.when, When::Intel(_));
        if config.alerts.active().any(intel) {
            if let Some(needs) = needs_channels(&self.shared, cx) {
                return Some(needs);
            }
        }
        let watchers = |r: &Rule| matches!(r.when, When::Watchers(_));
        if config.alerts.active().any(watchers) {
            return needs_watchers(&self.shared, cx);
        }
        None
    }
}

/// A button of an alert: there's nothing to do with one whose kind is off.
fn unless_off(button: Button, kind: Kind, off: bool) -> Button {
    match off {
        true => {
            let why = format!("Turn on {} first.", kind.label());
            button.disabled(true).tip(why)
        }
        false => button,
    }
}

impl Render for AlertsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        if let Some(editor) = &self.editor {
            let start = div().size_full().track_focus(&self.start);
            return start.child(editor.clone());
        }
        if let Some(tackled) = &self.tackled {
            let start = div().size_full().track_focus(&self.start);
            return start.child(tackled.clone());
        }
        let alerts = &self.shared.config(cx).alerts;
        let some = !alerts.rules.is_empty();
        let all_off = some && !alerts.is_tackled_on() && alerts.active().next().is_none();
        let removed = self.state.read(cx).removed.is_some();
        let trouble = self.state.read(cx).trouble.clone();
        let toolbar = intel_rows::toolbar()
            .px(size::S16)
            .child(Button::new("new", "New Alert").primary().on_click({
                let state = self.state.clone();
                move |_, _, cx| state.update(cx, |s, cx| s.open(Draft::blank(0), cx))
            }))
            .when(removed, |d| {
                let state = self.state.clone();
                d.child(Note::new("Alert removed.", Tone::Secondary)).child(
                    Button::new("undo", "Undo").on_click(move |_, _, cx| {
                        state.update(cx, |s, cx| s.undo_remove(cx));
                    }),
                )
            });
        // Here, for the checkbox just cleared to stay under the pointer.
        let toolbar = toolbar.when(all_off, |d| {
            d.child(Note::new(
                "No alert is on: nothing here will notify you.",
                Tone::Negative,
            ))
        });
        let toolbar = toolbar.children(trouble.map(|t| Note::new(t, Tone::Negative)));
        let unsaved = self.state.read(cx).unsaved(cx);
        let body = self.rules(window, cx);
        div()
            .track_focus(&self.start)
            .flex()
            .flex_col()
            .size_full()
            .when(some || removed, |d| {
                d.child(toolbar)
                    .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            })
            .when_some(unsaved, |d, is_new| {
                let state = self.state.clone();
                let line = unsaved_line("an alert", is_new, move |cx| {
                    state.update(cx, |s, cx| s.go_on_with_unsaved(cx));
                });
                d.child(line)
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("rules")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(body),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distance_for_a_bigger_monitor_is_left_alone() {
        assert_eq!(as_far(1900, 1900, 1560), 1900);
        assert_eq!(as_far(1901, 1900, 1560), 1560);
        assert_eq!(as_far(300, 1900, 1560), 300);
    }
}
