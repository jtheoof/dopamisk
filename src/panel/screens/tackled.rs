//! What each place that tells of a tackle has: the two texts to copy, and
//! with the intel of a system a line over them, which says who's held, or
//! was. The alert's card is in `alerts::tackled`.

use gpui::{div, prelude::*, AnyElement, App, Div, Role, Window};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::intel_card::line;
use super::Shared;
use crate::intel::positions::now;
use crate::panel::kit::{frame, icons, Button, ButtonRow, Truncated};
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::tackled::held::Held;
use crate::tackled::message::To;

/// At most so many of a system: more of mine in one are held at once only in
/// a fleet that knows.
pub const MOST: usize = 2;
/// How high each is on the map's card.
pub const HIGH: f32 = 64.;

/// The one that copies `to`, and says that it did for a moment. `icon`: with
/// room for one.
fn copy(held: &Held, to: To, icon: bool, shared: &Shared, cx: &App) -> Button {
    let (id, label, paste) = match to {
        To::Fleet => ("fleet", "Copy for Fleet", "Paste it in fleet chat"),
        To::Discord => ("discord", "Copy for Discord", "Paste it in Discord"),
    };
    let is_copied = shared.tackled.read(cx).is_copied(held.pilot(), to);
    let (tackled, of) = (shared.tackled.clone(), held.clone());
    let id = format!("copy-{id}-{}", held.pilot());
    let says = if is_copied { "Copied" } else { label };
    Button::new(gpui::ElementId::Name(id.into()), says)
        .room_for(label)
        .when(icon, |b| {
            b.icon(if is_copied { icons::CLEAR } else { icons::COPY })
        })
        .accessibility_label(format!("{says}: {}", held.pilot()))
        .tip(paste)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            tackled.update(cx, |t, cx| t.copy(&of, to, cx));
        })
}

/// The buttons that copy, with the names of the other texts for Discord under
/// them once they're asked for. Without another there's nothing to ask for.
pub struct Copies {
    pub buttons: ButtonRow,
    pub others: Option<Div>,
}

pub fn copies(held: &Held, first: bool, shared: &Shared, cx: &App) -> Copies {
    let tackled = shared.tackled.read(cx);
    let has_others = tackled.others(cx).len() > 0;
    let is_listed = has_others && tackled.is_listed(held.pilot());
    let fleet = copy(held, To::Fleet, !has_others, shared, cx);
    let mut buttons = ButtonRow::new()
        .button(if first { fleet.primary() } else { fleet })
        .button(copy(held, To::Discord, !has_others, shared, cx));
    if has_others {
        let (tackled, pilot) = (shared.tackled.clone(), held.pilot().to_string());
        let id = gpui::ElementId::Name(format!("others-{pilot}").into());
        buttons = buttons.button(
            Button::icon_only(id, icons::MOVE_DOWN, "Other Texts for Discord")
                .tip("Other Texts for Discord")
                .expanded(is_listed)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    tackled.update(cx, |t, cx| t.list(&pilot, cx));
                }),
        );
    }
    Copies {
        buttons,
        others: is_listed.then(|| others(held, shared, cx)),
    }
}

/// How high the names are, if they're listed.
pub fn others_high(held: &Held, shared: &Shared, cx: &App) -> f32 {
    let tackled = shared.tackled.read(cx);
    let others = tackled.others(cx).len();
    match others > 0 && tackled.is_listed(held.pilot()) {
        true => (others + 1) as f32 * f32::from(size::POPUP_ROW),
        false => 0.0,
    }
}

fn others(held: &Held, shared: &Shared, cx: &App) -> Div {
    let item = |id: String, icon, says: String, does: Box<dyn Fn(&mut App)>| TextRow {
        id: gpui::ElementId::Name(id.into()),
        icon,
        says,
        does,
    };
    let pilot = held.pilot();
    let names = shared.tackled.read(cx).others(cx).enumerate();
    let names = names.map(|(i, name)| {
        let (tackled, of) = (shared.tackled.clone(), held.clone());
        let copies = move |cx: &mut App| tackled.update(cx, |t, cx| t.copy_other(&of, i, cx));
        let id = format!("other-{i}-{pilot}");
        item(id, icons::COPY, name.to_string(), Box::new(copies))
    });
    let (tackled, of) = (shared.tackled.clone(), pilot.to_string());
    let edit = move |cx: &mut App| {
        tackled.update(cx, |t, cx| t.list(&of, cx));
        panel_bridge::request(UiRequest::EditTackled);
    };
    let id = format!("edit-{pilot}");
    let edit = item(id, icons::EDIT, "Edit Texts".into(), Box::new(edit));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .children(names)
        .child(edit)
}

/// One of the names under the buttons: clicked, or pressed from the keyboard.
#[derive(IntoElement)]
struct TextRow {
    id: gpui::ElementId,
    icon: IconName,
    says: String,
    does: Box<dyn Fn(&mut App)>,
}

impl RenderOnce for TextRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        });
        let focus = focus.read(cx).clone();
        let keys = frame::KeyPress::new(&self.id, &focus, window, cx);
        let ring =
            frame::shows_ring(&focus, window).then(|| frame::edge_ring(color(t.border_primary)));
        let does = self.does;
        keys.listen(line().id(self.id).track_focus(&focus))
            .w_full()
            .relative()
            .role(Role::Button)
            .aria_label(self.says.clone())
            .cursor_pointer()
            .hover(|s| s.bg(color(t.hover)))
            .active(|s| s.bg(color(t.pressed)))
            .when(keys.down, |d| d.bg(color(t.pressed)))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                does(cx);
            })
            .child(
                Icon::new(self.icon)
                    .size(size::ICON_SMALL)
                    .text_color(color(t.text)),
            )
            .child(div().min_w_0().truncate().child(self.says))
            .children(ring)
    }
}

/// Those a player held in a system lately, each with its buttons.
pub fn lately(system: usize, shared: &Shared, t: &Tokens, cx: &App) -> Vec<AnyElement> {
    let held = shared.tackled.read(cx).lately(system);
    let held = held.iter().take(MOST);
    held.map(|held| {
        let copies = copies(held, false, shared, cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(says(held, t))
            .child(div().px(size::S8).child(copies.buttons))
            .children(copies.others)
            .into_any_element()
    })
    .collect()
}

/// "Mia Hart held by Rook Dane", and since when, or how long ago it was.
fn says(held: &Held, t: &Tokens) -> Div {
    let now = now();
    let is_live = held.is_live(now);
    let name = |what: &'static str, name: &str| {
        let id = gpui::ElementId::Name(format!("{what}-{}", held.pilot()).into());
        div()
            .min_w_0()
            .text_color(color(t.text_strong))
            .child(Truncated::new(id, name.to_string()))
    };
    let (word, ink) = match is_live {
        true => ("held by", t.alarm),
        false => ("scrambled by", t.text_secondary),
    };
    line()
        .child(name("held", held.pilot()))
        .child(div().flex_none().text_color(color(ink)).child(word))
        .child(name("holder", &held.holder().name))
        .child(
            div()
                .flex_none()
                .ml_auto()
                .pl(size::S4)
                .text_color(color(t.text_secondary))
                .child(held.when_about(now)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_as_high_as_the_map_takes_it_for() {
        let high = size::POPUP_ROW + size::FORM_ROW;
        assert_eq!(f32::from(high), HIGH);
    }
}
