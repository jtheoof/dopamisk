//! Button (docs/design.md, Button): 32 px high, outlined over a faint
//! tint, the bottom-right corner cut, the label in `text`. Primary: the
//! accent outline and fill, one per dialog at most. Disabled: outline and
//! label in `text-disabled`, no fill. Hand cursor; Space and Enter press
//! it; a 1 px accent ring outside it shows keyboard focus (hover only
//! changes the fill). Buttons side by side go in a [`ButtonRow`], which
//! cuts only the outer corners, as the client does.
//!
//! Our own rather than GPUI Kit's, whose button sets the arrow cursor
//! and can't be restyled to this. Behaviour (focus, keys, accessibility)
//! comes from gpui-base's unstyled button.

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, ElementId, FocusHandle, IntoElement, RenderOnce,
    SharedString, Window,
};
use gpui_component::Icon;

use super::frame::{self, Cut, KeyPress};
use super::Tip;
use crate::panel::theme::{color, size, text, tokens};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Secondary,
    Primary,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    kind: Kind,
    disabled: bool,
    selected: bool,
    tip: Option<SharedString>,
    tall: bool,
    icon_only: bool,
    bare: bool,
    small: bool,
    room_for: Option<SharedString>,
    cut: Cut,
    accessibility_label: Option<SharedString>,
    toggled: Option<bool>,
    expanded: Option<bool>,
    focus: Option<FocusHandle>,
    on_click: Option<OnClick>,
}

impl Button {
    /// A secondary button; `label` in Title Case, saying what happens.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Button {
            id: id.into(),
            label: label.into(),
            icon: None,
            kind: Kind::Secondary,
            disabled: false,
            selected: false,
            tip: None,
            tall: false,
            icon_only: false,
            bare: false,
            small: false,
            room_for: None,
            cut: Cut::BottomRight,
            accessibility_label: None,
            toggled: None,
            expanded: None,
            focus: None,
            on_click: None,
        }
    }

    /// A square button showing only `icon`, for row actions where a
    /// label won't fit (Move Up, Remove). `label`, in Title Case, is its
    /// tooltip and what a screen reader says, unless it's given others.
    pub fn icon_only(
        id: impl Into<ElementId>,
        icon: impl Into<Icon>,
        label: impl Into<SharedString>,
    ) -> Self {
        let mut b = Button::new(id, label).icon(icon);
        b.icon_only = true;
        b
    }

    /// An icon alone, bigger and with no outline or fill until it's pointed
    /// at: the client's buttons over the map.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// As high as a row, for an icon in a table's header.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// The primary action (one per dialog at most).
    pub fn primary(mut self) -> Self {
        self.kind = Kind::Primary;
        self
    }

    /// What it shows is on: for a button that shows or hides something.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The same, for one that stays pressed: a screen reader says which it is.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.toggled = Some(pressed);
        self.selected(pressed)
    }

    /// Whether what it opens is open, for a screen reader.
    pub fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    /// A tooltip, for what the label doesn't say.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 40 px high, for the window's action bar.
    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    /// As wide as with this label, for one that changes: the buttons beside
    /// it stay where they are.
    pub fn room_for(mut self, label: impl Into<SharedString>) -> Self {
        self.room_for = Some(label.into());
        self
    }

    /// Which bottom corners are cut (a [`ButtonRow`] sets it).
    pub fn cut(mut self, cut: Cut) -> Self {
        self.cut = cut;
        self
    }

    /// What a screen reader says, when the label alone isn't clear
    /// ("Remove Mira Testpilot" for a chip showing the name).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// An icon left of the label.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// With a focus of the screen's own, to put the keyboard on it.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let tip = self.tip.or(self.icon_only.then(|| self.label.clone()));
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let ring = !self.disabled && frame::shows_ring(&focus, window);
        let (inside, hover, border, label) = match (self.disabled, self.kind) {
            (true, _) if self.bare => (None, None, None, t.text_disabled),
            // A window's `⋮` while its menu is open.
            (false, _) if self.bare && self.selected => {
                (Some(t.selected), Some(t.hover), None, t.text_strong)
            }
            (false, _) if self.bare => (None, Some(t.hover), None, t.text_secondary),
            (true, _) => (None, None, Some(t.text_disabled), t.text_disabled),
            (false, Kind::Primary) => (
                Some(t.primary_fill),
                Some(t.primary_hover),
                Some(t.border_primary),
                t.text_strong,
            ),
            (false, Kind::Secondary) if self.selected => (
                Some(t.selected),
                Some(t.hover),
                Some(t.border_primary),
                t.text_strong,
            ),
            (false, Kind::Secondary) => (
                Some(t.control_fill),
                Some(t.hover),
                Some(t.border_control),
                t.text,
            ),
        };
        let disabled = self.disabled;
        let cut = self.cut;
        let (icon_only, bare) = (self.icon_only, self.bare);
        let icon_size = if bare && !self.small {
            size::ICON_BARE
        } else {
            size::ICON
        };
        let height = match (self.tall, self.small) {
            (true, _) => size::FOOTER_BUTTON,
            (_, true) => size::TABLE_ROW,
            _ => size::CONTROL,
        };
        gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .disabled(disabled)
            .accessibility_label(self.accessibility_label.unwrap_or(self.label.clone()))
            .when_some(self.toggled, |b, on| {
                b.aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
            })
            .when_some(self.expanded, |b, open| b.aria_expanded(open))
            .relative()
            .flex_none()
            .h(height)
            .when(icon_only, |b| b.w(height).justify_center())
            .when(!icon_only, |b| b.px(size::S12).gap(size::S8))
            .text_size(text::BODY)
            .text_color(color(label))
            .whitespace_nowrap()
            .when(!disabled, |b| {
                let pointed = move |s: gpui::StyleRefinement| match bare {
                    true => s.text_color(color(t.text_strong)),
                    false => s,
                };
                keys.listen(b.cursor_pointer().hover(pointed))
            })
            .child(
                frame::backdrop(
                    cut,
                    inside.map(color),
                    hover.map(color),
                    (!disabled).then(|| color(t.pressed)),
                    border.map_or(gpui::transparent_black(), color),
                )
                .held(keys.down),
            )
            .when(ring, |b| {
                b.child(frame::focus_ring(cut, color(t.border_primary)))
            })
            .when_some(self.icon, |b, icon| b.child(icon.size(icon_size)))
            .when(!icon_only, |b| {
                let other = self.room_for.map(|l| div().h_0().invisible().child(l));
                b.child(div().relative().child(self.label.clone()).children(other))
            })
            .when_some(tip, |b, tip| b.tip(tip))
            .when_some(self.on_click.filter(|_| !disabled), |b, f| {
                b.on_click(move |e, w, cx| f(e, w, cx))
            })
    }
}

/// Buttons side by side, 8 px apart, only the outer bottom corners cut:
/// the first's left one and the last's right one (a lone button keeps
/// its bottom-right cut). Wraps when the window is narrow.
#[derive(IntoElement, Default)]
pub struct ButtonRow {
    buttons: Vec<Button>,
    trailing: Vec<AnyElement>,
}

impl ButtonRow {
    pub fn new() -> Self {
        ButtonRow::default()
    }

    pub fn button(mut self, button: Button) -> Self {
        self.buttons.push(button);
        self
    }

    pub fn buttons(mut self, buttons: impl IntoIterator<Item = Button>) -> Self {
        self.buttons.extend(buttons);
        self
    }

    /// Something after the buttons, such as why they're disabled.
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing.push(element.into_any_element());
        self
    }
}

impl RenderOnce for ButtonRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let last = self.buttons.len().saturating_sub(1);
        let buttons = self.buttons.into_iter().enumerate().map(|(i, b)| {
            b.cut(match (i == 0, i == last) {
                (_, true) if last == 0 => Cut::BottomRight,
                (true, _) => Cut::BottomLeft,
                (_, true) => Cut::BottomRight,
                _ => Cut::None,
            })
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S8)
            .min_h(size::FORM_ROW)
            .children(buttons)
            .children(self.trailing)
    }
}
