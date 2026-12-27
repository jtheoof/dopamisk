//! What mining sessions are called (`crate::mining::names`), in the settings:
//! a text, the parts to put in it, and how it looks.

use gpui::{
    div, prelude::*, App, Context, Entity, Focusable as _, IntoElement, Subscription, Window,
};

use super::Shared;
use crate::mining::names::{fill, tidy, Known, Part, USUAL};
use crate::panel::kit::{
    column, row, set_text, Button, InputEvent, InputState, Note, TextInput, Tone,
};
use crate::panel::theme::size;

/// Made up.
const SAMPLE: Known = Known {
    system: Some("HED-GP"),
    id: Some("ABC-123"),
    site: Some("Large Veldspar Deposit"),
    time: Some("18:04"),
};

pub struct SessionNames {
    shared: Shared,
    form: Entity<InputState>,
    /// What Dopamisk wrote in it: anything else was typed.
    filled: String,
    _typed: Subscription,
}

impl SessionNames {
    pub fn new(shared: &Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(
            &form,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.keep(cx);
                    this.fill(window, cx);
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        // What was typed counts as well if the page is left.
        cx.on_release(|this: &mut Self, cx| this.keep(cx)).detach();
        let mut names = SessionNames {
            shared: shared.clone(),
            form,
            filled: String::new(),
            _typed: typed,
        };
        names.fill(window, cx);
        names
    }

    fn fill(&mut self, window: &mut Window, cx: &mut App) {
        self.filled = self.shared.config(cx).mining.names.clone();
        set_text(&self.form, &self.filled, window, cx);
    }

    fn typed(&self, cx: &App) -> String {
        tidy(&self.form.read(cx).value())
    }

    /// What was typed. Nothing is the default.
    fn keep(&mut self, cx: &mut App) {
        let typed = self.typed(cx);
        if typed != self.filled {
            let form = if typed.is_empty() {
                USUAL.into()
            } else {
                typed
            };
            self.filled.clone_from(&form);
            self.shared
                .edit(cx, move |c| c.mining.names.clone_from(&form));
        }
    }

    /// It may have been changed elsewhere.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form.read(cx).focus_handle(cx).is_focused(window) {
            self.keep(cx);
            self.fill(window, cx);
        }
        cx.notify();
    }
}

impl Render for SessionNames {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.typed(cx);
        let form = if typed.is_empty() { USUAL } else { &typed };
        let without = Known { id: None, ..SAMPLE };
        let says = |known| fill(form, known).map_or_else(String::new, |title| title.text);
        let (whole, less) = (says(SAMPLE), says(without));
        let mut looks = vec![Note::new(whole.clone(), Tone::Normal)];
        if less != whole && !less.is_empty() {
            looks.push(Note::new(format!("Without an ID: {less}"), Tone::Secondary));
        }
        let parts = Part::ALL.into_iter().enumerate().map(|(i, part)| {
            let field = self.form.clone();
            Button::new(("part", i), part.braced())
                .small()
                .tip(part.help())
                .on_click(move |_, window, cx| {
                    field.update(cx, |f, cx| f.insert(part.braced(), window, cx));
                    window.focus(&field.read(cx).focus_handle(cx), cx);
                })
        });
        let reset = Button::new("usual-names", "Reset to Default")
            .disabled(form == USUAL)
            .on_click(cx.listener(|this, _, window, cx| {
                set_text(&this.form, USUAL, window, cx);
                this.keep(cx);
                cx.notify();
            }));
        column(size::S8)
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w(size::FIELD_MIN)
                            .child(TextInput::new(&self.form).accessibility_label("Session names")),
                    )
                    .child(reset),
            )
            .child(row().children(parts))
            .child(column(size::S2).children(looks))
    }
}
