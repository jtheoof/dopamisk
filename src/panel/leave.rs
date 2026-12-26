//! What's asked before Settings closes, or Dopamisk quits, while a page has
//! changes to EVE's files that aren't saved (docs/design.md, Dialog).

use gpui::{div, prelude::*, Context, Entity, FocusHandle, IntoElement, Render, Window};
use gpui_component::FocusTrapElement as _;

use super::app::Panel;
use super::kit::{column, Button, ButtonRow, Note, Spinner, Tone};
use super::screens::Unsaved;
use super::theme::{color, size, text, tokens};

/// The question, over all of Settings.
pub struct Leave {
    panel: Entity<Panel>,
    unsaved: Unsaved,
    /// The tab they're on.
    screen: usize,
    /// Dopamisk quits after it: else only the window closes.
    pub quits: bool,
    saving: bool,
    focus: FocusHandle,
    /// What had the keyboard.
    before: Option<FocusHandle>,
    _subs: Vec<gpui::Subscription>,
}

impl Leave {
    pub fn new(
        panel: Entity<Panel>,
        unsaved: Unsaved,
        screen: usize,
        quits: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        unsaved.files.update(cx, |f, cx| f.asked(true, cx));
        let focus = cx.focus_handle();
        let before = window.focused(cx);
        focus.focus(window, cx);
        let subs = vec![
            // How many clients run.
            cx.observe(&unsaved.files, |_, _, cx| cx.notify()),
            cx.on_release(|this, cx| this.unsaved.files.update(cx, |f, cx| f.asked(false, cx))),
        ];
        Leave {
            panel,
            unsaved,
            screen,
            quits,
            saving: false,
            focus,
            before,
            _subs: subs,
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        if let Some(before) = &self.before {
            before.focus(window, cx);
        }
        self.panel.update(cx, |p, cx| p.stay(None, cx));
    }

    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let quits = self.quits;
        self.unsaved.discard(cx);
        self.panel.update(cx, |p, cx| p.leave(quits, window, cx));
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = true;
        cx.notify();
        let saved = self.unsaved.save(cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (quits, screen) = (this.quits, this.screen);
                // What was saved, and its Undo, are there the next time
                // Settings opens.
                this.panel.update(cx, |p, cx| match saved {
                    true => p.leave(quits, window, cx),
                    // The tab says why.
                    false => p.stay(Some(screen), cx),
                });
            });
        })
        .detach();
    }
}

impl Render for Leave {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let files = self.unsaved.files.read(cx);
        let running = (files.clients > 0 && !self.saving).then(|| {
            let say = format!(
                "Close every EVE client to save them ({} running).",
                files.clients
            );
            Note::new(say, Tone::Negative)
        });
        let can = files.can_write() && !self.saving;
        let lines = (self.unsaved.pages.iter())
            .map(|(title, says)| Note::new(format!("{title}: {says}"), Tone::Normal).dense());
        let buttons = ButtonRow::new()
            .button(
                Button::new("save-all", "Save All")
                    .primary()
                    .disabled(!can)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .button(
                Button::new("discard", "Discard")
                    .disabled(self.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .button(
                Button::new("cancel", "Cancel")
                    .disabled(self.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
            );
        let buttons = match self.saving {
            true => buttons.trailing(Spinner::new()),
            false => buttons,
        };
        let dialog = column(size::S12)
            .w(size::DIALOG)
            .max_w_full()
            .p(size::S16)
            .bg(color(t.surface_popup))
            .border(size::LINE)
            .border_color(color(t.border_popup))
            .child(
                div()
                    .text_size(text::HEADER)
                    .text_color(color(t.text_strong))
                    .child("Save Your Changes?"),
            )
            .child(Note::new("They aren't in EVE's settings yet:", Tone::Normal).dense())
            .child(column(size::S4).pl(size::S12).children(lines))
            .child(
                Note::new(
                    "Every settings profile is backed up first.",
                    Tone::Secondary,
                )
                .dense(),
            )
            .children(running)
            .child(buttons)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.cancel(window, cx);
                }
            }))
            .focus_trap("leave", &self.focus);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(size::S16)
            .bg(color(t.surface).opacity(DIMMED))
            .child(dialog)
    }
}

/// How much the window under it is covered.
const DIMMED: f32 = 0.7;
