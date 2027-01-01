//! The list of the accounts or of the characters, with their portraits, to
//! pick one, or several. Characters are under their account, and can be moved
//! to another: dragged there, or by their menu.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, point, Bounds, KeyDownEvent, MouseButton, MouseDownEvent, Point, RenderImage,
    StyleRefinement,
};

use super::files::Owner;
use super::*;
use crate::panel::kit::{picture, search, ContextMenu, MenuItem, Tip as _, Truncated};
use crate::panel::pilots::{Drawn, Known, Viewer};
use crate::panel::screens::characters::DragGhost;
use crate::pilots::pictures::Picture;

const NO_ACCOUNT: &str = "No account";
const RENEW: &str = "Needs a new login";
const UNFOUND: &str = "No settings found";

/// A character's row, for what changes in it under the pointer.
const ROW: &str = "character";

/// A character on its way to another account.
struct Dragged {
    id: u64,
    from: Option<u64>,
}

/// The menu of a character in the list, and whose it is.
struct RowMenu {
    menu: Entity<ContextMenu>,
    of: u64,
}

impl RowMenu {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        // The row stays lit while it's open.
        cx.observe(&menu, |_, _, cx| cx.notify()).detach();
        RowMenu { menu, of: 0 }
    }

    /// Open it for a character. `by_key`: under its row, this high.
    fn open(
        &mut self,
        of: u64,
        files: &Entity<Files>,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = files.read(cx);
        let Some(owner) = (read.owners(Who::Character).iter()).find(|o| o.id == of) else {
            return;
        };
        let to = |label: SharedString, account: Option<u64>| {
            let files = files.clone();
            let item = MenuItem::new(label, move |_, cx| {
                files.update(cx, |f, cx| f.move_to(of, account, cx))
            });
            match account == owner.account {
                true => item.blocked(Some("Current")),
                false => item,
            }
        };
        let accounts = read.owners(Who::Account).iter();
        let accounts = accounts.map(|a| to(a.name.clone().into(), Some(a.id)));
        let accounts = vec![accounts.collect(), vec![to("No Account".into(), None)]];
        let long = search::is_long(accounts.iter().map(Vec::len).sum());
        let unnamed = (!owner.is_named()).then_some("Name not known");
        let item = MenuItem::submenu_of("Move to Account", accounts)
            .filtered(long)
            .blocked(unnamed);
        self.of = of;
        (self.menu).update(cx, |m, cx| m.open(vec![vec![item]], at, by_key, window, cx));
        cx.notify();
    }
}

/// A list of all of `who`, those in `picked` marked. With `many`, each has a
/// checkbox. `on_pick` gets the ID of the one clicked: what it does to
/// `picked` is the caller's.
#[allow(clippy::too_many_arguments)]
pub fn picker(
    id: &'static str,
    who: Who,
    files: &Entity<Files>,
    picked: &[u64],
    many: bool,
    on_pick: impl Fn(u64, &mut Window, &mut App) + 'static,
    shared: &Shared,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    picker_of(
        id,
        who,
        |_| true,
        None,
        &[],
        files,
        picked,
        many,
        on_pick,
        shared,
        window,
        cx,
    )
}

/// The same, of those `listed` alone. `source` is copied to the others: it has
/// the main's crown for a checkbox, with this in its tooltip. Nothing can be
/// copied to those `unfound`: they're last, and can't be ticked.
#[allow(clippy::too_many_arguments)]
pub fn picker_of(
    id: &'static str,
    who: Who,
    listed: impl Fn(&Owner) -> bool,
    source: Option<(u64, SharedString)>,
    unfound: &[String],
    files: &Entity<Files>,
    picked: &[u64],
    many: bool,
    on_pick: impl Fn(u64, &mut Window, &mut App) + 'static,
    shared: &Shared,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    list(
        id,
        who,
        listed,
        source,
        unfound,
        files,
        picked,
        many,
        |_| None,
        on_pick,
        shared,
        window,
        cx,
    )
}

/// All characters, to pick one. `renew`: why one has to log in again, if so.
#[allow(clippy::too_many_arguments)]
pub fn picker_with_logins(
    id: &'static str,
    files: &Entity<Files>,
    picked: &[u64],
    renew: impl Fn(&Owner) -> Option<String>,
    on_pick: impl Fn(u64, &mut Window, &mut App) + 'static,
    shared: &Shared,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    list(
        id,
        Who::Character,
        |_| true,
        None,
        &[],
        files,
        picked,
        false,
        renew,
        on_pick,
        shared,
        window,
        cx,
    )
}

/// What all of these draw.
#[allow(clippy::too_many_arguments)]
fn list(
    id: &'static str,
    who: Who,
    listed: impl Fn(&Owner) -> bool,
    source: Option<(u64, SharedString)>,
    unfound: &[String],
    files: &Entity<Files>,
    picked: &[u64],
    many: bool,
    renew: impl Fn(&Owner) -> Option<String>,
    on_pick: impl Fn(u64, &mut Window, &mut App) + 'static,
    shared: &Shared,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let t = tokens(window, cx);
    let side = face_side(window);
    let on_pick = Rc::new(on_pick);
    let menu = window.use_keyed_state((id, 2usize), cx, RowMenu::new);
    let lit = Some(menu.read(cx)).filter(|m| m.menu.read(cx).is_open());
    let lit = lit.map(|m| m.of);
    let entity = files;
    let files = files.read(cx);
    let loaded = files.loaded();
    let pilots = shared.pilots.read(cx);
    let main = shared.config(cx).main_character.as_ref();
    let dragging = files.dragged().is_some();
    // A portrait is as far from the grip as from a checkbox.
    let inset = match many {
        true => size::GRIP,
        false => size::GRIP + size::S8,
    };
    let rows: Vec<_> = (files.owners(who).iter())
        .filter(|owner| listed(owner))
        .map(|owner| {
            let grouped = who == Who::Character;
            let face = face_of(owner, side, pilots);
            let is_main = grouped && main == Some(&owner.name);
            let is_picked = picked.contains(&owner.id);
            let renew = renew(owner);
            let source = (source.as_ref()).filter(|(id, _)| *id == owner.id);
            let crown = |tip: SharedString| {
                div()
                    .id((ElementId::from(id), format!("main-{}", owner.id)))
                    .flex_none()
                    .tip(tip)
                    .child(icons::main().size(size::ICON).text_color(color(t.primary)))
            };
            let words = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(size::S8)
                        .text_size(text::BODY)
                        .child(
                            // A long name gives way to it. Without an id,
                            // its colour wouldn't follow the pointer.
                            div()
                                .id((ElementId::from(id), format!("name-{}", owner.id)))
                                .min_w_0()
                                .when(is_main && (many || !is_picked), |d| {
                                    // The accent can't be read on a row
                                    // that's lit.
                                    let plain = color(t.on_fill().primary);
                                    match dragging || lit == Some(owner.id) {
                                        true => d.text_color(plain),
                                        false => d
                                            .text_color(color(t.primary))
                                            .group_hover(ROW, move |s| s.text_color(plain)),
                                    }
                                })
                                .child(Truncated::new((id, owner.id), owner.name.clone())),
                        )
                        .when(is_main && source.is_none(), |d| {
                            d.child(crown("Main".into()))
                        }),
                )
                .when(!grouped && !owner.note.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(text::DETAIL)
                            .text_color(color(t.text_secondary))
                            .child(Truncated::new(
                                (ElementId::from(id), format!("note-{}", owner.id)),
                                owner.note.clone(),
                            )),
                    )
                });
            let words = words.children(renew.clone().map(|why| {
                div()
                    .id((ElementId::from(id), format!("renew-{}", owner.id)))
                    // Not cut off: that takes the bottom of its letters, too.
                    .whitespace_nowrap()
                    .text_size(text::DETAIL)
                    .text_color(color(match is_picked || lit == Some(owner.id) {
                        true => t.text,
                        false => t.on_menu().text_secondary,
                    }))
                    .tip(why)
                    .child(RENEW)
            }));
            // Its place is there also when it can't be moved.
            let grip = (grouped && owner.is_named()).then(|| {
                div()
                    .id((ElementId::from(id), format!("grip-{}", owner.id)))
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(size::GRIP)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_grab()
                    .text_color(color(match is_picked && !many {
                        true => t.text,
                        false => t.text_secondary,
                    }))
                    .hover(|s| s.text_color(color(t.text_strong)))
                    .tip("Drag to another account, right click for more")
                    .child(Icon::new(icons::GRIP).size(size::ICON))
            });
            let line = div()
                .relative()
                .flex()
                .items_center()
                .gap(size::S8)
                .min_h(match grouped {
                    true => size::CHARACTER_ROW,
                    false => size::ASSET_ROW,
                })
                .px(size::S8)
                .when(grouped, |d| d.pl(inset))
                .children(grip)
                .when(many, |d| match source {
                    // As wide as a checkbox, so the portraits line up.
                    Some((_, tip)) => d.child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_center()
                            .w(size::CHECKBOX)
                            .child(crown(format!("Main, {tip}").into())),
                    ),
                    None => d.child(crate::panel::kit::check_mark(is_picked, false, &t)),
                })
                .child(picture(
                    face,
                    match grouped {
                        true => size::CHARACTER_PICTURE,
                        false => size::ASSET_PICTURE,
                    },
                    icons::portrait(),
                    color(t.text_secondary),
                ))
                .child(words);
            let mut says = owner.name.clone();
            if is_main {
                says.push_str(", Main");
            }
            if !owner.note.is_empty() {
                says = format!("{says}, {}", owner.note);
            } else if grouped {
                says = format!("{says}, {NO_ACCOUNT}");
            }
            if renew.is_some() {
                says = format!("{says}, {RENEW}");
            }
            let (on_pick, of) = (on_pick.clone(), owner.id);
            let row = ElementId::from((ElementId::from(id), owner.id.to_string()));
            let pick = Pick::new(row, says, is_picked, line).lit(lit == Some(owner.id));
            let pick = match source {
                Some(_) => pick,
                None => (pick.ticks(many)).on_pick(move |window, cx| on_pick(of, window, cx)),
            };
            let row = div().flex_none().w_full();
            let row = match grouped {
                true => row.child(movable(pick, id, owner, entity, &menu)),
                false => row.child(pick),
            };
            // The account of who's copied is lit as well.
            (owner, is_picked || source.is_some(), row)
        })
        .collect();
    // Those of an account together, on its card.
    let nobody = rows.is_empty();
    let mut cards: Vec<gpui::AnyElement> = Vec::new();
    if who == Who::Character {
        let mut there: Vec<Card> = Vec::new();
        let somewhere = !files.owners(Who::Account).is_empty();
        for (owner, is_picked, row) in rows {
            if there.last().is_none_or(|c| c.account != owner.account) {
                there.push(Card::new(owner.account, &owner.note));
            }
            let card = there.last_mut().expect("just added");
            card.picked |= is_picked;
            card.hints |= owner.account.is_none() && owner.is_named() && somewhere;
            card.rows.push(row);
        }
        // Accounts without characters come up while one is dragged, last, so
        // that nothing moves under the pointer.
        if dragging {
            let accounts = files.owners(Who::Account).iter();
            let all = accounts.map(|a| Card::new(Some(a.id), &a.name));
            let all = all.chain([Card::new(None, "")]);
            let missing = |c: &Card| there.iter().all(|t| t.account != c.account);
            let others: Vec<_> = all.filter(missing).collect();
            there.extend(others);
        }
        let there = there.into_iter();
        cards.extend(there.map(|c| c.draw(id, inset, dragging, entity, &t).into_any_element()));
    } else {
        cards.extend(rows.into_iter().map(|(.., row)| row.into_any_element()));
    }
    want_faces(entity, side, shared, cx);
    let empty = (loaded && nobody).then(|| {
        let none = match who {
            Who::Account => "No account has settings on this computer yet.",
            Who::Character => "No character has settings on this computer yet.",
        };
        Note::new(none, Tone::Secondary)
    });
    let unfound = unfound.iter().map(|name| unfound_row(id, name, inset, &t));
    let unfound: Vec<_> = unfound.collect();
    let still = entity.clone();
    div()
        .id((id, 0usize))
        .on_hover(move |over, _, cx| still.update(cx, |f, cx| f.pointed(*over, cx)))
        .size_full()
        .min_h_0()
        .child({
            let all = column(match who {
                Who::Account => size::S2,
                Who::Character => size::S8,
            });
            let all = all.children(empty).children(cards).children(unfound);
            all.p(size::S8).overflow_y_scrollbar()
        })
        .child(menu.read(cx).menu.clone())
}

/// A character whose settings weren't found, as the others but disabled.
fn unfound_row(id: &'static str, name: &str, inset: Pixels, t: &Tokens) -> impl IntoElement {
    let ink = color(t.text_disabled_label);
    let key = |part: &str| (ElementId::from(id), format!("unfound-{part}-{name}"));
    let row = gpui_base::Checkbox::new(key("row"))
        .disabled(true)
        .accessibility_label(format!("{name}, {UNFOUND}"))
        .flex()
        .items_center()
        .gap(size::S8)
        .min_h(size::CHARACTER_ROW)
        .pr(size::S8)
        // As far in as on a card, whose edge is at its left.
        .pl(size::LINE + size::CARD_EDGE + inset)
        .text_color(ink)
        .child(crate::panel::kit::check_mark(false, true, t))
        .child(picture(
            None,
            size::CHARACTER_PICTURE,
            icons::portrait(),
            ink,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(text::BODY)
                        .child(Truncated::new(key("name"), name.to_string())),
                )
                .child(div().text_size(text::DETAIL).child(UNFOUND)),
        );
    div()
        .id(key("tip"))
        .flex_none()
        .tip("Log in with it once, in EVE.")
        .child(row)
}

/// An account with its characters, or those whose account isn't known: one of
/// another can be dropped anywhere on it.
struct Card {
    account: Option<u64>,
    name: SharedString,
    /// One of its characters is picked.
    picked: bool,
    /// It says that they can be dragged away.
    hints: bool,
    rows: Vec<gpui::Div>,
}

impl Card {
    fn new(account: Option<u64>, name: &str) -> Self {
        Card {
            account,
            name: match account {
                Some(_) => SharedString::from(name.to_string()),
                None => NO_ACCOUNT.into(),
            },
            picked: false,
            hints: false,
            rows: Vec::new(),
        }
    }

    fn draw(
        self,
        id: &'static str,
        inset: Pixels,
        dragging: bool,
        files: &Entity<Files>,
        t: &Tokens,
    ) -> impl IntoElement {
        let account = self.account;
        let edge = match account {
            None => t.text_disabled,
            Some(_) if self.picked => t.primary,
            Some(_) => t.border_control,
        };
        // Dim text can't be read on the card that's lit. Else as on a menu,
        // which is as light.
        let dim = color(match dragging {
            true => t.text,
            false => t.on_menu().text_secondary,
        });
        let foot = || {
            div()
                .flex()
                .items_center()
                .h(size::CARD_FOOT)
                .pr(size::S8)
                .pl(inset)
                .text_size(text::DETAIL)
                .text_color(dim)
        };
        let hint = self
            .hints
            .then(|| foot().child("Drag a character to its account."));
        let (over, fill) = (color(t.border_primary), color(t.hover));
        let files = files.clone();
        let of = account.map_or("none".into(), |a| a.to_string());
        let name = Truncated::new((ElementId::from(id), format!("account-{of}")), self.name);
        div()
            .id((ElementId::from(id), format!("card-{of}")))
            .relative()
            .flex()
            .flex_none()
            .flex_col()
            .w_full()
            .pl(size::CARD_EDGE)
            .border(size::LINE)
            .border_color(gpui::transparent_black())
            .bg(color(t.surface_raised))
            .drag_over::<Dragged>(move |s: StyleRefinement, d, _, _| match d.from == account {
                true => s,
                false => s.border_color(over).bg(fill),
            })
            .on_drop(move |d: &Dragged, _, cx| {
                if d.from != account {
                    files.update(cx, |f, cx| f.move_to(d.id, account, cx));
                }
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(size::CARD_EDGE)
                    .bg(color(edge)),
            )
            .children(self.rows)
            .children(hint)
            .child(foot().justify_end().child(div().min_w_0().child(name)))
    }
}

/// A character's row, to drag to another account or to move by its menu.
fn movable(
    pick: Pick,
    id: &'static str,
    owner: &Owner,
    files: &Entity<Files>,
    menu: &Entity<RowMenu>,
) -> impl IntoElement {
    let of = owner.id;
    let place = Rc::new(Cell::new(Bounds::default()));
    let measured = place.clone();
    let (by_pointer, by_key) = ((menu.clone(), files.clone()), (menu.clone(), files.clone()));
    let row = div()
        .id((ElementId::from(id), format!("row-{of}")))
        .group(ROW)
        .relative()
        .child(pick)
        .child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_mouse_down(
            MouseButton::Right,
            move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let (menu, files) = &by_pointer;
                menu.update(cx, |m, cx| m.open(of, files, ev.position, None, window, cx));
            },
        )
        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
            let keys = &ev.keystroke;
            if keys.key == "menu" || (keys.key == "f10" && keys.modifiers.shift) {
                cx.stop_propagation();
                let (menu, files) = &by_key;
                let row: Bounds<Pixels> = place.get();
                let at = row.bottom_left() + point(size::S24, Pixels::ZERO);
                let high = Some(row.size.height);
                menu.update(cx, |m, cx| m.open(of, files, at, high, window, cx));
            }
        });
    if !owner.is_named() {
        return row;
    }
    let dragged = Dragged {
        id: of,
        from: owner.account,
    };
    let (name, files) = (SharedString::from(owner.name.clone()), files.clone());
    row.cursor_grabbing().on_drag(dragged, move |d, _, _, cx| {
        files.update(cx, |f, cx| f.drag(Some(d.id), cx));
        let (files, name) = (files.clone(), name.clone());
        cx.new(|cx| {
            // Dropped, wherever that was.
            cx.on_release(move |_, cx| files.update(cx, |f, cx| f.drag(None, cx)))
                .detach();
            DragGhost(name)
        })
    })
}

/// How many pixels a side the portraits have, in the picker and elsewhere:
/// they're asked for once.
pub fn face_side(window: &Window) -> u32 {
    (f32::from(size::CHARACTER_PICTURE) * window.scale_factor()).round() as u32
}

/// Its portrait, once it's there.
pub fn face_of(owner: &Owner, side: u32, pilots: &Known) -> Option<Arc<RenderImage>> {
    match pilots.drawn(Picture::Pilot(owner.face?), side) {
        Drawn::There(face) => Some(face),
        _ => None,
    }
}

/// Have the portraits of all accounts and characters looked up.
pub fn want_faces(files: &Entity<Files>, side: u32, shared: &Shared, cx: &mut App) {
    // Of both alike: another page may show the others.
    let faces = files.read(cx).all().filter_map(|o| o.face);
    let mut faces: Vec<_> = faces.map(|f| (Picture::Pilot(f), side)).collect();
    faces.dedup();
    let missing = (shared.pilots.read(cx)).missing_pictures(Viewer::EveSettings, faces);
    if let Some(missing) = missing {
        let pilots = shared.pilots.clone();
        cx.defer(move |cx| {
            pilots.update(cx, |p, cx| {
                p.open(Viewer::EveSettings, cx);
                p.want(Viewer::EveSettings, missing, cx);
            })
        });
    }
}
