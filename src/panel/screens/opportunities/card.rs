//! A project as a card, or as a line of the list.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, point, prelude::*, AnyElement, App,
    Bounds, Div, Entity, FocusHandle, FontWeight, Hsla, MouseButton, PathBuilder, Pixels, Point,
    RenderImage, Role, ScrollHandle, SharedString, Stateful, Window,
};
use gpui_component::Icon;

use super::model::{away, isk};
use super::moves::{Glide, DIMS, LIGHTS};
use crate::eve_data;
use crate::map::colors::{rounded_security, security_color};
use crate::panel::kit::{
    cut_after, frame, icons, opportunity_art as art, paint_ring, square, Part, Tip as _, Truncated,
};
use crate::panel::motion;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::{CardInk, Rgb, Tokens};
use crate::projects::words::{Career, Mark, One, Spot};
use crate::waypoint::listed;

/// What isn't there yet, of a ring.
const TRACK: f32 = 0.55;
/// The light around a ring: how much wider than it, and how strong.
const GLOW: [(f32, f32); 3] = [(2., 0.18), (4., 0.1), (7., 0.05)];
/// Faces on a card: the others are counted.
const FACES: usize = 4;

pub type Picture = Option<Arc<RenderImage>>;

pub struct Card<'a> {
    pub corporation: u64,
    pub one: &'a One,
    /// The nearest place, and how far it is.
    pub place: Option<(&'a Spot, Option<u32>)>,
    /// Who contributed, with what they're called.
    pub faces: Vec<(Picture, String)>,
    /// "Limit Reached"
    pub note: Option<&'static str>,
    pub focus: FocusHandle,
}

type OpenOne = Rc<dyn Fn(u64, &str, &mut Window, &mut App)>;
type OpenMenu = Rc<dyn Fn(usize, Point<Pixels>, Option<Pixels>, &mut Window, &mut App)>;

/// What a card does.
#[derive(Clone)]
pub struct Does {
    pub open: OpenOne,
    /// The menu of a system, by its index: at a place in the window, or under
    /// a line this high.
    pub menu: OpenMenu,
    /// What it's in: see [`reveal`].
    pub scroll: ScrollHandle,
}

/// What a card keeps from one frame to the next.
#[derive(Default)]
struct Light {
    over: bool,
    held: bool,
    glide: Glide,
}

/// A card or a line, as it is now.
struct Lit {
    state: Entity<Light>,
    focus: FocusHandle,
    /// From 0 to 1.
    light: f32,
    held: bool,
    ring: bool,
    /// Where it was drawn last.
    drawn: Rc<Cell<Bounds<Pixels>>>,
}

impl Lit {
    fn new(id: &SharedString, focus: &FocusHandle, window: &mut Window, cx: &mut App) -> Lit {
        let state = window.use_keyed_state(id.clone(), cx, |_, _| Light::default());
        let focus = focus.clone();
        let ring = frame::shows_ring(&focus, window);
        let (now, still) = (Instant::now(), motion::is_less(cx));
        // gpui keeps the pointer's last place once it left.
        let here = window.is_window_hovered();
        let (light, held, moves) = state.update(cx, |state, _| {
            let lit = state.over && here;
            let (to, long) = if lit { (1., LIGHTS) } else { (0., DIMS) };
            state.glide.head(to, long, still, now);
            (
                state.glide.at(now),
                state.held && lit,
                state.glide.moves(now),
            )
        });
        if moves {
            window.request_animation_frame();
        }
        Lit {
            state,
            focus,
            light,
            held,
            ring,
            drawn: Rc::default(),
        }
    }

    /// It's a link to the project's page.
    fn listen(
        &self,
        on: Stateful<Div>,
        card: &Card,
        does: &Does,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let (corporation, id) = (card.corporation, card.one.id.clone());
        let open = does.open.clone();
        let follow =
            Rc::new(move |window: &mut Window, cx: &mut App| open(corporation, &id, window, cx));
        let by_key = follow.clone();
        let (over, down, up) = (self.state.clone(), self.state.clone(), self.state.clone());
        let system = card.place.and_then(|(spot, _)| match spot.systems[..] {
            [system] => Some(system),
            _ => None,
        });
        let (menu, menu_by_key) = (does.menu.clone(), does.menu.clone());
        let drawn = self.drawn.clone();
        let shown = SharedString::from(format!("{}-shown", card.one.id));
        let reveal = reveal(shown, self.ring, &does.scroll, &self.drawn, window, cx);
        on.role(Role::Link)
            .aria_label(SharedString::from(said(card)))
            .track_focus(&self.focus)
            .cursor_pointer()
            .on_hover(move |is, _, cx| {
                over.update(cx, |light, cx| {
                    light.over = *is;
                    light.held &= *is;
                    cx.notify();
                })
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                down.update(cx, |light, cx| {
                    light.held = true;
                    cx.notify();
                })
            })
            .capture_any_mouse_up(move |_, _, cx| {
                up.update(cx, |light, cx| {
                    if std::mem::take(&mut light.held) {
                        cx.notify();
                    }
                })
            })
            .on_click(move |ev, window, cx| {
                if frame::is_follow(ev) {
                    follow(window, cx);
                }
            })
            .on_key_down(move |ev, window, cx| {
                if frame::follows(ev) {
                    cx.stop_propagation();
                    by_key(window, cx);
                } else if let Some(system) = system.filter(|_| frame::is_menu(ev)) {
                    cx.stop_propagation();
                    let drawn = drawn.get();
                    let high = drawn.size.height;
                    menu_by_key(system, drawn.bottom_left(), Some(high), window, cx);
                }
            })
            .when_some(system, |d, system| {
                d.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    cx.stop_propagation();
                    menu(system, ev.position, None, window, cx);
                })
            })
            .child(reveal)
    }
}

/// A child of what's in `scroll`: brings it into sight once the keyboard gets
/// there, which `ring` says. Where it's drawn is in `drawn`.
pub fn reveal(
    id: SharedString,
    ring: bool,
    scroll: &ScrollHandle,
    drawn: &Rc<Cell<Bounds<Pixels>>>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let shown = window.use_keyed_state(id, cx, |_, _| false);
    let (scroll, drawn) = (scroll.clone(), drawn.clone());
    canvas(
        move |now, window, cx| {
            drawn.set(now);
            if ring == *shown.read(cx) {
                return;
            }
            shown.update(cx, |shown, _| *shown = ring);
            let view = scroll.bounds();
            let by = if now.top() < view.top() {
                view.top() - now.top() + size::S8
            } else {
                (view.bottom() - now.bottom() - size::S8).min(Pixels::ZERO)
            };
            if ring && by != Pixels::ZERO {
                let mut offset = scroll.offset();
                offset.y = (offset.y + by).min(Pixels::ZERO);
                scroll.set_offset(offset);
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// For a screen reader.
fn said(card: &Card) -> String {
    let one = card.one;
    let done = (one.share() * 100.) as u32;
    let mut parts = vec![one.name.clone()];
    let kind = one.kind.map(|k| k.name.to_string());
    parts.extend(kind.filter(|name| !name.is_empty()));
    parts.push(format!("{done}% done"));
    if let Some((spot, far)) = card.place {
        parts.extend(spot.name.clone());
        parts.extend(far.map(away));
    }
    parts.extend(one.reward.map(|r| isk(r.remaining)));
    parts.extend(card.note.map(String::from));
    let names: Vec<&str> = card.faces.iter().map(|(_, name)| &name[..]).collect();
    if !names.is_empty() {
        parts.push(format!("contributed: {}", listed(&names)));
    }
    parts.join(", ")
}

pub fn of_mark(mark: Mark) -> &'static str {
    match mark {
        Mark::Rats => art::RATS,
        Mark::Ships => art::SHIPS,
        Mark::Complex => art::COMPLEX,
        Mark::Deliver => art::DELIVER,
        Mark::Make => art::MAKE,
        Mark::Mine => art::MINE,
        Mark::Boost => art::BOOST,
        Mark::Scan => art::SCAN,
        Mark::Salvage => art::SALVAGE,
        Mark::Points => art::POINTS,
        Mark::Isk => art::ISK,
        Mark::Whom => art::WHOM,
        Mark::Other => art::OTHER,
    }
}

pub fn of_career(career: Career) -> &'static str {
    match career {
        Career::Enforcer => art::ENFORCER,
        Career::Explorer => art::EXPLORER,
        Career::Industrialist => art::INDUSTRIALIST,
        Career::Soldier => art::SOLDIER,
    }
}

pub fn behind(career: Career) -> &'static str {
    match career {
        Career::Enforcer => art::BEHIND_ENFORCER,
        Career::Explorer => art::BEHIND_EXPLORER,
        Career::Industrialist => art::BEHIND_INDUSTRIALIST,
        Career::Soldier => art::BEHIND_SOLDIER,
    }
}

/// The shape behind a card, or `times` as large behind a page's head.
pub fn shape(career: Option<Career>, ink: Hsla, times: f32) -> Option<impl IntoElement> {
    let shape = art::behind(behind(career?));
    let shape = shape.w(size::BEHIND_W * times).h(size::BEHIND_H * times);
    Some(
        shape
            .absolute()
            .top_0()
            .left_0()
            .text_color(ink.opacity(CardInk::SHAPE)),
    )
}

/// How far a project is, with a light around what's done.
pub fn progress(side: Pixels, share: f32, ink: Hsla, t: &Tokens) -> Div {
    let track = color(t.map_background).opacity(TRACK);
    let drawn = canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let wide = size::CARD_RING_WIDE;
            let done = |ink| Part {
                share,
                ink,
                thin: false,
            };
            paint_ring(&[], track, wide, b, window);
            for (more, strong) in GLOW {
                let more = size::LINE * more;
                let part = [done(ink.opacity(strong))];
                let around = b.dilate(more / 2.);
                paint_ring(
                    &part,
                    gpui::transparent_black(),
                    wide + more,
                    around,
                    window,
                );
            }
            paint_ring(&[done(ink)], gpui::transparent_black(), wide, b, window);
        },
    );
    square(side).relative().child(drawn.absolute().inset_0())
}

/// A character's portrait, round.
pub fn face(picture: Picture, side: Pixels, t: &Tokens) -> Div {
    let there = square(side).rounded_full().bg(color(t.surface_sunken));
    match picture {
        Some(picture) => there.child(img(picture).size(side).rounded_full()),
        None => there.child(
            Icon::new(icons::PILOT)
                .size(size::CARD_MARK_ICON)
                .text_color(color(t.text_secondary)),
        ),
    }
}

fn faces(all: &[(Picture, String)], ink: Rgb, t: &Tokens) -> Div {
    let more = all.len().saturating_sub(FACES);
    let shown = all
        .iter()
        .take(FACES)
        .enumerate()
        .map(|(i, (picture, name))| {
            let face = face(picture.clone(), size::CARD_FACE, t).when(i > 0, |d| d.ml(-size::S4));
            face.id(("face", i)).tip(name.clone())
        });
    let more = (more > 0).then(|| {
        let others: Vec<&str> = all[FACES..].iter().map(|(_, name)| &name[..]).collect();
        let count = div().id("more-faces").pl(size::S4).text_size(text::COUNT);
        let count = count.text_color(color(ink)).child(format!("+{more}"));
        count.tip(listed(&others))
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .children(shown)
        .children(more)
}

/// The colours that a system's security has under words, and those words'.
fn on_security(security: f32, amount: f32, t: &Tokens) -> (Hsla, Hsla) {
    let under = t.surface.mix(Rgb(security_color(security)), amount);
    let light = t.text_strong.contrast(under) >= 4.5;
    let ink = if light {
        t.text_strong
    } else {
        t.map_background
    };
    (color(under), color(ink))
}

/// "1 jump | SV5-8N -0.2 | +2"
fn chip(card: &Card, ink: &CardInk, t: &Tokens) -> Option<Stateful<Div>> {
    let (spot, far) = card.place?;
    let name = spot.name.clone();
    let part = || {
        let part = div().h(size::S16).line_height(size::S16);
        part.px(size::S4).whitespace_nowrap()
    };
    let named = match spot.systems[..] {
        [system] => {
            let system = &eve_data::universe().systems[system];
            let (name_fill, name_ink) = on_security(system.security, 0.35, t);
            let (fill, sec_ink) = on_security(system.security, 0.65, t);
            let security = format!("{:.1}", rounded_security(system.security));
            div()
                .flex()
                .min_w_0()
                .child(
                    part()
                        .min_w_0()
                        .truncate()
                        .bg(name_fill)
                        .text_color(name_ink)
                        .child(system.name.clone()),
                )
                .child(
                    part()
                        .flex_none()
                        .bg(fill)
                        .text_color(sec_ink)
                        .child(security),
                )
        }
        _ => div().flex().min_w_0().child(
            part()
                .min_w_0()
                .truncate()
                .bg(color(ink.mark))
                .text_color(color(t.text_strong))
                .child(name?),
        ),
    };
    // Inside a region or a constellation it's no "Current System".
    let far = far.map(|far| match far {
        0 if spot.systems.len() > 1 => "Here".to_string(),
        far => away(far),
    });
    let more = card.one.spots.len() - 1;
    let names = card.one.spots.iter().filter_map(|s| s.name.as_deref());
    let first = spot.name.as_deref();
    let others = names.filter(|name| Some(*name) != first);
    let names: Vec<&str> = first.into_iter().chain(others).collect();
    let quiet = |says: String| {
        let quiet = div()
            .flex_none()
            .px(size::S8)
            .text_color(color(t.text_secondary));
        quiet.whitespace_nowrap().child(says)
    };
    Some(
        div()
            .id("place")
            .flex()
            .items_center()
            .min_w_0()
            .max_w_full()
            .h(size::CARD_CHIP)
            .bg(color(t.map_background))
            .text_size(text::COUNT)
            .when(far.is_none(), |d| d.pl(size::S2))
            .children(far.map(quiet))
            .child(named)
            .pr(size::S2)
            .when(more > 0, |d| d.child(quiet(format!("+{more}"))))
            .tip(listed(&names)),
    )
}

/// What there is to do, and for which path: round marks.
fn marks(one: &One, ink: &CardInk, t: &Tokens) -> Div {
    let mark = |drawing, says: &'static str| {
        square(size::CARD_MARK)
            .id(says)
            .rounded_full()
            .bg(color(ink.mark))
            .child(
                art::icon(drawing)
                    .size(size::CARD_MARK_ICON)
                    .text_color(color(t.text_strong)),
            )
            .when(!says.is_empty(), |d| d.tip(says))
    };
    let kind = one.kind.map(|k| mark(of_mark(k.mark), k.name));
    let career = one.career.map(|c| mark(of_career(c), c.name()));
    let marks = div().flex().flex_none().gap(size::S4);
    marks.children(career).children(kind)
}

fn outline(b: Bounds<Pixels>, cut: Pixels) -> [Point<Pixels>; 5] {
    [
        b.origin,
        b.top_right(),
        point(b.right(), b.bottom() - cut),
        point(b.right() - cut, b.bottom()),
        b.bottom_left(),
    ]
}

fn paint(corners: &[Point<Pixels>], ink: Hsla, stroke: Option<Pixels>, window: &mut Window) {
    let mut path = match stroke {
        Some(wide) => PathBuilder::stroke(wide),
        None => PathBuilder::fill(),
    };
    path.move_to(corners[0]);
    for corner in &corners[1..] {
        path.line_to(*corner);
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

/// The card's ground: with a cut corner, and its last line.
fn ground(ink: &CardInk) -> impl IntoElement {
    let (fill, last) = (color(ink.fill), color(ink.last));
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            paint(&outline(b, size::CARD_CUT), fill, None, window);
            let mut foot = b;
            foot.origin.y = b.bottom() - size::CARD_LAST;
            foot.size.height = size::CARD_LAST;
            paint(&outline(foot, size::CARD_CUT), last, None, window);
        },
    )
    .absolute()
    .inset_0()
}

/// The line at its left, which shines as it lights up.
fn edge(ink: &CardInk, light: f32) -> Div {
    let line = color(ink.ring);
    let shine = color(ink.tint).opacity(0.3 + 0.3 * light);
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .w(size::CARD_SHINE * (0.6 + 0.6 * light))
        .bg(linear_gradient(
            90.,
            linear_color_stop(shine, 0.),
            linear_color_stop(shine.opacity(0.), 1.),
        ))
        .child(div().h_full().w(size::PROJECT_EDGE).bg(line))
}

pub fn card(card: Card, does: &Does, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(window, cx);
    let one = card.one;
    let id = SharedString::from(format!("card-{}", one.id));
    let lit = Lit::new(&id, &card.focus, window, cx);
    let ink = t.card(one.is_completed(), lit.light, lit.held);
    let dim = color(ink.dim);
    let kind = one.kind.map(|k| k.name).unwrap_or_default();
    let ring = lit.ring.then(|| color(t.border_primary));
    let ring = ring.map(|ring| {
        canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let corners = outline(b, size::CARD_CUT);
                paint(&corners, ring, Some(size::LINE), window)
            },
        )
        .absolute()
        .inset_0()
    });
    let pays = one.reward.map(|r| {
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .child(art::icon(art::ISK).size(size::ICON).text_color(dim))
            .child(isk(r.remaining))
    });
    let name_id = SharedString::from(format!("name-{}", one.id));
    let cut = window.use_keyed_state(name_id.clone(), cx, |_, _| false);
    let name = div()
        .id(name_id)
        .absolute()
        .top(size::CARD_NAME)
        .left(size::S16)
        .right(size::S12)
        .h(size::CARD_NAME_LINE * 2.)
        .line_clamp(2)
        .text_ellipsis()
        .text_size(text::CARD_TITLE)
        .line_height(size::CARD_NAME_LINE)
        .font_weight(FontWeight::BOLD)
        .text_color(color(t.text_strong))
        .when(*cut.read(cx), |d| d.tip(one.name.clone()))
        .child(one.name.clone())
        .child(cut_after(2, one.name.clone().into(), cut));
    let foot = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .items_center()
        .gap(size::S8)
        .h(size::CARD_LAST)
        .pl(size::S16)
        .pr(size::S16)
        .text_size(text::BODY)
        .children(pays)
        .child(div().flex_1())
        .children(card.note.map(|note| {
            let note = div().text_size(text::DETAIL).text_color(dim).child(note);
            note.whitespace_nowrap()
        }))
        .child(faces(&card.faces, ink.dim, &t));
    let on = div()
        .id(id)
        .relative()
        .flex_1()
        .min_w_0()
        .h(size::CARD_H)
        .overflow_hidden()
        .text_color(color(t.text));
    lit.listen(on, &card, does, window, cx)
        .child(ground(&ink))
        .children(shape(one.career, color(ink.tint), 1.))
        .child(edge(&ink, lit.light))
        .child(
            div()
                .absolute()
                .top(size::S12)
                .left(size::S16)
                .right(size::CARD_RING + size::S24)
                .flex()
                .items_center()
                .gap(size::S8)
                .text_size(text::DETAIL)
                .text_color(dim)
                .child(marks(one, &ink, &t))
                .child(div().flex_1().min_w_0().child(Truncated::new("kind", kind))),
        )
        .children(chip(&card, &ink, &t).map(|chip| {
            // It ends before the ring.
            let line = div().absolute().top(size::CARD_PLACE).left(size::S16);
            let line = line.right(size::CARD_RING + size::S24);
            line.flex().child(chip)
        }))
        .child(
            progress(size::CARD_RING, one.share(), color(ink.ring), &t)
                .absolute()
                .top(size::S16)
                .right(size::S16),
        )
        .child(name)
        .child(foot)
        .children(ring)
        .into_any_element()
}

/// What a line of the list has room for.
#[derive(Clone, Copy)]
pub struct Room {
    pub places: bool,
    pub pays: bool,
    pub faces: bool,
}

/// The same as a line of the list.
pub fn line(card: Card, does: &Does, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(window, cx);
    let one = card.one;
    let id = SharedString::from(format!("line-{}", one.id));
    let lit = Lit::new(&id, &card.focus, window, cx);
    let ink = t.card(one.is_completed(), lit.light, lit.held);
    let name = SharedString::from(format!("name-{}", one.id));
    let place = div().flex_none().w(size::PROJECT_PLACE).overflow_hidden();
    let pays = one.reward.map(|r| isk(r.remaining));
    let on = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .gap(size::S12)
        .h(size::PROJECT_ROW)
        .px(size::S12)
        .bg(color(ink.fill))
        .text_size(text::BODY)
        .text_color(color(t.text));
    lit.listen(on, &card, does, window, cx)
        .child(edge(&ink, lit.light))
        .child(marks(one, &ink, &t).w(size::CARD_MARK * 2. + size::S4))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(color(t.text_strong))
                .child(Truncated::new(name, one.name.clone())),
        )
        .when(room.places, |d| {
            let chip = chip(&card, &ink, &t);
            d.child(place.flex().children(chip))
        })
        .when(room.faces, |d| {
            let faces = faces(&card.faces, ink.dim, &t);
            let faces = div().flex().flex_none().w(size::PROJECT_FACES).child(faces);
            d.child(faces.justify_end())
        })
        .when(room.pays, |d| {
            let pays = div().flex_none().w(size::PROJECT_PAYS).children(pays);
            d.child(pays.text_right().whitespace_nowrap())
        })
        .child(progress(size::CARD_MARK, one.share(), color(ink.ring), &t))
        .when(lit.ring, |d| {
            d.child(frame::edge_ring(color(t.border_primary)))
        })
        .into_any_element()
}
