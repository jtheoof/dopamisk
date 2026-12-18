//! The map window: one region on a gpui canvas, drawn as Rift draws its
//! region map. Pan by dragging, zoom with the wheel, `0` to fit, `S` to
//! switch between region and security colours. The region name at the
//! top opens a list of regions; clicking a gate stub at the edge goes to
//! the region it leads to.
//!
//! My characters' systems get a green ring and their names under the
//! system's. The map follows the main character (the configured main, or
//! the first character found) from region to region until another region
//! is picked by hand; `F` follows again.
//!
//! On desktops that leave decorations to the app (GNOME on Wayland), the
//! top bar moves the window and has a close button.

use super::colors::{BACKGROUND, BAR, BORDER, DIM, HERE, OUTLINE, PLATE, TEXT};
use super::region::{region_color, security_color, Camera, RegionMap};
use crate::eve_data::universe::{Space, Universe};
use crate::intel::positions::Positions;
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, rgba, size, App, Bounds, Context, FocusHandle,
    Font, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathBuilder, Pixels, Point, Render, ScrollEvent, SharedString, TextAlign, TextRun, Window,
};
use std::cell::RefCell;
use std::rc::Rc;

const PILOT_TEXT: u32 = 0x9BE5A6;
/// Gates when systems are coloured by security, as Rift's default grey.
const NEUTRAL_GATE: u32 = 0x5A6E8C;
const DOT_RADIUS: f32 = 6.0;
/// Gates stop short of the dots by this much.
const GATE_GAP: f32 = DOT_RADIUS + 4.0;
const STUB_LENGTH: f32 = 70.0;
const NAME_SIZE: f32 = 13.0;
const REGION_SIZE: f32 = 11.0;
const BAR_HEIGHT: f32 = 34.0;
/// A press that moves less than this is a click, not a drag.
const CLICK_SLOP: f32 = 4.0;

/// What the canvas measured on its last paint, for the input handlers.
#[derive(Default)]
struct Viewport {
    origin: (f32, f32),
    size: (f32, f32),
    camera: Option<Camera>,
    /// The camera's scale when fitted, the reference for zoom limits.
    fitted: f32,
}

pub struct MapView {
    data: &'static Universe,
    font: SharedString,
    map: Rc<RegionMap>,
    viewport: Rc<RefCell<Viewport>>,
    /// Where the left button went down, and where it was last.
    press: Option<(Point<Pixels>, Point<Pixels>)>,
    dragged: bool,
    security_colors: bool,
    picker_open: bool,
    focus: FocusHandle,
    /// My characters and the index of their system, sorted by name.
    pilots: Rc<Vec<(String, usize)>>,
    /// The configured main character, if any.
    main: Option<String>,
    /// Follow the main from region to region.
    follow: bool,
    /// The `Pilots` version shown.
    pub seen: u64,
}

fn f(p: Pixels) -> f32 {
    p.into()
}

impl MapView {
    pub fn new(
        data: &'static Universe,
        region: u32,
        font: SharedString,
        main: Option<String>,
        follow: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let map = Rc::new(RegionMap::new(data, region));
        Self {
            data,
            font,
            map,
            viewport: Rc::default(),
            press: None,
            dragged: false,
            security_colors: false,
            picker_open: false,
            focus: cx.focus_handle(),
            pilots: Rc::default(),
            main,
            follow,
            seen: 0,
        }
    }

    /// The character the map follows: the configured main if it's
    /// logged in, else the first character found.
    fn followed(&self) -> Option<&(String, usize)> {
        self.main
            .as_ref()
            .and_then(|main| self.pilots.iter().find(|(name, _)| name == main))
            .or_else(|| self.pilots.first())
    }

    /// New positions from the logs. Systems the map doesn't know
    /// (wormholes) are left out.
    pub fn set_positions(&mut self, positions: Positions, cx: &mut Context<Self>) {
        self.pilots = Rc::new(
            positions
                .into_iter()
                .filter_map(|(name, system)| Some((name, self.data.find(&system)?)))
                .filter(|&(_, i)| self.data.systems[i].map.is_some())
                .collect(),
        );
        self.follow_main(cx);
        cx.notify();
    }

    fn follow_main(&mut self, cx: &mut Context<Self>) {
        if !self.follow {
            return;
        }
        if let Some(&(_, system)) = self.followed() {
            let region = self.data.systems[system].region;
            // Only on a change: switching closes the region picker, which
            // would otherwise close under the cursor each time alts move.
            if region != self.map.region {
                self.switch_region(region, cx);
            }
        }
    }

    /// Show a region picked by hand: stop following the main.
    fn pick_region(&mut self, region: u32, cx: &mut Context<Self>) {
        self.follow = false;
        self.switch_region(region, cx);
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Show `region`, fitted to the window.
    fn switch_region(&mut self, region: u32, cx: &mut Context<Self>) {
        if region != self.map.region {
            self.map = Rc::new(RegionMap::new(self.data, region));
            self.viewport.borrow_mut().camera = None;
        }
        self.picker_open = false;
        cx.notify();
    }

    fn region_name(&self, id: u32) -> &str {
        self.data.region(id).map_or("?", |r| r.name.as_str())
    }

    /// The region a click at `pos` (window pixels) leads to: a gate stub's
    /// end or its label.
    fn stub_at(&self, pos: Point<Pixels>) -> Option<u32> {
        let vp = self.viewport.borrow();
        let camera = vp.camera?;
        let (x, y) = (f(pos.x) - vp.origin.0, f(pos.y) - vp.origin.1);
        let (w, h) = vp.size;
        self.map.stubs.iter().find_map(|stub| {
            let s = &self.data.systems[stub.inside];
            let (sx, sy) = camera.to_screen(s.xy(), w, h);
            let (ex, ey) = (sx + stub.dir.0 * STUB_LENGTH, sy + stub.dir.1 * STUB_LENGTH);
            let near_end = (x - ex).powi(2) + (y - ey).powi(2) < 14.0f32.powi(2);
            let on_label = x >= ex + 8.0 && x <= ex + 120.0 && y >= ey && y <= ey + 34.0;
            (near_end || on_label).then(|| self.data.systems[stub.outside].region)
        })
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.picker_open = false;
            cx.notify();
            return;
        }
        if key == "s" {
            self.security_colors = !self.security_colors;
            cx.notify();
            return;
        }
        if key == "f" {
            self.follow = true;
            self.follow_main(cx);
            cx.notify();
            return;
        }
        let mut vp = self.viewport.borrow_mut();
        let (Some(cam), (w, h), fitted) = (vp.camera, vp.size, vp.fitted) else {
            return;
        };
        const STEP: f32 = 80.0;
        let centre = (w / 2.0, h / 2.0);
        vp.camera = match key {
            "left" => Some(cam.pan(STEP, 0.0)),
            "right" => Some(cam.pan(-STEP, 0.0)),
            "up" => Some(cam.pan(0.0, STEP)),
            "down" => Some(cam.pan(0.0, -STEP)),
            "+" | "=" => Some(cam.zoom_at(1.25, centre, w, h, fitted)),
            "-" => Some(cam.zoom_at(0.8, centre, w, h, fitted)),
            "0" => None,
            _ => return,
        };
        cx.notify();
    }

    /// The bar at the top. Where the desktop draws no title bar (GNOME on
    /// Wayland), it stands in for one: drag its empty part to move the
    /// window, and it gets a close button.
    fn top_bar(&self, client_side: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let source = &self.data.source;
        let release = match (&source.release, source.build_number) {
            (Some(r), Some(b)) => format!("SDE {r}, build {b}"),
            (Some(r), None) => format!("SDE {r}"),
            _ => String::new(),
        };
        let colours = if self.security_colors {
            "security"
        } else {
            "region"
        };
        div()
            .h(px(BAR_HEIGHT))
            .flex()
            .items_center()
            .gap(px(18.0))
            .px(px(14.0))
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .id("region-name")
                    .text_size(px(15.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT))
                    .cursor_pointer()
                    .child(format!("{} ▾", self.region_name(self.map.region)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.picker_open = !this.picker_open;
                        cx.notify();
                    })),
            )
            .child(self.follow_status())
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(px(12.0))
                    .text_color(rgb(DIM))
                    .when(client_side, |d| {
                        d.on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.start_window_move()
                        })
                    })
                    .child(format!(
                        "drag to pan · scroll to zoom · 0 fits · S colours by {}",
                        if self.security_colors {
                            "region"
                        } else {
                            "security"
                        }
                    )),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(DIM))
                    .child(format!("{colours} colours · {release}")),
            )
            .when(client_side, |d| {
                d.child(
                    div()
                        .id("close")
                        .px(px(6.0))
                        .text_size(px(15.0))
                        .text_color(rgb(DIM))
                        .hover(|s| s.text_color(rgb(TEXT)))
                        .cursor_pointer()
                        .child("✕")
                        .on_click(|_, window, _| window.remove_window()),
                )
            })
    }

    fn follow_status(&self) -> impl IntoElement {
        let (text, color) = match self.followed() {
            Some((name, system)) if self.follow => (
                format!("following {name} in {}", self.data.systems[*system].name),
                PILOT_TEXT,
            ),
            Some((name, _)) => (format!("F follows {name}"), DIM),
            None if self.pilots.is_empty() => ("no character logged in".to_string(), DIM),
            None => (String::new(), DIM),
        };
        div().text_size(px(12.0)).text_color(rgb(color)).child(text)
    }

    fn picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.map.region;
        let known = (self.data.regions.iter()).filter(|r| r.space() == Space::Known);
        div()
            .id("region-picker")
            // Keep the wheel and clicks over the list from reaching the map
            // behind it: the list scrolls, the map doesn't zoom.
            .occlude()
            .absolute()
            .top(px(4.0))
            .left(px(10.0))
            .w(px(220.0))
            .max_h(px(520.0))
            .overflow_y_scroll()
            .bg(rgb(BAR))
            .border_1()
            .border_color(rgb(OUTLINE))
            .py(px(4.0))
            .children(known.enumerate().map(|(i, r)| {
                let id = r.id;
                div()
                    .id(("region", i))
                    .px(px(10.0))
                    .py(px(3.0))
                    .text_size(px(13.0))
                    .text_color(rgb(if id == current { 0xFFFFFF } else { 0xB8BCC4 }))
                    .when(id == current, |d| d.font_weight(FontWeight::BOLD))
                    .hover(|s| s.bg(rgb(BORDER)))
                    .cursor_pointer()
                    .child(r.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_region(id, cx)))
            }))
    }
}

impl Render for MapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let client_side = matches!(
            window.window_decorations(),
            gpui::Decorations::Client { .. }
        );
        let (data, map, viewport) = (self.data, self.map.clone(), self.viewport.clone());
        let scene = Scene {
            font: self.font.clone(),
            security_colors: self.security_colors,
            pilots: self.pilots.clone(),
            followed: self.followed().map(|(name, _)| name.clone()),
        };
        let map_area = div()
            .relative()
            .flex_1()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        scene.paint(data, &map, &viewport, bounds, window, cx)
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| {
                    this.press = Some((ev.position, ev.position));
                    this.dragged = false;
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                    let pressed = this.press.take();
                    if pressed.is_some() && !this.dragged {
                        if this.picker_open {
                            this.picker_open = false;
                            cx.notify();
                        } else if let Some(region) = this.stub_at(ev.position) {
                            this.pick_region(region, cx);
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                let Some((start, last)) = this.press else {
                    return;
                };
                if !ev.dragging() {
                    this.press = None;
                    return;
                }
                let moved = f(ev.position.x - start.x).hypot(f(ev.position.y - start.y));
                if !this.dragged && moved < CLICK_SLOP {
                    return;
                }
                this.dragged = true;
                this.press = Some((start, ev.position));
                let mut vp = this.viewport.borrow_mut();
                if let Some(cam) = vp.camera {
                    vp.camera = Some(cam.pan(f(ev.position.x - last.x), f(ev.position.y - last.y)));
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                let dy = f(ev.delta.pixel_delta(px(40.0)).y);
                let mut vp = this.viewport.borrow_mut();
                let (Some(cam), (w, h), fitted) = (vp.camera, vp.size, vp.fitted) else {
                    return;
                };
                let at = (
                    f(ev.position.x) - vp.origin.0,
                    f(ev.position.y) - vp.origin.1,
                );
                vp.camera = Some(cam.zoom_at((dy / 300.0).exp(), at, w, h, fitted));
                cx.notify();
            }))
            .when(self.picker_open, |d| d.child(self.picker(cx)));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .font_family(self.font.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.on_key(ev, cx)))
            .child(self.top_bar(client_side, cx))
            .child(map_area)
    }
}

/// Everything the canvas needs besides the map, copied per frame.
struct Scene {
    font: SharedString,
    security_colors: bool,
    pilots: Rc<Vec<(String, usize)>>,
    /// The character the map follows, named first in its system.
    followed: Option<String>,
}

impl Scene {
    fn paint(
        &self,
        data: &Universe,
        map: &RegionMap,
        viewport: &RefCell<Viewport>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (ox, oy) = (f(bounds.origin.x), f(bounds.origin.y));
        let (w, h) = (f(bounds.size.width), f(bounds.size.height));
        let camera = {
            let mut vp = viewport.borrow_mut();
            vp.origin = (ox, oy);
            vp.size = (w, h);
            let fitted = Camera::fit(map.bounds, w, h);
            vp.fitted = fitted.scale;
            *vp.camera.get_or_insert(fitted)
        };
        let screen = |i: usize| {
            let s = &data.systems[i];
            let (x, y) = camera.to_screen(s.xy(), w, h);
            (ox + x, oy + y)
        };
        let visible = |(x, y): (f32, f32)| {
            x >= ox - 150.0 && y >= oy - 50.0 && x <= ox + w + 50.0 && y <= oy + h + 50.0
        };
        let region_rgb = |region: u32| region_color(data.region(region).map_or("", |r| &r.name));
        let dot_rgb = |i: usize| {
            let s = &data.systems[i];
            if self.security_colors {
                security_color(s.security)
            } else {
                region_rgb(s.region)
            }
        };
        let gate_rgb = |i: usize| {
            if self.security_colors {
                NEUTRAL_GATE
            } else {
                region_rgb(data.systems[i].region)
            }
        };

        window.paint_quad(fill(bounds, rgb(BACKGROUND)));
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            // Gates: solid inside a constellation, dashed across one.
            let mut solid = PathBuilder::stroke(px(1.5));
            let mut dashed = PathBuilder::stroke(px(1.5));
            let mut any = (false, false);
            for gate in &map.gates {
                let (a, b) = (screen(gate.a), screen(gate.b));
                if !visible(a) && !visible(b) {
                    continue;
                }
                let Some((a, b)) = shorten(a, b, GATE_GAP) else {
                    continue;
                };
                if gate.crosses_constellation {
                    dashes(&[a, b], 5.0, 3.0, &mut dashed);
                    any.1 = true;
                } else {
                    solid.move_to(pt(a));
                    solid.line_to(pt(b));
                    any.0 = true;
                }
            }
            let gate_color = if self.security_colors {
                NEUTRAL_GATE
            } else {
                region_rgb(map.region)
            };
            let gate_color = rgba((gate_color << 8) | 0xCC);
            for (path, used) in [(solid, any.0), (dashed, any.1)] {
                if used {
                    if let Ok(path) = path.build() {
                        window.paint_path(path, gate_color);
                    }
                }
            }

            // Stubs: dashed, to a smaller dot in the other region's colour.
            let mut stub_ends = Vec::new();
            for stub in &map.stubs {
                let a = screen(stub.inside);
                let end = (
                    a.0 + stub.dir.0 * STUB_LENGTH,
                    a.1 + stub.dir.1 * STUB_LENGTH,
                );
                if !visible(a) && !visible(end) {
                    continue;
                }
                let start = (a.0 + stub.dir.0 * GATE_GAP, a.1 + stub.dir.1 * GATE_GAP);
                let stop = (end.0 - stub.dir.0 * 6.0, end.1 - stub.dir.1 * 6.0);
                let mut path = PathBuilder::stroke(px(1.5));
                dashes(&[start, stop], 9.0, 4.0, &mut path);
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgba((gate_rgb(stub.outside) << 8) | 0xAA));
                }
                stub_ends.push((stub.outside, end));
            }

            // Labels, as in Rift: system names on dark plates, and the
            // region under the names of systems outside it. Plates go
            // under the dots and the text over them.
            let bold = Font {
                weight: FontWeight::BOLD,
                ..gpui::font(self.font.clone())
            };
            let regular = gpui::font(self.font.clone());
            let mut labels = Vec::new();
            // One line per system: the followed character, or the first
            // one there, and how many more.
            let pilots_in = |i: usize| -> Option<String> {
                let mut names: Vec<&str> = self
                    .pilots
                    .iter()
                    .filter(|(_, system)| *system == i)
                    .map(|(name, _)| name.as_str())
                    .collect();
                if let Some(at) = names
                    .iter()
                    .position(|n| Some(*n) == self.followed.as_deref())
                {
                    names.swap(0, at);
                }
                match names.len() {
                    0 => None,
                    1 => Some(names[0].to_string()),
                    n => Some(format!("{} +{}", names[0], n - 1)),
                }
            };
            for &i in &map.systems {
                let p = screen(i);
                if visible(p) {
                    let mut lines =
                        vec![(data.systems[i].name.clone().into(), &bold, NAME_SIZE, TEXT)];
                    if let Some(names) = pilots_in(i) {
                        lines.push((names.into(), &regular, REGION_SIZE, PILOT_TEXT));
                    }
                    let mut label = Label::shape(window, p, &lines);
                    label.on_top = lines.len() > 1;
                    labels.push(label);
                }
            }
            for &(i, p) in &stub_ends {
                if visible(p) {
                    let s = &data.systems[i];
                    let region = data.region(s.region).map_or("", |r| r.name.as_str());
                    let mut lines = vec![
                        (s.name.clone().into(), &bold, NAME_SIZE, TEXT),
                        (region.to_string().into(), &regular, REGION_SIZE, DIM),
                    ];
                    if let Some(names) = pilots_in(i) {
                        lines.push((names.into(), &regular, REGION_SIZE, PILOT_TEXT));
                    }
                    let mut label = Label::shape(window, p, &lines);
                    label.on_top = lines.len() > 2;
                    labels.push(label);
                }
            }
            for label in labels.iter().filter(|l| !l.on_top) {
                window.paint_quad(fill(label.plate, rgb(PLATE)));
            }

            for &i in &map.systems {
                let p = screen(i);
                if visible(p) {
                    dot(window, p, DOT_RADIUS, dot_rgb(i));
                }
            }
            for &(i, p) in &stub_ends {
                dot(window, p, DOT_RADIUS - 2.0, dot_rgb(i));
            }

            // Where my characters are.
            for &(_, i) in self.pilots.iter() {
                let p = if data.systems[i].region == map.region {
                    Some(screen(i))
                } else {
                    stub_ends.iter().find(|(o, _)| *o == i).map(|&(_, p)| p)
                };
                if let Some(p) = p.filter(|&p| visible(p)) {
                    ring(window, p, DOT_RADIUS + 3.5, HERE);
                }
            }

            for label in labels.iter().filter(|l| !l.on_top) {
                label.paint_text(window, cx);
            }
            // Labels listing my characters are taller: over the others.
            for label in labels.iter().filter(|l| l.on_top) {
                window.paint_quad(fill(label.plate, rgb(PLATE)));
                label.paint_text(window, cx);
            }
        });
    }
}

fn pt((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

fn dot(window: &mut Window, (x, y): (f32, f32), r: f32, color: u32) {
    let b = Bounds::new(point(px(x - r), px(y - r)), size(px(2.0 * r), px(2.0 * r)));
    window.paint_quad(fill(b, rgb(color)).corner_radii(px(r)));
}

fn ring(window: &mut Window, (x, y): (f32, f32), r: f32, color: u32) {
    let b = Bounds::new(point(px(x - r), px(y - r)), size(px(2.0 * r), px(2.0 * r)));
    window.paint_quad(
        fill(b, gpui::transparent_black())
            .corner_radii(px(r))
            .border_widths(px(2.0))
            .border_color(rgb(color)),
    );
}

/// Lines of text to the lower right of a dot, on one plate.
struct Label {
    /// Painted after the other labels, plate and all.
    on_top: bool,
    plate: Bounds<Pixels>,
    origin: (f32, f32),
    lines: Vec<(gpui::ShapedLine, f32)>,
}

impl Label {
    fn shape(
        window: &mut Window,
        (x, y): (f32, f32),
        lines: &[(SharedString, &Font, f32, u32)],
    ) -> Self {
        let lines: Vec<_> = lines
            .iter()
            .map(|(text, font, size, color)| {
                let run = TextRun {
                    len: text.len(),
                    font: (*font).clone(),
                    color: rgb(*color).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window
                    .text_system()
                    .shape_line(text.clone(), px(*size), &[run], None);
                (line, *size)
            })
            .collect();
        let origin = (x + 13.0, y + 4.0);
        let width = lines.iter().map(|(l, _)| f(l.width)).fold(0.0, f32::max);
        let height: f32 = lines.iter().map(|(_, s)| s * 1.25).sum();
        let plate = Bounds::new(
            point(px(origin.0 - 3.0), px(origin.1 - 1.0)),
            size(px(width + 6.0), px(height + 2.0)),
        );
        Self {
            on_top: false,
            plate,
            origin,
            lines,
        }
    }

    fn paint_text(&self, window: &mut Window, cx: &mut App) {
        let mut top = self.origin.1;
        for (line, size) in &self.lines {
            let _ = line.paint(
                point(px(self.origin.0), px(top)),
                px(size * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            top += size * 1.25;
        }
    }
}

/// The segment from `a` to `b` with `gap` cut off each end, or nothing if
/// it's too short to show.
fn shorten(a: (f32, f32), b: (f32, f32), gap: f32) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len <= 2.0 * gap + 2.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    Some((
        (a.0 + ux * gap, a.1 + uy * gap),
        (b.0 - ux * gap, b.1 - uy * gap),
    ))
}

/// Cut a polyline into dashes (gpui's paths have no dash pattern).
fn dashes(points: &[(f32, f32)], on: f32, off: f32, out: &mut PathBuilder) {
    let period = on + off;
    let mut walked = 0.0;
    for seg in points.windows(2) {
        let ((ax, ay), (bx, by)) = (seg[0], seg[1]);
        let len = (bx - ax).hypot(by - ay);
        if len == 0.0 {
            continue;
        }
        let at = |u: f32| point(px(ax + (bx - ax) * u / len), px(ay + (by - ay) * u / len));
        let mut x = 0.0;
        while x < len {
            let m = (walked + x) % period;
            let (drawn, left) = if m < on {
                (true, on - m)
            } else {
                (false, period - m)
            };
            let end = (x + left.max(1e-3)).min(len);
            if drawn {
                out.move_to(at(x));
                out.line_to(at(end));
            }
            x = end;
        }
        walked += len;
    }
}
