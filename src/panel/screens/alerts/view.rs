//! The list of rules, each a sentence, in their groups; the Threats
//! screen's watchers beside them; and what a new rule can start from.

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, IntoElement, Render, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::draft::presets;
use super::editor::{durations, filling, line, Editor};
use super::{Alerts, Page};
use crate::alerts::rules::{unread_because, PopupSettings, Rule, Spot, When};
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, icons, Button, ButtonRow, Checkbox, Choice, Choices, Dropdown, Note, Section, Slider,
    SliderEvent, SliderState, Tone,
};
use crate::panel::layer;
use crate::panel::screens::{intel_rows, Shared};
use crate::panel::theme::{color, size, text, tokens};

/// How far from an edge the notifications can be.
const FARTHEST: f32 = 1000.;
/// How long they can stay, in seconds.
const STAYS: [u32; 6] = [3, 5, 10, 20, 30, 60];

pub struct AlertsView {
    state: Entity<Alerts>,
    shared: Shared,
    /// The form, while it's open.
    editor: Option<Entity<Editor>>,
    volume: Entity<SliderState>,
    /// How far the notifications are from the edges.
    side: Entity<SliderState>,
    edge: Entity<SliderState>,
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
        let alerts = shared.config(cx).alerts.clone();
        let mut slider = |max: f32, step: f32, value: f32| {
            cx.new(|_| {
                let slider = SliderState::new().min(0.).max(max).step(step);
                slider.default_value(value)
            })
        };
        let volume = slider(100., 5., f32::from(alerts.volume));
        let side = slider(FARTHEST, 10., alerts.popup.side as f32);
        let edge = slider(FARTHEST, 10., alerts.popup.edge as f32);
        let (screen, pick_screen) = Choices::new(window, cx, |this: &mut Self, screen, _, cx| {
            this.place(cx, move |p| p.screen.clone_from(&screen));
        });
        let (spot, pick_spot) = Choices::new(window, cx, |this: &mut Self, spot, _, cx| {
            this.place(cx, move |p| p.spot = spot);
        });
        let (stays, pick_stays) = Choices::new(window, cx, |this: &mut Self, secs, _, cx| {
            this.state
                .update(cx, |s, cx| s.set_popup(move |p| p.secs = secs, cx));
        });
        let subs = vec![
            pick_screen,
            pick_spot,
            pick_stays,
            cx.subscribe(&side, |this, _, ev: &SliderEvent, cx| {
                if let SliderEvent::Release(v) = ev {
                    let side = v.end().round().max(0.) as u32;
                    this.place(cx, move |p| p.side = side);
                }
            }),
            cx.subscribe(&edge, |this, _, ev: &SliderEvent, cx| {
                if let SliderEvent::Release(v) = ev {
                    let edge = v.end().round().max(0.) as u32;
                    this.place(cx, move |p| p.edge = edge);
                }
            }),
            cx.observe_in(&layer::screens(cx), window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe_in(&shared.store, window, |this, _, window, cx| {
                this.sync(window, cx)
            }),
            cx.subscribe(&volume, |this, _, ev: &SliderEvent, cx| {
                if let SliderEvent::Change(v) = ev {
                    let volume = v.end().round().clamp(0., 100.) as u8;
                    this.state.update(cx, |s, cx| s.set_volume(volume, cx));
                }
            }),
        ];
        let mut view = AlertsView {
            state,
            shared: shared.clone(),
            editor: None,
            volume,
            side,
            edge,
            screen,
            spot,
            stays,
            _subs: subs,
        };
        view.sync(window, cx);
        view
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        for (slider, value) in [
            (&self.volume, f32::from(alerts.volume)),
            (&self.side, alerts.popup.side as f32),
            (&self.edge, alerts.popup.edge as f32),
        ] {
            slider.update(cx, |s, cx| {
                if s.value().end().round() != value {
                    s.set_value(value, window, cx);
                }
            });
        }
        let popup = &alerts.popup;
        let mut screens = vec![Choice::new(None, "The First One")];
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
            s.set_popup(set, cx);
            s.show_sample(cx);
        });
    }

    /// Where the notifications over the game are.
    fn notifications(&self, narrow: bool, cx: &Context<Self>) -> Section {
        let section = Section::new("Notifications over the Game");
        if layer::screens(cx).read(cx).supported() == Some(false) {
            return section.child(Note::new(
                "This desktop can't show them over the game, so desktop notifications are sent \
                 instead.",
                Tone::Secondary,
            ));
        }
        let centered = self.shared.config(cx).alerts.popup.spot.is_centered();
        let state = self.state.clone();
        section
            .subtitle("They never take the keyboard from the game. A click dismisses one.")
            .child(line("Monitor", narrow).child(filling(Dropdown::new(&self.screen))))
            .child(line("Place", narrow).child(filling(Dropdown::new(&self.spot))))
            .when(!centered, |s| {
                let slider = Slider::new(&self.side, "Distance from the Side");
                s.child(line("Distance from the Side", narrow).child(filling(slider)))
            })
            .child(
                line("Distance from the Edge", narrow)
                    .child(filling(Slider::new(&self.edge, "Distance from the Edge"))),
            )
            .child(line("Stays For", narrow).child(filling(Dropdown::new(&self.stays))))
            .child(
                ButtonRow::new().button(Button::new("sample", "Show One").on_click(
                    move |_, _, cx| {
                        state.update(cx, |s, cx| s.show_sample(cx));
                    },
                )),
            )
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
            (t.text_disabled_label, t.text_disabled_label)
        } else {
            (t.text_strong, t.text_secondary)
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
                    .child(rule.then()),
            );
        let buttons = ButtonRow::new()
            .button(
                Button::icon_only(("try", index), icons::TRY, "Try")
                    .tip("Try its notification and sound")
                    .on_click(act(|s, rule, cx| s.try_rule(&rule, cx))),
            )
            .button(
                Button::icon_only(("edit", index), icons::EDIT, "Edit")
                    .tip("Edit")
                    .on_click(act(|s, rule, cx| s.open(rule, false, cx))),
            )
            .button(
                Button::icon_only(("remove", index), icons::REMOVE, "Remove")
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
                "Start With an Alert",
                "Pick what should set it off. You can change everything about it.",
                cx,
            ));
        } else {
            page = page.child(list);
        }
        let narrow = window.viewport_size().width < size::NARROW;
        page.child(self.watchers(cx))
            .child(self.notifications(narrow, cx))
            .child(
                Section::new("Sound").child(
                    line("Volume", narrow).child(filling(Slider::new(&self.volume, "Volume"))),
                ),
            )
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
                .flex()
                .items_start()
                .gap(size::S8)
                .py(size::S4)
                .child(
                    column(size::S2)
                        .flex_1()
                        .min_w_0()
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
                        ),
                )
                .child(
                    Button::new(("set-up", name.len()), "Set Up")
                        .accessibility_label(format!("Set Up {name}"))
                        .on_click(|_, _, cx| show_screen("Threats", cx)),
                )
        });
        Section::new("Threats")
            .subtitle("These watch the EVE clients' windows, with a desktop notification.")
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
        Section::new(title).subtitle(subtitle).child(
            div()
                .flex()
                .flex_wrap()
                .gap(size::S8)
                .pt(size::S8)
                .children(rows),
        )
    }

    /// What keeps alerts from working.
    fn problem(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let config = self.shared.config(cx);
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
            return div().size_full().child(editor.clone());
        }
        let picking = self.state.read(cx).page == Page::New;
        let some = !self.shared.config(cx).alerts.rules.is_empty();
        let show = |page: Page| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |s, cx| s.show(page.clone(), cx));
            }
        };
        let removed = self.state.read(cx).removed.is_some();
        let toolbar = intel_rows::toolbar()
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
