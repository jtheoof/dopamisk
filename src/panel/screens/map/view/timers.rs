//! The sovereignty timers of New Eden, listed over the map while it has them
//! instead of who holds what (docs/design.md, Map): those that run, then the
//! next ones. A button at the top left switches between the two. One pressed
//! is picked on the map, in another region too.

use gpui::{div, prelude::*, px, Context, Div, Role, SharedString, Stateful, Window};
use gpui_component::scroll::ScrollableElement as _;

use super::super::Map;
use super::{feed, MapView};
use crate::config::{Corner, FeedAt};
use crate::feed::News;
use crate::intel::positions::now;
use crate::map::colors::Mode;
use crate::map::popup::{contains, overlaps, Area, XY};
use crate::panel::chrome::over_corner;
use crate::panel::kit::frame;
use crate::panel::kit::{icons, Button, Tip as _, Truncated};
use crate::panel::screens::intel_card::{inked, place, place_with, ROW};
use crate::panel::screens::map::canvas::timer_circle;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::sovereignty::timer::{clock, left, Timer};

/// Where the flag is, unless the button that lists the intel is there.
const AT: FeedAt = FeedAt {
    corner: Corner::TopLeft,
    ..feed::HOME
};
/// What a card's system, its mark and the line to the card take.
const BESIDE: f32 = 96.0;
/// How far a system is that no gates lead to.
const NO_WAY: &str = "No way through gates";
/// The radius of a timer's circle in its row: as on the map, close up.
const CIRCLE: f32 = 16.0;

impl Map {
    /// Why there are no timers to show, if there are none.
    pub(super) fn no_timers(&self, cx: &gpui::App) -> Option<&'static str> {
        let timers = self.shared.timers.read(cx);
        match self.timers.is_empty() {
            false => None,
            true if timers.is_silent() => Some("EVE's servers don't answer. Trying again soon."),
            true if timers.is_known() => Some("No sovereignty timers now"),
            true => Some("Asking EVE's servers…"),
        }
    }
}

impl MapView {
    /// Where the flag is, from the map's corner, while there is one.
    fn flag_at(&self, cx: &gpui::App) -> Option<XY> {
        let map = self.state.read(cx);
        let blocked = [self.feed_area(cx)];
        let there = map.mode.filter() == Mode::Sovereignty && map.settings.sovereignty_timers;
        there.then(|| feed::place(AT, map.lens.borrow().size, &blocked))
    }

    /// The list's left and top, and how high it may be; none while it's
    /// closed, or the intel is listed in its place.
    pub(super) fn timers_open(&self, cx: &gpui::App) -> Option<(XY, f32)> {
        let map = self.state.read(cx);
        let (x, y) = self
            .flag_at(cx)
            .filter(|_| map.mode == Mode::Timers && !map.list_waits)?;
        let (w, h) = map.lens.borrow().size;
        let (wide, intel_wide) = (self.timers_wide(w), f32::from(size::MAP_HISTORY));
        let (gap, edge) = (f32::from(size::S4), f32::from(size::S8));
        let top = y + feed::SIDE + gap;
        // Not `beside`, which knows of this one.
        let intel = self
            .list_opens(cx)
            .map(|o| ((o.left, 0.0), (o.left + intel_wide, h)));
        let mine = ((x, top), (x + wide, h));
        if x + wide > w || intel.is_some_and(|intel| overlaps(intel, mine)) {
            return None;
        }
        // Above the legend, which is on the same side.
        let floor = self
            .legend_at
            .get()
            .map_or(h - edge, |((_, top), _)| top - gap);
        Some(((x, top), (floor - top).max(0.0)))
    }

    /// Whether the list would push the card away, or go over its system.
    pub(super) fn timers_in_way(&self, cx: &gpui::App) -> bool {
        let map = self.state.read(cx);
        let Some(card) = self.card else {
            return false;
        };
        let (w, h) = map.lens.borrow().size;
        let (x, y) = feed::place(AT, (w, h), &[self.feed_area(cx)]);
        let air = f32::from(size::S8);
        let list = ((x, y), (x + self.timers_wide(w) + air, h));
        let at = map.goes_to(card.system).map(|at| {
            let lens = map.lens.borrow();
            lens.settled(&map.chart).to_screen(at, w, h)
        });
        overlaps(list, card.area) || at.is_some_and(|at| contains(list, at))
    }

    /// How wide the list is on a map so wide: with all its room if the widest
    /// card still has its own beside it, and the system that's about.
    fn timers_wide(&self, map: f32) -> f32 {
        let left = map - f32::from(size::MAP_POPUP_WIDE) - BESIDE;
        left.clamp(size::MAP_HISTORY.into(), size::MAP_TIMERS.into())
    }

    /// What the flag and its list cover: names and cards keep off.
    pub(super) fn timers_cover(&self, cx: &gpui::App) -> Vec<Area> {
        let flag = self.flag_at(cx).map(feed::drawn);
        let list = self.timers_open(cx).and_then(|((x, y), _)| {
            let wide = self.timers_wide(self.state.read(cx).lens.borrow().size.0);
            let high = self
                .timers_at
                .get()
                .map(|((_, top), (_, bottom))| bottom - top);
            high.map(|high| ((x, y), (x + wide, y + high)))
        });
        flag.into_iter().chain(list).collect()
    }

    /// The same for the card, which keeps off the button's place with every
    /// filter: choosing this one on it must not move it.
    pub(super) fn timers_by_card(&self, cx: &gpui::App) -> Vec<Area> {
        let map = self.state.read(cx);
        let size = map.lens.borrow().size;
        let flag = feed::drawn(feed::place(AT, size, &[self.feed_area(cx)]));
        let flag = map.settings.sovereignty_timers.then_some(flag);
        self.timers_cover(cx).into_iter().chain(flag).collect()
    }

    /// How far what's at the map's left and its right goes in: the lists.
    pub(super) fn sides(&self, cx: &gpui::App) -> XY {
        let (w, _) = self.state.read(cx).lens.borrow().size;
        let timers = self
            .timers_open(cx)
            .map(|((x, _), _)| x + self.timers_wide(w) + f32::from(size::S8));
        let timers = timers.unwrap_or_default();
        match self.beside(cx) {
            Some((wide, true)) => (wide.max(timers), w),
            Some((wide, false)) => (timers, w - wide),
            None => (timers, w),
        }
    }

    /// The flag, and the list while it's open.
    pub(super) fn timers(
        &mut self,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let Some((x, y)) = self.flag_at(cx) else {
            return Vec::new();
        };
        let open = self.timers_open(cx);
        let on = open.is_some();
        let count = self.state.read(cx).timers.len();
        let label = match on {
            true => "Hide Sovereignty Timers",
            false => "Show Sovereignty Timers",
        };
        let label = match count {
            0 => label.to_string(),
            n => format!("{label}, {n} in New Eden"),
        };
        let count = News {
            asked: count,
            ..News::default()
        };
        let flag = Button::icon_only("list-timers", icons::CONTESTED, label.clone())
            .tip(label)
            .selected(on)
            .on_click(cx.listener(move |view, _, window, cx| {
                // The intel may be listed in its place.
                if !on && view.state.read(cx).listing {
                    view.show_list(false, window, cx);
                }
                view.state.update(cx, |map, cx| map.show_timers(!on, cx));
            }));
        let at = |x: f32, y: f32| div().absolute().left(px(x)).top(px(y));
        let flag = at(x, y).occlude().child(over_corner(flag, count, t));
        let list = open.map(|((x, y), most)| {
            let list = self.timers_list(t, window, cx);
            let list = list.child(self.measured(&self.timers_at, cx));
            at(x, y).max_h(px(most)).flex().flex_col().child(list)
        });
        [flag].into_iter().chain(list).collect()
    }

    fn timers_list(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let map = self.state.read(cx);
        let wide = self.timers_wide(map.lens.borrow().size.0);
        let now = now();
        let timers = map.timers.clone();
        // What it has is as old as the last answer.
        let old = !timers.is_empty() && map.shared.timers.read(cx).is_silent();
        let old = old.then_some("EVE didn't answer: these may not be up to date.");
        let said = map.no_timers(cx).or(old);
        let quiet = color(t.text_secondary);
        let (running, next): (Vec<&Timer>, Vec<&Timer>) =
            timers.iter().partition(|timer| timer.is_running(now));
        let mut rows = Vec::new();
        let mut focused = None;
        for (title, timers) in [("Running", running), ("Next", next)] {
            if timers.is_empty() {
                continue;
            }
            let title = div()
                .flex_none()
                .px(size::S8)
                .py(size::S4)
                .text_color(quiet)
                .child(title);
            rows.push(title.into_any_element());
            for timer in timers {
                let (row, has_focus) = self.timer_row(timer, now, t, window, cx);
                focused = focused.or(has_focus.then_some(rows.len()));
                rows.push(row.into_any_element());
            }
        }
        if let Some(row) = focused.filter(|_| focused != self.timer_focused) {
            self.timers_scroll.scroll_to_item(row);
        }
        self.timer_focused = focused;
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(size::CONTROL)
            .px(size::S8)
            .border_b_1()
            .border_color(color(t.border_popup))
            .child(
                div()
                    .text_color(color(t.text_strong))
                    .child("Sovereignty Timers"),
            )
            .child(div().text_color(quiet).child("EVE Time"));
        let rows = div()
            .id("timers")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.timers_scroll)
            .children(rows);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .w(px(wide))
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_field))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(head)
            .children(said.map(|said| {
                let said = div().p(size::S8).text_color(quiet).child(said);
                said.flex_none()
            }))
            .child(
                (div().relative().flex().flex_col().min_h_0())
                    .child(rows)
                    .vertical_scrollbar(&self.timers_scroll),
            )
    }

    /// Its circle, where it is and who defends, how it stands or when it
    /// starts, and how far that is. Also whether it has the keyboard.
    fn timer_row(
        &self,
        timer: &Timer,
        now: i64,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, bool) {
        let map = self.state.read(cx);
        let roomy = self.timers_wide(map.lens.borrow().size.0) >= f32::from(size::MAP_TIMERS);
        let system = timer.system;
        let data = map.data;
        let name = &data.systems[system].name;
        let region = data.region(data.systems[system].region);
        let region = region.map_or("", |r| r.name.as_str());
        let defender = timer.defender.and_then(|id| map.defenders.get(&id));
        let knows_jumps = !map.shared.intel.read(cx).jumps.is_empty();
        let away = map.away(system, cx);
        let jumps = away.as_ref().and_then(|away| away.jumps);
        let from = away.and_then(|away| away.says(data));
        let picked = map.picked == Some(system);
        let far = jumps.map(|n| format!("{n} jump{}", if n == 1 { "" } else { "s" }));
        let (first, second) = match (timer.is_running(now), timer.score_at(now)) {
            (true, Some(score)) => (format!("Defender {score}%"), "since "),
            (true, None) => ("Running".to_string(), "since "),
            (false, _) => (format!("in {}", left(timer.start - now)), ""),
        };
        let second = format!("{second}{}", clock(timer.start, now));
        let said = [
            Some(format!("{name}, {region}")),
            defender.map(|name| format!("{name} defends")),
            Some(format!("{first}, {second} EVE time")),
            match &far {
                Some(_) => from.clone().or(far.clone()),
                None => knows_jumps.then(|| NO_WAY.to_string()),
            },
        ];
        let said = said.into_iter().flatten().collect::<Vec<_>>().join(". ");
        let defender = defender.cloned().unwrap_or_else(|| "Unknown".into());
        let id = SharedString::from(format!("timer-{}", timer.id));
        let focus =
            window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        let ring = frame::shows_ring(&focus, window);
        // The scrollbar goes over the rows.
        let scrolls = self.timers_scroll.max_offset().y > gpui::Pixels::ZERO;
        // On the picked row's fill too, quiet text is hard to read.
        let quiet = if picked { t.text } else { t.text_secondary };
        let line = || div().flex().items_center().gap(size::S12);
        let row = div()
            .id(id)
            .group(ROW)
            .role(Role::Button)
            .aria_label(SharedString::from(said))
            .aria_selected(picked)
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .px(size::S8)
            .when(scrolls, |d| d.pr(size::SCROLLBAR + size::S4))
            .py(size::S4)
            .cursor_pointer()
            .when(picked, |d| d.bg(color(t.selected)))
            .when(!picked, |d| d.hover(|s| s.bg(color(t.hover))))
            .active(|s| s.bg(color(t.pressed)))
            .on_click(cx.listener(move |view, ev, _, cx| {
                if frame::is_follow(ev) {
                    view.state.update(cx, |map, cx| map.find(system, cx));
                }
            }))
            .on_key_down(cx.listener(move |view, ev, _, cx| {
                if frame::follows(ev) {
                    cx.stop_propagation();
                    view.state.update(cx, |map, cx| map.find(system, cx));
                }
            }))
            .child(timer_circle(timer, now, CIRCLE, *t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        line()
                            .child(match picked {
                                true => place_with(system, t.text, t),
                                false => place(system, t),
                            })
                            .child(
                                inked(div().flex_1().min_w_0(), quiet, t)
                                    .child(Truncated::new("region", region.to_string())),
                            )
                            .child(div().flex_none().child(first)),
                    )
                    .child(
                        inked(line(), quiet, t)
                            .child(
                                (div().flex_1().min_w_0())
                                    .child(Truncated::new("defender", defender)),
                            )
                            .child(div().flex_none().child(second)),
                    ),
            )
            // No room is left for it while nobody is in the game.
            .when(knows_jumps, |d| {
                let (said, wide) = match roomy {
                    true => (far, size::MAP_JUMPS),
                    false => (jumps.map(|n| format!("{n} j")), size::MAP_JUMPS_SHORT),
                };
                let tip = if said.is_some() {
                    from
                } else {
                    Some(NO_WAY.into())
                };
                let said = said.unwrap_or_else(|| "–".into());
                let far = div().id("jumps").flex_none().min_w(wide).text_right();
                let far = far.when_some(tip, |far, tip| far.tip(tip));
                d.child(far.child(inked(div().whitespace_nowrap(), quiet, t).child(said)))
            })
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))));
        (row, focus.is_focused(window))
    }
}
