//! Who is with my characters, and who isn't: EVE's own flags, from their
//! corporations, alliances and contacts.
//!
//! Corporation and alliance are known without a login, contacts only with
//! one. Whoever isn't known counts as hostile, and has no flag: see
//! [`Standings::of`].
//!
//! All of this is the player's: it's in memory only, and not for a log.
//!
//! [`load`] asks EVE, for `crate::panel::standings`, which keeps it.

pub mod load;
pub mod sides;

use crate::eve_api::Affiliation;
use std::collections::HashMap;
use std::sync::Arc;

/// Those everyone is in who isn't in a player's: nobody's friends.
const NPC_CORPORATIONS: std::ops::Range<u64> = 1_000_000..2_000_000;

/// How long who a pilot flies for counts, in seconds. ESI has nothing newer
/// before that.
const COUNTS: i64 = 3600;
/// How long a pilot nobody speaks of any more is kept.
const KEPT: i64 = 24 * 3600;

/// What EVE shows before a pilot's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    /// One of my characters. EVE shows them as one of the corporation.
    Mine,
    Corporation,
    Alliance,
    Excellent,
    Good,
    /// No standing: for sure, not for want of knowing it.
    Neutral,
    Bad,
    Terrible,
}

impl Flag {
    /// None for 0: a contact without a standing says nothing.
    fn of(standing: f32) -> Option<Flag> {
        match standing {
            s if s > 5.0 => Some(Flag::Excellent),
            s if s > 0.0 => Some(Flag::Good),
            s if s < -5.0 => Some(Flag::Terrible),
            s if s < 0.0 => Some(Flag::Bad),
            _ => None,
        }
    }

    pub fn is_friend(self) -> bool {
        use Flag::*;
        matches!(self, Mine | Corporation | Alliance | Excellent | Good)
    }

    /// Which one counts when my characters disagree: the lowest.
    fn rank(self) -> u8 {
        match self {
            Flag::Mine => 0,
            Flag::Terrible => 1,
            Flag::Bad => 2,
            Flag::Corporation => 3,
            Flag::Alliance => 4,
            Flag::Excellent => 5,
            Flag::Good => 6,
            Flag::Neutral => 7,
        }
    }
}

/// Whose contacts they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Book {
    Character,
    Corporation,
    Alliance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Standing {
    pub flag: Flag,
    /// Whose contacts say so, if it's from some.
    pub from: Option<Book>,
}

impl From<Flag> for Standing {
    fn from(flag: Flag) -> Self {
        Standing { flag, from: None }
    }
}

/// The standings somebody set: from -10 to 10, for pilots, corporations and
/// alliances, whose IDs are never the same.
pub type Contacts = HashMap<u64, f32>;

/// What's known of it all.
#[derive(Clone, Default)]
pub struct Standings {
    /// Who my characters fly for.
    mine: Vec<Affiliation>,
    main: Option<u64>,
    /// By whose they are: a character, a corporation or an alliance. Those
    /// that aren't known aren't there.
    contacts: HashMap<u64, Arc<Contacts>>,
    pilots: HashMap<u64, Seen>,
}

#[derive(Debug, Clone, Default)]
struct Seen {
    /// When somebody last spoke of them, in Unix time.
    at: i64,
    /// Not only on a kill: who they fly for has to be up to date.
    asked: bool,
    /// Who they fly for, and when that was so.
    who: Option<(Affiliation, i64)>,
}

/// Nothing of it: it's not for a log, whoever prints what holds it.
impl std::fmt::Debug for Standings {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Standings").finish_non_exhaustive()
    }
}

impl Standings {
    /// What a pilot is to my characters. None: it's not known, and they
    /// count as hostile.
    pub fn of(&self, pilot: u64) -> Option<Standing> {
        if self.is_mine(pilot) {
            return Some(Flag::Mine.into());
        }
        let (who, _) = self.pilots.get(&pilot)?.who?;
        self.of_one(&who)
    }

    /// The same, of one who flies for these.
    pub fn of_one(&self, who: &Affiliation) -> Option<Standing> {
        match self.is_mine(who.pilot) {
            true => Some(Flag::Mine.into()),
            false => self.agree(|mine| self.to(mine, who)),
        }
    }

    /// What all who fly for a corporation, or only for an alliance, are.
    pub fn of_group(&self, corporation: Option<u64>, alliance: Option<u64>) -> Option<Standing> {
        // Nobody has these IDs.
        self.of_one(&Affiliation {
            pilot: 0,
            corporation: corporation.unwrap_or(0),
            alliance,
            faction: None,
        })
    }

    /// Who a pilot spoken of flies for, once that's known.
    pub fn flies_for(&self, pilot: u64) -> Option<Affiliation> {
        self.pilots.get(&pilot)?.who.map(|(who, _)| who)
    }

    /// Whether it's known who they fly for: if they have no standing then,
    /// none is on its way.
    pub fn is_looked_up(&self, pilot: u64) -> bool {
        self.pilots.get(&pilot).is_some_and(|s| s.who.is_some())
    }

    /// Why there's no standing of a pilot, in words.
    pub fn unknown_because(&self, pilot: u64) -> &'static str {
        match self.is_looked_up(pilot) {
            false => "Standing not known yet",
            true => self.no_standing(),
        }
    }

    /// The same, of one it's known who they fly for.
    pub fn no_standing(&self) -> &'static str {
        match self.contacts.is_empty() {
            true => "Standing not known: no contacts to go by",
            false => "Standing not known: not all contacts can be read",
        }
    }

    /// Whether they're with my characters, for sure.
    pub fn is_friend(&self, pilot: u64) -> bool {
        self.of(pilot).is_some_and(|s| s.flag.is_friend())
    }

    fn is_mine(&self, pilot: u64) -> bool {
        self.mine.iter().any(|m| m.pilot == pilot)
    }

    /// What my characters say together. The main one goes first, if it has
    /// something to say: an alt among the enemy mustn't turn friends into
    /// foes, nor foes into friends. Of the others, a bad standing counts
    /// before a good one.
    fn agree(&self, says: impl Fn(&Affiliation) -> Option<Standing>) -> Option<Standing> {
        let main = self.mine.iter().find(|m| Some(m.pilot) == self.main);
        let main = main.and_then(&says).filter(|s| s.flag != Flag::Neutral);
        main.or_else(|| {
            let all = self.mine.iter().filter_map(&says);
            all.min_by_key(|s| s.flag.rank())
        })
    }

    /// What `them` is to one of my characters, in EVE's order.
    fn to(&self, mine: &Affiliation, them: &Affiliation) -> Option<Standing> {
        if mine.corporation == them.corporation && !is_npc(mine.corporation) {
            return Some(Flag::Corporation.into());
        }
        if mine.alliance.is_some() && mine.alliance == them.alliance {
            return Some(Flag::Alliance.into());
        }
        let books = [
            (Book::Character, Some(mine.pilot)),
            (Book::Corporation, Some(mine.corporation)),
            (Book::Alliance, mine.alliance),
        ];
        let about = [Some(them.pilot), Some(them.corporation), them.alliance];
        for about in about.into_iter().flatten() {
            for (from, whose) in books {
                let contacts = whose.and_then(|id| self.contacts.get(&id));
                let standing = contacts.and_then(|c| c.get(&about));
                if let Some(flag) = standing.and_then(|&s| Flag::of(s)) {
                    let from = Some(from);
                    return Some(Standing { flag, from });
                }
            }
        }
        // They could be in those that aren't known.
        let known = books.iter().all(|(from, whose)| {
            whose.is_none_or(|id| {
                self.contacts.contains_key(&id) || (*from == Book::Corporation && is_npc(id))
            })
        });
        known.then(|| Flag::Neutral.into())
    }

    /// Who my characters are. Returns whether that's news, as do the rest.
    pub fn set_mine(&mut self, mut mine: Vec<Affiliation>, main: Option<u64>) -> bool {
        mine.sort_unstable_by_key(|m| m.pilot);
        mine.dedup_by_key(|m| m.pilot);
        let news = (&self.mine, self.main) != (&mine, main);
        (self.mine, self.main) = (mine, main);
        news
    }

    pub fn mine(&self) -> &[Affiliation] {
        &self.mine
    }

    /// All the contacts there are to know, by whose they are.
    pub fn set_contacts(&mut self, contacts: HashMap<u64, Arc<Contacts>>) -> bool {
        let news = self.contacts != contacts;
        self.contacts = contacts;
        news
    }

    pub fn contacts(&self) -> &HashMap<u64, Arc<Contacts>> {
        &self.contacts
    }

    /// Somebody spoke of these pilots.
    pub fn speak_of(&mut self, pilots: impl IntoIterator<Item = u64>, now: i64) {
        for pilot in pilots {
            let seen = self.pilots.entry(pilot).or_default();
            (seen.at, seen.asked) = (now, true);
        }
    }

    /// Who pilots flew for at `time`.
    pub fn learn(&mut self, who: impl IntoIterator<Item = Affiliation>, time: i64) -> bool {
        let mut news = false;
        for who in who {
            let seen = self.pilots.entry(who.pilot).or_default();
            if seen.who.is_some_and(|(_, at)| at > time) {
                continue;
            }
            news |= seen.who.map(|(w, _)| w) != Some(who);
            seen.who = Some((who, time));
            seen.at = seen.at.max(time);
        }
        news
    }

    /// Those to ask about: not known, or, if `also_old`, not lately.
    pub fn unknown(&self, now: i64, also_old: bool) -> Vec<u64> {
        let due = |s: &Seen| match s.who {
            None => true,
            Some((_, at)) => also_old && now - at >= COUNTS,
        };
        let pilots = self.pilots.iter().filter(|(_, s)| s.asked && due(s));
        pilots.map(|(&id, _)| id).collect()
    }

    /// Whether anybody was spoken of.
    pub fn is_used(&self) -> bool {
        self.pilots.values().any(|s| s.asked)
    }

    /// Forget those nobody spoke of for a day.
    pub fn forget_old(&mut self, now: i64) {
        self.pilots.retain(|_, s| now - s.at < KEPT);
    }
}

pub fn is_npc(corporation: u64) -> bool {
    NPC_CORPORATIONS.contains(&corporation)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// For what Ana makes of others: one of her alliance, one whose alliance
    /// she has in red, and one nobody asked about.
    pub const FRIEND: u64 = 10;
    pub const FOE: u64 = 20;
    pub const STRANGER: u64 = 30;

    pub fn ana_and() -> Standings {
        let mut all = Standings::default();
        all.set_mine(vec![flies(ANA, OURS.0, OURS.1)], None);
        all.set_contacts([(ANA, book(&[(THEIRS.1, -10.0)]))].into());
        all.learn(
            [
                flies(FRIEND, 98_000_009, OURS.1),
                flies(FOE, THEIRS.0, THEIRS.1),
            ],
            0,
        );
        all
    }

    const ANA: u64 = 1;
    const BORS: u64 = 2;
    /// Ana's corporation and alliance, then Bors's.
    const OURS: (u64, u64) = (98_000_001, 99_000_001);
    const THEIRS: (u64, u64) = (98_000_002, 99_000_002);
    const TESS: u64 = 10;

    fn flies(pilot: u64, corporation: u64, alliance: impl Into<Option<u64>>) -> Affiliation {
        Affiliation {
            pilot,
            corporation,
            alliance: alliance.into(),
            faction: None,
        }
    }

    /// What Tess is, flying for these, when Ana has these contacts: her own,
    /// her corporation's and her alliance's.
    fn is(tess: (u64, u64), contacts: [&[(u64, f32)]; 3]) -> Standing {
        let mut all = Standings::default();
        all.set_mine(vec![flies(ANA, OURS.0, OURS.1)], None);
        all.learn([flies(TESS, tess.0, tess.1)], 0);
        let of = [ANA, OURS.0, OURS.1].into_iter().zip(contacts);
        all.set_contacts(of.map(|(id, c)| (id, book(c))).collect());
        all.of(TESS).unwrap()
    }

    fn book(contacts: &[(u64, f32)]) -> Arc<Contacts> {
        Arc::new(contacts.iter().copied().collect())
    }

    fn from(flag: Flag, from: Book) -> Standing {
        let from = Some(from);
        Standing { flag, from }
    }

    #[test]
    fn the_flags_are_in_the_order_of_eve() {
        let bad = [(TESS, -10.0), (THEIRS.0, -10.0)];
        assert_eq!(is(OURS, [&bad, &[], &[]]), Flag::Corporation.into());
        let ally = (THEIRS.0, OURS.1);
        assert_eq!(is(ally, [&bad, &[], &[]]), Flag::Alliance.into());
        // The pilot goes before their corporation, and that one before their
        // alliance, whosever contacts they are in.
        let alliance = [(TESS, 5.0)];
        let own = [(THEIRS.0, -10.0), (THEIRS.1, 10.0)];
        assert_eq!(
            is(THEIRS, [&own, &[], &alliance]),
            from(Flag::Good, Book::Alliance)
        );
        // For the same one, mine go first.
        assert_eq!(
            is(THEIRS, [&own, &[(THEIRS.0, 10.0)], &[]]),
            from(Flag::Terrible, Book::Character)
        );
        // 0 says nothing.
        let nothing = [(TESS, 0.0), (THEIRS.0, 0.0)];
        assert_eq!(
            is(THEIRS, [&nothing, &[(THEIRS.1, 5.1)], &[]]),
            from(Flag::Excellent, Book::Corporation)
        );
        assert_eq!(
            is(THEIRS, [&[(TESS, -5.0)], &[], &[]]),
            from(Flag::Bad, Book::Character)
        );
        assert_eq!(is(THEIRS, [&nothing, &[], &[]]), Flag::Neutral.into());
    }

    #[test]
    fn what_is_not_known_has_no_flag() {
        let mut all = Standings::default();
        all.set_mine(vec![flies(ANA, OURS.0, OURS.1)], None);
        assert_eq!(all.of(TESS), None, "nobody asked");
        all.learn([flies(TESS, THEIRS.0, THEIRS.1)], 0);
        assert_eq!(all.of(TESS), None, "they may be a contact");
        // Not all of them: a bad standing is known, no standing isn't.
        let contacts = [(ANA, book(&[(TESS, -10.0)]))];
        all.set_contacts(contacts.into());
        assert_eq!(all.of(TESS).unwrap().flag, Flag::Terrible);
        all.learn([flies(TESS + 1, THEIRS.0, None)], 0);
        assert_eq!(all.of(TESS + 1), None);
        // Without a login, one's own are known.
        all.set_contacts(HashMap::new());
        all.learn([flies(TESS, OURS.0, OURS.1)], 1);
        assert!(all.is_friend(TESS) && all.is_friend(ANA));
    }

    #[test]
    fn npc_corporations_are_nobodys_friends() {
        const SCHOOL: u64 = 1_000_165;
        let mut all = Standings::default();
        all.set_mine(vec![flies(ANA, SCHOOL, None)], None);
        all.learn([flies(TESS, SCHOOL, None)], 0);
        assert_eq!(all.of(TESS), None);
        // Nor have they contacts to know of.
        all.set_contacts([(ANA, book(&[]))].into());
        assert_eq!(all.of(TESS), Some(Flag::Neutral.into()));
    }

    #[test]
    fn the_main_character_settles_it() {
        let mut all = Standings::default();
        let mine = || vec![flies(ANA, OURS.0, OURS.1), flies(BORS, THEIRS.0, THEIRS.1)];
        let (friend, foe, else_where) = (TESS, TESS + 1, TESS + 2);
        all.learn(
            [
                flies(friend, OURS.0, OURS.1),
                flies(foe, THEIRS.0, THEIRS.1),
                flies(else_where, 98_000_003, None),
            ],
            0,
        );
        // Each has the other's alliance in red.
        let contacts = [
            (ANA, book(&[])),
            (OURS.0, book(&[])),
            (OURS.1, book(&[(THEIRS.1, -10.0)])),
            (BORS, book(&[(else_where, 10.0)])),
            (THEIRS.1, book(&[(OURS.1, -10.0)])),
        ];
        all.set_contacts(contacts.into());
        all.set_mine(mine(), Some(ANA));
        assert!(all.is_friend(friend) && !all.is_friend(foe));
        assert!(all.is_friend(else_where), "Ana has nothing to say");
        all.set_mine(mine(), Some(BORS));
        assert!(!all.is_friend(friend) && all.is_friend(foe));
        // Without one, red counts: better a friend too few.
        all.set_mine(mine(), None);
        assert!(!all.is_friend(friend) && !all.is_friend(foe));
        assert!(all.is_friend(else_where));
        assert!(all.is_friend(ANA) && all.is_friend(BORS));
    }

    #[test]
    fn knows_whom_to_ask_about() {
        let mut all = Standings::default();
        all.speak_of([TESS, TESS + 1], 100);
        assert_eq!(all.unknown(100, true).len(), 2);
        assert!(all.learn([flies(TESS, OURS.0, None)], 100));
        assert!(!all.learn([flies(TESS, OURS.0, None)], 200), "the same");
        assert_eq!(all.unknown(200, true), [TESS + 1]);
        assert_eq!(all.unknown(200 + COUNTS, true).len(), 2);
        assert_eq!(all.unknown(200 + COUNTS, false), [TESS + 1]);
        // A kill from before says nothing new.
        assert!(!all.learn([flies(TESS, THEIRS.0, None)], 150));
        all.forget_old(150 + KEPT);
        assert_eq!(all.unknown(150 + KEPT, true), [TESS]);
        // One who was only on a kill isn't asked about.
        all.learn([flies(TESS + 2, OURS.0, None)], 200);
        assert_eq!(all.unknown(200 + COUNTS, true), [TESS]);
    }
}
