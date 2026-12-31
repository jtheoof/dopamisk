//! Where the notifications are on a screen: what the settings say as boxes on
//! it, and back. Nothing here draws or asks.

use crate::alerts::rules::{PopupSettings, Spot};
use crate::eve_monitor::Taken;
use crate::panel::theme::size;
use crate::preview_layout::{self, Rect};

/// How big the one is that shows where they are: two lines.
pub const CARD: (i32, i32) = (360, 61);
/// How many are drawn, to see which way they go.
const DRAWN: i32 = 4;
/// From one to the next.
const GAP: i32 = 8;
/// What's left free at the far end, as at the near one, but at most this.
const FREE: i32 = 80;

/// What bars leave of `screen`: all of it, if that's too little for one.
pub fn left_of(screen: Rect, taken: Taken) -> Rect {
    let left = Rect {
        x: screen.x + taken.left,
        y: screen.y + taken.top,
        w: screen.w - taken.left - taken.right,
        h: screen.h - taken.top - taken.bottom,
    };
    let fits = left.w >= CARD.0 && left.h >= CARD.1;
    if fits {
        left
    } else {
        screen
    }
}

/// The most the distances can be in `room`, for the first one to be on it
/// whole.
pub fn most(room: Rect) -> (u32, u32) {
    let most = |long: i32, card: i32| (long - card).max(0) as u32;
    (most(room.w, CARD.0), most(room.h, CARD.1))
}

/// The settings, on this screen: no farther from its edges than it's long.
pub fn within(popup: &PopupSettings, room: Rect) -> PopupSettings {
    let (side, edge) = most(room);
    PopupSettings {
        side: popup.side.min(side),
        edge: popup.edge.min(edge),
        ..popup.clone()
    }
}

/// Where the first one is, in `room`: what bars leave of the screen.
pub fn first(popup: &PopupSettings, room: Rect) -> Rect {
    let popup = within(popup, room);
    let (side, edge) = (popup.side as i32, popup.edge as i32);
    let (right, bottom) = (room.right() - CARD.0, room.bottom() - CARD.1);
    let x = match popup.spot {
        Spot::TopLeft | Spot::BottomLeft => room.x + side,
        Spot::Top | Spot::Bottom => room.x + (room.w - CARD.0) / 2,
        Spot::TopRight | Spot::BottomRight => right - side,
    };
    let y = match popup.spot.is_bottom() {
        true => bottom - edge,
        false => room.y + edge,
    };
    Rect::new((x, y), CARD)
}

/// The first one and those that come after it, as far as there's room: away
/// from the edge that they're held to.
pub fn stack(popup: &PopupSettings, room: Rect) -> Vec<Rect> {
    let first = first(popup, room);
    let step = match popup.spot.is_bottom() {
        true => -(CARD.1 + GAP),
        false => CARD.1 + GAP,
    };
    let all = (0..DRAWN).map(|i| Rect {
        y: first.y + i * step,
        ..first
    });
    all.filter(|r| r.y >= room.y && r.bottom() <= room.bottom())
        .collect()
}

/// Put the first one's corner at `at`, or as near as `room` lets it: held to
/// the corner of the screen that's nearest, and exactly there.
pub fn put(popup: &mut PopupSettings, at: preview_layout::Spot, room: Rect) {
    let (x, y) = room.keep(at, CARD);
    let (left, top) = (x - room.x, y - room.y);
    let (right, bottom) = (room.w - CARD.0 - left, room.h - CARD.1 - top);
    let is_low = top > bottom;
    popup.edge = top.min(bottom).max(0) as u32;
    let is_middle = left == (room.w - CARD.0) / 2;
    if !is_middle {
        popup.side = left.min(right).max(0) as u32;
    }
    popup.spot = match (is_low, is_middle, left < right) {
        (false, true, _) => Spot::Top,
        (false, _, true) => Spot::TopLeft,
        (false, _, false) => Spot::TopRight,
        (true, true, _) => Spot::Bottom,
        (true, _, true) => Spot::BottomLeft,
        (true, _, false) => Spot::BottomRight,
    };
}

/// `tile` on a monitor that's `from` to whoever placed it, and `to` here: the
/// previews on X11 may count in other pixels than a scaled desktop does.
pub fn onto(tile: Rect, from: Rect, to: Rect) -> Rect {
    let by =
        |n: i32, from: i32, to: i32| (n as f32 * to as f32 / from.max(1) as f32).round() as i32;
    Rect {
        x: to.x + by(tile.x - from.x, from.w, to.w),
        y: to.y + by(tile.y - from.y, from.h, to.h),
        w: by(tile.w, from.w, to.w),
        h: by(tile.h, from.h, to.h),
    }
}

/// "Top Right, 24, 80", or "Top, 80".
pub fn says(popup: &PopupSettings) -> String {
    let (spot, edge) = (popup.spot.label(), popup.edge);
    match popup.spot.is_centered() {
        true => format!("{spot}, {edge}"),
        false => format!("{spot}, {}, {edge}", popup.side),
    }
}

/// How high their window is, `edge` from the top or the bottom of a screen
/// `high`: to the other end of it, if that's nearer than they need.
pub fn window_height(high: i32, edge: i32) -> i32 {
    let there = high - edge;
    let least = (f32::from(size::POPUP_H_MIN) as i32).min(there);
    (there - edge.min(FREE)).clamp(least.max(1), f32::from(size::POPUP_H) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: Rect = Rect {
        x: 0,
        y: 0,
        w: 3840,
        h: 2160,
    };
    const SMALL: Rect = Rect {
        x: 3840,
        y: 0,
        w: 1920,
        h: 1080,
    };

    fn popup(spot: Spot, side: u32, edge: u32) -> PopupSettings {
        PopupSettings {
            spot,
            side,
            edge,
            ..PopupSettings::default()
        }
    }

    #[test]
    fn a_card_is_as_wide_as_they_are() {
        assert_eq!(CARD.0 as f32, f32::from(size::POPUP_W));
    }

    #[test]
    fn far_on_a_big_screen_is_still_on_a_small_one() {
        let far = popup(Spot::TopLeft, 1740, 1050);
        assert_eq!(within(&far, BIG), far);
        assert_eq!(within(&far, SMALL), popup(Spot::TopLeft, 1560, 1019));
    }

    #[test]
    fn what_was_on_the_screen_stays_where_it_was() {
        for spot in Spot::ALL {
            for (side, edge) in [(24, 80), (59, 4), (0, 0), (1500, 900)] {
                let old = popup(spot, side, edge);
                assert_eq!(within(&old, SMALL), old);
            }
        }
    }

    #[test]
    fn the_window_goes_to_the_other_end_at_most() {
        // As it always was near the edge.
        assert_eq!(window_height(2160, 80), 752);
        assert_eq!(window_height(800, 80), 640);
        // In the middle there's half of the screen.
        assert_eq!(window_height(1080, 510), 490);
        assert_eq!(window_height(2160, 1050), 752);
        // And never past the end.
        assert_eq!(window_height(1080, 1020), 60);
    }

    /// Bars at the top and the right.
    const ROOM: Rect = Rect {
        x: 1920,
        y: 40,
        w: 3740,
        h: 2120,
    };

    #[test]
    fn bars_keep_their_room() {
        let bars = Taken {
            top: 40,
            right: 100,
            ..Taken::default()
        };
        let screen = Rect { x: 1920, ..BIG };
        assert_eq!(left_of(screen, bars), ROOM);
        assert_eq!(left_of(screen, Taken::default()), screen);
        let all = Taken { top: 2120, ..bars };
        assert_eq!(left_of(screen, all), screen);
    }

    #[test]
    fn it_opens_where_it_was_dropped() {
        let mut p = popup(Spot::TopRight, 24, 80);
        let (middle_x, middle_y) = (1920 + (3740 - 360) / 2, 40 + (2120 - 61) / 2);
        // All along both middle lines, where the corner changes, and at the
        // ends.
        let near = |m: i32| (m - 3)..=(m + 3);
        let spots = near(middle_x).flat_map(|x| near(middle_y).map(move |y| (x, y)));
        for at in spots.chain([(1920, 40), (5300, 2099), (2000, 1500), (4001, 333)]) {
            put(&mut p, at, ROOM);
            assert_eq!(first(&p, ROOM), Rect::new(at, CARD), "{p:?}");
        }
        // Past the edge is at the edge.
        put(&mut p, (0, 9999), ROOM);
        assert_eq!((p.spot, p.side, p.edge), (Spot::BottomLeft, 0, 0));
    }

    #[test]
    fn it_is_held_to_the_nearest_corner() {
        let mut p = popup(Spot::TopRight, 24, 80);
        put(&mut p, (100, 1900), BIG);
        assert_eq!(says(&p), "Bottom Left, 100, 199");
        put(&mut p, (3400, 0), BIG);
        assert_eq!(says(&p), "Top Right, 80, 0");
        put(&mut p, (1740, 90), BIG);
        assert_eq!(says(&p), "Top, 90");
        assert_eq!(p.side, 80, "kept for later");
    }

    #[test]
    fn what_a_config_says_is_the_same_after_a_touch() {
        for spot in Spot::ALL {
            for (side, edge) in [(24, 80), (59, 4), (0, 0), (1700, 1000)] {
                let old = popup(spot, side, edge);
                let mut new = old.clone();
                let at = first(&old, BIG);
                put(&mut new, (at.x, at.y), BIG);
                assert_eq!(new, old);
            }
        }
    }

    #[test]
    fn the_others_go_away_from_the_edge() {
        let y =
            |p: &PopupSettings, room| -> Vec<i32> { stack(p, room).iter().map(|r| r.y).collect() };
        assert_eq!(y(&popup(Spot::Top, 0, 80), BIG), [80, 149, 218, 287]);
        let low = popup(Spot::BottomLeft, 0, 80);
        assert_eq!(y(&low, BIG), [2019, 1950, 1881, 1812]);
        // Only those there's room for.
        assert_eq!(y(&popup(Spot::Top, 0, 900), SMALL), [900, 969]);
    }

    #[test]
    fn previews_are_as_far_along_on_a_scaled_desktop() {
        let tile = Rect::new((3860, 20), (320, 180));
        assert_eq!(onto(tile, SMALL, SMALL), tile);
        let scaled = Rect::new((1920, 0), (960, 540));
        let half = Rect::new((1930, 10), (160, 90));
        assert_eq!(onto(tile, SMALL, scaled), half);
    }
}
