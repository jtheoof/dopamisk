//! How sources at an address are drawn, wherever they're set up: the list of
//! them, and the form for one. What they do is in `panel::sources`.

use gpui::{
    div, prelude::*, App, ClickEvent, Div, Entity, Focusable as _, ScrollHandle, SharedString,
    Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use crate::panel::kit::{
    column, icons, row, Button, ButtonRow, FormRow, InputState, Note, Spinner, TextInput, Tone,
    Truncated,
};
use crate::panel::sources::Setup;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Rgb;
use crate::source::address::BadAddress;

/// A frame around a list.
pub fn framed(border: Rgb, fill: Rgb) -> Div {
    div()
        .flex()
        .flex_col()
        .px(size::S8)
        .py(size::S4)
        .border_1()
        .border_color(color(border))
        .bg(color(fill))
}

/// A source in the list of them.
pub struct Listed<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// What kind of source it is, if that's worth showing.
    pub icon: Option<Icon>,
    pub paused: bool,
    /// How it's doing, a line each.
    pub says: Vec<(String, Tone)>,
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What its buttons do.
pub struct Does {
    pub pause: Click,
    pub edit: Click,
    pub remove: Click,
    /// What would make it work again, if there's something to do: unlock
    /// the keyring, say.
    pub fix: Option<(SharedString, Click)>,
}

pub fn listed(source: Listed, does: Does, window: &Window, cx: &App) -> Div {
    let t = tokens(window, cx);
    let Listed {
        id,
        name,
        paused,
        icon,
        ..
    } = source;
    let says = source.says.into_iter();
    let says = says.map(|(says, tone)| Note::new(says, tone).dense());
    let button = |what: &str| gpui::ElementId::Name(format!("{what}-{id}").into());
    let label = if paused { "Resume" } else { "Pause" };
    let buttons = ButtonRow::new()
        .button(
            Button::new(button("pause"), label)
                // Edit and Remove stay where they are.
                .room_for("Resume")
                .accessibility_label(format!("{label} {name}"))
                .on_click(does.pause),
        )
        .button(
            Button::icon_only(button("edit"), icons::EDIT, format!("Edit {name}"))
                .on_click(does.edit),
        )
        .button(
            Button::icon_only(button("remove"), icons::REMOVE, format!("Remove {name}"))
                .on_click(does.remove),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(size::S8)
        .py(size::S4)
        .min_h(size::FORM_ROW)
        .child(
            column(size::S2)
                .flex_1()
                .min_w(size::FIELD_MIN)
                .child(
                    row()
                        .flex_nowrap()
                        .gap(size::S4)
                        .text_size(text::DETAIL)
                        .text_color(color(t.text_strong))
                        .children(icon.map(|icon| {
                            let icon = icon.size(size::ICON).text_color(color(t.text_secondary));
                            div().flex_none().child(icon)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Truncated::new(button("name"), name.to_string())),
                        ),
                )
                .children(says)
                .children(does.fix.map(|(label, fix)| {
                    row().child(Button::new(button("fix"), label).on_click(fix))
                })),
        )
        .child(buttons)
}

/// What's wrong with the address in `field`, but not while it's still being
/// typed.
pub fn wrong(
    field: &Entity<InputState>,
    typed: &str,
    address: Result<(), BadAddress>,
    window: &Window,
    cx: &App,
) -> Option<Note> {
    let typing = field.read(cx).focus_handle(cx).is_focused(window);
    let host = typed.rsplit_once('.');
    let typing = typing && host.is_none_or(|(_, end)| end.trim().len() < 2);
    let bad = address.err()?;
    let say = !typed.trim().is_empty() && !typing;
    say.then(|| Note::new(bad.to_string(), Tone::Negative))
}

pub fn address_row(field: &Entity<InputState>) -> FormRow {
    FormRow::new("Address").child(
        field_box().child(
            TextInput::new(field)
                .accessibility_label("Address")
                .placeholder("https://"),
        ),
    )
}

/// `default`: what it's called without a name.
pub fn name_row(field: &Entity<InputState>, default: String) -> FormRow {
    let placeholder = match default.is_empty() {
        true => "As you call it".to_string(),
        false => default,
    };
    FormRow::new("Name").child(
        field_box().child(
            TextInput::new(field)
                .accessibility_label("Name")
                .placeholder(placeholder),
        ),
    )
}

/// Room for a field in a row, which may end with something beside it.
pub fn field_box() -> Div {
    div().flex_1().min_w(size::FIELD_MIN)
}

/// The key, and a button that asks `address` with it.
pub fn key_row(
    field: &Entity<InputState>,
    setup: &Setup,
    address: Option<&reqwest::Url>,
    check: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> FormRow {
    let placeholder = match setup.may_have_key(address) {
        true => "The one in the keyring",
        false => "If it needs one",
    };
    let check = Button::new("check-address", "Check")
        .disabled(address.is_none() || setup.busy_shown)
        .on_click(check);
    FormRow::new("Key")
        .child(
            div().flex_1().min_w(size::FIELD_MIN).child(
                TextInput::new(field)
                    .accessibility_label("Key")
                    .placeholder(placeholder),
            ),
        )
        .child(check)
}

pub fn spinning(says: &'static str) -> Div {
    let spinner = row().flex_nowrap().child(Spinner::new());
    spinner.child(Note::new(says, Tone::Normal))
}

/// What the form waits for, if that takes a while. `changing`: a key is, of
/// this form or one that was given up.
pub fn waits(setup: &Setup, changing: bool) -> Option<Div> {
    match setup.busy {
        None if changing => Some(spinning("Waiting for the keyring…")),
        busy => busy.filter(|_| setup.busy_shown).map(spinning),
    }
}

/// A page that scrolls in a screen that fills its room.
pub fn scrolling(id: &'static str, scroll: &ScrollHandle, page: impl IntoElement) -> Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(page),
        )
        .vertical_scrollbar(scroll)
}

/// A form over its buttons, which stay in sight however long it is.
pub fn over_buttons(form: Div, buttons: ButtonRow, window: &Window, cx: &App) -> Div {
    let t = tokens(window, cx);
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(form)
        .child(div().flex_none().h(size::LINE).bg(color(t.divider)))
        .child(
            row()
                .flex_none()
                .justify_end()
                .px(size::S12)
                .py(size::S8)
                .bg(color(t.surface_header))
                .child(buttons),
        )
}
