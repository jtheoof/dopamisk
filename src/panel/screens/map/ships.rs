//! The ships around systems, over the chart: they turn while the intel is
//! fresh. A view of its own, so that a step of theirs draws nothing else
//! of the map again.

use std::time::{Duration, Instant};

use gpui::{canvas, fill, point, prelude::*, px, Bounds, Context, Entity, Pixels, Window};
use gpui::{Task, TransformationMatrix};

use super::canvas::{self as chart, XY};
use super::Map;
use crate::intel::positions::now;
use crate::map::ships::{turning, Orbits, Ship};
use crate::panel::screens::ship_symbols as symbols;
use crate::panel::theme::{color, tokens};

/// A symbol's side.
pub const SIDE: f32 = 16.0;
/// Between two steps. They go some 4 pixels a second, so that's less than
/// half a pixel at a time, and most of what they cost is the number of
/// steps.
const STEP: Duration = Duration::from_millis(100);

pub struct Ships {
    map: Entity<Map>,
    orbits: Orbits,
    /// The next step: asked for when one is drawn, so that nothing moves
    /// in a window nobody sees.
    next: Option<Task<()>>,
}

impl Ships {
    pub fn new(map: Entity<Map>) -> Self {
        Ships {
            map,
            orbits: Orbits::default(),
            next: None,
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.next = None;
        let map = self.map.read(cx);
        self.orbits.keep(&map.intel);
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let camera = map.lens.borrow().camera(&map.chart);
        let gap = camera.gap(&map.chart);
        if !map.settings.ships_around || !chart::has_ships(gap) || map.is_away() {
            return;
        }
        let edge = chart::clearance(chart::LARGEST, gap, true);
        let seen = |&(x, y): &XY| x > -edge && y > -edge && x < w + edge && y < h + edge;
        let there: Vec<(usize, XY, &[Ship])> = (map.intel.iter())
            .filter(|(_, intel)| !intel.ships.is_empty())
            .filter_map(|(&system, intel)| {
                let at = map.chart.nodes[map.chart.node(system)?].at;
                let at = Some(camera.to_screen(at, w, h)).filter(seen)?;
                Some((system, at, &intel.ships[..]))
            })
            .collect();
        let turning = match map.still {
            true => Vec::new(),
            false => {
                let jumps = &map.shared.intel.read(cx).jumps;
                turning(&map.intel, jumps, there.iter().map(|s| s.0), now())
            }
        };
        self.orbits.step(&turning, Instant::now());
        let t = tokens(window, cx);
        let scale = window.scale_factor();
        window.paint_layer(|window| {
            for (system, (x, y), ships) in there {
                let far = chart::to_ships(map.radius_of(system, gap));
                for ((dx, dy), ship) in self.orbits.places(system, ships.len()).zip(ships) {
                    let at = bounds.origin + point(px(x + far * dx), px(y + far * dy));
                    // What's behind would make it hard to tell.
                    let half = px(SIDE / 2.0);
                    let plate =
                        Bounds::from_corners(at - point(half, half), at + point(half, half));
                    let background = color(t.map_background);
                    window.paint_quad(fill(plate, background).corner_radii(half));
                    // gpui draws at whole pixels, which would make them
                    // tremble: the rest is in the transformation.
                    let corner = plate.origin.scale(scale);
                    let whole = corner.map(|v| v.round());
                    let rest = corner - whole;
                    let mut draw = |(path, svg): (&'static str, &'static [u8]), ink| {
                        let _ = window.paint_svg(
                            Bounds::new(whole.map(|v| px(v.0 / scale)), plate.size),
                            path.into(),
                            Some(svg),
                            TransformationMatrix {
                                translation: [rest.x.0, rest.y.0],
                                ..TransformationMatrix::unit()
                            },
                            color(ink),
                            cx,
                        );
                    };
                    draw(symbols::of(ship.class), symbols::ink(*ship, &t));
                    if ship.friend {
                        draw(symbols::PLUS_EDGE, t.map_background);
                        draw(symbols::PLUS, t.friend);
                    }
                }
            }
        });
        if !turning.is_empty() {
            self.next = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STEP).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
    }
}

impl Render for Ships {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                this.update(cx, |ships, cx| ships.paint(bounds, window, cx))
            },
        )
        .absolute()
        .size_full()
    }
}
