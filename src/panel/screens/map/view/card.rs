//! The card of the system picked (docs/design.md, Map): its intel as its
//! popup has it, what else is known of it, and where to go from it. It's
//! beside its system, and goes along when the map moves.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, MouseButton, MouseDownEvent, Stateful, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use super::menu::From;
use super::MapView;
use crate::clock::ago;
use crate::eve_data::types::Types;
use crate::intel::popup::{Most, Popup};
use crate::intel::positions::now;
use crate::intel::state::{Dated, Replaced};
use crate::map::chart::Kind;
use crate::map::colors::Mode;
use crate::map::mining;
use crate::map::popup::{contains, make_room, overlaps, place, Area, Room, Side, Spot, XY};
use crate::mining::book::{Now, Site, Source};
use crate::mining::time::span;
use crate::panel::kit::{frame, icons, Button, ButtonRow, Link, Truncated};
use crate::panel::screens::intel_card;
use crate::panel::screens::map::own::{self, Own};
use crate::panel::screens::map::popup::{self, rule, RULE};
use crate::panel::screens::map::{canvas, Map, Tab};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::panel_bridge::{self, UiRequest};

/// The most sites to mine in the card: a website could list any number.
const SITES: usize = 40;
const IN_CARD: Most = Most {
    pilots: 20,
    ships: 10,
    lost: 5,
};
/// The most rows of intel to see at once, and the fewest where there's
/// little room: the rest is scrolled to.
const ROWS: usize = 12;
const FEW_ROWS: usize = 3;
/// The same of sites, in pixels.
const FEW_SITES: f32 = 88.0;

/// What's known of a system: words for it, its icon on the map, and what.
type Fact = (&'static str, Option<Own>, String);

/// All the intel of the system picked: what's there now, and what was.
pub(super) struct Details {
    pub now: Popup,
    pub earlier: Option<Earlier>,
    /// Somebody watches the system: its card says who, at the right.
    pub watched: bool,
}

/// What newer reports replaced, or was said to be clear.
pub(super) struct Earlier {
    pub popup: Popup,
    /// When the last of it went, and whether a clear did that.
    pub time: i64,
    pub cleared: bool,
}

impl Details {
    /// As wide as its popup, narrower when no pilot is named nor anybody
    /// watches: also what was there before.
    pub fn width(&self) -> gpui::Pixels {
        let earlier = self.earlier.as_ref().map(|e| popup::width(&e.popup, false));
        popup::width(&self.now, self.watched).max(earlier.unwrap_or_default())
    }

    /// How many rows: what was there before has one more that says so.
    fn rows(&self) -> usize {
        let earlier = self.earlier.as_ref().map_or(0, |e| 1 + e.popup.rows.len());
        self.now.rows.len() + earlier
    }
}

/// What was in a system before what's `found` there now: what newer
/// reports `replaced`, and what was said to be clear. None if nothing.
pub(super) fn earlier<'a>(
    found: &[Dated],
    replaced: &[Replaced],
    types: &Types,
    who: &crate::standings::Standings,
    stats: impl Fn(u64) -> Option<&'a crate::pilots::stats::Stats>,
) -> Option<Earlier> {
    let cleared = found.iter().filter_map(|d| Some((d, d.cleared?, true)));
    let replaced = replaced.iter().map(|r| (&r.dated, r.time, false));
    let all: Vec<(&Dated, i64, bool)> = replaced.chain(cleared).collect();
    let &(_, time, cleared) = all.iter().max_by_key(|(_, time, _)| *time)?;
    // As it was, before it went.
    let was: Vec<Dated> = (all.into_iter())
        .map(|(dated, ..)| Dated {
            cleared: None,
            cleared_by: None,
            ..dated.clone()
        })
        .collect();
    let popup = Popup::new(&was, IN_CARD, types, who, stats);
    Some(Earlier {
        popup,
        time,
        cleared,
    })
}

/// Where the card is, from the map's corner.
#[derive(Clone, Copy)]
pub(super) struct Card {
    pub system: usize,
    pub area: Area,
    /// None in a corner, as there's no room by its system.
    spot: Option<Spot>,
}

/// What it has to find room in.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct In {
    listing: bool,
    size: XY,
    kind: Kind,
}

fn rows_high(rows: usize) -> f32 {
    rows as f32 * f32::from(size::POPUP_ROW)
}

/// How high so many sites are: two lines each.
fn sites_high(sites: usize) -> f32 {
    let (line, gap) = (f32::from(size::MAP_FACT), f32::from(size::S8));
    let more = if sites > SITES { line + gap } else { 0.0 };
    let shown = sites.min(SITES) as f32;
    shown * (2.0 * line + gap) - gap + more
}

/// For what starts with a small letter after a site's name on the map, and
/// is alone here.
fn capital(said: &str) -> String {
    let mut chars = said.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// What was there before, after what's there now: a line that says when
/// it went, and its rows in `text-secondary`, as what's gone in Intel.
/// Whether one of them has the keyboard's focus.
fn earlier_rows(
    earlier: &Earlier,
    system: usize,
    look: &intel_card::Look,
    window: &mut Window,
    cx: &mut gpui::App,
) -> (AnyElement, bool) {
    let t = look.t;
    let gone = Tokens {
        text_strong: t.text_secondary,
        ..*t
    };
    let look = intel_card::Look { t: &gone, ..*look };
    // A pilot there now and before has a row of each.
    let (rows, focused) = window.with_id("earlier", |window| {
        intel_card::rows(&earlier.popup, system, &look, window, cx)
    });
    let how = match earlier.cleared {
        true => "reported clear",
        false => "replaced",
    };
    let when = format!("{how} {} ago", intel_card::age(look.now - earlier.time));
    let said = intel_card::line()
        .justify_between()
        .child("Earlier")
        .child(when);
    let rows = div()
        .id("earlier")
        .flex()
        .flex_col()
        .flex_none()
        .text_color(color(t.text_secondary))
        .child(said)
        .children(rows);
    (rows.into_any_element(), focused.is_some())
}

/// A part of the card, after a line.
fn ruled(part: Div, t: &Tokens) -> [Div; 2] {
    [rule(t), part]
}

impl MapView {
    /// All the intel of the system picked.
    pub(super) fn details(&self, window: &Window, cx: &gpui::App) -> Option<(usize, Rc<Details>)> {
        let map = self.state.read(cx);
        let picked = map.picked?;
        let found = map.known.get(&picked).map_or(&[][..], Vec::as_slice);
        if found.is_empty() && !map.eyes.contains_key(&picked) {
            return None;
        }
        let keys = window.last_input_was_keyboard();
        let held = self.over_card || (keys && self.card_focus.contains_focused(window, cx));
        let before = self.details.as_ref().filter(|(s, _)| held && *s == picked);
        Some(before.cloned().unwrap_or_else(|| {
            let known = map.shared.pilots.read(cx);
            let stats = |id| known.stats(id);
            let types = crate::eve_data::types();
            let who = map.shared.standings.read(cx).known();
            let mut now = Popup::new(found, IN_CARD, types, &who, stats);
            // The watchers' too.
            now.hint(&map.shared.sources.read(cx).flown);
            let intel = map.shared.intel.read(cx);
            let replaced = intel.earlier.get(&picked).map_or(&[][..], Vec::as_slice);
            // What's gone isn't told what it flies, as in Intel.
            let earlier = earlier(found, replaced, types, &who, stats);
            let watched = map.eyes.contains_key(&picked);
            let details = Details {
                now,
                earlier,
                watched,
            };
            (picked, Rc::new(details))
        }))
    }

    /// What's known of a system besides its intel: words for it, and what.
    fn facts(&self, system: usize, cx: &gpui::App) -> Vec<Fact> {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let mut facts = Vec::new();
        if let Some(region) = map.data.region(s.region) {
            facts.push(("Region", region.name.clone()));
        }
        if let Some(home) = map.home.filter(|&h| h != system && map.is_on_map(h)) {
            let far = map.data.systems[home].light_years(s);
            facts.push(("Distance", format!("{far:.2} ly")));
        }
        if let Some(activity) = &map.status.activity {
            let a = activity.get(&system).copied().unwrap_or_default();
            facts.push(("Jumps, Last Hour", a.jumps.to_string()));
            facts.push(("Ships Destroyed", a.ships.to_string()));
            facts.push(("Pods Destroyed", a.pods.to_string()));
            facts.push(("NPC Kills", a.npc_kills.to_string()));
        }
        let mut facts: Vec<Fact> = (facts.into_iter())
            .map(|(label, said)| (label, None, said))
            .collect();
        let places = &map.shared.places.read(cx).known;
        let wanted = own::wanted(&map.settings);
        facts.extend(own::facts(&wanted, system, places.known_in(system)));
        facts
    }

    /// The sites to mine in a system, while that's what the map is about.
    fn sites_of<'a>(&self, system: usize, cx: &'a gpui::App) -> Option<&'a Vec<Site>> {
        let map = self.state.read(cx);
        let sites = map.sites.get(&system).filter(|s| !s.is_empty());
        sites.filter(|_| map.mode == Mode::Mining)
    }

    /// How high the intel's rows and the sites are, and all of the card;
    /// and that at least.
    fn heights(&self, system: usize, cx: &gpui::App) -> (f32, f32, f32, f32) {
        let rows = self.details.as_ref().map_or(0, |(_, d)| d.rows());
        let sites = self
            .sites_of(system, cx)
            .map_or(0.0, |s| sites_high(s.len()));
        let sites = sites.min(size::PREVIEW_MAX.into());
        let shown = rows_high(rows.min(ROWS));
        let fact = f32::from(size::MAP_FACT);
        let facts = self.facts(system, cx).len() as f32 * fact;
        let alone = self.state.read(cx).shared.status.read(cx).one_window;
        let lines = self
            .ways_of(system, cx)
            .len()
            .div_ceil(self.ways_in_a_row());
        let buttons = lines as f32
            + if alone {
                0.0
            } else {
                self.intel_lines() as f32
            };
        let ruled = [shown > 0.0, sites > 0.0, true];
        let rules = ruled.iter().filter(|r| **r).count() as f32;
        // A line more where somebody watches.
        let watched = self.state.read(cx).eyes.contains_key(&system);
        let rest = f32::from(size::S4 * 3. + size::LINE * 2.)
            + rows_high(if watched { 3 } else { 2 })
            + rules * RULE
            // Off the line below.
            + if sites > 0.0 { f32::from(size::S4) } else { 0.0 }
            + facts
            + buttons * f32::from(size::FORM_ROW);
        let least = rest + shown.min(rows_high(FEW_ROWS)) + sites.min(FEW_SITES);
        (shown, sites, rest + shown + sites, least)
    }

    /// Where the card goes: beside its system, over neither the list nor
    /// the buttons, and where it was if it still can. The map moves for it
    /// when it's picked, or if what there is of the map is another; not when
    /// the map is dragged, which takes the card along.
    pub(super) fn put_card(&mut self, cx: &gpui::App) -> Option<Card> {
        let map = self.state.read(cx);
        let listing = map.listing;
        let picked = map.picked?;
        // What they read of the lens, before it's taken to move.
        let (beside, feed) = (self.beside(cx), self.feed_area(cx));
        let list = self.covered(map.lens.borrow().size, cx);
        let mut lens = map.lens.borrow_mut();
        lens.go(&map.chart);
        let (w, h) = lens.size;
        if w <= 0.0 {
            return None;
        }
        let kind = map.chart.kind;
        let size = (w, h);
        let last = self.card_in.replace(In {
            listing,
            size,
            kind,
        });
        // The list going leaves more of it.
        let other =
            last.is_some_and(|l| (listing && !l.listing) || l.size != size || l.kind != kind);
        let asked = lens.settle.take();
        let node = map.chart.node(picked)?;
        let mut camera = lens.camera(&map.chart);
        let gap = camera.gap(&map.chart);
        let on_chart = map.chart.nodes[node].at;
        let at = camera.to_screen(on_chart, w, h);
        let seen = contains(((0.0, 0.0), (w, h)), at);
        let settle = asked.unwrap_or(other && seen);
        let ships = map.settings.ships_around
            && (map.intel.get(&picked)).is_some_and(|i| !i.ships.is_empty());
        let aside = canvas::aside(gap, ships);
        // As wide as its popup, narrower when no pilot is named.
        let wide = self
            .details
            .as_ref()
            .map_or(size::MAP_CARD, |(_, d)| d.width());
        // One with a pilot's ship is no wider than what the list leaves,
        // nor narrower than any other.
        let room = beside.map_or(w, |(beside, _)| w - beside);
        let room = room.max(f32::from(size::MAP_CARD));
        let wide = f32::from(wide).min(room).min(w);
        let (_, _, natural, least) = self.heights(picked, cx);
        let (natural, least) = (natural.min(h), least.min(h));
        let step = f32::from(size::POPUP_ROW);
        let steps = ((natural - least) / step).ceil().max(0.0) as usize;
        let heights = (0..=steps).map(|i| (natural - i as f32 * step).max(least));

        // All of the list's side, as it gets longer; else what it has now.
        let side = beside.map(|(wide, on_left)| match on_left {
            true => ((0.0, 0.0), (wide, h)),
            false => ((w - wide, 0.0), (w, h)),
        });
        let buttons = self.buttons_at.get().into_iter().chain([feed]);
        let buttons: Vec<Area> = buttons.collect();
        let off: Vec<Area> = side.into_iter().chain(buttons.iter().copied()).collect();
        let near: Vec<Area> = list.into_iter().chain(buttons).collect();
        let only_list: Vec<Area> = list.into_iter().collect();
        // What it had better not cover either.
        let soft = self.popups.iter().filter(|p| p.system != picked);
        let soft = soft.map(|p| p.area).chain(self.legend_at.get());
        let clear: Vec<Area> = off.iter().copied().chain(soft).collect();
        let mine = map.shared.intel.read(cx);
        let matter = (map.intel.keys()).chain(mine.positions.iter().map(|(_, s)| s));
        let matter = matter.filter(|s| **s != picked).filter_map(|&s| {
            let node = map.chart.node(s)?;
            Some(camera.to_screen(map.chart.nodes[node].at, w, h))
        });
        let matter: Vec<XY> = matter.collect();
        let room = |taken| Room {
            size,
            taken,
            systems: &matter,
        };
        let card = |(spot, area)| Card {
            system: picked,
            area,
            spot: Some(spot),
        };

        // Where it was, or its popup.
        let popup = self.popups.iter().find(|p| p.system == picked);
        let old = self.card.filter(|c| c.system == picked);
        let before = match old {
            Some(card) => card.spot,
            None => popup.map(|p| p.spot),
        };
        let covers = |at| only_list.iter().any(|&area| contains(area, at));
        let there = seen && !covers(at);
        let as_it_is = |high: f32| {
            let tries = [&clear, &off, &near, &only_list];
            // Once there it stays, whatever that covers.
            let tries = tries.into_iter().skip(old.is_some().into());
            let mut tries = tries.map(|taken| place(at, aside, (wide, high), before, &room(taken)));
            tries.find_map(|found| found)
        };
        // Out of its popup: its first lines where the popup's were, the rows
        // going on below, so nothing of what it said moves. Over the legend
        // if need be, but off the other cards. Above its system, it would
        // have to grow over it.
        let from_popup = popup.filter(|p| old.is_none() && there && p.spot.0 != Side::Above);
        if let Some(p) = from_popup {
            let ((left, top), (right, _)) = p.area;
            let x = if p.spot.0 == Side::Left {
                right - wide
            } else {
                left
            };
            let others = self.popups.iter().filter(|o| o.system != picked);
            let taken: Vec<Area> = off.iter().copied().chain(others.map(|o| o.area)).collect();
            let fits = |high: f32| {
                let area = ((x, top), (x + wide, top + high));
                let inside = x >= 0.0 && top >= 0.0 && x + wide <= w && top + high <= h;
                let free = inside && !taken.iter().any(|&t| overlaps(area, t));
                free.then_some(area)
            };
            if let Some(area) = heights.clone().find_map(fits) {
                let spot = Some(p.spot);
                return Some(Card {
                    system: picked,
                    area,
                    spot,
                });
            }
        }
        if let Some(found) = as_it_is(natural).filter(|_| there) {
            return Some(card(found));
        }
        if settle {
            let reach = canvas::clearance(gap, ships);
            let go = |high: f32| make_room(at, aside, (wide, high), reach, &room(&off));
            if let Some((to, found)) = heights.clone().find_map(go) {
                camera.centre.0 += (at.0 - to.0) / camera.scale;
                camera.centre.1 += (at.1 - to.1) / camera.scale;
                lens.cameras.insert(kind, camera);
                return Some(card(found));
            }
        }
        if !there {
            return None;
        }
        if let Some(found) = heights.skip(1).find_map(as_it_is) {
            return Some(card(found));
        }
        // No room by its system: in the corner furthest from it, beside the
        // list if it can.
        let (beside, on_left) = beside.unwrap_or_default();
        let (from, free) = match w - beside >= wide {
            true if on_left => (beside, w - beside),
            true => (0.0, w - beside),
            false => (0.0, w),
        };
        let x = from
            + if at.0 - from > free / 2.0 {
                0.0
            } else {
                free - wide
            };
        let y = if at.1 > h / 2.0 { 0.0 } else { h - natural };
        Some(Card {
            system: picked,
            area: ((x, y), (x + wide, y + natural)),
            spot: None,
        })
    }

    /// The first lines, and the rows of the intel.
    fn heard(
        &mut self,
        system: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Div, Vec<AnyElement>) {
        let details = self.details.as_ref().map(|(_, details)| details.clone());
        let (title, summary, rows, row) = self.state.update(cx, |map, cx| {
            let mut head = map.head(system, cx);
            if let (false, Some(details)) = (head.heard, &details) {
                // All there was is over.
                (head.heard, head.clear, head.time) = (true, true, details.now.time);
            }
            map.with_look(t, true, cx, |look, cx| {
                let pilots = details.as_ref().map_or(&[][..], |d| &d.now.pilots);
                let title = popup::title(&head, look, window, cx);
                let summary = popup::summary(&head, pilots, look);
                let watch = (head.watch.as_ref()).map(|w| {
                    let name = &map.data.systems[system].name;
                    let watching = intel_card::Watching {
                        id: w.id.clone(),
                        name: w.source.clone(),
                        alerts: w.alerts,
                        sources: map.shared.sources.clone(),
                    };
                    popup::watch_line(w, look).child(watching.bell(system, name))
                });
                let summary = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .child(summary)
                    .children(watch);
                let rows =
                    (details.as_ref()).map(|d| intel_card::rows(&d.now, system, look, window, cx));
                let (mut rows, mut row) = rows.unwrap_or_default();
                let earlier = details.as_ref().and_then(|d| d.earlier.as_ref());
                if let Some(earlier) = earlier {
                    let (earlier, focused) = earlier_rows(earlier, system, look, window, cx);
                    // They're one item, after those of now.
                    row = row.or(focused.then_some(rows.len()));
                    rows.push(earlier);
                }
                (title, summary, rows, row)
            })
        });
        if let Some(row) = row.filter(|_| row != self.row) {
            self.rows.scroll_to_item(row);
        }
        self.row = row;
        (title, summary, rows)
    }

    /// What's known of the system picked, and where to go from it.
    pub(super) fn card(
        &mut self,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let Card { system, area, .. } = self.card?;
        if self.sites_of.replace(system) != Some(system) {
            self.sites_scroll.set_offset(gpui::Point::default());
            self.rows.set_offset(gpui::Point::default());
        }
        let (rows_high, sites_high, ..) = self.heights(system, cx);
        let (title, summary, rows) = self.heard(system, t, window, cx);
        // Only these scroll: what's around them is always there.
        let rows = (!rows.is_empty()).then(|| {
            let rows = div()
                .id("details-rows")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.rows)
                .children(rows);
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .h(px(rows_high))
                .child(rows)
                .vertical_scrollbar(&self.rows)
        });
        // Alone in its process, the map has no Assets.
        let alone = self.state.read(cx).shared.status.read(cx).one_window;
        let id = self.state.read(cx).data.systems[system].id;
        let facts = self
            .facts(system, cx)
            .into_iter()
            .map(|(label, own, value)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(size::S8)
                    .h(size::MAP_FACT)
                    .child(
                        div()
                            .flex_none()
                            .text_color(color(t.text_secondary))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(size::S4)
                            .min_w_0()
                            .children(own.map(|own| own.drawn(t).flex_none().size(size::ICON)))
                            .child(match own {
                                Some(Own::Assets) if !alone => {
                                    let show = move |_: &mut gpui::App| {
                                        panel_bridge::request(UiRequest::ShowAssets(id));
                                    };
                                    let link = Link::to("show-assets", value, show);
                                    div().min_w_0().child(link.tip("Show Assets"))
                                }
                                _ => div().min_w_0().child(Truncated::new(label, value)),
                            }),
                    )
            });
        let facts: Vec<Div> = facts.collect();
        let sites = self.sites_of(system, cx);
        let sites = sites.map(|sites| {
            let sites = self.sites(sites, t, window, cx);
            sites.h(px(sites_high)).mb(size::S4)
        });
        let name = self.state.read(cx).data.systems[system].name.clone();
        let close = Button::icon_only("unpick", icons::REMOVE, format!("Close {name}"))
            .bare()
            .small()
            .tip("Close (Esc)")
            .on_click(cx.listener(|view, _, window, cx| view.unpick(window, cx)));
        let menu_open = self.menu_of == Some((system, From::Card));
        let menu = Button::icon_only("system-menu", icons::MENU, format!("Menu of {name}"))
            .bare()
            .small()
            .selected(menu_open)
            .tip("System Menu")
            .on_click(cx.listener(move |view, ev: &gpui::ClickEvent, window, cx| {
                let by_key = matches!(ev, gpui::ClickEvent::Keyboard(_));
                let by_key = by_key.then_some(size::POPUP_ROW);
                view.open_menu(system, From::Card, ev.position(), by_key, window, cx);
            }));
        let title = title.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                view.open_menu(system, From::Card, ev.position, None, window, cx);
            }),
        );
        let dragged = self.drag.as_ref().is_some_and(|d| !d.is_click());
        let ((x, y), (right, bottom)) = area;
        let card = div()
            .id(("card", system))
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                view.over_card = *over;
                cx.notify();
            }))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(right - x))
            .h(px(bottom - y))
            .flex()
            .flex_col()
            .overflow_hidden()
            .py(size::S4)
            .track_focus(&self.card_focus)
            // The map is dragged under the pointer, whatever comes by.
            .when(!dragged, |d| d.occlude())
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_popup))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .child(title.flex_1().min_w_0())
                    // Their focus rings have room.
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .mr(size::S4)
                            .child(menu)
                            .child(close),
                    ),
            )
            .child(summary)
            .children(rows.map(|rows| ruled(rows, t)).into_iter().flatten())
            .children(sites.map(|sites| ruled(sites, t)).into_iter().flatten())
            .child(rule(t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px(size::S8)
                    .children(facts),
            )
            .child(self.ways(system, cx));
        Some(card)
    }

    /// How many of the ways to go fit in a row: two in a narrow card.
    fn ways_in_a_row(&self) -> usize {
        let narrow = |(_, d): &(usize, Rc<Details>)| d.width() < size::MAP_CARD;
        if self.details.as_ref().is_some_and(narrow) {
            2
        } else {
            3
        }
    }

    /// The lines of Show Messages and New Alert: one, or one each on a
    /// narrow card, which hasn't room for both.
    fn intel_lines(&self) -> usize {
        match self.ways_in_a_row() {
            2 => 2,
            _ => 1,
        }
    }

    /// Where to go from a system, a button each.
    fn ways_of(&self, system: usize, cx: &gpui::App) -> Vec<Button> {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let go = |f: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| f(map, system, cx))
            }
        };
        let mut buttons = Vec::new();
        if map.tab != Tab::Region(s.region) {
            buttons.push(
                Button::new("region", "Region").on_click(go(|map, system, cx| {
                    let region = map.region_of(system);
                    map.open(Tab::Region(region), cx);
                    map.show(system, cx);
                })),
            );
        }
        let around = Kind::Nearby {
            centre: system,
            jumps: map.settings.nearby_jumps,
        };
        if map.chart.kind != around {
            buttons.push(
                Button::new("nearby", "Nearby").on_click(go(|map, system, cx| {
                    map.open(Tab::Nearby, cx);
                    map.set_around(Some(system), cx);
                })),
            );
        }
        buttons.push(
            Button::new("range", "Jump Range").on_click(go(|map, system, cx| {
                map.set_from(Some(system), cx);
                map.set_mode(Mode::JumpRange, cx);
            })),
        );
        buttons
    }

    /// Where to go from a system: so many buttons a row, as `heights`
    /// counts them, and Show Messages and New Alert on a line of their own,
    /// or a line each.
    fn ways(&self, system: usize, cx: &gpui::App) -> Div {
        let map = self.state.read(cx);
        let s = &map.data.systems[system];
        let mut rows = Vec::new();
        let mut row = ButtonRow::new();
        for (i, button) in self.ways_of(system, cx).into_iter().enumerate() {
            if i > 0 && i % self.ways_in_a_row() == 0 {
                rows.push(std::mem::replace(&mut row, ButtonRow::new()));
            }
            row = row.button(button);
        }
        rows.push(row);
        // Alone in its process, the map has no alerts, nor an Intel window.
        let alone = map.shared.status.read(cx).one_window;
        let system_id = s.id;
        let messages = Button::new("messages", "Show Messages")
            .icon(icons::REPORTS)
            .tip("What each source said of this system, in the Intel window")
            .on_click(move |_, _, _| {
                panel_bridge::request(UiRequest::ShowHistory(Some(system_id)));
            });
        let alerted = map.shared.happened.read(cx).alerted(system).map(|e| e.id);
        let alert = match alerted {
            Some(entry) => Button::new("notify", "Edit Alert")
                .icon(icons::EDIT)
                .tip("The alert that asked for what's reported here")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::EditAlertOf(entry));
                }),
            None => Button::new("notify", "New Alert")
                .icon(icons::ALERTS)
                .tip("Start an alert for hostiles reported in this system")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::NewAlertFor(system_id));
                }),
        };
        let intel = match self.intel_lines() {
            1 => vec![ButtonRow::new().button(messages).button(alert)],
            _ => vec![
                ButtonRow::new().button(messages),
                ButtonRow::new().button(alert),
            ],
        };
        let intel = intel.into_iter().filter(|_| !alone);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(size::S4)
            .px(size::S8)
            .children(rows)
            .children(intel)
    }

    /// All the sites of a system, with who told of each and when.
    fn sites(&self, sites: &[Site], t: &Tokens, window: &Window, cx: &gpui::App) -> Div {
        let map = self.state.read(cx);
        let sources = &map.shared.config(cx).mining.sources;
        let now = now();
        let said = |site: &Site| {
            let who = match &site.source {
                Source::Scan => "Probe Scanner",
                Source::Hub => "Sovereignty hub",
                Source::Copied => "Copied table",
                Source::Set(id) => (sources.iter().find(|s| s.id == *id))
                    .map_or("A website", |source| source.name.as_str()),
            };
            let takes = site
                .respawn
                .map(|secs| format!(", returns after {}", span(secs)));
            let when = ago(now - site.heard);
            format!("{who}, {when} ago{}", takes.unwrap_or_default())
        };
        let more = sites.len().saturating_sub(SITES);
        let more = (more > 0).then(|| {
            let said = div().flex_none().h(size::MAP_FACT);
            let said = said.text_color(color(t.text_secondary));
            said.child(format!("+{more} more"))
        });
        let rows = sites.iter().take(SITES).enumerate().map(|(i, site)| {
            let ink = match site.now {
                Now::Mined(_) => t.text_secondary,
                _ => t.text,
            };
            let state = capital(&mining::state(site, now));
            div()
                .flex_none()
                .line_height(size::MAP_FACT)
                .child(
                    div()
                        .flex()
                        .h(size::MAP_FACT)
                        .justify_between()
                        .gap(size::S8)
                        .child(
                            div()
                                .min_w_0()
                                .text_color(color(t.text_strong))
                                .child(Truncated::new(("site", i), site.name.clone())),
                        )
                        .child(div().flex_none().text_color(color(ink)).child(state)),
                )
                .child(
                    div()
                        .min_w_0()
                        .h(size::MAP_FACT)
                        .text_color(color(t.text_secondary))
                        .child(Truncated::new(("site-source", i), said(site))),
                )
        });
        let list = div()
            .id("sites")
            .track_focus(&self.sites_focus)
            .on_key_down({
                let scroll = self.sites_scroll.clone();
                move |ev: &gpui::KeyDownEvent, window, cx| {
                    let page = scroll.bounds().size.height;
                    let mut at = scroll.offset();
                    match ev.keystroke.key.as_str() {
                        _ if ev.keystroke.modifiers.modified() => return,
                        "down" => at.y -= size::FORM_ROW,
                        "up" => at.y += size::FORM_ROW,
                        "pagedown" => at.y -= page,
                        "pageup" => at.y += page,
                        _ => return,
                    }
                    let end = scroll.max_offset().y;
                    at.y = at.y.clamp(-end, gpui::Pixels::ZERO);
                    scroll.set_offset(at);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .flex()
            .flex_col()
            .min_h_0()
            .gap(size::S8)
            .px(size::S8)
            .overflow_y_scroll()
            .track_scroll(&self.sites_scroll)
            .children(rows)
            .children(more);
        let ring = frame::shows_ring(&self.sites_focus, window);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.sites_scroll)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }
}

#[cfg(test)]
mod tests {
    use super::super::IN_POPUP;
    use super::IN_CARD;
    use crate::eve_data::types;
    use crate::intel::popup::{Popup, What};
    use crate::intel::state::{Dated, Found};
    use crate::pilots::stats::Stats;
    use crate::standings::tests::{ana_and, FRIEND};

    /// A system with more of everything than a popup has room for.
    fn busy() -> Vec<Dated> {
        let ship = |name| types().ship(name).unwrap().id;
        let pilot = |id: u64| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let mut found: Vec<Dated> = (1..=8).map(|id| Dated::new(id as i64, pilot(id))).collect();
        found.push(Dated::new(9, pilot(FRIEND)));
        found.push(Dated::new(10, Found::Others(8)));
        found.push(Dated::new(11, Found::GateCamp));
        found.push(Dated::new(12, Found::NoVisual));
        for (i, name) in ["Sabre", "Loki", "Stiletto", "Rifter", "Stabber"]
            .iter()
            .enumerate()
        {
            let ship = ship(name);
            found.push(Dated::new(20 + i as i64, Found::Ship { ship, count: 1 }));
        }
        for id in [70, 71, 72] {
            let lost = ship("Rifter");
            let kill = Found::Kill {
                id,
                lost,
                victim: None,
            };
            found.push(Dated::new(id as i64, kill));
        }
        found
    }

    #[test]
    fn earlier_has_what_was_replaced_and_cleared() {
        use crate::intel::source::Source;
        use crate::intel::state::Replaced;
        use crate::standings::Standings;
        let pilot = |id: u64| Found::Pilot {
            id,
            name: format!("Pilot {id}"),
            ship: None,
        };
        let who = Standings::default();
        let now = [Dated::new(60, Found::Others(8))];
        // Nothing went: no Earlier.
        assert!(super::earlier(&now, &[], types(), &who, |_| None).is_none());
        let replaced: Vec<Replaced> = [1, 2]
            .map(|id| Replaced {
                dated: Dated::new(10 * id as i64, pilot(id)),
                time: 60,
                by: Source::channel("north.intel"),
            })
            .into();
        let earlier = super::earlier(&now, &replaced, types(), &who, |_| None).unwrap();
        assert_eq!((earlier.time, earlier.cleared), (60, false));
        assert_eq!(earlier.popup.shown().collect::<Vec<_>>(), [2, 1]);
        // Each row with its own time.
        let times: Vec<i64> = earlier.popup.rows.iter().map(|r| r.time).collect();
        assert_eq!(times, [20, 10]);
        // Said to be clear since: as it was, with the rest.
        let mut gone = Dated::new(70, Found::GateCamp);
        gone.cleared = Some(90);
        let found = [now[0].clone(), gone];
        let earlier = super::earlier(&found, &replaced, types(), &who, |_| None).unwrap();
        assert_eq!((earlier.time, earlier.cleared), (90, true));
        assert_eq!(earlier.popup.rows[0].what, What::Alert(vec!["Gate camp"]));
        assert_eq!(earlier.popup.rows.len(), 3);
        // What's there now is all the card counts.
        let card = Popup::new(&found, IN_CARD, types(), &who, |_| None);
        assert_eq!((card.crowd.hostiles, card.rows.len()), (8, 1));
    }

    #[test]
    fn the_card_has_all_its_popup_had() {
        let found = busy();
        let who = ana_and();
        let worst = Stats {
            danger: Some(90),
            ..Default::default()
        };
        let stats = |id| (id == 6).then_some(&worst);
        let popup = Popup::new(&found, IN_POPUP, types(), &who, stats);
        let card = Popup::new(&found, IN_CARD, types(), &who, stats);
        // What the title and the summary are made of.
        assert_eq!(
            (
                popup.time,
                popup.clear,
                popup.crowd,
                &popup.pilots,
                &popup.friends
            ),
            (
                card.time,
                card.clear,
                card.crowd,
                &card.pilots,
                &card.friends
            )
        );
        // Each of the popup's rows, in the same order; but "5 more", which
        // the card has rows for.
        let more = |what: &What| {
            matches!(
                what,
                What::MorePilots(..) | What::MoreShips(_) | What::MoreLost(..) | What::More(_)
            )
        };
        let mut rows = card.rows.iter();
        for row in popup.rows.iter().filter(|r| !more(&r.what)) {
            assert!(rows.any(|r| r == row), "the card has no {row:?}");
        }
        assert!(popup.rows.iter().any(|r| more(&r.what)));
        assert!(card.rows.len() > popup.rows.len());
    }
}
