//! A website's cookie, sent anew with its answers, as a browser takes it:
//! out of an answer, kept in memory, and written to the keyring now and
//! then, so that what was pasted once goes on for as long as it's used.

use super::ask::cookie_fits;
use crate::eve_login::Token;
use reqwest::header::{HeaderMap, SET_COOKIE};
use reqwest::Url;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

/// As long as a browser takes one, and more of them than a website sends.
const LONGEST: usize = 4096;
const MOST: usize = 50;
/// How often a cookie is written to the keyring at most, in seconds: some
/// change with every answer.
const EVERY: i64 = 600;
/// How long nothing is taken from a website after it refused a cookie it had
/// just sent, in seconds: every other request would be for nothing.
const DISTRUST: i64 = 600;

/// The new value of the cookie `name` in the headers of an answer from
/// `address`, if there's one that would be sent there again. None if it's
/// deleted: whether that's a log-out is for the next answer to say.
pub fn renewed(headers: &HeaderMap, address: &Url, name: &str) -> Option<Token> {
    let mut new = None;
    for header in headers.get_all(SET_COOKIE).iter().take(MOST) {
        let Ok(text) = header.to_str() else { continue };
        let mut parts = text.split(';');
        let Some((of, value)) = parts.next().and_then(|p| p.split_once('=')) else {
            continue;
        };
        let attributes = Attributes::read(parts);
        if of.trim() != name || !attributes.goes_to(address) {
            continue;
        }
        let value = value.trim();
        let fits = !value.is_empty() && value.len() <= LONGEST && cookie_fits(name, value);
        // The last one counts, also when it deletes the cookie.
        new = (fits && !attributes.is_over()).then(|| Token::new(value.to_string()));
    }
    new
}

/// What a `Set-Cookie` says after the value. The last of each counts.
#[derive(Default)]
struct Attributes<'a> {
    max_age: Option<&'a str>,
    expires: Option<&'a str>,
    domain: Option<&'a str>,
    path: Option<&'a str>,
}

impl<'a> Attributes<'a> {
    fn read(parts: impl Iterator<Item = &'a str>) -> Self {
        let mut all = Attributes::default();
        for part in parts {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                // One that's no number doesn't count.
                "max-age" if is_number(value) => all.max_age = Some(value),
                "expires" => all.expires = Some(value),
                "domain" => all.domain = Some(value),
                "path" => all.path = Some(value),
                _ => {}
            }
        }
        all
    }

    fn is_over(&self) -> bool {
        if let Some(secs) = self.max_age {
            return secs.starts_with('-') || secs.bytes().all(|b| b == b'0');
        }
        let Some(date) = self.expires else {
            return false;
        };
        // Older websites write 09-Jun-2027. What can't be read may well be
        // some odd date long ago.
        let until = httpdate::parse_http_date(date)
            .or_else(|_| httpdate::parse_http_date(&date.replace('-', " ")));
        until.map_or(true, |until| until <= SystemTime::now())
    }

    /// Whether a browser would send the cookie to `address` again.
    fn goes_to(&self, address: &Url) -> bool {
        let host = address.host_str().unwrap_or_default();
        let domain = self.domain.unwrap_or_default().to_ascii_lowercase();
        let domain = domain.strip_prefix('.').unwrap_or(&domain);
        let is_name = address.domain().is_some();
        let here = domain.is_empty()
            || host == domain
            || (is_name && (host.strip_suffix(domain)).is_some_and(|h| h.ends_with('.')));
        // Without a path it's for where the address is.
        let path = self.path.filter(|p| p.starts_with('/'));
        let under = path.is_none_or(|path| {
            let rest = address.path().strip_prefix(path);
            rest.is_some_and(|r| r.is_empty() || path.ends_with('/') || r.starts_with('/'))
        });
        here && under
    }
}

fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The cookies that were renewed, by the IDs of their sources. One is only
/// for the keyring once the website took it: it may send one that's logged
/// out, for one while it starts again.
#[derive(Default)]
pub struct Cookies {
    held: HashMap<String, Held>,
    /// Those that worked, but were refused since: nothing else is held then.
    /// It may have been by mistake, so Check tries them first.
    aside: HashMap<String, Held>,
    /// When a website last refused a cookie that it had just sent.
    distrusted: HashMap<String, i64>,
    /// Changes with each new cookie of a source, pasted ones too: an answer
    /// to a question from before says nothing about it.
    turns: HashMap<String, u32>,
}

struct Held {
    /// What it's for: the website and the cookie's name.
    site: String,
    name: String,
    value: Token,
    /// The last one that got a good answer.
    proven: Option<Token>,
    /// What the keyring had when it was last read or written here.
    kept: Token,
    /// It's being written.
    saving: bool,
    /// When one was last written, or couldn't be.
    tried: Option<i64>,
}

/// One for the keyring, to take the place of `was`.
pub struct Unsaved {
    pub id: String,
    pub site: String,
    pub was: Token,
    pub value: Token,
}

/// What came of writing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrote {
    Done,
    Failed,
    /// Another key was being changed.
    NotNow,
    /// The keyring has another one by now, or none.
    Replaced,
}

impl Cookies {
    /// What a question asked now has to have, for [`Cookies::take`].
    pub fn turn(&self, id: &str) -> u32 {
        self.turns.get(id).copied().unwrap_or(0)
    }

    fn next_turn(&mut self, id: &str) {
        let turn = self.turns.entry(id.to_string()).or_default();
        *turn = turn.wrapping_add(1);
    }

    /// The cookie `name` of the source `id` for `site`, if it was renewed.
    pub fn held(&self, id: &str, site: &str, name: &str) -> Option<Token> {
        let held = self.held.get(id)?;
        (held.site == site && held.name == name).then(|| held.value.clone())
    }

    /// The same for Check, or else one that worked and was refused.
    pub fn latest(&self, id: &str, site: &str, name: &str) -> Option<Token> {
        let aside = self.aside.get(id);
        let aside = aside.filter(|h| h.site == site && h.name == name);
        self.held(id, site, name)
            .or_else(|| aside.map(|h| h.value.clone()))
    }

    /// The website took `sent`.
    pub fn works(&mut self, id: &str, sent: &Token) {
        if let Some(aside) = self.aside.remove(id).filter(|h| h.value == *sent) {
            self.held.insert(id.to_string(), aside);
        }
        if let Some(held) = self.held.get_mut(id).filter(|h| h.value == *sent) {
            held.proven = Some(sent.clone());
        }
    }

    /// Whether `sent` was renewed, and never got a good answer.
    pub fn is_unproven(&self, id: &str, sent: &Token) -> bool {
        let held = self.held.get(id);
        held.is_some_and(|h| h.value == *sent && h.proven.as_ref() != Some(sent))
    }

    /// Take in what the answer to a question from `turn`, asked with `sent`,
    /// renewed.
    pub fn take(
        &mut self,
        id: &str,
        (site, name): (&str, &str),
        turn: u32,
        sent: &Token,
        value: Token,
        now: i64,
    ) {
        let refused = self.distrusted.get(id);
        let distrusted = refused.is_some_and(|t| (0..DISTRUST).contains(&(now - t)));
        if distrusted || turn != self.turn(id) {
            return;
        }
        self.next_turn(id);
        let held = self.held.entry(id.to_string()).or_insert_with(|| Held {
            site: site.to_string(),
            name: name.to_string(),
            value: value.clone(),
            proven: None,
            // Nothing was held, so it's from there.
            kept: sent.clone(),
            saving: false,
            tried: None,
        });
        held.value = value;
    }

    /// The website doesn't take `sent`. Whether there's another one to try:
    /// the last that worked, or else the keyring's.
    pub fn refused(&mut self, id: &str, sent: &Token, now: i64) -> bool {
        let Some(mut held) = self.held.remove(id) else {
            return false;
        };
        if held.value != *sent {
            self.held.insert(id.to_string(), held);
        } else if held.proven.as_ref() == Some(sent) {
            held.saving = false;
            self.aside.insert(id.to_string(), held);
        } else {
            self.distrusted.insert(id.to_string(), now);
            if let Some(proven) = held.proven.clone() {
                held.value = proven;
                self.held.insert(id.to_string(), held);
            }
        }
        true
    }

    /// The source is gone, or has another key.
    pub fn forget(&mut self, id: &str) {
        self.held.remove(id);
        self.aside.remove(id);
        self.distrusted.remove(id);
        self.next_turn(id);
    }

    /// Forget those that aren't for their source, website and name any more.
    pub fn keep(&mut self, is_for: impl Fn(&str, &str, &str) -> bool) {
        let gone = |(id, h): (&String, &Held)| (!is_for(id, &h.site, &h.name)).then(|| id.clone());
        let all = self.held.iter().chain(&self.aside);
        let gone: Vec<String> = all.filter_map(gone).collect();
        gone.iter().for_each(|id| self.forget(id));
    }

    /// Those to write to the keyring now; [`Cookies::wrote`] has to follow.
    pub fn due(&mut self, now: i64) -> Vec<Unsaved> {
        let mut due = Vec::new();
        for (id, held) in &mut self.held {
            let lately = held.tried.is_some_and(|t| (0..EVERY).contains(&(now - t)));
            if held.saving || lately {
                continue;
            }
            if let Some(unsaved) = held.unsaved(id) {
                (held.saving, held.tried) = (true, Some(now));
                due.push(unsaved);
            }
        }
        due
    }

    pub fn wrote(&mut self, id: &str, value: &Token, how: Wrote) {
        let Some(held) = self.held.get_mut(id) else {
            return;
        };
        held.saving = false;
        match how {
            Wrote::Done => held.kept = value.clone(),
            Wrote::Failed => {}
            Wrote::NotNow => held.tried = None,
            Wrote::Replaced => self.forget(id),
        }
    }

    /// All the keyring doesn't have yet, for when Dopamisk quits.
    pub fn unsaved(&self) -> Vec<Unsaved> {
        let all = self.held.iter();
        all.filter_map(|(id, held)| held.unsaved(id)).collect()
    }
}

impl Held {
    fn unsaved(&self, id: &str) -> Option<Unsaved> {
        let value = self.proven.clone().filter(|p| *p != self.kept)?;
        Some(Unsaved {
            id: id.to_string(),
            site: self.site.clone(),
            was: self.kept.clone(),
            value,
        })
    }
}

/// Put `value` in the place of `was`, unless something else is there by now:
/// another Dopamisk may have put it there. Whether it did.
pub fn replace<E>(
    was: &Token,
    value: &Token,
    read: impl FnOnce() -> Result<Option<Token>, E>,
    write: impl FnOnce(&Token) -> Result<(), E>,
) -> Result<bool, E> {
    if read()?.as_ref() != Some(was) {
        return Ok(false);
    }
    write(value).map(|()| true)
}

/// Changes to the keyring, one at a time: what the user does with a key is
/// never undone by a renewed cookie from before.
#[derive(Default)]
pub struct Gate {
    turn: AtomicU32,
    one: Mutex<()>,
}

impl Gate {
    pub fn turn(&self) -> u32 {
        self.turn.load(Ordering::SeqCst)
    }

    /// The user changes a key: [`Gate::change`] follows, on another thread.
    pub fn announce(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
    }

    pub fn change<T>(&self, change: impl FnOnce() -> T) -> T {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        change()
    }

    /// The same, unless the user changed a key since `turn`.
    pub fn change_since<T>(&self, turn: u32, change: impl FnOnce() -> T) -> Option<T> {
        self.change(|| (self.turn() == turn).then(change))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::ask::tests::{answer, site};
    use crate::source::ask::{ask, Answer, Failed, Secret};
    use std::sync::{mpsc, Arc};

    const SITE: &str = "https://intel.example";
    const AT: (&str, &str) = (SITE, "session");

    /// An answer to a request with `sent` renews it.
    fn renew(c: &mut Cookies, sent: &str, value: &str) {
        c.works("a", &token(sent));
        c.take("a", AT, c.turn("a"), &token(sent), token(value), 0);
    }

    fn token(value: &str) -> Token {
        Token::new(value.into())
    }

    /// The new value of `session` in `cookies`, from intel.example/a/b.
    fn new(cookies: &[&str]) -> Option<String> {
        let mut headers = HeaderMap::new();
        for cookie in cookies {
            headers.append(SET_COOKIE, cookie.parse().unwrap());
        }
        let url = Url::parse("https://www.intel.example/a/b?c=d").unwrap();
        renewed(&headers, &url, "session").map(|t| t.reveal().to_string())
    }

    #[test]
    fn takes_the_cookie_of_that_name() {
        assert_eq!(
            new(&["session=new; HttpOnly; Secure"]).as_deref(),
            Some("new")
        );
        assert_eq!(new(&["session=a=b=="]).as_deref(), Some("a=b=="));
        let several = ["other=1", "session=new; Path=/", "session2=2"];
        assert_eq!(new(&several).as_deref(), Some("new"));
        // The last one counts, as in a browser.
        assert_eq!(new(&["session=a", "session=b"]).as_deref(), Some("b"));
        for none in ["other=1", "Session=1", "session", "=session", ""] {
            assert_eq!(new(&[none]), None, "{none}");
        }
        assert_eq!(new(&[]), None);
    }

    #[test]
    fn a_log_out_is_not_taken() {
        for gone in [
            "session=",
            "session=x; Max-Age=0",
            "session=x; max-age=-1; Expires=Fri, 01 Jan 2100 00:00:00 GMT",
            "session=x; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            "session=x; expires=Thu, 01-Jan-1970 00:00:01 GMT",
            "session=x; Expires=Mon, 01 Jan 0001 00:00:00 GMT",
        ] {
            assert_eq!(new(&[gone]), None, "{gone}");
            assert_eq!(new(&["session=a", gone]), None, "{gone}");
        }
        for good in [
            "session=x; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            "session=x; Max-Age=soon",
            "session=x; Expires=Fri, 01 Jan 2100 00:00:00 GMT",
            "session=x; Expires=Fri, 01-Jan-2100 00:00:00 GMT",
        ] {
            assert_eq!(new(&[good]).as_deref(), Some("x"), "{good}");
        }
    }

    #[test]
    fn only_one_that_would_come_back_and_can_be_sent() {
        for good in [
            "Domain=intel.example",
            "Domain=.Intel.Example",
            "Domain=www.intel.example",
            "Domain=",
            "Path=/a",
            "Path=/a/",
            "Path=/a/b",
            "Path=a",
        ] {
            let cookie = format!("session=x; {good}");
            assert_eq!(new(&[&cookie]).as_deref(), Some("x"), "{good}");
        }
        for bad in [
            "Domain=other.example",
            "Domain=tel.example",
            "Domain=api.www.intel.example",
            "Path=/login",
            "Path=/a/b/c",
            "Path=/a/bc",
        ] {
            let cookie = format!("session=x; {bad}");
            assert_eq!(new(&[&cookie]), None, "{bad}");
        }
        let long = |n| format!("session={}", "x".repeat(n));
        assert!(new(&[&long(LONGEST)]).is_some());
        assert_eq!(new(&[&long(LONGEST + 1)]), None);
        let mut many = vec!["other=1"; MOST];
        many.push("session=x");
        assert_eq!(new(&many), None);
    }

    fn asked(status: &str, headers: &str, cookie: Option<&str>) -> Result<Answer, Failed> {
        let (url, _asked) = site(answer(status, headers, "{}"));
        let value = token("old");
        let secret = Secret {
            value: &value,
            cookie,
        };
        ask(&url, Some(secret), Some("\"v1\""), 1000)
    }

    #[test]
    fn a_good_answer_renews_it() {
        let sent = "Set-Cookie: other=1\r\nSet-Cookie: session=new; Path=/\r\n";
        let got = asked("200 OK", sent, Some("session")).unwrap();
        assert_eq!(got.renewed, Some(token("new")));
        assert!(!format!("{got:?}").contains("new\""), "{got:?}");
        let got = asked("304 Not Modified", sent, Some("session")).unwrap();
        assert_eq!((got.text, got.renewed), (None, Some(token("new"))));
        // Unchanged, or of another name.
        let same = "Set-Cookie: session=old\r\n";
        assert_eq!(
            asked("200 OK", same, Some("session")).unwrap().renewed,
            None
        );
        assert_eq!(asked("200 OK", sent, Some("sid")).unwrap().renewed, None);
        // Sent with a key, or with nothing.
        assert_eq!(asked("200 OK", sent, None).unwrap().renewed, None);
        let (url, _asked) = site(answer("200 OK", sent, "{}"));
        assert_eq!(ask(&url, None, None, 1000).unwrap().renewed, None);
        for bad in ["302 Found", "401 Unauthorized", "500 Oops"] {
            let failed = asked(bad, sent, Some("session")).unwrap_err();
            assert!(!format!("{failed:?}").contains("new"), "{failed:?}");
        }
    }

    /// Ask with a cookie, and do `meanwhile` to `cookies` before the website
    /// answers with another one.
    fn while_asked(cookies: &mut Cookies, meanwhile: impl FnOnce(&mut Cookies)) {
        use std::io::{Read as _, Write as _};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let (came, comes) = mpsc::channel();
        let (go, goes) = mpsc::channel::<()>();
        let website = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            came.send(()).unwrap();
            goes.recv().unwrap();
            let late = answer("200 OK", "Set-Cookie: session=late\r\n", "{}");
            stream.write_all(late.as_bytes()).unwrap();
        });
        let turn = cookies.turn("a");
        let value = token("old");
        let asking = std::thread::spawn(move || {
            let cookie = Some("session");
            let value = &value;
            let url = Url::parse(&url).unwrap();
            ask(&url, Some(Secret { value, cookie }), None, 1000).unwrap()
        });
        comes.recv().unwrap();
        meanwhile(cookies);
        go.send(()).unwrap();
        let new = asking.join().unwrap().renewed.unwrap();
        website.join().unwrap();
        cookies.take("a", AT, turn, &token("old"), new, 0);
    }

    #[test]
    fn a_late_answer_changes_nothing_that_was_pasted_or_removed() {
        let mut cookies = Cookies::default();
        while_asked(&mut cookies, |_| {});
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("late")));
        // Another one is pasted, or the website removed.
        while_asked(&mut cookies, |c| c.forget("a"));
        assert_eq!(cookies.held("a", SITE, "session"), None);
        assert!(cookies.due(0).is_empty() && cookies.unsaved().is_empty());
        // It was renewed by another answer.
        while_asked(&mut cookies, |c| {
            renew(c, "old", "newer");
        });
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("newer")));
        // It's for another website now, or another name.
        while_asked(&mut cookies, |c| c.keep(|_, _, name| name == "sid"));
        assert_eq!(cookies.held("a", SITE, "session"), None);
    }

    #[test]
    fn each_website_has_its_own() {
        let mut cookies = Cookies::default();
        cookies.take("a", AT, 0, &token("old"), token("1"), 0);
        cookies.take("b", AT, 0, &token("old"), token("2"), 0);
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("1")));
        assert_eq!(cookies.held("b", SITE, "session"), Some(token("2")));
        assert_eq!(cookies.held("a", SITE, "sid"), None);
        assert_eq!(cookies.held("a", "https://other.example", "session"), None);
        cookies.forget("a");
        assert_eq!(cookies.held("b", SITE, "session"), Some(token("2")));
    }

    fn due(c: &mut Cookies, now: i64) -> Vec<String> {
        let due = c.due(now).into_iter();
        due.map(|u| u.value.reveal().to_string()).collect()
    }

    #[test]
    fn it_is_written_now_and_then() {
        let mut cookies = Cookies::default();
        renew(&mut cookies, "0", "1");
        renew(&mut cookies, "1", "2");
        assert_eq!(due(&mut cookies, 1000), ["1"]);
        // Renewed while it's written.
        renew(&mut cookies, "2", "3");
        assert!(due(&mut cookies, 5000).is_empty(), "one at a time");
        cookies.wrote("a", &token("1"), Wrote::Done);
        assert!(due(&mut cookies, 1000 + EVERY - 1).is_empty());
        let left = cookies.unsaved();
        assert_eq!((&left[0].was, &left[0].value), (&token("1"), &token("2")));
        assert_eq!(due(&mut cookies, 1000 + EVERY), ["2"]);
        // One that fails isn't tried again and again.
        cookies.wrote("a", &token("2"), Wrote::Failed);
        assert!(due(&mut cookies, 1001 + EVERY).is_empty());
        assert_eq!(due(&mut cookies, 1000 + 2 * EVERY), ["2"]);
        cookies.wrote("a", &token("2"), Wrote::NotNow);
        assert_eq!(due(&mut cookies, 1001 + 2 * EVERY), ["2"]);
        cookies.wrote("a", &token("2"), Wrote::Done);
        assert!(cookies.unsaved().is_empty());
        assert!(due(&mut cookies, 9000).is_empty(), "nothing new");
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("3")));
    }

    #[test]
    fn one_the_website_refuses_never_replaces_the_good_one() {
        let mut cookies = Cookies::default();
        // Nothing for the keyring before the website took it.
        renew(&mut cookies, "pasted", "anonymous");
        assert!(due(&mut cookies, 1000).is_empty() && cookies.unsaved().is_empty());
        assert!(cookies.is_unproven("a", &token("anonymous")));
        // Refused: the keyring's is tried, and then there's no other.
        assert!(cookies.refused("a", &token("anonymous"), -DISTRUST));
        assert_eq!(cookies.held("a", SITE, "session"), None);
        assert!(!cookies.refused("a", &token("pasted"), -DISTRUST));
        // One that worked comes before the keyring's.
        renew(&mut cookies, "pasted", "good");
        renew(&mut cookies, "good", "anonymous");
        assert!(cookies.refused("a", &token("anonymous"), -DISTRUST));
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("good")));
        assert_eq!(due(&mut cookies, 1000), ["good"]);
        assert!(cookies.refused("a", &token("good"), -DISTRUST));
        assert!(cookies.unsaved().is_empty());
        assert!(!cookies.refused("a", &token("pasted"), -DISTRUST));
    }

    #[test]
    fn a_website_that_sends_unusable_cookies_is_left_with_the_good_one() {
        // Each good answer comes with another one, which it then refuses.
        let refused_by = |secs: std::ops::Range<i64>, cookies: &mut Cookies| {
            let mut refused = 0;
            for now in secs.step_by(5) {
                let sent = cookies.held("a", SITE, "session");
                match sent {
                    Some(sent) => {
                        assert!(cookies.refused("a", &sent, now));
                        refused += 1;
                    }
                    None => {
                        let (sent, new) = (token("good"), token(&format!("bad{now}")));
                        cookies.works("a", &sent);
                        cookies.take("a", AT, cookies.turn("a"), &sent, new, now);
                    }
                }
            }
            refused
        };
        let mut cookies = Cookies::default();
        assert_eq!(refused_by(0..600, &mut cookies), 1);
        assert_eq!(refused_by(600..1200, &mut cookies), 1);
        // One that's pasted starts over.
        cookies.forget("a");
        assert_eq!(refused_by(1200..1210, &mut cookies), 1);
    }

    #[test]
    fn one_that_worked_is_kept_aside_for_check() {
        let mut cookies = Cookies::default();
        renew(&mut cookies, "pasted", "good");
        cookies.works("a", &token("good"));
        assert!(cookies.refused("a", &token("good"), 0));
        // Not asked with by itself, nor written.
        assert_eq!(cookies.held("a", SITE, "session"), None);
        assert!(cookies.unsaved().is_empty());
        assert_eq!(cookies.latest("a", SITE, "session"), Some(token("good")));
        assert_eq!(cookies.latest("a", SITE, "sid"), None);
        // Check worked with it: it's back.
        cookies.works("a", &token("good"));
        assert_eq!(cookies.held("a", SITE, "session"), Some(token("good")));
        assert_eq!(cookies.unsaved().len(), 1);
        // The keyring's worked instead, or the source changed.
        assert!(cookies.refused("a", &token("good"), 0));
        cookies.works("a", &token("pasted"));
        assert_eq!(cookies.latest("a", SITE, "session"), None);
        renew(&mut cookies, "pasted", "good");
        cookies.works("a", &token("good"));
        assert!(cookies.refused("a", &token("good"), 0));
        cookies.keep(|_, _, name| name == "sid");
        assert_eq!(cookies.latest("a", SITE, "session"), None);
    }

    #[test]
    fn what_another_dopamisk_put_in_the_keyring_stays() {
        let put = |has: Option<&str>| {
            let keyring = std::cell::RefCell::new(has.map(token));
            let read = || Ok::<_, ()>(keyring.borrow().clone());
            let write = |new: &Token| {
                *keyring.borrow_mut() = Some(new.clone());
                Ok(())
            };
            let done = replace(&token("old"), &token("new"), read, write).unwrap();
            (done, keyring.into_inner())
        };
        assert_eq!(put(Some("old")), (true, Some(token("new"))));
        assert_eq!(put(Some("pasted")), (false, Some(token("pasted"))));
        assert_eq!(put(None), (false, None));
        // What's held goes, for the keyring's to be read again.
        let mut cookies = Cookies::default();
        renew(&mut cookies, "0", "1");
        renew(&mut cookies, "1", "2");
        assert_eq!(due(&mut cookies, 1000), ["1"]);
        cookies.wrote("a", &token("1"), Wrote::Replaced);
        assert_eq!(cookies.held("a", SITE, "session"), None);
    }

    #[test]
    fn what_the_user_does_with_a_key_comes_last() {
        let gate = Arc::new(Gate::default());
        let turn = gate.turn();
        assert_eq!(gate.change_since(turn, || 1), Some(1));
        // A paste or a removal waits for the cookie that's being written.
        let kept = Arc::new(Mutex::new("old"));
        let pasting = gate.change_since(turn, || {
            gate.announce();
            let (gate, kept) = (gate.clone(), kept.clone());
            let pasting = std::thread::spawn(move || {
                gate.change(|| *kept.lock().unwrap() = "pasted");
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            pasting
        });
        pasting.unwrap().join().unwrap();
        // One that comes after it isn't written.
        let late = gate.change_since(turn, || *kept.lock().unwrap() = "renewed");
        assert_eq!((late, *kept.lock().unwrap()), (None, "pasted"));
    }
}
