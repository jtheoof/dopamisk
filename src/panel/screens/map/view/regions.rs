//! New Eden as its regions in the map's window: where the plates go, which
//! is worked out off the UI's thread and kept by the window's size, the way
//! there and back, and the plates for the keyboard and a screen reader.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, point, prelude::*, px, AccessibleAction, AnyElement, App, Bounds, Context, Deferred, Role,
    Task, Window,
};

use super::{feed, MapView};
use crate::intel::positions::now;
use crate::map::popup::{Area, XY};
use crate::map::regions::{between, Room, Settled, Way};
use crate::panel::kit::frame::{self, Cut};
use crate::panel::kit::tip_at;
use crate::panel::screens::map::canvas::Scene;
use crate::panel::screens::map::regions::{plate_size, scale_in, there, Overview, There, SCALES};
use crate::panel::screens::map::Tab;
use crate::panel::theme::{color, font};
use crate::panel::tokens::Tokens;

/// How long a window has to keep its size for the plates to be placed in
/// it: until then they're where they were, as much as it's bigger or
/// smaller.
const SETTLES: Duration = Duration::from_millis(120);
/// How long they take to their new places.
const MOVES: Duration = Duration::from_millis(200);
/// How many sizes' places are kept.
const KEPT: usize = 8;
/// What's left free around the map, and between two plates.
const EDGE: f32 = 8.0;
const AIR: XY = (6.0, 5.0);
/// How wide the legend gets with the regions: they keep off that, so that
/// none of them moves with what's in it.
pub(super) const LEGEND: f32 = 200.0;

/// Where the plates are in a window.
struct Laid {
    size: XY,
    room: Room,
    plates: Settled,
}

impl Laid {
    /// Where one is in a window of another size.
    fn at(&self, i: usize, (w, h): XY) -> XY {
        let (x, y) = self.plates.places.at[i];
        (x * w / self.size.0, y * h / self.size.1)
    }
}

#[derive(Default)]
pub(super) struct Layout {
    now: Option<Rc<Laid>>,
    /// Where they were, and when that changed.
    before: Option<(Rc<Laid>, Instant)>,
    kept: Vec<Rc<Laid>>,
    /// What they're being placed in.
    wanted: Option<Room>,
    placing: Option<Task<()>>,
}

impl Layout {
    fn put(&mut self, laid: Rc<Laid>) {
        let last = self.now.replace(laid);
        self.before = last.map(|last| (last, Instant::now()));
        (self.wanted, self.placing) = (None, None);
    }
}

impl MapView {
    /// The regions, if they're to be drawn, and how much of the chart under
    /// or after them.
    pub(super) fn overview(
        &mut self,
        scene: &Scene,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Overview, f32)> {
        // Placed ahead of time, then only while they're seen.
        if self.regions.now.is_some() && !self.state.read(cx).is_away() {
            return None;
        }
        let (mut sizes, scale) = self.lay_regions(window, cx)?;
        let map = self.state.read(cx);
        let (flight, left_at) = {
            let lens = map.lens.borrow();
            (lens.flight, lens.left_at)
        };
        let still = map.still;
        let moves = flight.map(|(flight, start)| (flight, flight.at(start.elapsed())));
        if matches!(moves, Some((_, None))) {
            // It's there: what's over the map comes back.
            map.lens.borrow_mut().flight = None;
            let view = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        let (into, part, landed) = match moves {
            Some((flight, Some((part, landed)))) => (Some(flight.into), part, landed),
            _ if map.shows_regions() => (None, 0.0, 0.0),
            _ => return None,
        };
        let size = map.lens.borrow().size;
        let laid = self.regions.now.clone()?;
        for (alone, most) in &mut sizes {
            *alone *= laid.plates.by;
            *most = (most.0 * laid.plates.by, most.1 * laid.plates.by);
        }
        let mut at: Vec<XY> = (0..sizes.len()).map(|i| laid.at(i, size)).collect();
        let since = self.regions.before.as_ref().map(|(_, at)| at.elapsed());
        let shifts = since.filter(|since| *since < MOVES && !still);
        if let (Some(since), Some((before, _))) = (shifts, &self.regions.before) {
            let done = since.as_secs_f32() / MOVES.as_secs_f32();
            let done = 1.0 - (1.0 - done).powi(3);
            for (i, at) in at.iter_mut().enumerate() {
                let (x, y) = before.at(i, size);
                *at = (between(x, at.0, done), between(y, at.1, done));
            }
        }
        let settled = since.is_some() && shifts.is_none();
        if shifts.is_some() || matches!(moves, Some((_, Some(_)))) {
            window.request_animation_frame();
        }
        let regions = map.all_regions.clone();
        let chart = map.new_eden.clone();
        let places = map.shared.places.read(cx).known.clone();
        let order = &map.shared.lineup.read(cx).order;
        let mut over = Overview {
            there: there(scene, &regions, &chart, &map.painted.legend, &places, order),
            into: into.and_then(|id| regions.find(id)),
            regions,
            chart,
            at,
            fits: laid.plates.places.fits.clone(),
            sizes,
            scale: scale * laid.plates.by,
            part,
            from: flight.filter(|(flight, _)| flight.back).and(left_at),
        };
        if settled {
            // The tooltip and what a screen reader has go there too.
            self.regions.before = None;
            let view = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        over.lay(scene.now, &scene.font, window);
        Some((over, landed))
    }

    /// Have the plates placed for the window as it is, and how big they are
    /// in it. None until it's known how big that is.
    fn lay_regions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(Vec<(f32, XY)>, f32)> {
        let map = self.state.read(cx);
        let size = map.lens.borrow().size;
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return None;
        }
        let (regions, data) = (map.all_regions.clone(), map.data);
        let scale = scale_in(size);
        let font = font(cx);
        let plates = regions.all.iter().map(|region| {
            let name = data.region(region.id).map_or("", |r| r.name.as_str());
            plate_size(name, scale, &font, window)
        });
        let plates: Vec<(f32, XY)> = plates.collect();
        // Beside the list, and off the buttons. The legend isn't asked: it has
        // its strip, whatever is in it.
        let (left, right) = match self.beside(cx) {
            Some((wide, true)) => (wide, size.0),
            Some((wide, false)) => (0.0, size.0 - wide),
            None => (0.0, size.0),
        };
        let whole = |((a, b), (c, d)): Area| ((a.floor(), b.floor()), (c.ceil(), d.ceil()));
        let buttons = self.buttons_at.get();
        // Where it is without the legend, which it keeps off too.
        let feed = map.settings.feed_at.unwrap_or(feed::HOME);
        let feed = feed::drawn(feed::place(feed, size, buttons.as_slice()));
        let off = buttons.into_iter().chain([feed]).map(whole);
        let room = Room {
            area: whole(((left + EDGE, EDGE), (right - EDGE, size.1 - EDGE))),
            off: off.collect(),
            plates: plates.iter().map(|(_, most)| *most).collect(),
            air: (AIR.0 * scale, AIR.1 * scale),
        };
        let strip = (LEGEND + EDGE - left).max(0.0);
        self.place_regions(size, room, strip, scale, cx);
        Some((plates, scale))
    }

    fn place_regions(
        &mut self,
        size: XY,
        room: Room,
        strip: f32,
        scale: f32,
        cx: &mut Context<Self>,
    ) {
        let regions = self.state.read(cx).all_regions.clone();
        let layout = &mut self.regions;
        if layout.now.as_ref().is_some_and(|now| now.room == room) {
            (layout.wanted, layout.placing) = (None, None);
            return;
        }
        if layout.wanted.as_ref() == Some(&room) {
            return;
        }
        if let Some(kept) = layout.kept.iter().find(|kept| kept.room == room) {
            let kept = kept.clone();
            layout.put(kept);
            return;
        }
        layout.wanted = Some(room.clone());
        // One that's being resized has another size soon.
        let resized = layout.now.as_ref().is_some_and(|now| now.size != size);
        layout.placing = Some(cx.spawn(async move |view, cx| {
            if resized {
                cx.background_executor().timer(SETTLES).await;
            }
            let placed = cx.background_spawn(async move {
                let plates = regions.settle(&room, strip, SCALES.0 / scale);
                Laid { size, room, plates }
            });
            let laid = Rc::new(placed.await);
            let _ = view.update(cx, |view, cx| {
                let layout = &mut view.regions;
                if layout.kept.len() == KEPT {
                    layout.kept.remove(0);
                }
                layout.kept.push(laid.clone());
                layout.put(laid);
                cx.notify();
            });
        }));
    }

    /// Keep whether the regions, or Nearby's rows, leave the legend room, for
    /// all that keeps off it.
    pub(super) fn room_for_legend(&self, cx: &mut Context<Self>) {
        let no_room = self.no_legend(cx);
        if self.legend_at.no_room.replace(no_room) != no_room {
            let view = cx.entity_id();
            cx.defer(move |cx| cx.notify(view));
        }
    }

    fn no_legend(&self, cx: &gpui::App) -> bool {
        let map = self.state.read(cx);
        if map.rows.is_some() {
            return self.rows_space(cx).1;
        }
        let laid = self.regions.now.as_ref();
        map.shows_regions() && laid.is_some_and(|laid| laid.plates.no_strip)
    }

    /// The region that's lit: the one the keys chose last, while they go to
    /// the map, or the one pointed at.
    pub(super) fn lit_region(&self, window: &Window, cx: &App) -> Option<u32> {
        if !self.by_key || !self.state.read(cx).shows_regions() {
            return self.over_region;
        }
        // On the way back they all come alike.
        let there =
            self.focus.is_focused(window) && self.state.read(cx).lens.borrow().flight.is_none();
        self.chosen_region.filter(|_| there)
    }

    /// Whether the region that's lit has the keyboard's focus ring.
    pub(super) fn has_ring(&self, window: &Window, cx: &App) -> bool {
        self.by_key
            && self.state.read(cx).shows_regions()
            && self.lit_region(window, cx).is_some()
            && frame::shows_ring(&self.focus, window)
    }

    /// Whether a plate has the sign for characters.
    pub(super) fn shows_pilot(&self) -> bool {
        let over = self.overview.as_ref();
        over.is_some_and(|over| over.there.iter().any(There::has_pilot))
    }

    /// Light the next region that way; if none is lit the one chosen last,
    /// the main's, or the first.
    pub(super) fn step_region(&mut self, way: Way, window: &Window, cx: &mut Context<Self>) {
        let Some(laid) = self.regions.now.clone() else {
            return;
        };
        let lit = self.lit_region(window, cx);
        let map = self.state.read(cx);
        let regions = &map.all_regions;
        let there = |id: u32| regions.find(id).filter(|&i| laid.plates.places.fits[i]);
        let next = match lit.and_then(there) {
            Some(from) => regions.next(from, way, &laid.plates.places).or(Some(from)),
            None => (self.chosen_region.and_then(there))
                .or_else(|| map.home.and_then(|home| there(map.region_of(home))))
                .or_else(|| laid.plates.places.fits.iter().position(|fits| *fits)),
        };
        self.chosen_region = next.map(|i| regions.all[i].id);
        (self.by_key, self.over_region) = (true, None);
        cx.notify();
    }

    /// The tooltip of the region that's lit: the map draws its plate.
    pub(super) fn region_tip(&self, t: &Tokens, window: &Window, cx: &App) -> Option<Deferred> {
        let over = self.overview.as_ref().filter(|over| over.part == 0.0)?;
        let i = over.regions.find(self.lit_region(window, cx)?)?;
        let there = &over.there[i];
        if !over.fits[i] || !there.has_news() || self.drag.is_some() {
            return None;
        }
        let (x, y) = self.state.read(cx).lens.borrow().origin;
        let ((x0, y0), (x1, y1)) = over.area(i);
        let corner = |a: f32, b: f32| point(px(a + x), px(b + y));
        let of = Bounds::from_corners(corner(x0, y0), corner(x1, y1));
        Some(tip_at(&there.legend(now(), t), of, window, cx))
    }

    /// The plates for a screen reader: the map draws them.
    pub(super) fn spoken_regions(&self, t: &Tokens, window: &Window, cx: &App) -> Vec<AnyElement> {
        let Some(over) = self.overview.clone().filter(|over| over.part == 0.0) else {
            return Vec::new();
        };
        let (lit, ring) = (self.lit_region(window, cx), self.has_ring(window, cx));
        let shown = (0..over.at.len()).filter(|&i| over.fits[i]);
        let plates = shown.map(|i| {
            let id = over.regions.all[i].id;
            let ((x0, y0), (x1, y1)) = over.area(i);
            let state = self.state.clone();
            div()
                .id(("region", id))
                .absolute()
                .left(px(x0))
                .top(px(y0))
                .w(px(x1 - x0))
                .h(px(y1 - y0))
                .role(Role::Button)
                .aria_label(over.there[i].legend(now(), t).spoken())
                .when(lit == Some(id), |d| {
                    d.aria_active_descendant().when(ring, |d| {
                        d.child(frame::focus_ring(Cut::None, color(t.border_primary)))
                    })
                })
                .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                    state.update(cx, |map, cx| map.open(Tab::Region(id), cx));
                })
                .into_any_element()
        });
        plates.collect()
    }
}
