//! What's said of a tackle, also when it's over: over a d-scan that was copied
//! while one of my characters was held, which it stays with, and with the
//! intel. The log doesn't tell when a tackle ends, so after a while it only
//! says when the last attempt was, and that they got away if they jumped.

use super::message::Known;
use super::{Holder, Ship, Tackle};
use crate::clock::LocalTime;
use crate::scanner::dscan::DScan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    tackle: Tackle,
    /// Which of my characters copied the scan, if that's known.
    copied_by: Option<String>,
}

/// What a ship of the scan is to who's held.
#[derive(Debug, PartialEq, Eq)]
pub struct Mark {
    /// Next to its name.
    pub says: String,
    pub tip: String,
    /// It's one of several: no telling which.
    pub is_one_of: bool,
}

impl Held {
    pub fn new(tackle: &Tackle, copied_by: Option<&str>) -> Held {
        Held {
            tackle: tackle.clone(),
            copied_by: copied_by.map(str::to_string),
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

    /// What became of it, unless it ended or `tackle` is another one.
    pub fn follow(&mut self, tackle: &Tackle) {
        let is_same = tackle.pilot == self.tackle.pilot && tackle.since == self.tackle.since;
        if !is_same || self.tackle.jumped.is_some() {
            return;
        }
        self.tackle = tackle.clone();
    }

    /// For how long, or since when there's been nothing new.
    pub fn when(&self, now: i64) -> String {
        match self.is_live(now) {
            true => exactly(now - self.tackle.since),
            false => format!("last {} ago", exactly(now - self.tackle.last)),
        }
    }

    /// "Mia copied this scan while held."
    pub fn copied(&self) -> String {
        match &self.copied_by {
            Some(who) if who == self.pilot() => {
                format!("{} copied this scan while held.", first_name(who))
            }
            Some(who) => format!("{} copied this scan in the same system.", first_name(who)),
            None => "This scan is of the same system.".into(),
        }
    }

    pub fn got_away(&self) -> Option<String> {
        let (system, at) = self.tackle.jumped.as_ref()?;
        let at = LocalTime::from_secs(*at);
        Some(format!(
            "Got away: jumped to {system} at {:02}:{:02}.",
            at.hour, at.minute
        ))
    }

    /// Whether ships called `name` are marked: only while they're held.
    pub fn mark(&self, name: &str, scan: &DScan, now: i64) -> Option<Mark> {
        if !self.is_live(now) {
            return None;
        }
        let flies = |h: &&Holder| h.ship.as_ref().is_some_and(|s| s.name == name);
        let holding = self.tackle.by.iter().filter(flies).count();
        if holding == 0 {
            return None;
        }
        let pilot = self.pilot();
        let is_one_of = scan.ships_called(name) > holding;
        Some(match is_one_of {
            false => Mark {
                says: format!("holds {pilot}"),
                tip: format!("A {name} holds {pilot}, and there's no other in this scan."),
                is_one_of,
            },
            true => Mark {
                says: format!("like the one that holds {pilot}"),
                tip: format!(
                    "A {name} holds {pilot}. A d-scan doesn't say who flies what, so it may be \
                     any of these."
                ),
                is_one_of,
            },
        })
    }

    /// The same with the intel, where a minute more or less doesn't matter:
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

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::super::message::{fill, To};
    use super::super::Tackles;
    use super::*;
    use crate::eve_data::types;
    use crate::scanner::parse::{read, Copied};

    const SABRE: &str = "Sabre [CORP] [Rook Dane]";

    fn held(by: &[&str]) -> (Tackles, Held) {
        let mut tackles = Tackles::default();
        by.iter().for_each(|who| {
            tackles.held("Mia Hart", *who, Some("HED-GP".into()), 100);
        });
        let held = Held::new(tackles.of("Mia Hart").unwrap(), None);
        (tackles, held)
    }

    fn scan(sabres: usize) -> DScan {
        let sabre = types().ship("Sabre").unwrap().id;
        let line = format!("{sabre}\tMine\tSabre\t10 km\n");
        match read(&line.repeat(sabres)) {
            Some(Copied::DScan(entries)) => DScan::new(entries, None),
            _ => panic!("no d-scan"),
        }
    }

    #[test]
    fn it_turns_quiet_and_never_says_free() {
        let (mut tackles, mut held) = held(&[SABRE]);
        assert_eq!((held.is_live(160), held.when(160)), (true, "1m 00s".into()));
        assert!(!held.is_live(161));
        assert_eq!(held.when(225), "last 2m 05s ago");
        assert_eq!(held.got_away(), None);
        // Held again: another tackle, for another scan.
        tackles.held("Mia Hart", SABRE, None, 300);
        held.follow(tackles.of("Mia Hart").unwrap());
        assert!(!held.is_live(300));
    }

    #[test]
    fn it_goes_on_with_the_tackle() {
        let (mut tackles, mut held) = held(&[SABRE]);
        tackles.held("Mia Hart", "Loki [Ida Moss]", None, 150);
        held.follow(tackles.of("Mia Hart").unwrap());
        assert_eq!(held.more(), 1);
        assert_eq!(held.when(200), "1m 40s");
        // Closing the warning over the game doesn't end it.
        tackles.close("Mia Hart");
        assert_eq!(tackles.held_now(160).count(), 1);
    }

    #[test]
    fn a_jump_ends_it() {
        let (mut tackles, mut held) = held(&[SABRE]);
        tackles.jumped("Ben Holt", "SV5-8N", 110);
        assert_eq!(tackles.held_now(111).count(), 1);
        tackles.jumped("Mia Hart", "SV5-8N", 130);
        assert_eq!(tackles.held_now(131).count(), 0);
        held.follow(tackles.of("Mia Hart").unwrap());
        assert!(!held.is_live(131));
        let away = "Got away: jumped to SV5-8N at 00:02.";
        assert_eq!(held.got_away().as_deref(), Some(away));
        // Caught again on the other side: not this scan's.
        tackles.held("Mia Hart", SABRE, None, 140);
        assert_eq!(tackles.held_now(141).count(), 1);
        held.follow(tackles.of("Mia Hart").unwrap());
        assert_eq!(held.got_away().as_deref(), Some(away));
    }

    #[test]
    fn a_text_copied_late_says_so() {
        let (mut tackles, mut held) = held(&[SABRE]);
        assert_eq!(held.late(160), None);
        assert_eq!(held.late(345).as_deref(), Some("last held 4m ago"));
        tackles.jumped("Mia Hart", "SV5-8N", 170);
        held.follow(tackles.of("Mia Hart").unwrap());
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

    #[test]
    fn a_ship_is_marked_as_surely_as_it_is_known() {
        let (_, held) = held(&[SABRE]);
        let says = |sabres, now| held.mark("Sabre", &scan(sabres), now).map(|m| m.says);
        assert_eq!(says(1, 101).as_deref(), Some("holds Mia Hart"));
        let like = "like the one that holds Mia Hart";
        assert_eq!(says(3, 101).as_deref(), Some(like));
        assert_eq!(says(1, 300), None, "quiet");
        assert_eq!(held.mark("Loki", &scan(1), 101), None);
        let (_, both) = self::held(&[SABRE, "Sabre [CORP] [Ida Moss]"]);
        assert!(!both.mark("Sabre", &scan(2), 101).unwrap().is_one_of);
    }

    #[test]
    fn who_copied_it() {
        let (tackles, _) = held(&[SABRE]);
        let tackle = tackles.of("Mia Hart").unwrap();
        for (who, says) in [
            (Some("Mia Hart"), "Mia copied this scan while held."),
            (Some("Ben Holt"), "Ben copied this scan in the same system."),
            (None, "This scan is of the same system."),
        ] {
            assert_eq!(Held::new(tackle, who).copied(), says);
        }
    }
}
