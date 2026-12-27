//! What's said of a tackle, also when it's over, with the intel. The log
//! doesn't tell when a tackle ends, so after a while it only says when the
//! last attempt was, and that they got away if they jumped.

use super::message::Known;
use super::{Holder, Ship, Tackle};
use crate::clock::LocalTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    tackle: Tackle,
}

impl Held {
    pub fn new(tackle: &Tackle) -> Held {
        Held {
            tackle: tackle.clone(),
        }
    }

    pub fn pilot(&self) -> &str {
        &self.tackle.pilot
    }

    /// My ship, where that's known.
    pub fn ship(&self) -> Option<&Ship> {
        self.tackle.ship.as_ref()
    }

    /// Whether there's more to say of the two than their names.
    pub fn has_ships(&self) -> bool {
        let holder = self.holder();
        let theirs = holder.ship.is_some() || !holder.tickers.is_empty();
        self.ship().is_some() || theirs || self.more() > 0
    }

    /// Where they were caught.
    pub fn system(&self) -> Option<&str> {
        self.tackle.system.as_deref()
    }

    /// When the last attempt was.
    pub fn last(&self) -> i64 {
        self.tackle.last
    }

    pub fn holder(&self) -> &Holder {
        self.tackle.holder()
    }

    /// How many more hold them.
    pub fn more(&self) -> usize {
        self.tackle.by.len() - 1
    }

    /// They were held a moment ago.
    pub fn is_live(&self, now: i64) -> bool {
        self.tackle.is_held(now)
    }

    pub fn got_away(&self) -> Option<String> {
        let (system, at) = self.tackle.jumped.as_ref()?;
        let at = LocalTime::from_secs(*at);
        Some(format!(
            "Got away: jumped to {system} at {:02}:{:02}.",
            at.hour, at.minute
        ))
    }

    /// For how long, where a minute more or less doesn't matter:
    /// "12s", "4m ago".
    pub fn when_about(&self, now: i64) -> String {
        match self.is_live(now) {
            true => exactly(now - self.tackle.since),
            false => format!("{} ago", short(now - self.tackle.last)),
        }
    }

    /// "last held 4m ago", for who reads it later than it happened. Where they
    /// got away to is nobody's business there: whoever hunts them may read it.
    pub fn late(&self, now: i64) -> Option<String> {
        match &self.tackle.jumped {
            Some(_) => Some("got away".into()),
            None if self.is_live(now) => None,
            None => Some(format!("last held {} ago", short(now - self.tackle.last))),
        }
    }

    /// For the messages. `link`: to a d-scan of it, once it's shared.
    pub fn known(&self, link: Option<String>, now: i64) -> Known {
        let holder = self.holder();
        Known {
            pilot: Some(self.pilot().to_string()),
            ship: self.ship().map(|s| s.name.clone()),
            system: self.tackle.system.clone(),
            tackler: Some(holder.name.clone()),
            tackler_ship: holder.ship.as_ref().map(|s| s.name.clone()),
            tickers: holder.bracketed(),
            dscan: link,
            late: self.late(now),
        }
    }
}

/// "1m 05s": seconds count for as long as somebody may come to help.
pub fn exactly(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..60 => format!("{s}s"),
        s @ 60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

/// "4m": seconds count for a minute.
pub fn short(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..60 => format!("{s}s"),
        s @ 60..3600 => format!("{}m", s / 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::super::message::{fill, To};
    use super::super::Tackles;
    use super::*;

    const SABRE: &str = "Sabre [CORP] [Rook Dane]";

    fn held(by: &[&str]) -> (Tackles, Held) {
        let mut tackles = Tackles::default();
        by.iter().for_each(|who| {
            tackles.held("Mia Hart", *who, Some("HED-GP".into()), 100);
        });
        let held = Held::new(tackles.of("Mia Hart").unwrap());
        (tackles, held)
    }

    #[test]
    fn it_turns_quiet_and_never_says_free() {
        let (mut tackles, held) = held(&[SABRE]);
        assert_eq!(
            (held.is_live(160), held.when_about(160)),
            (true, "1m 00s".into())
        );
        assert!(!held.is_live(161));
        assert_eq!(held.when_about(225), "2m ago");
        // Closing the notification doesn't end it.
        tackles.close("Mia Hart");
        assert_eq!(tackles.held_now(160).count(), 1);
    }

    #[test]
    fn a_jump_ends_it() {
        let (mut tackles, _) = held(&[SABRE]);
        tackles.jumped("Ben Holt", "SV5-8N", 110);
        assert_eq!(tackles.held_now(111).count(), 1);
        tackles.jumped("Mia Hart", "SV5-8N", 130);
        assert_eq!(tackles.held_now(131).count(), 0);
        let held = Held::new(tackles.of("Mia Hart").unwrap());
        assert!(!held.is_live(131));
        let away = "Got away: jumped to SV5-8N at 00:02.";
        assert_eq!(held.got_away().as_deref(), Some(away));
        // Caught again on the other side.
        tackles.held("Mia Hart", SABRE, None, 140);
        assert_eq!(tackles.held_now(141).count(), 1);
    }

    #[test]
    fn a_text_copied_late_says_so() {
        let (mut tackles, held) = held(&[SABRE]);
        assert_eq!(held.late(160), None);
        assert_eq!(held.late(345).as_deref(), Some("last held 4m ago"));
        tackles.jumped("Mia Hart", "SV5-8N", 170);
        let held = Held::new(tackles.of("Mia Hart").unwrap());
        assert_eq!(held.late(171).as_deref(), Some("got away"));
        let every = "{pilot} {ship} {system} {tackler} {tackler ship} {tickers} {dscan}";
        for to in [To::Fleet, To::Discord] {
            let text = fill(every, &held.known(None, 171), to);
            assert!(text.contains("(got away)"), "{text}");
            assert!(!text.contains("SV5-8N"), "{text}");
        }
        assert!(
            held.got_away().unwrap().contains("SV5-8N"),
            "for the player"
        );
    }

    #[test]
    fn a_rat_has_no_line() {
        let (tackles, _) = held(&["Dire Guristas Infiltrator"]);
        assert_eq!(tackles.held_now(101).count(), 0);
    }
}
