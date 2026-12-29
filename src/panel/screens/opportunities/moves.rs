//! What moves in the Opportunities window, as in the game, measured there at
//! 120 frames a second (docs/design.md, Opportunities). Nothing does with
//! reduced motion.

use std::time::{Duration, Instant};

/// The rail opens or closes.
pub const RAIL: Duration = Duration::from_millis(200);
/// A card lights up under the pointer, and goes back.
pub const LIGHTS: Duration = Duration::from_millis(100);
pub const DIMS: Duration = Duration::from_millis(120);
/// Another page comes: the old one is gone at once.
pub const PAGE: Duration = Duration::from_millis(340);
/// The words over it are typed.
pub const CRUMB: Duration = Duration::from_millis(140);
/// The large ring fills.
pub const RING: Duration = Duration::from_millis(700);

/// Slow, fast, slow.
pub fn ease(far: f32) -> f32 {
    let far = far.clamp(0., 1.);
    far * far * (3. - 2. * far)
}

/// How far something that takes `long` is, from 0 to 1. One that never began
/// is over.
pub fn since(began: Option<Instant>, long: Duration, now: Instant) -> f32 {
    began.map_or(1., |began| {
        let past = now.saturating_duration_since(began);
        (past.as_secs_f32() / long.as_secs_f32()).min(1.)
    })
}

/// Goes from one end to the other, and turns around on the way if it has to.
#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    from: f32,
    to: f32,
    began: Option<Instant>,
    long: Duration,
}

impl Glide {
    pub fn at(&self, now: Instant) -> f32 {
        let far = match self.began {
            None => 1.,
            Some(_) => ease(since(self.began, self.long, now)),
        };
        self.from + (self.to - self.from) * far
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.began.is_some() && since(self.began, self.long, now) < 1.
    }

    /// Where it's to go from now on. With `still` it's there.
    pub fn head(&mut self, to: f32, long: Duration, still: bool, now: Instant) {
        if self.to == to && !(still && self.moves(now)) {
            return;
        }
        *self = Glide {
            from: self.at(now),
            to,
            began: (!still).then_some(now),
            long,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glides_there_and_turns_around() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut glide = Glide::default();
        assert_eq!((glide.at(start), glide.moves(start)), (0., false));
        glide.head(1., RAIL, false, start);
        assert_eq!(glide.at(start), 0.);
        assert!((glide.at(at(100)) - 0.5).abs() < 0.01 && glide.moves(at(100)));
        // It goes back from where it is.
        glide.head(0., RAIL, false, at(100));
        assert!((glide.at(at(100)) - 0.5).abs() < 0.01);
        assert_eq!((glide.at(at(300)), glide.moves(at(300))), (0., false));
        glide.head(1., RAIL, true, at(300));
        assert_eq!((glide.at(at(300)), glide.moves(at(300))), (1., false));
        // Less motion is asked for on the way.
        glide.head(0., RAIL, false, at(300));
        glide.head(0., RAIL, true, at(310));
        assert_eq!(glide.at(at(310)), 0.);
    }

    #[test]
    fn what_never_began_is_over() {
        let now = Instant::now();
        assert_eq!(since(None, PAGE, now), 1.);
        assert_eq!(since(Some(now), PAGE, now), 0.);
        assert_eq!(since(Some(now), PAGE, now + PAGE * 2), 1.);
    }
}
