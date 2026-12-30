//! Makes messages of mail, for the Notifications window. Everything here
//! waits for the network.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::text::{self, Text};
use super::{Budget, Header, List, Recipient, To};
use crate::eve_api::{in_parallel, Api, Called};
use crate::eve_login::{Logins, Problem};
use crate::eve_notifications::load::{Answer, Who};
use crate::eve_notifications::message::{picture_of, Is, Message};
use crate::eve_notifications::personal::{self, Learned, MAIL};
use crate::eve_notifications::words::Words;
use crate::notifications::tidy;
use crate::pilots::pictures::Picture;

const LONGEST: usize = 150;
/// So many of those a mail is to are named. More are counted.
const NAMED: usize = 3;
const DAY: i64 = 86_400;

/// What's asked of EVE.
pub trait Eve: Sync {
    fn mails(&self, character: u64) -> Result<Vec<Header>, Problem>;
    fn lists(&self, character: u64) -> Result<Vec<List>, Problem>;
    fn text(&self, character: u64, mail: u64) -> Result<Option<String>, Problem>;
    fn names(&self, ids: &[u64]) -> Called;
}

/// The real one, asked no more than the [`Budget`] allows.
pub struct Esi;

/// Whether to ask as this character: contacts are counted with mail.
fn may(character: u64) -> Result<(), Problem> {
    static ASKED: Mutex<Option<HashMap<u64, Budget>>> = Mutex::new(None);
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let budget = asked.get_or_insert_default().entry(character).or_default();
    match budget.take(Instant::now()) {
        true => Ok(()),
        false => Err(Problem::NoAnswer),
    }
}

impl Eve for Esi {
    fn mails(&self, character: u64) -> Result<Vec<Header>, Problem> {
        may(character)?;
        super::ask(Logins::shared(), character)
    }

    fn lists(&self, character: u64) -> Result<Vec<List>, Problem> {
        may(character)?;
        super::lists(Logins::shared(), character)
    }

    fn text(&self, character: u64, mail: u64) -> Result<Option<String>, Problem> {
        may(character)?;
        super::text(Logins::shared(), character, mail)
    }

    fn names(&self, ids: &[u64]) -> Called {
        Api::shared().named(ids)
    }
}

/// Ask for the mail of all of `who`. `known` are the messages there are.
pub fn ask(
    eve: &impl Eve,
    who: &[Who],
    known: &HashSet<u64>,
    learned: &mut Learned,
    now: i64,
) -> Answer {
    let mut answer = Answer::default();
    let told = in_parallel(who, |who| eve.mails(who.id));
    let mut all: Vec<(&Who, Header, i64)> = Vec::new();
    for (who, told) in who.iter().zip(told) {
        match told {
            Ok(mails) => {
                answer.answered.insert(who.id);
                let theirs = mails.into_iter().filter(|m| m.from != who.id);
                let dated = theirs.filter_map(|m| {
                    let at = m.time().filter(|at| *at <= now + DAY)?;
                    Some((who, m, at))
                });
                all.extend(dated);
            }
            Err(problem) => {
                answer.problems.insert(who.id, problem);
            }
        }
    }
    let is_list = |to: &&Recipient| to.is == To::MailingList;
    for (who, mail, _) in &all {
        for list in mail.recipients.iter().filter(is_list) {
            let known = learned.names.all.contains_key(&list.id);
            if known || !learned.lists.insert((who.id, list.id)) {
                continue;
            }
            match eve.lists(who.id) {
                Ok(lists) => learned
                    .names
                    .all
                    .extend(lists.into_iter().map(|l| (l.id, l.name))),
                Err(Problem::NoAnswer) => {
                    learned.lists.remove(&(who.id, list.id));
                }
                Err(_) => {}
            }
        }
    }
    // Those of mailing lists aren't among the names: asked about one, ESI
    // refuses them all.
    let to = all.iter().flat_map(|(_, mail, _)| &mail.recipients);
    let lists: HashSet<u64> = to.clone().filter(is_list).map(|to| to.id).collect();
    let to = to.filter(|to| matches!(to.is, To::Character | To::Corporation | To::Alliance));
    let ids = to.map(|to| to.id).chain(all.iter().map(|(_, m, _)| m.from));
    let ids: Vec<u64> = ids.filter(|id| !lists.contains(id)).collect();
    learned.learn_names(ids, |ids| eve.names(ids));
    let told = all
        .iter()
        .map(|(who, mail, at)| message(who, mail, *at, learned));
    personal::sort(told.collect(), known, &mut answer);
    answer
}

/// Which of its kinds it is, for `me`: the closest one.
fn kind(mail: &Header, me: u64) -> &'static str {
    let is = |of: To| mail.recipients.iter().any(|to| to.is == of);
    let to_me = |to: &Recipient| to.is == To::Character && to.id == me;
    if mail.recipients.iter().any(to_me) {
        "MailPersonal"
    } else if is(To::Corporation) {
        "MailCorporation"
    } else if is(To::Alliance) {
        "MailAlliance"
    } else if is(To::MailingList) {
        "MailList"
    } else {
        "MailPersonal"
    }
}

/// "Example Corp, the mailing list Teapots and 2 more". None if it's only to
/// one character: that's who was told.
fn to(mail: &Header, learned: &Learned) -> Option<Words> {
    if let [Recipient {
        is: To::Character, ..
    }] = mail.recipients[..]
    {
        return None;
    }
    let name = |to: &Recipient| match to.is {
        To::MailingList => Some(match learned.names.all.get(&to.id) {
            Some(name) => Words::named(name, None)?.after("the mailing list"),
            None => "a mailing list".into(),
        }),
        _ => learned.names.of(to.id),
    };
    let names: Vec<Words> = mail.recipients.iter().filter_map(name).collect();
    let more = names.len().saturating_sub(NAMED);
    let mut said = Words::join(names.into_iter().take(NAMED), ", ");
    if more > 0 {
        said.add(format!(" and {more} more"));
    }
    (!said.is_empty()).then(|| said.after("To"))
}

fn message(who: &Who, mail: &Header, at: i64, learned: &Learned) -> Message {
    let mut message = Message::bare(MAIL | mail.id, at, kind(mail, who.id), personal::told(who));
    let subject = tidy(&mail.subject, LONGEST);
    message.short = match subject.is_empty() {
        true => "No subject".into(),
        false => subject,
    };
    // One from the same with the same subject says the same.
    let mut hasher = DefaultHasher::new();
    (mail.from, &message.short).hash(&mut hasher);
    message.about = Some(hasher.finish());
    let from = learned.names.of(mail.from);
    let from = from.map_or_else(|| "Mail".into(), |name| name.after("Mail from"));
    message.more = [from].into_iter().chain(to(mail, learned)).collect();
    let pilot = learned.names.is.get(&mail.from) == Some(&Is::Pilot);
    let pilot = pilot.then_some(Picture::Pilot(mail.from));
    let from = pilot.or_else(|| picture_of(mail.from));
    message.picture = from.map(Picture::private);
    message.is_read = mail.is_read;
    message
}

/// What became of asking for a text.
#[derive(Clone, PartialEq, Eq)]
pub enum Reading {
    Asking,
    There(std::rc::Rc<Text>),
    /// It was deleted in the game.
    Gone,
    NoAnswer,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a mail")
    }
}

/// The text of a mail that these characters got, under any of these IDs.
/// `Ok(None)`: it was deleted in the game.
pub fn read(eve: &impl Eve, to: &[u64], ids: &[u64]) -> Result<Option<Text>, Problem> {
    let mut problem = None;
    for id in ids.iter().filter(|id| *id & MAIL != 0) {
        for who in to {
            match eve.text(*who, *id & !MAIL) {
                Ok(Some(said)) => return Ok(Some(text::read(&said))),
                Ok(None) => {}
                Err(why) => problem = Some(why),
            }
        }
    }
    problem.map_or(Ok(None), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_api::Named;
    use crate::eve_notifications::book::Book;
    use crate::standings::Standings;
    use serde_json::{json, Value};

    const ANA: u64 = 90_000_001;
    const BEN: u64 = 90_000_002;
    const CID: u64 = 90_000_003;
    const CORP: u64 = 98_000_001;
    const LIST: u64 = 145_000_001;
    /// 2026-12-10 10:00 EVE time.
    const NOW: i64 = 1_796_896_800;

    #[derive(Default)]
    struct Fake {
        mails: HashMap<u64, Vec<Value>>,
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().drain(..).collect()
        }
    }

    impl Eve for Fake {
        fn mails(&self, character: u64) -> Result<Vec<Header>, Problem> {
            let all = self.mails.get(&character).ok_or(Problem::NoAnswer)?;
            let all = all.iter().cloned();
            Ok(all.map(|m| serde_json::from_value(m).unwrap()).collect())
        }
        fn lists(&self, _: u64) -> Result<Vec<List>, Problem> {
            self.asked.lock().unwrap().push("lists".into());
            let list = json!([{"mailing_list_id": LIST, "name": "Teapot Roams"}]);
            Ok(serde_json::from_value(list).unwrap())
        }
        fn text(&self, character: u64, mail: u64) -> Result<Option<String>, Problem> {
            match (character, mail) {
                (ANA, 1) => Err(Problem::NoAnswer),
                (CID, 1) => Ok(Some("Hello<br>there".into())),
                _ => Ok(None),
            }
        }
        fn names(&self, ids: &[u64]) -> Called {
            let mut ids = ids.to_vec();
            ids.sort();
            self.asked.lock().unwrap().push(format!("names {ids:?}"));
            let all = [
                (BEN, "Ben Sample", "character"),
                (CORP, "Example Corp", "corporation"),
            ];
            let named = all.into_iter().filter(|(id, ..)| ids.contains(id));
            let named = named.map(|(id, name, category)| Named {
                id,
                name: name.into(),
                category: category.into(),
            });
            let unknown = ids.iter().filter(|id| ![BEN, CORP].contains(id));
            Called {
                named: named.collect(),
                unknown: unknown.copied().collect(),
            }
        }
    }

    fn who(id: u64, name: &str) -> Who {
        Who {
            id,
            name: name.into(),
            structures: false,
        }
    }

    fn mail(id: u64, from: u64, to: &[(u64, &str)], is_read: bool) -> Value {
        let to = to
            .iter()
            .map(|(id, is)| json!({"recipient_id": id, "recipient_type": is}));
        json!({
            "mail_id": id, "from": from, "subject": format!("Doctrine {id}"),
            "timestamp": "2026-12-10T09:00:00Z", "is_read": is_read,
            "recipients": to.collect::<Vec<Value>>(),
        })
    }

    #[test]
    fn one_row_for_a_mail_that_several_got() {
        let to_corp = [(CORP, "corporation")];
        let (ana, cid) = (
            vec![
                mail(1, BEN, &to_corp, false),
                mail(2, BEN, &[(ANA, "character")], false),
                // Sent by themselves.
                mail(3, ANA, &[(BEN, "character")], true),
            ],
            vec![
                mail(1, BEN, &to_corp, false),
                mail(4, BEN, &[(LIST, "mailing_list")], true),
            ],
        );
        let mut eve = Fake {
            mails: [(ANA, ana), (CID, cid)].into(),
            ..Fake::default()
        };
        let who = [who(ANA, "Ana Prime"), who(CID, "Cid Demo"), who(5, "Dee")];
        let (mut book, mut learned) = (Book::default(), Learned::default());
        let answer = ask(&eve, &who, &HashSet::new(), &mut learned, NOW);
        assert_eq!(answer.problems.len(), 1);
        book.take(answer, NOW);
        let mut rows: Vec<(String, String, String, String, bool)> = (book.all().iter())
            .map(|m| {
                let below = Words::join(m.details(&Standings::default()), " · ").to_string();
                (m.title(), below, m.told_to(), m.kind.clone(), m.is_read)
            })
            .collect();
        rows.sort();
        let row = |title: &str, below: &str, to: &str, kind: &str, is_read| {
            (title.into(), below.into(), to.into(), kind.into(), is_read)
        };
        assert_eq!(
            rows,
            [
                row(
                    "Doctrine 1",
                    "Mail from Ben Sample · To Example Corp",
                    "Ana Prime, Cid Demo",
                    "MailCorporation",
                    false
                ),
                row(
                    "Doctrine 2",
                    "Mail from Ben Sample",
                    "Ana Prime",
                    "MailPersonal",
                    false
                ),
                row(
                    "Doctrine 4",
                    "Mail from Ben Sample · To the mailing list Teapot Roams",
                    "Cid Demo",
                    "MailList",
                    true
                ),
            ]
        );
        // ESI has no names of lists there.
        assert_eq!(
            eve.asked(),
            ["lists".to_string(), format!("names [{ANA}, {BEN}, {CORP}]")]
        );

        // Nothing is asked twice, and what was read in the game is known.
        let known = book.before().known;
        eve.mails.get_mut(&CID).unwrap()[0]["is_read"] = json!(true);
        let news = book.take(ask(&eve, &who, &known, &mut learned, NOW), NOW);
        assert!(news.len() == 1 && !news[0].is_new && !news[0].alerts);
        assert!(news[0].message.is_read && eve.asked().is_empty());
        let news = book.take(ask(&eve, &who, &known, &mut learned, NOW), NOW);
        assert!(news.is_empty());
    }

    #[test]
    fn a_text_comes_from_whoever_has_it() {
        let eve = Fake::default();
        let read = |to: &[u64], id| read(&eve, to, &[MAIL | id]).map(|t| t.map(|t| t.plain()));
        assert_eq!(read(&[ANA, CID], 1), Ok(Some("Hello\nthere".into())));
        assert_eq!(read(&[ANA], 1), Err(Problem::NoAnswer));
        assert_eq!(read(&[ANA, CID], 2), Ok(None));
    }

    #[test]
    fn no_more_is_asked_than_the_budget_has() {
        // Nobody else in these tests.
        let me = 90_009_999;
        let asked = (0..100).filter(|_| may(me).is_ok()).count();
        assert_eq!(asked, 30);
        assert!(may(me + 1).is_ok());
    }
}
