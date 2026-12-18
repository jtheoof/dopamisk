//! The list of rules, each a sentence, in their groups; the Threats
//! screen's watchers beside them; and what a new rule can start from.

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, IntoElement, Render, Subscription, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::draft::presets;
use super::editor::Editor;
use super::{Alerts, Page};
use crate::alerts::rules::{Rule, When};
use crate::panel::app::show_screen;
use crate::panel::kit::{
    column, icons, Button, ButtonRow, Checkbox, FormRow, Note, Section, Slider, SliderEvent,
    SliderState, Tone,
};
use crate::panel::screens::{intel_rows, Shared};
use crate::panel::theme::{color, size, text, tokens};

pub struct AlertsView {
    state: Entity<Alerts>,
    shared: Shared,
    /// The form, while it's open.
    editor: Option<Entity<Editor>>,
    volume: Entity<SliderState>,
    _subs: Vec<Subscription>,
}

impl AlertsView {
    pub(super) fn new(
        state: Entity<Alerts>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let volume = shared.config(cx).alerts.volume;
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(5.)
                .default_value(f32::from(volume))
        });
        let subs = vec![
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
        let volume = f32::from(self.shared.config(cx).alerts.volume);
        self.volume.update(cx, |s, cx| {
            if s.value().end().round() != volume {
                s.set_value(volume, window, cx);
            }
        });
        cx.notify();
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
        let mut page = column(size::SECTION_GAP)
            .px(size::S24)
            .py(size::S16)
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
        page.child(self.watchers(cx))
            .child(
                Section::new("Sound")
                    .child(FormRow::new("Volume").child(Slider::new(&self.volume, "Volume"))),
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
