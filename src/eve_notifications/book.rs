//! What EVE told my characters, and which of it is news. In memory only: it
//! goes when Dopamisk quits, and a character's when they log out.

use std::collections::HashSet;
use std::rc::Rc;

use super::kinds::Group;
use super::load::{Answer, Before};
use super::message::Message;

pub const DAY: i64 = 86_400;
/// The last ones of each group are kept, however old: to see that they come,
/// on a day without any.
pub const LATEST: usize = 3;
/// How old what alerts may be, in seconds: in the first answer, where it's
/// from before Dopamisk asked, and after that, when ESI may not have
/// answered for a while.
const FRESH_AT_FIRST: i64 = 15 * 60;
const FRESH: i64 = 3600;

pub fn is_recent(time: i64, now: i64) -> bool {
    now - time < DAY
}

/// Something for the Intel window, and maybe an alert.
#[derive(Debug, Clone)]
pub struct News {
    pub message: Rc<Message>,
    /// The player can't have seen it here before.
    pub is_new: bool,
    /// It's fresh enough to alert.
    pub alerts: bool,
}

#[derive(Default)]
pub struct Book {
    /// The newest first.
    messages: Vec<Rc<Message>>,
    /// Who EVE has answered for since it's been asked all the time.
    answered: HashSet<u64>,
    before: Before,
}

impl Book {
    /// What's known, to ask for the rest.
    pub fn before(&self) -> Before {
        self.before.clone()
    }

    /// Take in what EVE said. Returns what of it is for the Intel window, the oldest
    /// first.
    pub fn take(&mut self, answer: Answer, now: i64) -> Vec<News> {
        let mut news = Vec::new();
        for (id, to) in answer.again {
            let same = self.messages.iter_mut().find(|m| m.has_id(id));
            if let Some(message) = same.filter(|m| !m.to.contains(&to)) {
                Rc::make_mut(message).tell(to);
                news.push((message.clone(), false));
            }
        }
        for message in answer.new {
            self.before.known.extend(message.ids());
            match self.messages.iter_mut().find(|m| m.is(&message)) {
                Some(same) => {
                    Rc::make_mut(same).take_in(message);
                    news.push((same.clone(), false));
                }
                None => {
                    let message = Rc::new(message);
                    self.messages.push(message.clone());
                    news.push((message, true));
                }
            }
        }
        let first = |m: &Message| m.to.iter().all(|(id, _)| !self.answered.contains(id));
        let news = news.into_iter().filter(|(m, _)| is_recent(m.time, now));
        let news = news.map(|(message, is_new)| {
            let first = first(&message);
            let fresh = if first { FRESH_AT_FIRST } else { FRESH };
            News {
                is_new: is_new && !first,
                alerts: is_new && now - message.time <= fresh,
                message,
            }
        });
        let mut news: Vec<News> = news.collect();
        news.sort_by_key(|n| n.message.time);
        self.answered.extend(answer.answered);
        (self.before.names, self.before.closed) = (answer.names, answer.closed);
        self.messages.sort_by_key(|m| std::cmp::Reverse(m.time));
        self.tidy(now);
        news
    }

    /// Forget those that aren't shown anywhere any more. Their IDs stay
    /// known: EVE tells of them for weeks.
    fn tidy(&mut self, now: i64) {
        let mut each = std::collections::HashMap::new();
        self.messages.retain(|m| {
            let count: &mut usize = each.entry(m.group).or_default();
            *count += 1;
            *count <= LATEST || is_recent(m.time, now)
        });
    }

    /// The last ones of these groups. If there's none, the last of any, and
    /// false.
    pub fn latest(&self, of: &[Group]) -> (Vec<Rc<Message>>, bool) {
        let asked = self.messages.iter().filter(|m| of.contains(&m.group));
        let asked: Vec<Rc<Message>> = asked.take(LATEST).cloned().collect();
        match asked.is_empty() {
            true => (self.messages.first().cloned().into_iter().collect(), false),
            false => (asked, true),
        }
    }

    /// Whether EVE has answered for anybody.
    pub fn has_answers(&self) -> bool {
        !self.answered.is_empty()
    }

    /// It's not asked any more for now: what comes after that is as in a
    /// first answer.
    pub fn pause(&mut self) {
        self.answered.clear();
    }

    /// Only these are logged in now: what the others were told goes.
    /// Returns who they were.
    pub fn keep_only(&mut self, logged_in: &HashSet<u64>) -> HashSet<u64> {
        let told = self.messages.iter().flat_map(|m| &m.to).map(|(id, _)| *id);
        let told = told.chain(self.answered.iter().copied());
        let gone: HashSet<u64> = told.filter(|id| !logged_in.contains(id)).collect();
        if gone.is_empty() {
            return gone;
        }
        without(&mut self.messages, &gone, |m| m);
        self.answered.retain(|id| !gone.contains(id));
        self.forget_names();
        gone
    }

    /// Somebody logged out, and whose structures the names are of isn't
    /// known. Asking again costs little.
    pub fn forget_names(&mut self) {
        self.before = Before {
            known: self
                .messages
                .iter()
                .flat_map(|m| m.ids().collect::<Vec<_>>())
                .collect(),
            ..Before::default()
        };
    }
}

/// Take those who are `gone` from `of`, and what only they were told.
pub fn without<T>(
    of: &mut Vec<T>,
    gone: &HashSet<u64>,
    message: impl Fn(&mut T) -> &mut Rc<Message>,
) {
    of.retain_mut(|item| {
        let message = message(item);
        if message.to.iter().any(|(id, _)| gone.contains(id)) {
            Rc::make_mut(message)
                .to
                .retain(|(id, _)| !gone.contains(id));
        }
        !message.to.is_empty()
    });
}

#[cfg(test)]
mod tests {
    use super::super::examples;
    use super::super::tests::NOW;
    use super::*;

    fn message(id: u64, group: Group, time: i64, to: &[u64]) -> Message {
        let mut message = examples::of(group, time).unwrap();
        message.id = id;
        message.about = Some(id);
        message.to = to.iter().map(|id| (*id, format!("Pilot {id}"))).collect();
        message
    }

    fn answer(answered: &[u64], new: Vec<Message>) -> Answer {
        Answer {
            answered: answered.iter().copied().collect(),
            new,
            ..Answer::default()
        }
    }

    /// The ID of each, whether it's new and whether it alerts.
    fn told(news: &[News]) -> Vec<(u64, bool, bool)> {
        let told = news.iter().map(|n| (n.message.id, n.is_new, n.alerts));
        told.collect()
    }

    #[test]
    fn no_flood_at_first_and_everything_after() {
        let mut book = Book::default();
        let new = |id, ago| message(id, Group::Attacked, NOW - ago, &[1]);
        let first = vec![new(1, 60), new(2, 16 * 60), new(3, 7200), new(4, 2 * DAY)];
        let news = book.take(answer(&[1], first), NOW);
        let wanted = [(3, false, false), (2, false, false), (1, false, true)];
        assert_eq!(told(&news), wanted);
        let next = vec![new(5, 50 * 60), new(6, 2 * 3600), new(7, 2 * DAY)];
        let news = book.take(answer(&[1], next), NOW);
        assert_eq!(told(&news), [(6, true, false), (5, true, true)]);
        // After a while without asking it's as at first.
        book.pause();
        let news = book.take(answer(&[1], vec![new(8, 50 * 60)]), NOW);
        assert_eq!(told(&news), [(8, false, false)]);
        assert!(book.before().known.contains(&4), "known, though not kept");
    }

    #[test]
    fn what_two_are_told_is_news_once() {
        let mut book = Book::default();
        let one = message(1, Group::Attacked, NOW, &[1]);
        book.take(answer(&[1], vec![one.clone()]), NOW);
        let mut two = one.clone();
        (two.id, two.to) = (2, vec![(2, "Pilot 2".into())]);
        let news = book.take(answer(&[2], vec![two]), NOW);
        assert_eq!(told(&news), [(1, false, false)]);
        assert_eq!(news[0].message.told_to(), "Pilot 1, Pilot 2");
        // Told again, they add nothing.
        let mut again = answer(&[2], Vec::new());
        again.again = vec![(1, (2, "Pilot 2".into()))];
        assert!(book.take(again, NOW).is_empty());
    }

    #[test]
    fn who_logs_out_takes_theirs_along() {
        let mut book = Book::default();
        let new = vec![
            message(1, Group::Attacked, NOW, &[1]),
            message(2, Group::Attacked, NOW, &[1, 2]),
        ];
        book.take(answer(&[1, 2], new), NOW);
        assert!(book.keep_only(&HashSet::from([1, 2])).is_empty());
        assert_eq!(book.keep_only(&HashSet::from([2])), HashSet::from([1]));
        let (left, _) = book.latest(&[Group::Attacked]);
        let left: Vec<String> = left.iter().map(|m| m.told_to()).collect();
        assert_eq!(left, ["Pilot 2"]);
        assert_eq!(book.before().known, HashSet::from([2]));
    }

    #[test]
    fn the_latest_are_there_on_a_quiet_day() {
        let mut book = Book::default();
        assert_eq!(book.latest(&Group::ALL).0.len(), 0);
        let old = |id| message(id, Group::RunningLow, NOW - id as i64 * DAY, &[1]);
        let new = (2..9).map(old).chain([message(9, Group::Other, NOW, &[1])]);
        book.take(answer(&[1], new.collect()), NOW);
        let ids = |(all, asked): (Vec<Rc<Message>>, bool)| {
            (all.iter().map(|m| m.id).collect::<Vec<u64>>(), asked)
        };
        assert_eq!(
            ids(book.latest(&[Group::RunningLow])),
            (vec![2, 3, 4], true)
        );
        assert_eq!(ids(book.latest(&[Group::Wars])), (vec![9], false));
    }
}
