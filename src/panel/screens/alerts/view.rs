//! The list of rules, each a sentence, in their groups; the Threats
//! screen's watchers beside them; and what a new rule can start from.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, Focusable as _, IntoElement,
    Render, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::draft::presets;
use super::editor::{durations, filling, line, Editor};
use super::{room, Alerts, Page};
use crate::alerts::rules::{unread_because, AlertSettings, PopupSettings, Rule, Spot, When};
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, icons, set_text, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, FormRow,
    InputEvent, InputState, Note, Section, Slider, SliderEvent, SliderState, StepAction, TextInput,
    Tone,
};
use crate::panel::layer;
use crate::panel::screens::{intel_rows, Shared};
use crate::panel::theme::{color, size, text, tokens};

/// How long they can stay, in seconds.
const STAYS: [u32; 6] = [3, 5, 10, 20, 30, 60];

/// The settings that are numbers, in the order of `AlertsView::amounts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Amount {
    Volume,
    Side,
    Edge,
}

impl Amount {
    const ALL: [Amount; 3] = [Amount::Volume, Amount::Side, Amount::Edge];

    fn label(self) -> &'static str {
        match self {
            Amount::Volume => "Volume",
            Amount::Side => "Distance from the Side",
            Amount::Edge => "Distance from the Edge",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Amount::Volume => "%",
            Amount::Side | Amount::Edge => "px",
        }
    }

    fn max(self) -> u32 {
        match self {
            Amount::Volume => 100,
            Amount::Side | Amount::Edge => 2000,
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
        let value = value.min(self.max());
        state.update(cx, |s, cx| {
            if self.of(&s.shared.config(cx).alerts) == value {
                return;
            }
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

struct AmountWidgets {
    amount: Amount,
    slider: Entity<SliderState>,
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
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(amount.max() as f32)
                .step(1.)
                .default_value(value as f32)
        });
        let input = cx.new(|cx| InputState::new(window, cx));
        subs.push(cx.subscribe(&slider, move |this, _, ev: &SliderEvent, cx| {
            let v = match ev {
                // A window opens at each new place: not all along the way.
                SliderEvent::Change(v) if amount == Amount::Volume => v,
                SliderEvent::Release(v) => v,
                SliderEvent::Change(_) => return,
            };
            amount.change(&this.state, v.end().round().max(0.) as u32, cx);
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

pub struct AlertsView {
    state: Entity<Alerts>,
    shared: Shared,
    /// Where the page starts: Tab goes on from there once the button that
    /// changed it is gone, and not from the window's first.
    start: FocusHandle,
    /// What's on the page, to tell when it changes: the form's ID or
    /// whether it's the examples, and how many alerts there are.
    page: (Option<usize>, bool, usize),
    /// The form, while it's open.
    editor: Option<Entity<Editor>>,
    amounts: Vec<AmountWidgets>,
    screen: Choices<Choice<Option<String>>>,
    spot: Choices<Choice<Spot>>,
    stays: Choices<Choice<u32>>,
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
        let mut subs = vec![
            pick_screen,
            pick_spot,
            pick_stays,
            cx.observe_in(&layer::screens(cx), window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe(&state.read(cx).popups.clone(), |_, _, cx| cx.notify()),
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
            amounts,
            screen,
            spot,
            stays,
            _subs: subs,
        };
        view.sync(window, cx);
        view
    }

    fn page(state: &Entity<Alerts>, shared: &Shared, cx: &App) -> (Option<usize>, bool, usize) {
        let rules = shared.config(cx).alerts.rules.len();
        match &state.read(cx).page {
            Page::Edit(draft) => (Some(draft.id), false, 0),
            Page::New => (None, true, 0),
            Page::Rules => (None, false, rules),
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = Self::page(&self.state, &self.shared, cx);
        if std::mem::replace(&mut self.page, page) != page {
            self.start.focus(window, cx);
        }
        let draft = match &self.state.read(cx).page {
            Page::Edit(draft) => Some(draft.id),
            _ => None,
        };
        let shown = self.editor.as_ref().map(|e| e.read(cx).id);
        if draft != shown {
            let (state, shared) = (self.state.clone(), self.shared.clone());
            self.editor = draft.map(|id| cx.new(|cx| Editor::new(id, state, &shared, window, cx)));
        }
        let alerts = self.shared.config(cx).alerts.clone();
        for w in &self.amounts {
            let value = w.amount.of(&alerts);
            w.slider.update(cx, |s, cx| {
                if s.value().end().round() != value as f32 {
                    s.set_value(value as f32, window, cx);
                }
            });
            // Not while it's being typed in: it's read on Enter or blur.
            if !w.input.read(cx).focus_handle(cx).is_focused(window) {
                set_text(&w.input, &value.to_string(), window, cx);
            }
        }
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

    /// A number, its slider, and what it's in.
    fn amount(&self, amount: Amount, narrow: bool, window: &Window, cx: &Context<Self>) -> FormRow {
        let t = tokens(window, cx);
        let w = &self.amounts[amount as usize];
        let (state, input) = (self.state.clone(), w.input.clone());
        let number = TextInput::new(&w.input)
            .accessibility_label(amount.label())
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
        line(amount.label(), narrow)
            .child(
                div()
                    .flex_1()
                    .min_w(size::NUMBER_FIELD)
                    .child(Slider::new(&w.slider, amount.label())),
            )
            .child(div().flex_none().w(size::NUMBER_FIELD).child(number))
            .child(
                div()
                    .flex_none()
                    .w(size::S24)
                    .text_size(text::BODY)
                    .text_color(color(t.text_secondary))
                    .child(amount.unit()),
            )
    }

    /// Where our own notifications are.
    fn notifications(&self, narrow: bool, window: &Window, cx: &Context<Self>) -> Section {
        let section = Section::new("Notifications");
        if layer::screens(cx).read(cx).supported() == Some(false) {
            return section.child(Note::new(
                "Dopamisk can't show its own on this desktop, so desktop notifications are sent \
                 instead.",
                Tone::Secondary,
            ));
        }
        let popup = &self.shared.config(cx).alerts.popup;
        let (centered, on_eves) = (popup.spot.is_centered(), popup.screen.is_none());
        let state = self.state.clone();
        let trouble = self.state.read(cx).popups.read(cx).trouble.clone();
        section
            .subtitle("Click one for its details, or its cross to dismiss it.")
            .help("They show over the game, and never take the keyboard from it.")
            .child(line("Monitor", narrow).child(filling(Dropdown::new(&self.screen))))
            .when(on_eves, |s| {
                s.child(Note::new(
                    "Where the EVE client you used last is, or else the first one from the left.",
                    Tone::Secondary,
                ))
            })
            .child(line("Place", narrow).child(filling(Dropdown::new(&self.spot))))
            .when(!centered, |s| {
                s.child(self.amount(Amount::Side, narrow, window, cx))
            })
            .child(self.amount(Amount::Edge, narrow, window, cx))
            .child(line("Stays For", narrow).child(filling(Dropdown::new(&self.stays))))
            .child(
                ButtonRow::new().button(Button::new("sample", "Show One").on_click(
                    move |_, _, cx| {
                        state.update(cx, |s, cx| s.show_sample(cx));
                    },
                )),
            )
            .children(trouble.map(|t| Note::new(t, Tone::Negative)))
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
        let quiet = off || !rule.enabled;
        let (ink, detail) = if quiet {
            // Not as if it were disabled: it's read to switch it on.
            (t.text_secondary, t.text_secondary)
        } else {
            (t.text_strong, t.text_secondary)
        };
        let gone = self.state.read(cx).gone(rule.sound.as_ref());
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
                    .child(rule.then()),
            )
            .children(gone.map(|g| Note::new(g, Tone::Negative).dense()));
        let buttons = ButtonRow::new()
            .button(
                Button::icon_only(("try", index), icons::TRY, format!("Try: {sentence}"))
                    .tip("Try its notification and sound")
                    .on_click(act(|s, rule, cx| s.try_rule(&rule, cx))),
            )
            .button(
                Button::icon_only(("edit", index), icons::EDIT, format!("Edit: {sentence}"))
                    .tip("Edit")
                    .on_click(act(|s, rule, cx| s.open(rule, false, cx))),
            )
            .button(
                Button::icon_only(
                    ("remove", index),
                    icons::REMOVE,
                    format!("Remove: {sentence}"),
                )
                .tip("Remove")
                .on_click(act(|s, rule, cx| s.remove(rule, cx))),
            );
        div()
            .flex()
            .items_start()
            .gap(size::S4)
            .py(size::S8)
            .child(
                Checkbox::new(("rule", index))
                    .accessibility_label(sentence)
                    .checked(rule.enabled)
                    .on_change(on),
            )
            .child(says.pt(size::S4))
            .child(div().flex_none().child(buttons))
            .into_any_element()
    }

    fn rules(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let alerts = self.shared.config(cx).alerts.clone();
        let mut list = Section::new("Your Alerts");
        let rules = || alerts.rules.iter().enumerate();
        for (i, rule) in rules().filter(|(_, r)| r.group.is_none()) {
            list = list.child(self.rule(i, rule, false, window, cx));
        }
        for (g, group) in alerts.groups().into_iter().enumerate() {
            let on = !alerts.groups_off.iter().any(|off| off == group);
            let (state, name) = (self.state.clone(), group.to_string());
            list = list.child(
                div().pt(size::S12).child(
                    Checkbox::new(("group", g))
                        .label(group.to_string())
                        .checked(on)
                        .on_change(move |on, _, cx| {
                            state.update(cx, |s, cx| s.switch_group(name.clone(), on, cx))
                        }),
                ),
            );
            let grouped = rules().filter(|(_, r)| r.group.as_deref() == Some(group));
            let grouped = grouped.map(|(i, rule)| self.rule(i, rule, !on, window, cx));
            list = list.child(div().pl(size::S24).children(grouped));
        }
        let unread = alerts.unread.iter().map(|rule| {
            let why = unread_because(rule);
            Note::new(
                format!("An alert in config.toml can't be read, so it's off: {why}"),
                Tone::Negative,
            )
        });
        let mut page = column(size::SECTION_GAP)
            .px(size::S24)
            .py(size::S16)
            .when(!alerts.unread.is_empty(), |d| {
                d.child(column(size::S4).children(unread))
            })
            .children(self.problem(cx));
        if alerts.rules.is_empty() {
            page = page.child(self.start_from(
                "Start with an Alert",
                "Pick what should set it off. You can change everything about it.",
                cx,
            ));
        } else {
            page = page.child(list);
        }
        // A slider, its number and its unit are the widest.
        let widest = size::NUMBER_FIELD * 2. + size::S24 + size::S8 * 3.;
        let narrow = room(window) < size::S24 * 2. + size::LABEL_COLUMN + widest;
        page.child(self.watchers(cx))
            .child(self.notifications(narrow, window, cx))
            .child(Section::new("Sound").child(self.amount(Amount::Volume, narrow, window, cx)))
            .into_any_element()
    }

    /// The Threats screen's, which have their own settings there.
    fn watchers(&self, cx: &Context<Self>) -> impl IntoElement {
        let config = self.shared.config(cx);
        type Set = fn(&mut crate::config::Config, bool);
        let watchers: [(_, _, _, Set); 2] = [
            (
                "Local Threats",
                "A hostile standing shows up in Local",
                &config.local_scan,
                |c, on| c.local_scan.enabled = on,
            ),
            (
                "Grid Scan",
                "The overview lists more than before",
                &config.grid_scan,
                |c, on| c.grid_scan.enabled = on,
            ),
        ];
        let rows = watchers.map(|(name, what, settings, set)| {
            let state = self.state.clone();
            let note = match settings.region {
                Some(_) => what.to_string(),
                None => format!("{what}. It has to be set up first."),
            };
            div()
                .py(size::S4)
                .child(
                    Checkbox::new(name)
                        .label(name)
                        .checked(settings.enabled)
                        .disabled(settings.region.is_none() && !settings.enabled)
                        .on_change(move |on, _, cx| {
                            state.update(cx, |s, cx| {
                                s.shared.edit(cx, move |c| set(c, on));
                            })
                        }),
                )
                .child(
                    div()
                        .pl(size::S24)
                        .child(Note::new(note, Tone::Secondary).dense()),
                )
        });
        Section::new("Threats")
            .subtitle("These watch the EVE clients' windows, with a desktop notification.")
            .action(
                Button::new("threats", "Open Threats")
                    .on_click(|_, _, cx| show_screen("Threats", cx)),
            )
            .children(rows)
    }

    /// The rules there are to start from.
    fn start_from(
        &self,
        title: &'static str,
        subtitle: &'static str,
        _cx: &Context<Self>,
    ) -> Section {
        let rows = presets().into_iter().enumerate().map(|(i, (name, rule))| {
            let state = self.state.clone();
            Button::new(("preset", i), name).on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.open(rule.clone(), true, cx));
            })
        });
        Section::new(title)
            .subtitle(subtitle)
            .child(ButtonRow::new().buttons(rows))
    }

    /// What keeps alerts from working.
    fn problem(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let config = self.shared.config(cx);
        if config.alerts.rules.is_empty() {
            let state = self.state.clone();
            let note =
                "No alert is on: nothing will tell you about intel, chat or your characters.";
            let offer = "Most useful: hostiles reported within 5 jumps of your characters, with a \
                         notification and a sound.";
            let add = Button::new("useful", "Add This Alert").on_click(move |_, _, cx| {
                state.update(cx, |s, cx| s.add_most_useful(cx));
            });
            // "New Alert" is, in the toolbar, next to "Undo".
            let alone = self.state.read(cx).removed.is_none();
            let add = if alone { add.primary() } else { add };
            return Some(
                column(size::S8)
                    .items_start()
                    .child(Note::new(note, Tone::Negative))
                    .child(Note::new(offer, Tone::Normal))
                    .child(add)
                    .into_any_element(),
            );
        }
        let intel = |r: &Rule| matches!(r.when, When::Intel(_));
        if config.alerts.active().any(intel) && config.intel.channels.is_empty() {
            let choose = Button::new("choose", "Choose Intel Channels")
                .on_click(|_, _, cx| show_screen("Intel", cx));
            let note = "Alerts about intel need the chat channels where it's reported.";
            return Some(
                column(size::S8)
                    .items_start()
                    .child(Note::new(note, Tone::Negative))
                    .child(choose)
                    .into_any_element(),
            );
        }
        None
    }
}

impl Render for AlertsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        if let Some(editor) = &self.editor {
            let start = div().size_full().track_focus(&self.start);
            return start.child(editor.clone());
        }
        let picking = self.state.read(cx).page == Page::New;
        let alerts = &self.shared.config(cx).alerts;
        let some = !alerts.rules.is_empty();
        let all_off = some && alerts.active().next().is_none();
        let show = |page: Page| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |s, cx| s.show(page.clone(), cx));
            }
        };
        let removed = self.state.read(cx).removed.is_some();
        let trouble = self.state.read(cx).trouble.clone();
        let toolbar = intel_rows::toolbar()
            .px(size::S24)
            .when(picking, |d| {
                d.child(Button::new("back", "Cancel").on_click(show(Page::Rules)))
            })
            .when(!picking, |d| {
                d.child(
                    Button::new("new", "New Alert")
                        .primary()
                        .on_click(show(Page::New)),
                )
            })
            .when(removed && !picking, |d| {
                let state = self.state.clone();
                d.child(Note::new("Alert removed.", Tone::Secondary)).child(
                    Button::new("undo", "Undo").on_click(move |_, _, cx| {
                        state.update(cx, |s, cx| s.undo_remove(cx));
                    }),
                )
            });
        // Here, for the checkbox just cleared to stay under the pointer.
        let toolbar = toolbar.when(all_off && !picking, |d| {
            d.child(Note::new(
                "No alert is on: nothing here will notify you.",
                Tone::Negative,
            ))
        });
        let toolbar = toolbar.children(trouble.map(|t| Note::new(t, Tone::Negative)));
        let body = if picking {
            column(size::SECTION_GAP)
                .px(size::S24)
                .py(size::S16)
                .child(self.start_from(
                    "New Alert",
                    "Pick what should set it off. You can change everything about it.",
                    cx,
                ))
                .into_any_element()
        } else {
            self.rules(window, cx)
        };
        div()
            .track_focus(&self.start)
            .flex()
            .flex_col()
            .size_full()
            .when(some || removed || picking, |d| {
                d.child(toolbar)
                    .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(div().size_full().child(body).overflow_y_scrollbar()),
            )
    }
}
