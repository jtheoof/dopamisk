//! An overview window with made-up ships, in the account's tabs and colours.

use gpui::{Hsla, WeakEntity};

use super::blink::Pulse;
use super::*;
use crate::eve_settings::overview_setup::sample::{Sample, SAMPLES};
use crate::eve_settings::overview_setup::Look;
use crate::panel::theme::font;
use crate::panel::tokens::WHITE;

/// How strong the client draws a background.
const BACKGROUND: f32 = 0.75;

/// A view of its own, for the rest of the page not to be drawn again each
/// time it blinks.
pub struct Preview {
    page: WeakEntity<Overview>,
    pulse: Entity<Pulse>,
    /// One of the samples does.
    blinks: bool,
    _sub: Subscription,
}

impl Preview {
    pub fn new(page: WeakEntity<Overview>, pulse: Entity<Pulse>, cx: &mut Context<Self>) -> Self {
        let mut was_on = pulse.read(cx).is_on();
        let _sub = cx.observe(&pulse, move |this: &mut Self, pulse, cx| {
            let on = pulse.read(cx).is_on();
            // Its button says whether it's on.
            if this.blinks || std::mem::replace(&mut was_on, on) != on {
                cx.notify();
            }
        });
        Preview {
            page,
            pulse,
            blinks: false,
            _sub,
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pulse = self.pulse.read(cx);
        let now = (pulse.is_on(), pulse.strength());
        let drawn = self.page.update(cx, |page, cx| {
            page.with_draft(cx, |page, account, draft, cx| {
                let tab = page.shown(account, &draft.now)?;
                let its = page.preview(account, &draft.now, tab, now, window, cx);
                Some((its, blinks(&draft.now)))
            })
        });
        let drawn = drawn.ok().flatten().flatten();
        self.blinks = drawn.as_ref().is_some_and(|d| d.1);
        if self.blinks {
            self.pulse.update(cx, |pulse, cx| pulse.keep_going(cx));
        }
        div().children(drawn.map(|d| d.0))
    }
}

/// How many of the samples there's room for, before they scroll. `over`: how
/// high what's over them is.
fn rows_in(window: &Window, over: Pixels) -> usize {
    let high = window.viewport_size().height;
    if high < size::SHORT {
        return 0;
    }
    let room = high - size::SAMPLE_REST - over;
    let rows = (room / size::TABLE_ROW).floor() as isize;
    rows.clamp(3, SAMPLES.len() as isize) as usize
}

/// Whether anything in it may blink.
fn blinks(setup: &Setup) -> bool {
    let all = setup.tags.iter().chain(&setup.backgrounds);
    let mut lit = all.filter(|l| l.on && l.blinks);
    lit.any(|l| SAMPLES.iter().any(|s| s.has(l.state)))
}

/// The sign in a tag: our own, not EVE's.
pub(super) fn sign(state: i128) -> Icon {
    match state {
        12..=14 | 44 | 45 | 49 => icons::flag_star(),
        15 | 16 => icons::flag_plus(),
        17 | 48 => icons::flag_equal(),
        18 | 19 => icons::flag_minus(),
        9 | 10 | 50..=53 | 68 => icons::flag_triangle(),
        _ => icons::flag_dot(),
    }
}

impl Overview {
    pub(super) fn preview(
        &self,
        account: u64,
        setup: &Setup,
        tab: &Tab,
        (on, strength): (bool, f32),
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let t = &tokens(window, cx);
        let wide = window.viewport_size().width >= size::SAMPLE_WIDE;
        let rows_shown = rows_in(window, self.sync_line_height());
        let window = setup.window_of(tab.id).unwrap_or(0);
        let filter = self.shown_filter(tab, setup);
        let its = self.part == Part::Colours && setup.looks(self.surface).iter().any(|l| l.blinks);
        let button = (its || blinks(setup)).then(|| {
            let says = match on {
                true => "Pause Blinking",
                false => "Resume Blinking",
            };
            Button::new("blinking", says)
                .room_for("Resume Blinking")
                .icon(if on { IconName::Pause } else { IconName::Play })
                .small()
                .tip(match on {
                    true => "Only here. It doesn't change your settings.",
                    false => "As in EVE. It doesn't change your settings.",
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pulse.update(cx, |p, cx| p.switch(cx));
                }))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::CONTROL)
            .px(size::S8)
            .child(
                div()
                    .flex_none()
                    .text_color(color(t.text_strong))
                    .child(window_name(window)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(filter_ink(filter, t))
                    .child(Truncated::new(
                        "preview-filter",
                        format!("({})", filter_label(filter)),
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .child(Note::new("Sample ships", Tone::Secondary).dense()),
            )
            .children(button);
        let tabs = setup.windows[window].iter().map(|its| {
            let (id, picked) = (its.id, its.id == tab.id);
            let plain = if picked {
                t.text_strong
            } else {
                t.text_secondary
            };
            let page = cx.entity();
            PreviewTab {
                id,
                says: label(&its.name).into(),
                picked,
                name: tab_name(its, plain),
                on_pick: Box::new(move |cx| page.update(cx, |this, cx| this.pick(account, id, cx))),
            }
        });
        let tabs = div()
            .flex()
            .flex_wrap()
            .px(size::S4)
            .border_b_1()
            .border_color(color(t.divider))
            .children(tabs);
        let filter = setup.filter(filter);
        let shown = SAMPLES
            .iter()
            .filter(|s| filter.is_none_or(|f| s.is_shown(f)));
        let rows = shown.map(|s| {
            // To what colours it.
            let back = s.look(&setup.backgrounds);
            let to = back.map(|l| (Surface::Background, l.state));
            let to = to.or_else(|| Some((Surface::Tag, s.look(&setup.tags)?.state)));
            let page = cx.entity();
            let on_pick = to.map(|(surface, state)| {
                Box::new(move |cx: &mut App| {
                    page.update(cx, |this, cx| {
                        this.part = Part::Colours;
                        this.surface = surface;
                        this.lit = Some(state);
                        this.coloring_look = None;
                        cx.notify();
                    })
                }) as OnPick
            });
            row_of(s, setup, strength, wide, on_pick, t)
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| {
            div().p(size::S8).child(Note::new(
                "This tab lists none of the samples.",
                Tone::Secondary,
            ))
        });
        let pitch = size::TABLE_ROW + size::LINE;
        let body = (rows_shown > 0).then(|| {
            column(size::LINE)
                .p(size::S4)
                .child(columns(wide, t))
                .child(
                    column(size::LINE)
                        .id("samples")
                        // As high with any tab: what's under it stays in place.
                        .h(pitch * rows_shown as f32)
                        .overflow_y_scroll()
                        .children(rows)
                        .children(none),
                )
        });
        column(size::LINE)
            .flex_none()
            .bg(color(t.surface_sunken))
            .border_1()
            .border_color(color(t.border_control))
            .text_size(text::BODY)
            .font_family(font(cx))
            .child(head)
            .child(tabs)
            .children(body)
    }
}

/// The cells of a row, as wide in each.
fn cells(tag: Option<AnyElement>, says: [&'static str; 5], wide: bool) -> gpui::Div {
    let [distance, name, kind, corporation, alliance] = says;
    let grow = |says: &'static str| div().flex_1().min_w_0().truncate().child(says);
    let ticker = |says: &'static str| {
        let cell = div().flex_none().w(size::SAMPLE_TICKER);
        cell.truncate().child(says)
    };
    div()
        .flex()
        .items_center()
        .gap(size::S8)
        .h(size::TABLE_ROW)
        .flex_none()
        .px(size::S8)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(size::ICON)
                .children(tag),
        )
        .child(div().flex_none().w(size::SAMPLE_DISTANCE).child(distance))
        .child(grow(name))
        .child(grow(kind))
        .child(ticker(corporation))
        .when(wide, |d| d.child(ticker(alliance)))
}

fn columns(wide: bool, t: &Tokens) -> gpui::Div {
    let says = ["Distance", "Name", "Type", "Corporation", "Alliance"];
    cells(None, says, wide).text_color(color(t.text_secondary))
}

fn row_of(
    sample: &'static Sample,
    setup: &Setup,
    strength: f32,
    wide: bool,
    on_pick: Option<OnPick>,
    t: &Tokens,
) -> SampleRow {
    let left = |look: &Look| if look.blinks { strength } else { 1.0 };
    let tag = sample.look(&setup.tags).map(|look| {
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(size::FLAG)
            .bg(color(ink(look.color)).opacity(left(look)))
            .child(sign(look.state).size_full().text_color(color(WHITE)))
            .into_any_element()
    });
    let back = sample.look(&setup.backgrounds);
    let says = |what: &str, look: Option<&Look>| {
        let look = look?;
        let of = colours::says(look.state);
        Some(format!("{what}: {of}"))
    };
    let tip = [
        says("Tag", sample.look(&setup.tags)),
        says("Background", back),
    ];
    let to = on_pick
        .is_some()
        .then(|| "Click to change it in Colours.".into());
    let tip: Vec<String> = tip.into_iter().flatten().chain(to).collect();
    let words = [
        sample.distance,
        sample.name,
        sample.kind,
        sample.corporation,
        sample.alliance,
    ];
    let fill = |look: &Look| {
        let its = ink(look.color);
        color(t.surface_sunken.mix(its, BACKGROUND * left(look)))
    };
    // Over the colour it has.
    let over = |on: Rgb| match back {
        Some(look) => color(on.mix(ink(look.color), BACKGROUND * left(look) * 0.8)),
        None => color(on),
    };
    SampleRow {
        name: sample.name,
        cells: cells(tag, words, wide).text_color(color(t.text_strong)),
        fill: back.map(fill),
        hover: over(t.hover),
        pressed: over(t.pressed),
        tip: tip.join("\n"),
        on_pick,
    }
}

/// One of the samples: a button where there's a colour to go to.
#[derive(IntoElement)]
struct SampleRow {
    name: &'static str,
    cells: gpui::Div,
    fill: Option<Hsla>,
    hover: Hsla,
    pressed: Hsla,
    tip: String,
    on_pick: Option<OnPick>,
}

impl RenderOnce for SampleRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cells = self.cells;
        let Some(on_pick) = self.on_pick else {
            let fill = self.fill;
            return cells
                .when_some(fill, |d, fill| d.bg(fill))
                .into_any_element();
        };
        let t = tokens(window, cx);
        let id: ElementId = (ElementId::from(self.name), "sample").into();
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&id, &focus, window, cx);
        let (hover, pressed) = (self.hover, self.pressed);
        let button = gpui_base::Button::new(id)
            .track_focus(&focus)
            .accessibility_label(format!("{}: {}", self.name, self.tip.replace('\n', ". ")))
            .relative()
            .w_full()
            .flex_none()
            .line_height(window.line_height())
            .cursor_pointer()
            .when_some(self.fill, |b, fill| b.bg(fill))
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed));
        keys.listen(button)
            .when(keys.down, |b| b.bg(pressed))
            .child(cells.w_full())
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::edge_ring(color(t.border_primary)))
            })
            .tip(self.tip)
            .on_click(move |_, _, cx| on_pick(cx))
            .into_any_element()
    }
}

type OnPick = Box<dyn Fn(&mut App)>;

/// A tab of it, as EVE draws them: in their colours.
#[derive(IntoElement)]
struct PreviewTab {
    id: usize,
    says: SharedString,
    picked: bool,
    name: gpui::Div,
    on_pick: OnPick,
}

impl RenderOnce for PreviewTab {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let id: ElementId = ("preview-tab", self.id).into();
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&id, &focus, window, cx);
        let on_pick = self.on_pick;
        let button = gpui_base::Button::new(id)
            .track_focus(&focus)
            .accessibility_label(self.says)
            .aria_selected(self.picked)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(size::TAB)
            .px(size::S8)
            .cursor_pointer()
            .when(window.is_window_hovered(), |b| {
                b.hover(|s| s.bg(color(t.hover)))
            })
            .active(|s| s.bg(color(t.pressed)));
        keys.listen(button)
            .when(keys.down, |b| b.bg(color(t.pressed)))
            .when(frame::shows_ring(&focus, window), |b| {
                b.child(frame::edge_ring(color(t.border_primary)))
            })
            .child(self.name)
            // At the foot of the tab, as in EVE: well under the line of an
            // underlined name.
            .when(self.picked, |b| {
                b.child(
                    div()
                        .absolute()
                        .left(size::S8)
                        .right(size::S8)
                        .bottom_0()
                        .h(size::LINE)
                        .bg(color(t.tab_underline)),
                )
            })
            .on_click(move |_, _, cx| on_pick(cx))
    }
}
