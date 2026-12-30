//! What a notification's card shows once it's clicked, and a row of the
//! Intel window's: all that was said, what's known of it, and what can be
//! done about it.
//!
//! What was said is a stranger's: it's drawn as plain text, never as links.
//! What a button opens is made from numbers alone.

use gpui::{div, prelude::*, App, Div, SharedString, Window};

use crate::eve_data;
use crate::intel::positions::now;
use crate::notifications::{Notification, Origin};
use crate::panel::intel_sources::mark;
use crate::panel::kit::{column, icons, Button, ButtonRow};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel_bridge::{self, UiRequest};

/// What was said, and the rest of what's known. `has_rows`: who and what is
/// there is above it already.
pub fn details(note: &Notification, has_rows: bool, window: &Window, cx: &App) -> Div {
    let t = tokens(window, cx);
    let rows = note.details(now()).into_iter().map(|(label, value)| {
        div()
            .flex()
            .gap(size::S8)
            .text_size(text::DETAIL)
            .child(
                div()
                    .flex_none()
                    .w(size::NOTE_LABEL)
                    .text_color(color(t.text_secondary))
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(t.text))
                    .child(value),
            )
    });
    let repeats = has_rows && note.origin == Origin::Local;
    let said = Some(note.said()).filter(|said| !repeats && !said.is_empty());
    let said = said.map(SharedString::from);
    column(size::S8)
        .children(said.map(|said| {
            div()
                .text_size(text::BODY)
                .text_color(color(t.text))
                .child(said)
        }))
        .child(column(size::S2).children(rows))
}

/// What can be done about it, if anything. `edit`: what leads to its alert.
pub fn actions(
    note: &Notification,
    edit: UiRequest,
    shared: &Shared,
    cx: &App,
) -> Option<ButtonRow> {
    let mut buttons = Vec::new();
    let on_map = |id: &u32| {
        let systems = &eve_data::universe().systems;
        systems.iter().any(|s| s.id == *id && s.map.is_some())
    };
    if let Some(system) = note.system.filter(on_map) {
        let show = Button::new("map", "Show on Map").on_click(move |_, _, _| {
            panel_bridge::request(UiRequest::ShowOnMap(Some(system)));
        });
        buttons.push(show.icon(icons::MAP));
    }
    if note.eve.len() > 1 {
        // It only counts them.
        let open = Button::new("notifications", "Open Notifications").on_click(|_, _, _| {
            panel_bridge::request(UiRequest::ShowNotifications);
        });
        buttons.push(open.icon(icons::NOTIFICATIONS));
    }
    if let Some(kill) = note.kill {
        let open = Button::new("kill", "Open on zKillboard").on_click(move |_, _, cx| {
            cx.open_url(&format!("https://zkillboard.com/kill/{kill}/"));
        });
        buttons.push(open.icon(icons::zkillboard()));
    }
    if let Some(website) = note.website.as_deref().map(mark) {
        let again = Button::new("log-in", "Log In Again").on_click(move |_, _, _| {
            panel_bridge::request(UiRequest::LogInAgain(website));
        });
        buttons.push(again);
    }
    if shared.config(cx).alerts.rule_for(&note.because).is_some() {
        let edit = Button::new("edit", "Edit Alert").on_click(move |_, _, _| {
            panel_bridge::request(edit);
        });
        buttons.push(edit.icon(icons::EDIT));
    }
    (!buttons.is_empty()).then(|| ButtonRow::new().buttons(buttons))
}
