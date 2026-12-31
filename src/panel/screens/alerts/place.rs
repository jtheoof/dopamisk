//! Where the notifications are on a screen: what the settings say as boxes on
//! it, and back. Nothing here draws or asks.

use crate::alerts::rules::PopupSettings;
use crate::panel::theme::size;
use crate::preview_layout::Rect;

/// How big the one is that shows where they are: two lines.
pub const CARD: (i32, i32) = (360, 60);
/// What's left free at the far end, as at the near one, but at most this.
const FREE: i32 = 80;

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
    use crate::alerts::rules::Spot;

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
        assert_eq!(within(&far, SMALL), popup(Spot::TopLeft, 1560, 1020));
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
}
