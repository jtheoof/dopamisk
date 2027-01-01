//! Layout pieces (docs/design.md, Section, Form row, Help, Tooltip) and
//! text in the type scale.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, relative, svg, Anchor, Anchored,
    AnyElement, AnyView, App, Bounds, Context, Deferred, Div, ElementId, Entity, Hsla, IntoElement,
    KeyDownEvent, ParentElement, PathBuilder, Pixels, Point, Render, RenderOnce, ScrollHandle,
    SharedString, Window,
};
use gpui_component::{window_paddings, Icon};
use gpui_kit_assets::IconName;

use super::button::Button;
use super::frame::{self, Cut};
use super::link::Link;
use super::search;
use crate::panel::theme::{color, size, text, tokens};

/// A section: its title at header size in `text-strong`, regular weight, in
/// a bar of its own, an optional one-line subtitle in `text-secondary`, an
/// optional `?` with the long explanation, then its rows. What's under the
/// bar starts where the title does.
#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    subtitle: Option<SharedString>,
    help: Option<SharedString>,
    action: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl Section {
    /// `title` in Title Case.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Section {
            title: title.into(),
            subtitle: None,
            help: None,
            action: None,
            children: Vec::new(),
        }
    }

    /// A button for the whole section, at the right end of its bar.
    pub fn action(mut self, button: impl IntoElement) -> Self {
        self.action = Some(button.into_any_element());
        self
    }

    /// One line, sentence case.
    pub fn subtitle(mut self, text: impl Into<SharedString>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// The long explanation, behind a `?` next to the header.
    pub fn help(mut self, text: impl Into<SharedString>) -> Self {
        self.help = Some(text.into());
        self
    }
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let id = ElementId::Name(format!("section-help-{}", self.title).into());
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::S8)
                    .min_h(size::SECTION_BAR)
                    .pl(size::S8)
                    .when(self.action.is_none(), |d| d.pr(size::S8))
                    .bg(color(t.section_bar))
                    .text_size(text::HEADER)
                    .text_color(color(t.text_strong))
                    .child(self.title)
                    .when_some(self.help, |d, help| {
                        d.child(HelpIcon::new(id, help).on_bar())
                    })
                    .when_some(self.action, |d, action| {
                        d.child(div().flex_1())
                            .child(div().flex_none().child(action))
                    }),
            )
            .when_some(self.subtitle, |d, s| {
                d.child(
                    div()
                        .pt(size::S8)
                        .px(size::S8)
                        .text_size(text::SUBTITLE)
                        .text_color(color(t.text_secondary))
                        .child(s),
                )
            })
            // Rows sit at their own pitch (40 for a form row, 28 for a
            // checkbox), with no gap; other children bring their own
            // space.
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(size::S8)
                    .px(size::S8)
                    .children(self.children),
            )
    }
}

/// A form row: the label in the label column at detail size, the control
/// filling the rest, 40 px high. Controls in a section line up on one
/// edge. When the controls can't fit beside the label, [`FormRow::stacked`]
/// puts the label above them, as the client's "Window margin size" does.
#[derive(IntoElement)]
pub struct FormRow {
    label: SharedString,
    disabled: bool,
    stacked: bool,
    children: Vec<AnyElement>,
}

impl FormRow {
    /// `label` in Title Case.
    pub fn new(label: impl Into<SharedString>) -> Self {
        FormRow {
            label: label.into(),
            disabled: false,
            stacked: false,
            children: Vec::new(),
        }
    }

    /// The label of a disabled row, in `text-disabled-label`.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The label above the controls, which then take the whole width.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl ParentElement for FormRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FormRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let label = div()
            .flex_none()
            .text_size(text::DETAIL)
            .text_color(color(if self.disabled {
                t.text_disabled_label
            } else {
                t.text
            }))
            .child(self.label);
        let controls = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(size::S8)
            // One line is still a row high; controls that wrap keep the
            // gap between them and the next row's.
            .py(size::S4)
            .min_h(size::FORM_ROW)
            .children(self.children);
        if self.stacked {
            return div()
                .flex()
                .flex_col()
                .child(div().pt(size::S8).child(label))
                .child(controls);
        }
        div()
            .flex()
            .items_center()
            .min_h(size::FORM_ROW)
            .child(label.w(size::LABEL_COLUMN).pr(size::S12))
            .child(controls)
    }
}

/// A label over a group of rows, as the client's grey "PRESETS": detail
/// size, `text-secondary`, a little space above.
#[derive(IntoElement)]
pub struct GroupHeader {
    text: SharedString,
    icon: Option<Icon>,
    switch: Option<AnyElement>,
}

impl GroupHeader {
    pub fn new(text: impl Into<SharedString>) -> Self {
        GroupHeader {
            text: text.into(),
            icon: None,
            switch: None,
        }
    }

    /// Before the text, in its colour.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// A small button for all of the group, over the last one of its rows.
    pub fn switch(mut self, button: Button) -> Self {
        let place = div().w(size::CONTROL).flex().justify_center();
        self.switch = Some(place.flex_none().child(button).into_any_element());
        self
    }
}

impl RenderOnce for GroupHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            .pt(size::S12)
            .pb(size::S4)
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .flex()
            .items_center()
            .gap(size::S8)
            .children(self.icon.map(|icon| icon.size(size::ICON).flex_none()))
            .child(div().flex_1().min_w_0().child(self.text))
            .children(self.switch)
    }
}

/// The small round `?` next to a header: hover it, or Tab to it, for the
/// explanation.
#[derive(IntoElement)]
pub struct HelpIcon {
    id: ElementId,
    text: SharedString,
    icon: Option<IconName>,
    negative: bool,
    on_bar: bool,
}

impl HelpIcon {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        HelpIcon {
            id: id.into(),
            text: text.into(),
            icon: None,
            negative: false,
            on_bar: false,
        }
    }

    /// In a section's bar, where `text-secondary` is too dim to read.
    fn on_bar(mut self) -> Self {
        self.on_bar = true;
        self
    }

    /// A sign that something doesn't work, in `negative`; the text is why.
    pub fn problem(mut self) -> Self {
        self.negative = true;
        self.icon(super::icons::ALERT)
    }

    /// Another icon than the `?`, that says something by itself.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for HelpIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let (focus, at) = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                let at: DrawnAt = Rc::default();
                (cx.focus_handle().tab_stop(true), at)
            })
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        let text = self.text;
        div()
            .id(self.id)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .text_color(color(match self.negative {
                true => t.negative,
                false if ring || self.on_bar || self.icon.is_some() => t.text_strong,
                false => t.text_secondary,
            }))
            .when(!self.negative, |d| {
                d.hover(|s| s.text_color(color(t.text_strong)))
            })
            .child(Icon::new(self.icon.unwrap_or(super::icons::HELP)).size(size::ICON))
            .child(where_drawn(at.clone()))
            .when(ring, |d| {
                // Focused from the keyboard: the ring, and the
                // explanation without waiting for a hover, where the
                // hover's would be (and instead of it).
                d.child(frame::focus_ring(Cut::None, color(t.border_primary)))
                    .when_some(at.get(), |d, of| {
                        d.child(deferred(tip_by(of, &text.clone().into(), window, cx)))
                    })
            })
            .when(!ring, |d| d.tip(text))
    }
}

/// One line of text that ends in "…" where it doesn't fit, and then
/// shows all of it in a tooltip. Give it a width (it fills its parent).
#[derive(IntoElement)]
pub struct Truncated {
    id: ElementId,
    text: SharedString,
    note: Option<SharedString>,
    typed: SharedString,
}

impl Truncated {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Truncated {
            id: id.into(),
            text: text.into(),
            note: None,
            typed: SharedString::default(),
        }
    }

    /// With what was typed to find it underlined.
    pub fn marked(mut self, typed: &SharedString) -> Self {
        self.typed = typed.clone();
        self
    }

    /// For the tooltip, also if nothing is cut off.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl RenderOnce for Truncated {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cut = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let tip = match (*cut.read(cx), self.note) {
            (true, Some(note)) => Some(format!("{}\n{note}", self.text).into()),
            (true, None) => Some(self.text.clone()),
            (false, note) => note,
        };
        let text = self.text.clone();
        let says = match self.typed.is_empty() {
            true => self.text.into_any_element(),
            false => {
                let t = tokens(window, cx);
                search::marked(&self.text, &self.typed, &t).into_any_element()
            }
        };
        div()
            .id(self.id)
            .relative()
            .w_full()
            .truncate()
            .when_some(tip, |d, tip| d.tip(tip))
            .child(says)
            .child(cut_off(text, cut))
    }
}

/// A child of text that's cut off after so many lines: keeps in `cut` whether
/// `text`, all of it, was.
pub fn cut_after(lines: usize, text: SharedString, cut: Entity<bool>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(text.len());
            let wide = Some(bounds.size.width);
            let all = window
                .text_system()
                .shape_text(text, font_size, &[run], wide, None);
            let all = all.unwrap_or_default();
            let count: usize = all.iter().map(|l| l.wrap_boundaries().len() + 1).sum();
            keep_cut(count > lines, &cut, cx);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn keep_cut(now: bool, cut: &Entity<bool>, cx: &mut App) {
    if now != *cut.read(cx) {
        let cut = cut.clone();
        // After this frame: a change during it wouldn't draw another.
        cx.defer(move |cx| {
            cut.update(cx, |cut, cx| {
                *cut = now;
                cx.notify();
            })
        });
    }
}

/// A child of a line that's cut off where there's no room: keeps in `cut`
/// whether `text`, all of it, was.
pub(super) fn cut_off(text: SharedString, cut: Entity<bool>) -> impl IntoElement {
    // Laid out with the text's own style, so measured as drawn.
    canvas(
        move |bounds, window, cx| {
            let style = window.text_style();
            let font_size = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(text.len());
            let line = window
                .text_system()
                .shape_line(text, font_size, &[run], None);
            // One as wide as its text may be rounded down.
            let now = line.width > bounds.size.width + size::LINE;
            keep_cut(now, &cut, cx);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Scroll as a key says, if it does.
pub fn scroll_by_key(handle: &ScrollHandle, ev: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if ev.keystroke.modifiers.modified() {
        return;
    }
    let most = handle.max_offset().y;
    let page = (handle.bounds().size.height - size::TABLE_ROW).max(size::TABLE_ROW);
    let mut offset = handle.offset();
    offset.y = match ev.keystroke.key.as_str() {
        "down" => offset.y - size::TABLE_ROW,
        "up" => offset.y + size::TABLE_ROW,
        "pagedown" => offset.y - page,
        "pageup" => offset.y + page,
        "home" => Pixels::ZERO,
        "end" => -most,
        _ => return,
    };
    offset.y = offset.y.max(-most).min(Pixels::ZERO);
    handle.set_offset(offset);
    cx.stop_propagation();
    window.refresh();
}

/// `.tip(text)` on any element with an id: the panel's tooltip, shown
/// at once. Use it rather than gpui's `.tooltip()`, which waits 500 ms
/// and puts it at the pointer, where it may cover what it's about.
pub trait Tip: StatefulInteractiveElement + ParentElement {
    fn tip(self, text: impl Into<SharedString>) -> Self {
        self.legend(text.into().into())
    }

    fn legend(self, says: Legend) -> Self {
        let of = Rc::new(Cell::new(None));
        self.child(where_drawn(of.clone()))
            .tooltip(tooltip(says, of))
            .tooltip_show_delay(Duration::ZERO)
    }
}

impl<E: StatefulInteractiveElement + ParentElement> Tip for E {}

/// What a tooltip says, with what the colours or the signs mean of what it's
/// about.
#[derive(Clone, Default)]
pub struct Legend {
    text: SharedString,
    /// Before the lines after the first, where there's such a sign in it.
    signs: Vec<Option<Sign>>,
}

/// What a line of a tooltip is about, as it's drawn there.
#[derive(Clone, Copy)]
pub enum Sign {
    /// The square of a colour.
    Square(Hsla),
    /// Intel on the map, wide while it's fresh.
    Ring(Hsla, bool),
    /// An SVG.
    Picture(&'static [u8], Hsla),
}

impl Sign {
    fn drawn(self) -> AnyElement {
        match self {
            Sign::Square(ink) => swatch(ink).into_any_element(),
            Sign::Ring(ink, fresh) => glow(ink, fresh).into_any_element(),
            Sign::Picture(picture, ink) => svg()
                .data(picture)
                .flex_none()
                .size(size::ICON)
                .text_color(ink)
                .into_any_element(),
        }
    }
}

impl Legend {
    pub fn new(title: &str, parts: Vec<(Option<Hsla>, String)>) -> Self {
        let (inks, lines): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
        let signs = inks.into_iter().map(|ink| ink.map(Sign::Square));
        Self::of(title, signs.collect(), lines)
    }

    pub fn with_signs(title: &str, parts: Vec<(Sign, String)>) -> Self {
        let (signs, lines): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
        Self::of(title, signs.into_iter().map(Some).collect(), lines)
    }

    fn of(title: &str, signs: Vec<Option<Sign>>, mut lines: Vec<String>) -> Self {
        lines.insert(0, title.to_string());
        let text = lines.join("\n").into();
        Legend { text, signs }
    }

    /// How wide the signs' column is.
    fn sign(&self) -> Option<Pixels> {
        let pictures = |sign: &Option<Sign>| matches!(sign, Some(Sign::Picture(..)));
        match self.signs.iter().any(pictures) {
            true => Some(size::ICON),
            false => (!self.signs.is_empty()).then_some(size::SWATCH),
        }
    }

    /// In one line, for a screen reader.
    pub fn spoken(&self) -> SharedString {
        self.text.replace('\n', ", ").into()
    }
}

impl From<SharedString> for Legend {
    fn from(text: SharedString) -> Self {
        let signs = Vec::new();
        Legend { text, signs }
    }
}

/// Where an element was drawn last, for its tooltip to go by it.
pub(super) type DrawnAt = Rc<Cell<Option<Bounds<Pixels>>>>;

/// A child of the element that keeps where it's drawn in `at`: the
/// part in sight, if it's scrolled half out.
pub(super) fn where_drawn(at: DrawnAt) -> impl IntoElement {
    canvas(
        move |bounds, window, _| at.set(Some(bounds.intersect(&window.content_mask().bounds))),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// What's chosen with the keyboard has its tooltip as if the pointer was over
/// it: a child of it. `at` is where it was in the last frame, so there's
/// another when it's elsewhere now.
pub(super) fn tip_of_chosen(says: &Legend, at: DrawnAt, window: &Window, cx: &App) -> Div {
    let tip = at.get().map(|of| deferred(tip_by(of, says, window, cx)));
    let was = at.get();
    let look = canvas(
        move |_, window, cx| {
            if at.get() != was {
                window.defer(cx, |window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    );
    let place = div().absolute().inset_0();
    place.children(tip).child(look)
}

/// A tooltip: `surface-tooltip`, the text in `text`, no border.
fn tooltip(says: Legend, of: DrawnAt) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        let (says, of) = (says.clone(), of.clone());
        cx.new(|_| Tooltip { says, of }).into()
    }
}

/// The tooltip of what a screen draws by itself at `of` in the window.
pub fn tip_at(says: &Legend, of: Bounds<Pixels>, window: &Window, cx: &App) -> Deferred {
    deferred(tip_by(of, says, window, cx))
}

struct Tooltip {
    says: Legend,
    of: DrawnAt,
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.of.get() {
            Some(of) => tip_by(of, &self.says, window, cx).into_any_element(),
            // Not drawn yet: where gpui puts it.
            None => tooltip_box(&self.says, window, cx).into_any_element(),
        }
    }
}

/// A tooltip by the element drawn at `of`, never over it: 8 px above
/// it, or below it when there's no room above. Centred on it, or where
/// it starts when it's wider than the tooltip (a line of text, a cell).
/// Its triangle, in the gap, points at it.
fn tip_by(of: Bounds<Pixels>, says: &Legend, window: &Window, cx: &App) -> Anchored {
    let wide = tip_width(says, window, cx);
    let (on, by, aim, left) = match of.size.width > wide {
        // Where the text starts, in the tooltip and often in the element.
        true => {
            let left = of.left();
            (Anchor::TopLeft, Anchor::BottomLeft, left + size::S12, left)
        }
        false => {
            let middle = of.center().x;
            let left = middle - wide / 2.;
            (Anchor::TopCenter, Anchor::BottomCenter, middle, left)
        }
    };
    // gpui only moves what's past the shadow around the window as well.
    let around = window_paddings(window);
    let sides = (
        around.left + size::S8,
        window.viewport_size().width - around.right - size::S8,
    );
    anchored()
        .attach(of, on)
        .anchor(by)
        .offset(point(pushed(left, wide, sides), -size::S8))
        .snap_to_window_with_margin(size::S8)
        .child(tooltip_box(says, window, cx).child(arrow(
            move |tip| arrow_by(tip, of, aim),
            window,
            cx,
        )))
}

/// How far to push a tooltip that would begin at `left`, to keep it between
/// the two `sides`: from the first, if it's too `wide` for both.
fn pushed(left: Pixels, wide: Pixels, sides: (Pixels, Pixels)) -> Pixels {
    left.min(sides.1 - wide).max(sides.0) - left
}

/// The edge of a tooltip its triangle is on, and where along it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Arrow {
    Top(Pixels),
    Bottom(Pixels),
    Left(Pixels),
    Right(Pixels),
}

/// The triangle of the tooltip drawn at `tip`, above or below `of`: at
/// `aim` across, or as near as the tooltip reaches when a window's side
/// pushed it off. None on a tooltip that had to go over `of`.
fn arrow_by(tip: Bounds<Pixels>, of: Bounds<Pixels>, aim: Pixels) -> Option<Arrow> {
    let half = size::TIP_ARROW;
    let x = aim.round().min(tip.right() - half).max(tip.left() + half);
    if tip.bottom() <= of.top() {
        Some(Arrow::Bottom(x))
    } else if tip.top() >= of.bottom() {
        Some(Arrow::Top(x))
    } else {
        None
    }
}

/// The corners of a triangle on the edge of `tip`: its base, a pixel
/// inside so that no seam shows, and its point last.
fn arrow_corners(tip: Bounds<Pixels>, arrow: Arrow) -> [Point<Pixels>; 5] {
    let (deep, inside) = (size::TIP_ARROW, size::LINE);
    // From the edge, `out` of the tooltip, and `along` it.
    let at = |out: Pixels, along: Pixels| match arrow {
        Arrow::Top(x) => point(x + along, tip.top() - out),
        Arrow::Bottom(x) => point(x + along, tip.bottom() + out),
        Arrow::Left(y) => point(tip.left() - out, y + along),
        Arrow::Right(y) => point(tip.right() + out, y + along),
    };
    [
        at(Pixels::ZERO, deep),
        at(-inside, deep),
        at(-inside, -deep),
        at(Pixels::ZERO, -deep),
        at(deep, Pixels::ZERO),
    ]
}

/// The triangle of a tooltip, a child of its box: `on` says where from
/// where the box is drawn.
fn arrow(
    on: impl Fn(Bounds<Pixels>) -> Option<Arrow> + 'static,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let fill = color(tokens(window, cx).surface_tooltip);
    canvas(
        |_, _, _| {},
        move |tip, _, window, _| {
            let Some(arrow) = on(tip) else { return };
            let mut path = PathBuilder::fill();
            path.add_polygon(&arrow_corners(tip, arrow), true);
            if let Ok(path) = path.build() {
                window.paint_path(path, fill);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// How wide `tooltip_box` draws it, at most.
fn tip_width(says: &Legend, window: &Window, cx: &App) -> Pixels {
    let mut style = window.text_style();
    style.font_family = crate::panel::theme::font(cx);
    style.font_size = text::BODY.into();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let widest = (says.text)
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let run = style.to_run(line.len());
            let line = SharedString::from(line.to_string());
            window
                .text_system()
                .shape_line(line, font_size, &[run], None)
                .width
        })
        .fold(Pixels::ZERO, Pixels::max);
    let square = says.sign().map_or(Pixels::ZERO, |sign| sign + size::S8);
    (widest + square + size::S12 * 2.).min(size::TOOLTIP_MAX)
}

/// A tooltip beside what it's about, for one that isn't `.tip`'s: centred
/// on it from top to bottom, with its triangle on that side. On the
/// element's left when `on_left`.
pub fn tooltip_beside(text: SharedString, on_left: bool, window: &Window, cx: &App) -> Div {
    let on = move |tip: Bounds<Pixels>| {
        let y = tip.center().y.round();
        Some(match on_left {
            true => Arrow::Right(y),
            false => Arrow::Left(y),
        })
    };
    tooltip_box(&text.into(), window, cx)
        .whitespace_nowrap()
        .child(arrow(on, window, cx))
}

/// What a tooltip is drawn as, but for its triangle.
fn tooltip_box(says: &Legend, window: &Window, cx: &App) -> Div {
    let t = tokens(window, cx);
    let line = |(i, line): (usize, &str)| {
        let sign = i.checked_sub(1).and_then(|i| says.signs.get(i));
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .children(sign.zip(says.sign()).map(|(sign, side)| {
                let place = div().flex_none().size(side).flex();
                let place = place.items_center().justify_center();
                place.children(sign.map(Sign::drawn))
            }))
            .child(div().min_w_0().child(line.to_string()))
    };
    let tip = div()
        .font_family(crate::panel::theme::font(cx))
        .relative()
        .max_w(size::TOOLTIP_MAX)
        .px(size::S12)
        .py(size::S8)
        .bg(color(t.surface_tooltip))
        .text_size(text::BODY)
        .text_color(color(t.text));
    match says.signs.is_empty() {
        true => tip.child(says.text.clone()),
        false => tip.children(says.text.lines().enumerate().map(line)),
    }
}

/// The square of a part of something, by what's said of it.
pub fn swatch(ink: Hsla) -> Div {
    div().flex_none().size(size::SWATCH).bg(ink)
}

/// Intel in a legend: a glow in a ring, wide while it's fresh, as on the
/// map. A disc is what systems are coloured by.
pub fn glow(ink: Hsla, fresh: bool) -> Div {
    let glow = swatch(ink.opacity(0.35)).rounded_full().border_color(ink);
    match fresh {
        true => glow.border_2(),
        false => glow.border_1(),
    }
}

/// Above a list, when a form with changes was left for it: `what` isn't
/// saved yet, with the way back to it.
pub fn unsaved_line(what: &str, is_new: bool, go_back: impl Fn(&mut App) + 'static) -> Div {
    let says = match is_new {
        true => format!("You have {what} that isn't saved."),
        false => format!("You have changes to {what} that aren't saved."),
    };
    let on = Link::to("unsaved", "Go Back to It", go_back);
    row()
        .flex_none()
        .px(size::S24)
        .pt(size::S12)
        .child(Note::new(says, Tone::Secondary))
        .child(div().flex().text_size(text::BODY).child(on))
}

/// The colour of a line of text, by what it says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Labels, values, messages.
    Normal,
    /// Help, captions, details.
    Secondary,
    /// Success, "clear".
    Positive,
    /// Errors, blocking conditions.
    Negative,
}

/// A line of body text in `tone`, with a little space above and below
/// (it isn't a row: rows bring their own pitch). It wraps.
#[derive(IntoElement)]
pub struct Note {
    text: SharedString,
    tone: Tone,
    indent: bool,
    dense: bool,
}

impl Note {
    pub fn new(text: impl Into<SharedString>, tone: Tone) -> Self {
        Note {
            text: text.into(),
            tone,
            indent: false,
            dense: false,
        }
    }

    /// No space above or below: a line among others in a box.
    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    /// Indented one step under the line before (never with spaces).
    pub fn indented(mut self) -> Self {
        self.indent = true;
        self
    }
}

impl RenderOnce for Note {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let c = match self.tone {
            Tone::Normal => t.text,
            Tone::Secondary => t.text_secondary,
            Tone::Positive => t.positive,
            Tone::Negative => t.negative,
        };
        div()
            .min_w_0()
            .when(!self.dense, |d| d.py(size::S4))
            .when(self.indent, |d| d.pl(size::S16))
            .text_size(text::BODY)
            .text_color(color(c))
            .child(self.text)
    }
}

/// A column of rows `gap` apart.
pub fn column(gap: gpui::Pixels) -> Div {
    div().flex().flex_col().gap(gap)
}

/// A title and what to do about it, in place of what isn't there yet.
pub fn middle<const N: usize>(
    title: &'static str,
    lines: [&'static str; N],
    window: &Window,
    cx: &App,
) -> gpui::AnyElement {
    let t = tokens(window, cx);
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .size_full()
        .px(size::S24)
        .text_center()
        .child(
            div()
                .text_size(text::HEADER)
                .text_color(color(t.text_strong))
                .pb(size::S8)
                .child(title),
        )
        .children(lines.map(|line| Note::new(line, Tone::Secondary)))
        .into_any_element()
}

/// Columns of sections beside each other, or under each other where there's
/// no room for them all.
pub fn columns(each: impl IntoIterator<Item = impl IntoElement>) -> Div {
    let each = each.into_iter().map(|one| {
        div()
            .flex_grow(1.)
            .flex_shrink(1.)
            .flex_basis(size::COLUMN)
            .min_w_0()
            .child(one)
    });
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(size::S16)
        .gap_y(size::SECTION_GAP)
        .children(each)
}

/// How wide what's in a section is, in one of two [`columns`] that fill
/// Settings.
pub fn section_room(window: &Window) -> Pixels {
    room_in(page_room(window)) - size::S8 * 2.
}

/// Whether there's room for two [`columns`] that fill Settings.
pub fn has_two_columns(window: &Window) -> bool {
    two_in(page_room(window))
}

/// How wide a page that fills Settings is, without its margins.
pub fn page_room(window: &Window) -> Pixels {
    let around = window_paddings(window);
    let window = window.viewport_size().width - around.left - around.right;
    window - size::LINE * 2. - size::S16 * 2.
}

fn two_in(room: Pixels) -> bool {
    room >= size::COLUMN * 2. + size::S16
}

/// How wide each of two [`columns`] is in `room`.
fn room_in(room: Pixels) -> Pixels {
    if two_in(room) {
        (room - size::S16) / 2.
    } else {
        room
    }
}

/// A row of controls, centred, 8 px apart, wrapping when narrow.
pub fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(size::S8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size as sized;

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), sized(px(w), px(h)))
    }

    #[test]
    fn columns_are_under_each_other_where_they_are_too_narrow() {
        assert_eq!(room_in(px(895.)), px(895.));
        assert_eq!(room_in(px(896.)), size::COLUMN);
        assert_eq!(room_in(px(916.)), px(450.));
    }

    #[test]
    fn a_tooltip_points_at_the_middle_of_a_small_element() {
        let of = at(100., 100., 20., 20.);
        let tip = at(60., 58., 100., 34.);
        let arrow = arrow_by(tip, of, of.center().x);
        assert_eq!(arrow, Some(Arrow::Bottom(px(110.))));
    }

    #[test]
    fn a_tooltip_points_at_the_start_of_a_wide_element() {
        let of = at(100., 100., 400., 20.);
        let tip = at(100., 58., 80., 34.);
        let arrow = arrow_by(tip, of, of.left() + size::S12);
        assert_eq!(arrow, Some(Arrow::Bottom(px(112.))));
    }

    #[test]
    fn a_tooltip_below_points_up() {
        let of = at(100., 4., 20., 20.);
        let tip = at(60., 32., 100., 34.);
        let arrow = arrow_by(tip, of, of.center().x);
        assert_eq!(arrow, Some(Arrow::Top(px(110.))));
    }

    #[test]
    fn a_tooltip_pushed_off_a_side_still_points_at_its_element() {
        // The window is 300 wide: the tooltip ends 8 px before.
        let tip = at(192., 58., 100., 34.);
        let of = at(270., 100., 20., 20.);
        let arrow = arrow_by(tip, of, of.center().x);
        assert_eq!(arrow, Some(Arrow::Bottom(px(280.))));
        // Nearer the side than the tooltip reaches: its last 12 px.
        let of = at(290., 100., 10., 20.);
        let arrow = arrow_by(tip, of, of.center().x);
        assert_eq!(arrow, Some(Arrow::Bottom(px(286.))));
        // And on the left.
        let (tip, of) = (at(8., 58., 100., 34.), at(0., 100., 10., 20.));
        let arrow = arrow_by(tip, of, of.center().x);
        assert_eq!(arrow, Some(Arrow::Bottom(px(14.))));
    }

    #[test]
    fn a_tooltip_keeps_off_the_sides() {
        // The visible part of a window with 12 px of shadow, less 8 px.
        let sides = (px(20.), px(280.));
        let pushed = |left, wide| pushed(px(left), px(wide), sides);
        assert_eq!(pushed(100., 100.), px(0.));
        // Into the shadow, but not past it.
        assert_eq!(pushed(195., 100.), px(-15.));
        assert_eq!(pushed(5., 100.), px(15.));
        // Too wide: its start is in sight.
        assert_eq!(pushed(-20., 300.), px(40.));
    }

    #[test]
    fn a_tooltip_over_its_element_points_nowhere() {
        let of = at(100., 10., 20., 80.);
        let tip = at(60., 8., 100., 84.);
        assert_eq!(arrow_by(tip, of, of.center().x), None);
    }

    #[test]
    fn the_triangle_stays_in_the_gap() {
        let tip = at(60., 58., 100., 34.);
        let point_of = |arrow| arrow_corners(tip, arrow)[4];
        let deep = size::TIP_ARROW;
        assert!(deep < size::S8);
        assert_eq!(
            point_of(Arrow::Bottom(px(110.))),
            point(px(110.), px(92.) + deep)
        );
        assert_eq!(
            point_of(Arrow::Top(px(110.))),
            point(px(110.), px(58.) - deep)
        );
        assert_eq!(
            point_of(Arrow::Left(px(75.))),
            point(px(60.) - deep, px(75.))
        );
        assert_eq!(
            point_of(Arrow::Right(px(75.))),
            point(px(160.) + deep, px(75.))
        );
    }
}
