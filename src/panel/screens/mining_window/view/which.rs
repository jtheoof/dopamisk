//! The line under the tabs when a Probe Scanner copy came and nobody knows
//! where from: which system it's of.

use gpui::{div, prelude::*, App, Context, Div, Entity, Subscription, Window};

use super::MiningWindowView;
use crate::eve_data::universe;
use crate::panel::kit::{set_text, Button, InputEvent, InputState, Note, TextInput, Tone};
use crate::panel::mining::in_words;
use crate::panel::theme::{color, size, tokens};

/// The field of the system's name.
pub(super) fn field(
    window: &mut Window,
    cx: &mut Context<MiningWindowView>,
) -> (Entity<InputState>, Subscription) {
    let field = cx.new(|cx| InputState::new(window, cx));
    let typed = cx.subscribe_in(&field, window, |this, _, ev, window, cx| match ev {
        InputEvent::PressEnter { .. } => this.use_system(window, cx),
        _ => cx.notify(),
    });
    (field, typed)
}

impl MiningWindowView {
    /// The scan is of the system that was typed.
    fn use_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.system.read(cx).value();
        let Some(system) = universe().find(&typed) else {
            return;
        };
        self.shared.mining.update(cx, |m, cx| {
            if let Some(scan) = m.asking.take() {
                m.scanned(scan, system, cx);
            }
        });
        set_text(&self.system, "", window, cx);
    }

    pub(super) fn which_line(
        &self,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = tokens(window, cx);
        let sites = in_words(self.shown.which?);
        let typed = self.system.read(cx).value();
        let known = universe().find(&typed).is_some();
        let wrong = !known && typed.trim().len() > 2;
        let mining = self.shared.mining.clone();
        let ask = format!(
            "Which system is this scan of? {sites}, and it isn't known where it was copied."
        );
        let words = div()
            .flex_1()
            .min_w_0()
            .when(narrow, |d| d.flex_none().w_full())
            .child(Note::new(ask, Tone::Normal).dense())
            .when(wrong, |d| {
                d.child(Note::new("No system has this name.", Tone::Negative).dense())
            });
        let field = TextInput::new(&self.system)
            .accessibility_label("System")
            .placeholder("Whole name");
        let field = div().w(size::MAP_SEARCH).child(field);
        let edge = div().absolute().left_0().top_0().bottom_0().w(size::S2);
        Some(
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .min_h(size::FORM_ROW)
                .px(size::S12)
                .py(size::S4)
                .when(narrow, |d| d.flex_wrap())
                .border_t_1()
                .border_color(color(t.divider))
                .child(edge.bg(color(t.act_on)))
                .child(words)
                .child(field)
                .child(
                    Button::new("use-system", "Use")
                        .disabled(!known)
                        .on_click(cx.listener(|this, _, window, cx| this.use_system(window, cx))),
                )
                .child(Button::new("drop-scan", "Don't Use").on_click(
                    move |_, _, cx: &mut App| mining.update(cx, |m, cx| m.drop_scan(cx)),
                )),
        )
    }
}
