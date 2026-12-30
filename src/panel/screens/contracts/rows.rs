//! How each line of the list is drawn. In a wide window the ISK and the time
//! have a column each; in a narrow one the time goes below the ISK, and the
//! system below the title.

use std::rc::Rc;

use gpui::{
    div, prelude::*, relative, AnyElement, App, Context, Div, Entity, FontWeight, MouseButton,
    Pixels, Role, SharedString, Window,
};

use super::model::{isk, Group, Line, Row, When};
use super::view::ContractsView;
use crate::contracts::Kind;
use crate::eve_data;
use crate::eve_notifications::words::Words;
use crate::panel::kit::{
    self, frame, icons, Link, MenuOn, NameLink, NamedLine, Tip as _, Truncated,
};
use crate::panel::pilots::Known;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};
use crate::pilots::pictures::Picture;
use crate::pilots::Page;

/// How high the row of one is.
pub fn height(compact: bool) -> Pixels {
    match compact {
        true => size::CHECK_ROW,
        false => size::ASSET_PICTURE + size::S16,
    }
}

/// What the rows are drawn from.
pub struct Drawing<'a> {
    pub view: &'a Entity<ContractsView>,
    pub this: &'a ContractsView,
    pub known: &'a Known,
    pub compact: bool,
    pub narrow: bool,
    /// With when they were issued.
    pub dated: bool,
    /// The pointer is on the window.
    pub here: bool,
    pub t: &'a Tokens,
}

impl Drawing<'_> {
    /// `over` keeps whether the pointer is on the row, and `pointed` is that
    /// now.
    pub fn line(
        &self,
        line: &Rc<Line>,
        over: Entity<bool>,
        pointed: bool,
        window: &Window,
    ) -> AnyElement {
        match &**line {
            Line::Band {
                group,
                count,
                sums,
                open,
            } => {
                let lit = pointed && open.is_some();
                let ink = if lit { self.t.on_fill() } else { *self.t };
                Drawing { t: &ink, ..*self }.band((*group, *count), sums, *open, over)
            }
            Line::Row(row) => {
                let lit = pointed || self.this.has_menu(row.id);
                let ink = if lit { self.t.on_fill() } else { *self.t };
                Drawing { t: &ink, ..*self }.row(row, over, window)
            }
        }
    }

    fn band(
        &self,
        (group, count): (Group, usize),
        sums: &[(String, &'static str)],
        open: Option<bool>,
        over: Entity<bool>,
    ) -> AnyElement {
        let t = self.t;
        let caret = open.map(|open| {
            let view = self.view.clone();
            let label = if open {
                "Hide Finished"
            } else {
                "Show Finished"
            };
            let fold = move |cx: &mut App| view.update(cx, |view, cx| view.fold(cx));
            Link::to("finished", label, fold).open(open).in_row()
        });
        let folds = open.is_some();
        // In a narrow one there's room for the first.
        let most = if self.narrow { 1 } else { sums.len() };
        let sums = sums.iter().take(most).map(|(sum, what)| {
            (div().flex().flex_none().gap(size::S4))
                .child(div().text_color(color(t.text)).child(sum.clone()))
                .child(*what)
        });
        let view = self.view.clone();
        div()
            .id(("band", group as usize))
            .flex()
            .items_center()
            .w_full()
            .gap(size::S8)
            .h(size::TABLE_ROW)
            .px(size::S12)
            .pr(size::S16)
            .bg(color(t.surface_header))
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .whitespace_nowrap()
            .children(caret)
            .child(
                (div().font_weight(FontWeight::BOLD))
                    .text_color(color(t.text))
                    .child(group.name()),
            )
            .child(count.to_string())
            .child(div().flex_1())
            .child(div().flex().gap(size::S16).children(sums))
            .when(folds, |d| {
                d.cursor_pointer()
                    .hover(|s| match self.here {
                        true => s.bg(color(t.hover)),
                        false => s,
                    })
                    .active(|s| s.bg(color(t.pressed)))
                    .on_hover(move |on, _, cx| {
                        over.update(cx, |over, cx| {
                            *over = *on;
                            cx.notify();
                        })
                    })
                    .on_click(move |_, _, cx| view.update(cx, |view, cx| view.fold(cx)))
            })
            .into_any_element()
    }

    fn row(&self, row: &Row, over: Entity<bool>, window: &Window) -> AnyElement {
        let t = self.t;
        let id = row.id;
        let (view, by_key) = (self.view.clone(), self.view.clone());
        let at_pointer = self.view.clone();
        let focus = self.this.focus_of(id);
        let ring = (focus.as_ref()).is_some_and(|focus| frame::shows_ring(focus, window));
        let details = row.details(!self.narrow);
        let wrote = row.wrote.as_ref().map(|wrote| format!("{wrote}, "));
        let own: Vec<&str> = row.own.iter().map(|(_, name)| name.as_str()).collect();
        let said = format!(
            "{}: {}{}, {details}, {}, {}",
            own.join(" to "),
            wrote.unwrap_or_default(),
            row.whole_title(),
            isk(row.isk),
            row.below()
        );
        div()
            .id(("row", id as usize))
            .role(Role::Button)
            .aria_label(SharedString::from(said))
            .when_some(focus, |d, focus| d.track_focus(&focus))
            .relative()
            .flex()
            .items_center()
            .w_full()
            .gap(size::S12)
            .h(height(self.compact))
            // The scrollbar lies over them.
            .px(size::S16)
            .text_size(text::BODY)
            .when(self.this.has_menu(id), |d| d.bg(color(t.hover)))
            .when(!self.compact, |d| {
                d.border_b_1().border_color(color(t.divider))
            })
            .cursor_pointer()
            .hover(|s| match self.here {
                true => s.bg(color(t.hover)),
                false => s,
            })
            .active(|s| s.bg(color(t.pressed)))
            .on_hover(move |on, _, cx| {
                over.update(cx, |over, cx| {
                    *over = *on;
                    cx.notify();
                })
            })
            .on_click(move |ev, window, cx| {
                if frame::is_follow(ev) {
                    view.update(cx, |view, cx| view.open(id, window, cx));
                }
            })
            .on_key_down(move |ev, window, cx| {
                if frame::is_press(ev) {
                    cx.stop_propagation();
                    if frame::follows(ev) {
                        by_key.update(cx, |view, cx| view.open(id, window, cx));
                    }
                }
            })
            .child(self.faces(row))
            .child(self.words(row, details))
            .children(self.at_the_right(row))
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
            .map(|d| {
                let menu = MenuOn::new(("menu", id as usize), d, move |at, by_key, window, cx| {
                    at_pointer.update(cx, |v, cx| v.open_menu(id, at, by_key, window, cx));
                });
                menu.into_any_element()
            })
    }

    /// Whose it is. Two of them share the room of one.
    fn faces(&self, row: &Row) -> Div {
        self.this.faces(&row.own, self.compact, self.known, self.t)
    }

    fn words(&self, row: &Row, details: Words) -> Div {
        let t = self.t;
        let id = row.id as usize;
        let is_below = self.narrow && !self.compact;
        // There the courier's place is in its title.
        let whole = is_below && row.kind == Kind::Courier && row.wrote.is_none();
        let title = match whole {
            true => row.whole_title(),
            false => row.title.clone(),
        };
        // What the issuer wrote goes first, and in a narrow one alone.
        let alone = self.narrow && row.wrote.is_some();
        let wrote = row.wrote.as_ref().map(|wrote| {
            let wrote = Truncated::new(("wrote", id), wrote.clone());
            let wrote = match alone {
                true if row.contents.is_empty() => wrote.note(row.title.clone()),
                true => wrote.note(row.contents.join("\n")),
                false => wrote,
            };
            let strong = div().min_w_0().text_color(color(t.text_strong));
            strong.child(wrote)
        });
        let ink = match wrote.is_some() {
            true => t.text_secondary,
            false => t.text_strong,
        };
        let title = Truncated::new(("title", id), title);
        let title = match row.contents.is_empty() {
            true => title,
            false => title.note(row.contents.join("\n")),
        };
        let title = (!alone).then(|| div().min_w_0().text_color(color(ink)).child(title));
        let title = title.map(|title| {
            // What the issuer wrote is cut before what's in it.
            title.when(wrote.is_some(), |d| {
                d.flex_none().max_w(relative(0.5)).pl(size::S4)
            })
        });
        let system = row.system.filter(|_| !whole);
        let first = (div().flex().min_w_0().items_center().gap(size::S4))
            .children(wrote)
            .children(title)
            .children(system.filter(|_| !is_below).map(|system| {
                (div().flex().flex_none().gap(size::S4))
                    .child(
                        div()
                            .text_color(color(t.text_secondary))
                            .child(row.toward()),
                    )
                    .child(self.system(row.id, system))
            }));
        let below = system.filter(|_| is_below).map(|system| {
            let dot = (!details.is_empty()).then_some("·");
            (div().flex().flex_none().gap(size::S4))
                .child(self.system(row.id, system))
                .children(dot)
        });
        let details = (div().flex().min_w_0().gap(size::S4))
            .text_size(text::DETAIL)
            .text_color(color(t.text_secondary))
            .children(below)
            .child(self.named(("details", id), &details, row.id));
        let all = div().flex().flex_1().min_w_0();
        match self.compact {
            false => all.flex_col().child(first).child(details),
            true if self.narrow => all.child(first),
            true => (all.items_center().gap(size::S12))
                .child(first)
                .child(details.flex_1()),
        }
    }

    /// Its system: a click shows it on the map, a right click has its menu.
    fn system(&self, of: u64, system: usize) -> AnyElement {
        self.this.system(self.view, of, system, "system", self.t)
    }

    /// `words` with their names as links.
    fn named(&self, id: (&'static str, usize), words: &Words, of: u64) -> NamedLine {
        named(id, words, of, self.view)
    }

    /// The ISK and the time.
    fn at_the_right(&self, row: &Row) -> Vec<Div> {
        let t = self.t;
        let strong = |says: String| div().text_color(color(t.text_strong)).child(says);
        let quiet = |says: String| {
            div()
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(says)
        };
        let column = || {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_end()
                .whitespace_nowrap()
        };
        let isk = strong(isk(row.isk));
        if self.narrow && !self.compact {
            return vec![column().child(isk).child(quiet(row.below()))];
        }
        let (time, what) = match &row.when {
            When::In(time, what) => (time.clone(), Some(what.to_string())),
            When::Since(what, ago) => (what.to_string(), ago.clone()),
        };
        if self.compact && self.narrow {
            let time = column().w(size::CONTRACT_TIME_NARROW).child(strong(time));
            return vec![column().child(isk), time];
        }
        if self.compact {
            let one = || column().flex_row().items_center().justify_end();
            let date = self.dated.then(|| {
                let date = row.issued.clone().map(quiet);
                one().w(size::CONTRACT_DATE).children(date)
            });
            let what = what.map(quiet);
            let pays = row.pays(false).map(|pays| quiet(pays.into()));
            let isk = one().gap(size::S4).child(isk).children(pays);
            let time = (one().gap(size::S4).w(size::CONTRACT_TIME_COMPACT))
                .child(strong(time))
                .children(what);
            return [Some(isk), date, Some(time)]
                .into_iter()
                .flatten()
                .collect();
        }
        // The ISK stay on the first line without a word below them.
        let pays = quiet(row.pays(false).unwrap_or("\u{a0}").into());
        let isk = column().child(isk).child(pays);
        let date = self.dated.then(|| {
            let date = row.issued.clone();
            let below = date.is_some().then(|| quiet("issued".into()));
            let column = column().w(size::CONTRACT_DATE);
            column.children(date.map(strong)).children(below)
        });
        let time = (column().w(size::CONTRACT_TIME))
            .child(strong(time))
            .children(what.map(quiet));
        [Some(isk), date, Some(time)]
            .into_iter()
            .flatten()
            .collect()
    }
}

/// `words` with their names as links, in the row or on the page `of`.
pub fn named(
    id: (&'static str, usize),
    words: &Words,
    of: u64,
    view: &Entity<ContractsView>,
) -> NamedLine {
    let view = view.clone();
    let parts = words.parts().into_iter();
    let parts = parts.map(|(text, page)| (text, page.map(|page| (page, text.to_string()))));
    NamedLine::new(id, parts, &move |id,
                                     (page, name): &(Page, String),
                                     drawn| {
        let link = match page.about() {
            Some((site, url)) => NameLink::new(id, url, format!("{name} on {site}"), drawn),
            None => NameLink::new(id, page.url(), name.clone(), drawn),
        };
        let (view, name, page) = (view.clone(), name.clone(), *page);
        link.on_menu(move |at, window, cx| {
            view.update(cx, |v, cx| v.open_menu_of(of, &name, page, at, window, cx));
        })
    })
}

impl ContractsView {
    /// Portraits of these: two of them share the room of one.
    pub(super) fn faces(
        &self,
        own: &[(u64, String)],
        compact: bool,
        known: &Known,
        t: &Tokens,
    ) -> Div {
        // Two overlap a bit.
        let (side, small) = match compact {
            true => (size::POPUP_PICTURE, size::CONTRACT_FACE),
            false => (size::ASSET_PICTURE, size::POPUP_PICTURE),
        };
        let ink = color(t.text_secondary);
        let face = |id: u64, side: Pixels| {
            let there = self.picture(Picture::Pilot(id), side, known);
            kit::picture(there, side, icons::portrait(), ink).flex_none()
        };
        let names: Vec<&str> = own.iter().map(|(_, name)| name.as_str()).collect();
        let tip = names.join(" to ");
        let id = own.first().map_or(0, |(id, _)| *id as usize);
        let around = kit::square(side).relative();
        match own {
            [] => around,
            [(one, _)] => around.child(div().id(("face", id)).tip(tip).child(face(*one, side))),
            [(one, _), (other, _), ..] => {
                let edge = size::LINE * 2.;
                around.child(
                    (div().id(("faces", id)).size(side).relative().tip(tip))
                        .child(div().absolute().top_0().left_0().child(face(*one, small)))
                        .child(
                            div()
                                .absolute()
                                .right(-edge)
                                .bottom(-edge)
                                .border_2()
                                .border_color(color(t.surface))
                                .bg(color(t.surface))
                                .child(face(*other, small)),
                        ),
                )
            }
        }
    }

    pub(super) fn system(
        &self,
        view: &Entity<ContractsView>,
        of: u64,
        system: usize,
        id: &'static str,
        t: &Tokens,
    ) -> AnyElement {
        let place = &eve_data::universe().systems[system];
        let name = SharedString::from(place.name.clone());
        if place.map.is_none() {
            return name.into_any_element();
        }
        let eve_id = place.id;
        let show = move |_: &mut App| {
            panel_bridge::request(UiRequest::ShowOnMap(Some(eve_id)));
        };
        let link = Link::to((id, of as usize), name, show).tip("Show on Map");
        let view = view.clone();
        let menu = MenuOn::new(
            (SharedString::from(format!("{id}-menu")), of as usize),
            link.ink(color(t.primary)),
            move |at, by_key, window: &mut Window, cx: &mut App| {
                view.update(cx, |v, cx: &mut Context<ContractsView>| {
                    v.open_system_menu(of, system, at, by_key, window, cx)
                });
            },
        );
        // Or the row would look pressed.
        div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu)
            .into_any_element()
    }
}
