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
use std::sync::Arc;

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, ElementId, FocusHandle, IntoElement, RenderOnce,
    SharedString, Window,
};
use gpui_component::{Icon, IconName};

use super::act::{Act, Shows};
use super::frame::{self, Cut, KeyPress};
use super::spinner::turned;
use super::{icons, Tip};
use crate::panel::motion;
use crate::panel::theme::{color, size, text, tokens};

/// How strong the light over what's done is, at its brightest.
const LIGHT: f32 = 0.6;

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Secondary,
    Primary,
}

/// See [`Button::act`].
struct Says {
    act: Act,
    busy: SharedString,
    done: SharedString,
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
    room_for: Vec<SharedString>,
    says: Option<Says>,
    turns: bool,
    about: Option<SharedString>,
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
            room_for: Vec::new(),
            says: None,
            turns: false,
            about: None,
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
        self.room_for.push(label.into());
        self
    }

    /// It copies or makes something, and says so in its own place: `busy`
    /// ("Generating…") while that takes time, then `done` ("Link Copied") for
    /// a moment. It's as wide as the longest of its labels all along, and
    /// can't be pressed while it's busy.
    pub fn act(
        mut self,
        act: Act,
        busy: impl Into<SharedString>,
        done: impl Into<SharedString>,
    ) -> Self {
        self.says = Some(Says {
            act,
            busy: busy.into(),
            done: done.into(),
        });
        self
    }

    /// Its icon is round: while it's busy, that turns, not the spinner.
    pub fn turns(mut self) -> Self {
        self.turns = true;
        self
    }

    /// What it's about, for a screen reader to say after its label, whichever
    /// it is: "Copy for Fleet: Mira Testpilot".
    pub fn about(mut self, about: impl Into<SharedString>) -> Self {
        self.about = Some(about.into());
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
        let shows = match &self.says {
            Some(says) => says.act.follow(&self.id, window, cx),
            None => Shows::Ready,
        };
        // As wide as the longest of what it may say.
        let mut room_for = self.room_for;
        let mut says = self.label.clone();
        if let Some(Says { busy, done, .. }) = &self.says {
            room_for.extend([says.clone(), busy.clone(), done.clone()]);
            match shows {
                Shows::Ready => {}
                Shows::Busy(_) => says = busy.clone(),
                Shows::Done(_) => says = done.clone(),
            }
        }
        let still = motion::is_less(cx);
        let is_busy = matches!(shows, Shows::Busy(_));
        let is_done = matches!(shows, Shows::Done(_));
        let light = match shows {
            Shows::Done(light) => light.filter(|_| !still),
            _ => None,
        };
        if light.is_some() || is_busy && !still {
            // Draw it further on in the next frame.
            window.request_animation_frame();
        }
        let icon = self.icon.map(|icon| match shows {
            Shows::Ready => icon,
            Shows::Busy(past) => {
                let icon = match self.turns {
                    true => icon,
                    false => IconName::Loader.into(),
                };
                let icon = icon.text_color(color(t.primary));
                match still {
                    true => icon,
                    false => turned(icon, past),
                }
            }
            Shows::Done(_) => icons::CLEAR.into(),
        });
        // Pressed, one that says what it did has no tooltip until the pointer
        // has left it: that would be over what it says.
        let gets_quiet = !self.disabled && self.says.is_some();
        let quiet = window.use_keyed_state(
            ElementId::NamedChild(Arc::new(self.id.clone()), "quiet".into()),
            cx,
            |_, _| false,
        );
        let tip = match shows {
            Shows::Ready => self.tip.or(self.icon_only.then(|| says.clone())),
            // Its own label says it.
            _ => self.icon_only.then(|| says.clone()),
        };
        let tip = tip.filter(|_| !*quiet.read(cx));
        let set_quiet = move |to: bool| {
            let quiet = quiet.clone();
            move |cx: &mut App| {
                quiet.update(cx, |quiet, cx| {
                    if *quiet != to {
                        *quiet = to;
                        cx.notify();
                    }
                })
            }
        };
        let (pressed, left) = (set_quiet(true), set_quiet(false));
        let spoken = self.accessibility_label.unwrap_or(match self.about {
            Some(about) => format!("{says}: {about}").into(),
            None => says.clone(),
        });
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
            (false, _) if is_done => (
                Some(t.primary_hover),
                None,
                Some(t.border_primary),
                t.text_strong,
            ),
            (false, Kind::Secondary) if is_busy => {
                (Some(t.control_fill), None, Some(t.border_control), t.text)
            }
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
            .accessibility_label(spoken)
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
                let b = match is_busy {
                    true => b.cursor_default(),
                    false => b.cursor_pointer(),
                };
                keys.listen(b.hover(pointed))
            })
            .when(gets_quiet, |b| {
                b.capture_any_mouse_down(move |_, _, cx| pressed(cx))
            })
            .on_hover(move |over, _, cx| {
                if !over {
                    left(cx)
                }
            })
            .child(
                frame::backdrop(
                    cut,
                    inside.map(color),
                    hover.map(color),
                    (!disabled && !is_busy).then(|| color(t.pressed)),
                    border.map_or(gpui::transparent_black(), color),
                )
                .held(keys.down),
            )
            .children(light.map(|far| {
                let light = color(t.primary).opacity(LIGHT);
                frame::sweep(cut, far, light)
            }))
            .when(ring, |b| {
                b.child(frame::focus_ring(cut, color(t.border_primary)))
            })
            .when_some(icon, |b, icon| b.child(icon.size(icon_size)))
            .when(!icon_only, |b| {
                let others = room_for.into_iter();
                let others = others.map(|l| div().h_0().invisible().child(l));
                b.child(div().relative().child(says).children(others))
            })
            .when_some(tip, |b, tip| b.tip(tip))
            .when_some(self.on_click.filter(|_| !disabled && !is_busy), |b, f| {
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
