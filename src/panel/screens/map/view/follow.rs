//! Whom the map follows, chosen in its options, and keeping them in view.
//!
//! The character followed stays in view: on a region's map or New Eden,
//! when where they are gets near an edge of what the list leaves of the
//! map, or out of it, the map glides to bring them back to its middle (as
//! Focus Current Location has it). One well inside stays where it is, and
//! the map doesn't move for a while after the player moved it or picked a
//! system from elsewhere, nor while they hold it, are on a card or have a
//! system's menu open. In Nearby's rows they're at the top, always at the
//! same place: once zoomed in, that's brought back into view after a jump.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, Context, Div, Window};

use super::{Map, MapView};
use crate::config::Following;
use crate::eve_focus;
use crate::map::chart::{Camera, Kind};
use crate::map::popup::{Area, XY};
use crate::panel::kit::{row, Checkbox, Choice, Dropdown, Group, HelpIcon, Tip as _};
use crate::panel::lineup::Order;
use crate::panel::theme::size;

/// How long the map stays where the player put it before following moves
/// it: long enough to look at what they moved to, short enough that the
/// next jump isn't missed.
pub const HANDS_OFF: Duration = Duration::from_secs(4);
/// How long a glide takes, and between two of its steps.
const GLIDE: Duration = Duration::from_millis(300);
const STEP: Duration = Duration::from_millis(16);
/// How close to an edge of the map is too close: a share of its width or
/// height, and at least room for a name.
const EDGE: f32 = 0.15;
const LEAST_EDGE: (f32, f32) = (90.0, 50.0);

/// What following asks of the map, and what the player did to it.
#[derive(Default)]
pub struct Keep {
    /// The system to keep in view when the map is next drawn.
    wanted: Option<usize>,
    /// The player asked for it: it doesn't wait.
    asked: bool,
    /// When the player last moved the map.
    touched: Option<Instant>,
    glide: Option<Glide>,
    /// The chart drawn last.
    drawn: Option<Kind>,
    /// Whether the map was held, or a card or a menu was on, then.
    held: bool,
}

impl Keep {
    /// The player moved the map: it's theirs for a while.
    pub fn touch(&mut self) {
        self.touched = Some(Instant::now());
        self.glide = None;
    }

    /// The map is held, or something on it is read: nothing moves under
    /// that but what the player asked for.
    fn hold(&mut self) {
        self.touched = Some(Instant::now());
        self.glide = self.glide.filter(|glide| glide.asked);
    }

    /// Have a system in view when the map is next drawn.
    pub fn go_to(&mut self, system: usize, asked: bool) {
        (self.wanted, self.asked) = (Some(system), asked);
    }

    /// The map stays where it is after all.
    pub fn drop_wanted(&mut self) {
        (self.wanted, self.asked) = (None, false);
    }

    /// Where the map is gliding to.
    pub fn goes_to(&self, kind: Kind) -> Option<Camera> {
        let glide = self.glide.filter(|glide| glide.kind == kind);
        glide.map(|glide| glide.to)
    }

    /// The map was moved elsewhere for another reason.
    pub fn stop(&mut self) {
        self.glide = None;
    }

    /// The window was hidden: what it shows next is new.
    pub fn hidden(&mut self) {
        (self.glide, self.drawn) = (None, None);
    }

    /// How long it's still the player's.
    fn wait(&self, now: Instant) -> Option<Duration> {
        let until = self.touched? + HANDS_OFF;
        (until > now).then(|| until - now)
    }
}

#[derive(Debug, Clone, Copy)]
struct Glide {
    kind: Kind,
    from: Camera,
    to: Camera,
    start: Instant,
    /// By the player.
    asked: bool,
}

impl Glide {
    /// Where it is at `now`, and whether it's there.
    fn at(&self, now: Instant) -> (Camera, bool) {
        let done = now.saturating_duration_since(self.start).as_secs_f32() / GLIDE.as_secs_f32();
        let done = done.clamp(0.0, 1.0);
        // Fast, then slowing down as it gets there.
        let eased = 1.0 - (1.0 - done).powi(3);
        let between = |a: f32, b: f32| a + (b - a) * eased;
        let (from, to) = (self.from.centre, self.to.centre);
        let camera = Camera {
            centre: (between(from.0, to.0), between(from.1, to.1)),
            scale: between(self.from.scale, self.to.scale),
        };
        (camera, done >= 1.0)
    }
}

/// Where the map should look for what's drawn at `at` to be well inside
/// `free`, at `middle`; `None` if it is already: at least `share` of its size
/// from its edges.
pub fn bring_in(
    camera: Camera,
    at: XY,
    ((x0, y0), (x1, y1)): Area,
    middle: XY,
    share: f32,
) -> Option<Camera> {
    let (w, h) = (x1 - x0, y1 - y0);
    let edge = |size: f32, least: f32| (size * share).max(least).min(size / 2.0);
    let (ex, ey) = (edge(w, LEAST_EDGE.0), edge(h, LEAST_EDGE.1));
    let inside = (x0 + ex..=x1 - ex).contains(&at.0) && (y0 + ey..=y1 - ey).contains(&at.1);
    if inside {
        return None;
    }
    let (cx, cy) = camera.centre;
    Some(Camera {
        centre: (
            cx + (at.0 - middle.0) / camera.scale,
            cy + (at.1 - middle.1) / camera.scale,
        ),
        ..camera
    })
}

/// Whom the map can follow: the main, whoever is flown, and each
/// character in the game, and the one chosen if they aren't.
fn whom(map: &Map, cx: &gpui::App) -> Vec<Group<Choice<Following>>> {
    let general = vec![
        Choice::new(Following::Main, "Main"),
        Choice::new(Following::Flying, "Active Character"),
    ];
    let positions = &map.shared.intel.read(cx).positions;
    let chosen = match &map.settings.following {
        Following::Character(name) => Some(name.as_str()),
        _ => None,
    };
    let order = &map.shared.lineup.read(cx).order;
    let names = characters(positions, chosen, order).into_iter();
    let characters: Vec<_> = names
        .map(|(name, label)| Choice::new(Following::Character(name.into()), label))
        .collect();
    let mut groups = vec![Group::new("General", general)];
    if !characters.is_empty() {
        groups.push(Group::new("Characters", characters));
    }
    groups
}

/// Those in the game and the one `chosen`, each with what they're called.
fn characters<'a>(
    positions: &'a [(String, usize)],
    chosen: Option<&'a str>,
    order: &Order,
) -> Vec<(&'a str, String)> {
    let there = |name: &str| positions.iter().any(|(n, _)| n == name);
    let gone = chosen.filter(|name| !there(name));
    let gone = gone.map(|name| (name, format!("{name} (not in the game)")));
    let names = positions.iter().map(|(name, _)| name.as_str());
    let mut all: Vec<_> = names.map(|name| (name, name.to_string())).collect();
    all.extend(gone);
    order.sort(&mut all, |(name, _)| name);
    all.dedup();
    all
}

impl MapView {
    /// State → the choice of whom to follow.
    pub(super) fn sync_following(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.state.read(cx);
        let groups = whom(map, cx);
        let chosen = map.settings.following.clone();
        self.following_whom
            .set_groups(groups, Some(&chosen), window, cx);
    }

    /// Following on or off, and whom: that's also whom Focus Current Location
    /// shows, with following off as well.
    pub(super) fn follow_options(&self, cx: &gpui::App) -> Div {
        let map = self.state.read(cx);
        let state = self.state.clone();
        let blind = map.settings.following == Following::Flying && !eve_focus::is_told();
        // As wide as the ship's, for the longest names.
        let whom = Dropdown::new(&self.following_whom)
            .menu_width(size::MAP_SHIP)
            .accessibility_label("Whom to Follow");
        let follow = Checkbox::new("follow")
            .label("Follow")
            .checked(map.about.follows())
            .on_change(move |on, _, cx| state.update(cx, |map, cx| map.set_follow(on, cx)));
        let why = "This Dopamisk can't tell which EVE client has the focus: it runs without \
                   its previews (started apart from its daemon, or they couldn't start), \
                   so Active Character is your main.";
        row()
            .flex_none()
            // Apart from the next option, as Which Intel is.
            .mr(size::S8)
            .child(
                div()
                    .id("follow-tip")
                    .tip("Keep the map on the character as they travel (F)")
                    .child(follow),
            )
            .child(
                div()
                    .id("follow-whom")
                    .flex_none()
                    .w(size::MAP_SEARCH)
                    .tip("Whom the map follows, where distances start, and whom Focus Current Location shows")
                    .child(whom),
            )
            .when(blind, |d| {
                d.child(HelpIcon::new("follow-blind", why).problem())
            })
    }

    /// Bring the system following asked for into view, before the map is
    /// drawn: at once on a chart that wasn't there in the last frame, or
    /// when the desktop asks for less motion; else with a glide.
    pub(super) fn keep_in_view(&mut self, window: &Window, cx: &mut Context<Self>) {
        let beside = self.beside(cx);
        let aside = self.middle_aside(cx);
        // Held, a card or what's mined somewhere is being read or a system's menu is open, submenus
        // and all: nothing moves under them.
        // A click leaves the focus where it was: that's not the keyboard.
        let keys = window.last_input_was_keyboard();
        let held = self.drag.is_some()
            || self.menu.read(cx).is_open()
            || self.over_card
            || self.reads_sites(cx)
            || self.held.is_some()
            || (keys && self.card_focus.contains_focused(window, cx));
        let map = self.state.read(cx);
        let kind = map.chart.kind;
        let still = map.still;
        let now = Instant::now();
        let regions = map.shows_regions();
        let mut lens = map.lens.borrow_mut();
        if regions {
            // They're all in view.
            lens.keep.wanted = None;
        }
        // Rows slide to their places: that's no other map.
        let other = lens.keep.drawn.replace(kind) != Some(kind) && map.slide.is_none();
        // Until they let go, and from then.
        let was = std::mem::replace(&mut lens.keep.held, held);
        if held || was {
            lens.keep.hold();
        }
        let (w, h) = lens.size;
        let Some(system) = lens.keep.wanted.filter(|_| w > 0.0) else {
            return;
        };
        let Some(on_chart) = map.chart.node(system).and(map.goes_to(system)) else {
            lens.keep.wanted = None;
            return;
        };
        let asked = std::mem::take(&mut lens.keep.asked);
        if let Some(wait) = lens.keep.wait(now).filter(|_| !asked) {
            drop(lens);
            // Then again.
            self.following = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(wait).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            }));
            return;
        }
        lens.keep.wanted = None;
        lens.go(&map.chart, map.rows.as_deref());
        let camera = lens.camera(&map.chart);
        let at = camera.to_screen(on_chart, w, h);
        let free = match beside {
            Some((wide, true)) => ((wide, 0.0), (w, h)),
            Some((wide, false)) => ((0.0, 0.0), (w - wide, h)),
            None => ((0.0, 0.0), (w, h)),
        };
        let middle = (w / 2.0 - aside.0, h / 2.0 - aside.1);
        // The first row is as near to the edge as it fits.
        let share = if map.rows.is_some() { 0.0 } else { EDGE };
        let to = bring_in(camera, at, free, middle, share).map(|to| to.held(&map.chart));
        let Some(to) = to.filter(|to| *to != camera) else {
            return;
        };
        if other || still {
            lens.keep.glide = None;
            lens.cameras.insert(kind, to);
            return;
        }
        let from = lens.keep.glide.map_or(camera, |g| g.at(now).0);
        lens.keep.glide = Some(Glide {
            kind,
            from,
            to,
            start: now,
            asked,
        });
        lens.cameras.insert(kind, from);
        drop(lens);
        self.following = Some(cx.spawn(async move |view, cx| loop {
            cx.background_executor().timer(STEP).await;
            let going = view.update(cx, |view, cx| {
                let map = view.state.read(cx);
                let kind = map.chart.kind;
                let mut lens = map.lens.borrow_mut();
                let Some(glide) = lens.keep.glide.filter(|g| g.kind == kind) else {
                    lens.keep.glide = None;
                    return false;
                };
                let (camera, there) = glide.at(Instant::now());
                lens.cameras.insert(kind, camera);
                if there {
                    lens.keep.glide = None;
                }
                drop(lens);
                cx.notify();
                !there
            });
            if !going.unwrap_or(false) {
                break;
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: Area = ((0.0, 0.0), (1000.0, 800.0));
    const MIDDLE: XY = (500.0, 400.0);

    fn camera() -> Camera {
        Camera {
            centre: (0.0, 0.0),
            scale: 2.0,
        }
    }

    #[test]
    fn whom_to_follow_is_in_the_order_of_the_characters_page() {
        let at = |name: &str| (name.to_string(), 3);
        let order = ["Cleo Prime", "Bram Testpilot", "Ana Prime"].map(String::from);
        let order = Order::from(order.to_vec());
        let positions = [at("Ana Prime"), at("Cleo Prime")];
        let says = |chosen| -> Vec<String> {
            let all = characters(&positions, chosen, &order).into_iter();
            all.map(|(_, label)| label).collect()
        };
        assert_eq!(says(Some("Ana Prime")), ["Cleo Prime", "Ana Prime"]);
        let gone = "Bram Testpilot (not in the game)";
        assert_eq!(
            says(Some("Bram Testpilot")),
            ["Cleo Prime", gone, "Ana Prime"]
        );
    }

    #[test]
    fn one_well_inside_leaves_the_map_alone() {
        assert!(bring_in(camera(), (500.0, 400.0), MAP, MIDDLE, EDGE).is_none());
        assert!(bring_in(camera(), (200.0, 150.0), MAP, MIDDLE, EDGE).is_none());
        assert!(bring_in(camera(), (840.0, 660.0), MAP, MIDDLE, EDGE).is_none());
    }

    #[test]
    fn one_near_an_edge_or_out_goes_to_the_middle() {
        for at in [
            (100.0, 400.0),
            (500.0, 790.0),
            (-300.0, 400.0),
            (1400.0, 900.0),
        ] {
            let to = bring_in(camera(), at, MAP, MIDDLE, EDGE).expect("moves");
            assert_eq!(to.scale, camera().scale, "no zoom");
            let there = to.to_screen(camera().to_chart(at, 1000.0, 800.0), 1000.0, 800.0);
            assert!((there.0 - 500.0).abs() < 0.01 && (there.1 - 400.0).abs() < 0.01);
        }
    }

    #[test]
    fn the_list_takes_its_side() {
        // The list on the left: what's left of the map starts at 400.
        let free = ((400.0, 0.0), (1000.0, 800.0));
        assert!(bring_in(camera(), (500.0, 400.0), MAP, MIDDLE, EDGE).is_none());
        let to = bring_in(camera(), (450.0, 400.0), free, (700.0, 400.0), EDGE)
            .expect("too close to the list");
        let there = to.to_screen(
            camera().to_chart((450.0, 400.0), 1000.0, 800.0),
            1000.0,
            800.0,
        );
        assert!((there.0 - 700.0).abs() < 0.01, "in the middle of the rest");
    }

    #[test]
    fn a_glide_slows_down_and_gets_there() {
        let start = Instant::now();
        let glide = Glide {
            kind: Kind::NewEden,
            from: camera(),
            to: Camera {
                centre: (100.0, 0.0),
                ..camera()
            },
            start,
            asked: false,
        };
        let (half, done) = glide.at(start + GLIDE / 2);
        assert!(!done && half.centre.0 > 50.0, "more than half way");
        let (end, done) = glide.at(start + GLIDE);
        assert!(done && end.centre == (100.0, 0.0));
    }

    #[test]
    fn the_map_is_the_players_for_a_while() {
        let mut keep = Keep::default();
        let now = Instant::now();
        assert!(keep.wait(now).is_none());
        keep.touch();
        assert!(keep.wait(Instant::now()).is_some());
        assert!(keep.wait(Instant::now() + HANDS_OFF).is_none());
    }

    #[test]
    fn only_a_glide_asked_for_goes_on_under_a_card() {
        for asked in [false, true] {
            let glide = Glide {
                kind: Kind::NewEden,
                from: camera(),
                to: camera(),
                start: Instant::now(),
                asked,
            };
            let mut keep = Keep {
                glide: Some(glide),
                ..Keep::default()
            };
            keep.hold();
            assert_eq!(keep.goes_to(Kind::NewEden).is_some(), asked);
            assert!(keep.goes_to(Kind::Region(1)).is_none());
            keep.touch();
            assert!(keep.goes_to(Kind::NewEden).is_none(), "it's dragged");
        }
    }

    #[test]
    fn the_first_row_is_near_enough_to_the_edge() {
        // As far down as it is before the map is zoomed.
        let at = (500.0, 56.0);
        assert!(bring_in(camera(), at, MAP, MIDDLE, EDGE).is_some());
        assert!(bring_in(camera(), at, MAP, MIDDLE, 0.0).is_none());
        let above = bring_in(camera(), (500.0, -56.0), MAP, MIDDLE, 0.0);
        assert!(above.is_some());
    }
}
