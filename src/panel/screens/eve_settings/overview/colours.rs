//! What a pilot is to me, and the tag and the background it gives their ship:
//! which are on, in which order, their colours, and whether they blink.

use gpui::KeyDownEvent;

use super::preview::sign;
use super::tabs::{hex, SwatchButton};
use super::*;
use crate::eve_settings::overview_setup::{
    state_name, step_look, Look, Surface, LOOK_COLORS, OPTIONS,
};
use crate::panel::kit::{Checkbox, Colors, Tip as _};
use crate::panel::theme::font;
use crate::panel::tokens::WHITE;

/// A line that's dragged.
#[derive(Clone)]
struct Dragged {
    account: u64,
    state: i128,
}

/// What's under the pointer meanwhile.
struct Ghost(i128);

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            .font_family(font(cx))
            .flex()
            .items_center()
            .h(size::CONTROL)
            .px(size::S12)
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_primary))
            .text_size(text::BODY)
            .text_color(color(t.text))
            .child(says(self.0))
    }
}

pub(super) fn says(state: i128) -> String {
    match state_name(state) {
        Some(name) => name.into(),
        None => format!("Unknown state {state}"),
    }
}

/// What the player does.
impl Overview {
    fn change_look(
        &mut self,
        account: u64,
        state: i128,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Look),
    ) {
        let surface = self.surface;
        self.lit = Some(state);
        self.change(account, cx, |setup| {
            let looks = setup.looks_mut(surface);
            if let Some(look) = looks.iter_mut().find(|l| l.state == state) {
                f(look);
            }
            Ok(())
        });
    }

    /// Put a line where another is.
    fn move_look(&mut self, account: u64, state: i128, on: i128, cx: &mut Context<Self>) {
        let surface = self.surface;
        self.lit = Some(state);
        self.change(account, cx, |setup| {
            let looks = setup.looks_mut(surface);
            let place = |state| looks.iter().position(|l| l.state == state);
            if let (Some(from), Some(to)) = (place(state), place(on)) {
                step_look(looks, from, to);
            }
            Ok(())
        });
    }
}

/// Drawing.
impl Overview {
    fn look_row(
        &self,
        account: u64,
        look: &Look,
        next: [Option<i128>; 2],
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let state = look.state;
        let key = state as u64;
        let name = says(state);
        let focus = self.grips.get(&state);
        let grip = div()
            .id(("look-grip", key))
            .when_some(focus, |d, f| d.track_focus(f))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(size::GRIP)
            .h(size::CHECK_ROW)
            .cursor_grab()
            .role(gpui::Role::Button)
            .aria_label(format!("Move {name}"))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(color(match self.lit == Some(state) {
                true => t.text,
                false => t.text_secondary,
            }))
            .hover(|s| s.text_color(color(t.text_strong)))
            .focus_visible(|s| {
                s.border_color(color(t.border_primary))
                    .text_color(color(t.text_strong))
            })
            .tip("Drag it, or press Up or Down.")
            .child(Icon::new(icons::GRIP).size(size::ICON))
            .on_drag(Dragged { account, state }, move |d, _, _, cx| {
                let state = d.state;
                cx.new(|_| Ghost(state))
            })
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let on = match ev.keystroke.key.as_str() {
                    "up" => next[0],
                    "down" => next[1],
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(on) = on {
                    this.move_look(account, state, on, cx);
                }
            }));
        let on = Checkbox::new(("look-on", key))
            .checked(look.on)
            .accessibility_label(name.clone())
            .on_change({
                let page = cx.entity();
                move |on, _, cx| {
                    page.update(cx, |this, cx| {
                        this.change_look(account, state, cx, |l| l.on = on)
                    })
                }
            });
        let sample = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size::CHECKBOX)
            .bg(color(ink(look.color)))
            .when(self.surface == Surface::Tag, |d| {
                d.child(sign(state).size(size::FLAG).text_color(color(WHITE)))
            })
            .when(!look.on, |d| d.opacity(OFF));
        let blink = Checkbox::new(("look-blinks", key))
            .label("Blink")
            .checked(look.blinks)
            .accessibility_label(format!("Blink: {name}"))
            .on_change({
                let page = cx.entity();
                move |on, _, cx| {
                    page.update(cx, |this, cx| {
                        this.change_look(account, state, cx, |l| l.blinks = on)
                    })
                }
            });
        let open = self.coloring_look == Some(state);
        let swatch = SwatchButton::new(
            ("look-color", key),
            format!("Colour: {name}"),
            open,
            Some(ink(look.color)),
            {
                let page = cx.entity();
                move |cx| {
                    page.update(cx, |this, cx| {
                        this.coloring_look = (!open).then_some(state);
                        this.lit = Some(state);
                        cx.notify();
                    })
                }
            },
        )
        // Steady while a colour is picked for it.
        .blinks((look.blinks && !open).then(|| self.places.clone()));
        let (over, line) = (color(t.selected), color(t.border_primary));
        let row = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::CONTROL)
            .px(size::S8)
            .child(grip)
            .child(on)
            .child(sample)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(match look.on || self.lit == Some(state) {
                        true => t.text,
                        false => t.text_secondary,
                    }))
                    .child(Truncated::new(("look-name", key), name.clone())),
            )
            .child(blink)
            .child(swatch);
        let colors = open.then(|| {
            let its = LOOK_COLORS
                .iter()
                .position(|(_, c)| hex(*c) == hex(look.color));
            let options = LOOK_COLORS.iter().map(|(name, c)| (*name, ink(*c)));
            let page = cx.entity();
            div().px(size::S24).pb(size::S8).child(
                Colors::new(format!("look-colors-{state}"), options)
                    .selected(its)
                    .on_select(move |i, _, cx| {
                        page.update(cx, |this, cx| {
                            this.change_look(account, state, cx, |l| l.color = LOOK_COLORS[i].1)
                        })
                    }),
            )
        });
        div()
            .id(("look", key))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(self.lit == Some(state), |d| d.bg(color(t.selected)))
            .drag_over::<Dragged>(move |s, d, _, _| {
                match d.account == account && d.state != state {
                    true => s.bg(over).border_color(line),
                    false => s,
                }
            })
            .on_drop(cx.listener(move |this, d: &Dragged, _, cx| {
                this.move_look(d.account, d.state, state, cx)
            }))
            .child(row)
            .children(colors)
    }

    pub(super) fn colours(
        &mut self,
        account: u64,
        setup: &Setup,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let surface = self.surface;
        // One that nobody knows is only listed if it does something: EVE
        // doesn't list it either.
        let looks = setup.looks(surface).iter();
        let looks: Vec<&Look> = looks
            .filter(|l| l.on || state_name(l.state).is_some())
            .collect();
        for look in &looks {
            let new = || cx.focus_handle().tab_stop(true);
            self.grips.entry(look.state).or_insert_with(new);
        }
        let which = |id: &'static str, of: Surface| {
            Button::new(id, id)
                .pressed(surface == of)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.surface = of;
                    this.coloring_look = None;
                    cx.notify();
                }))
        };
        let help = "The first that's ticked and true of a pilot counts. Drag to reorder.";
        let head = row()
            .gap(size::S8)
            .child(which("Tags", Surface::Tag))
            .child(which("Backgrounds", Surface::Background))
            .child(Note::new(help, Tone::Secondary));
        let what = match surface {
            Surface::Tag => {
                "The small square on a ship's icon: in the overview, on brackets in space and in \
                 chat."
            }
            Surface::Background => {
                "The colour behind a row of the overview and behind icons in space. Not in chat."
            }
        };
        let state = |i: Option<usize>| Some(looks.get(i?)?.state);
        let mut rows = Vec::new();
        for (i, look) in looks.iter().enumerate() {
            let next = [state(i.checked_sub(1)), state(i.checked_add(1))];
            rows.push(self.look_row(account, look, next, t, cx));
        }
        let options = OPTIONS.iter().enumerate().map(|(i, option)| {
            let page = cx.entity();
            let switch = Checkbox::new(("overview-option", i))
                .label(option.name)
                .checked(setup.options[i])
                .on_change(move |on, _, cx| {
                    page.update(cx, |this, cx| {
                        this.change(account, cx, |setup| {
                            setup.options[i] = on;
                            Ok(())
                        });
                    })
                });
            div()
                .id(("about-option", i))
                .child(switch)
                .tip(option.about)
        });
        let options = div()
            .flex()
            .flex_wrap()
            .gap_x(size::S24)
            .gap_y(size::S4)
            .pt(size::S8)
            .border_t(size::LINE)
            .border_color(color(t.divider))
            .children(options);
        column(size::S8)
            .text_size(text::BODY)
            .child(head)
            .child(Note::new(what, Tone::Secondary))
            .child(column(size::LINE).children(rows))
            .child(options)
    }
}

/// How much is left of the colour of one that's off.
const OFF: f32 = 0.35;
