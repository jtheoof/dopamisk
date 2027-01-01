//! Reading a chat message as intel: which of its words are systems,
//! pilots, ships, numbers and so on.
//!
//! Nothing marks them in the log, and words can be several things, so
//! every way to split the message is tried and the best one kept, as Rift
//! does: "3x Sabre HED" is three Sabres in HED-GP. What the game does
//! leave is two spaces after a link.

use crate::dscan_site::{Link, Scan};
use crate::eve_api::{is_pilot_name, Activity, Pilot};
use crate::eve_data::{self, words::is_word};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

/// The most words one thing takes.
const MAX_WORDS: usize = 5;
/// The most ways to read a message up to some word that are followed: of more,
/// those that make the most of it. What's written is a stranger's, and the
/// ways double with each name.
const MAX_WAYS: usize = 25;
/// A message of more words than EVE's chat can send isn't read.
const MOST_WORDS: usize = 500;

/// Who the names in a message belong to, as `Api::pilots` answers.
pub type Names = HashMap<String, Option<Pilot>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Keyword {
    NoVisual,
    Clear,
    Wormhole,
    /// "wh closed", "no wh": there isn't one any more.
    WormholeClosed,
    Spike,
    Ess,
    Skyhook,
    GateCamp,
    CombatProbes,
    Bubbles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Question {
    Location,
    Ships,
    Number,
    Status,
}

/// What some words of a message are. Systems are indices in the universe.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Kind {
    System(usize),
    Pilot(u64),
    Ship {
        /// Its type ID.
        ship: u32,
        count: u32,
    },
    Keyword(Keyword),
    /// "5": so many in all. `more`, "+5": besides those named.
    Count {
        count: u32,
        more: bool,
    },
    Question(Question),
    Kill {
        victim: String,
        pilot: Option<u64>,
        /// What they lost, as written.
        ship: String,
    },
    Url,
    /// A link to a scan somebody shared, and what's in it once it's read.
    DScan {
        link: Link,
        scan: Option<Arc<Scan>>,
    },
    /// At the gate to a system, or the Ansiblex.
    Gate {
        to: usize,
        ansiblex: bool,
    },
    /// On their way to a system.
    Movement {
        to: usize,
    },
}

/// Some words of a message, and what they are: None for plain text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Token {
    pub text: String,
    pub kind: Option<Kind>,
}

/// Words `start..end` of the message, and all they could be.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Part {
    start: usize,
    end: usize,
    kinds: Vec<Kind>,
    /// Was a link in the game.
    link: bool,
}

impl Part {
    fn plain(&self) -> bool {
        self.kinds.is_empty() && !self.link
    }

    /// Plain text or a question.
    fn is_talk(&self) -> bool {
        self.kinds.iter().all(|k| matches!(k, Kind::Question(_)))
    }

    fn system(&self) -> Option<usize> {
        self.kinds.iter().find_map(|k| match k {
            Kind::System(i) => Some(*i),
            _ => None,
        })
    }

    fn has_ship(&self) -> bool {
        self.kinds.iter().any(|k| matches!(k, Kind::Ship { .. }))
    }

    fn has_pilot(&self) -> bool {
        self.kinds.iter().any(|k| matches!(k, Kind::Pilot(_)))
    }
}

/// What the parts of a way are worth so far, what counts most first.
type Promise = [usize; 5];

fn add(a: Promise, b: Promise) -> Promise {
    std::array::from_fn(|i| a[i] + b[i])
}

/// How many parts at the end of a way may still be joined with what comes.
const JOINED: usize = 4;

/// A way to read the message up to some word. Ways share their beginnings:
/// with hundreds of words, each would be long.
#[derive(Debug, Clone, Default)]
struct Way {
    /// The parts that nothing changes any more, the last one first...
    first: Option<Rc<Before>>,
    /// ...what tells them from others, and what they're worth.
    hash: u64,
    promise: Promise,
    last: Vec<Part>,
}

#[derive(Debug)]
struct Before {
    part: Part,
    before: Option<Rc<Before>>,
}

impl Way {
    /// Nothing changes `part`, the one after `first`, any more.
    fn leave(&mut self, part: Part, promise: impl Fn(&Part) -> Promise) {
        self.hash = hash(&(self.hash, &part));
        self.promise = add(self.promise, promise(&part));
        let before = self.first.take();
        self.first = Some(Rc::new(Before { part, before }));
    }

    fn parts(self) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut next = self.first.as_ref();
        while let Some(this) = next {
            parts.push(this.part.clone());
            next = this.before.as_ref();
        }
        parts.reverse();
        parts.extend(self.last);
        parts
    }
}

/// By one at a time: a long way would overflow the stack.
impl Drop for Before {
    fn drop(&mut self) {
        let mut next = self.before.take();
        while let Some(mut this) = next.and_then(Rc::into_inner) {
            next = this.before.take();
        }
    }
}

fn hash(of: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// A part whose kind is settled.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Settled {
    start: usize,
    end: usize,
    kind: Option<Kind>,
    link: bool,
}

fn keyword(text: &str) -> Option<Keyword> {
    // The Cyrillic с looks the same, and is typed as often.
    let text = text.replace('с', "c");
    Some(match text.strip_suffix(" du").unwrap_or(&text) {
        "nv" => Keyword::NoVisual,
        "clr" | "clear" => Keyword::Clear,
        "wh" | "wormhole" | "k162" => Keyword::Wormhole,
        "spike" | "local spike" => Keyword::Spike,
        "ess" | "ess intrusion" | "ess hacking" | "ess link" => Keyword::Ess,
        "skyhook" | "robbing skyhook" | "skyhook theft" => Keyword::Skyhook,
        "gate camp" | "gatecamp" | "gate camping" | "gate camped" => Keyword::GateCamp,
        "combat probes" | "combat scanners" => Keyword::CombatProbes,
        "bubble" | "bubbles" | "bubbled" => Keyword::Bubbles,
        _ => return None,
    })
}

fn question(text: &str) -> Option<Question> {
    let asked = text.strip_suffix('?').map(str::trim_end);
    Some(match asked.unwrap_or(text) {
        "where is he" => Question::Location,
        "what ships" => Question::Ships,
        "how many" => Question::Number,
        "status" | "status please" | "status pls" => Question::Status,
        "loc" | "location" if asked.is_some() => Question::Location,
        "shiptypes" | "shiptype" | "ship types" | "ship type" | "ships" | "ship"
            if asked.is_some() =>
        {
            Question::Ships
        }
        "sts" | "clr" | "clear" if asked.is_some() => Question::Status,
        _ => return None,
    })
}

/// 1 to 99.
fn number(text: &str) -> Option<u32> {
    people(text).filter(|n| *n < 100)
}

/// 1 to 999: so many may be in Local.
fn people(text: &str) -> Option<u32> {
    let digits = !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit());
    text.parse()
        .ok()
        .filter(|n| digits && (1..1000).contains(n))
}

/// "3x", "3*", "x3" or "*3".
fn times(text: &str) -> Option<u32> {
    let n = (text.strip_suffix(['x', '*', 'X'])).or_else(|| text.strip_prefix(['x', '*', 'X']));
    number(n?)
}

/// How many ships the word before a ship says there are.
fn ship_count(word: &str) -> Option<u32> {
    number(word).or_else(|| times(word)).or(match word {
        "one" => Some(1),
        "two" | "both" => Some(2),
        "three" => Some(3),
        _ => None,
    })
}

fn count(text: &str) -> Option<Kind> {
    let more = (text.strip_prefix('+').map(str::trim_start))
        .or_else(|| text.strip_suffix('+').map(str::trim_end));
    if let Some(count) = more.and_then(people) {
        return Some(Kind::Count { count, more: true });
    }
    let all = text.strip_prefix('=').or_else(|| {
        let (n, who) = text.split_once(' ')?;
        let who = who.to_lowercase();
        let counted = ["neuts", "neut", "reds", "hostiles", "hostile"];
        counted.contains(&who.as_str()).then_some(n)
    });
    let count = all.and_then(people).or_else(|| times(text))?;
    Some(Kind::Count { count, more: false })
}

/// The names to ask about before reading `text`: every one to three of
/// its words that could be a pilot's. Plain lowercase talk is left out,
/// unless it was a link.
pub fn possible_names(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').collect();
    let mut names = Vec::new();
    for start in 0..words.len() {
        for end in start + 1..=words.len().min(start + 3) {
            let said = &words[start..end];
            if said.iter().any(|w| w.is_empty()) {
                break;
            }
            let name = said.join(" ");
            let name = name.strip_suffix('*').unwrap_or(&name).to_string();
            let link = words.get(end) == Some(&"");
            let talk = said.iter().all(|w| is_lowercase(w) && is_word(w));
            if is_pilot_name(&name) && (link || !talk) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn is_lowercase(word: &str) -> bool {
    word.chars().all(char::is_lowercase)
}

/// Whether `text` may be about a wormhole: quick to tell, before it's read.
pub fn may_tell_of_wormhole(text: &str) -> bool {
    text.split(' ').any(|word| {
        let word = word.strip_suffix('*').unwrap_or(word);
        let word = word.replace(['(', ')', ',', '.'], "").to_lowercase();
        keyword(&word) == Some(Keyword::Wormhole)
    })
}

/// What `text` says. `regions` (names) settle the systems whose name is
/// only begun; `names` is who `possible_names` are.
pub fn read(text: &str, regions: &[String], names: &Names) -> Vec<Token> {
    let reader = Reader {
        words: text.split(' ').collect(),
        regions,
        names,
    };
    if reader.words.len() > MOST_WORDS {
        let kind = None;
        let text = text.to_string();
        return vec![Token { text, kind }];
    }
    let best = reader.best(reader.ways());
    let tokens = best
        .into_iter()
        .map(|t| {
            let mut text = reader.text(t.start, t.end);
            // The game's mark of a translated name, not part of it.
            if t.kind.is_some() && text.ends_with('*') {
                text.pop();
            }
            Token { text, kind: t.kind }
        })
        .collect();
    wormholes(tokens)
}

/// Who comes out of a wormhole, or lives in one, isn't one: "wh guys".
const NOT_A_WORMHOLE: [&str; 21] = [
    "guy",
    "guys",
    "dude",
    "dudes",
    "people",
    "pilot",
    "pilots",
    "corp",
    "corps",
    "alliance",
    "group",
    "groups",
    "gang",
    "gangs",
    "fleet",
    "fleets",
    "resident",
    "residents",
    "space",
    "system",
    "systems",
];
const CLOSED: [&str; 6] = [
    "closed",
    "rolled",
    "collapsed",
    "gone",
    "popped",
    "despawned",
];

/// A word as it's compared: "Isn't," is "isnt".
fn bare(word: &str) -> String {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '?');
    word.to_lowercase().replace(['\'', '’', '\u{60}'], "")
}

fn ends_sentence(word: &str) -> bool {
    word.ends_with([',', '.', ';', '!', ':'])
}

/// "wh" stays for hours once it's taken for a wormhole, so what's said around
/// it counts: it may be closed, or be about who lives in one.
fn wormholes(mut tokens: Vec<Token>) -> Vec<Token> {
    let is_one = |t: &Token| t.kind == Some(Kind::Keyword(Keyword::Wormhole));
    let mut i = 0;
    while i < tokens.len() {
        if !is_one(&tokens[i]) {
            i += 1;
            continue;
        }
        let whole = !ends_sentence(&tokens[i].text);
        let next = tokens.get(i + 1).filter(|t| whole && t.kind.is_none());
        let next = next.and_then(|t| t.text.split(' ').find(|w| !w.is_empty()));
        if next.is_some_and(|w| NOT_A_WORMHOLE.contains(&bare(w).as_str())) {
            tokens[i].kind = None;
            i = join_plain(&mut tokens, i) + 1;
            continue;
        }
        if let Some((at, words)) = is_closed_after(&tokens, i) {
            tokens[i].kind = Some(Kind::Keyword(Keyword::WormholeClosed));
            // Not over a system: that's a word of its own.
            if at == i + 1 {
                let said = tokens[i + 1].text.clone();
                let said: Vec<&str> = said.split(' ').collect();
                let (its, rest) = said.split_at(words);
                tokens[i].text = format!("{} {}", tokens[i].text, its.join(" "));
                match rest.is_empty() {
                    true => _ = tokens.remove(i + 1),
                    false => tokens[i + 1].text = rest.join(" "),
                }
            }
        } else if let Some(from) = is_closed_before(&tokens, i) {
            tokens[i].kind = Some(Kind::Keyword(Keyword::WormholeClosed));
            let said = tokens[i - 1].text.clone();
            let said: Vec<&str> = said.split(' ').collect();
            let (rest, its) = said.split_at(from);
            tokens[i].text = format!("{} {}", its.join(" "), tokens[i].text);
            match rest.is_empty() {
                true => _ = tokens.remove(i - 1),
                false => tokens[i - 1].text = rest.join(" "),
            }
        }
        i += 1;
    }
    tokens
}

/// Make one of the plain token at `i` and those beside it; where that is now.
fn join_plain(tokens: &mut Vec<Token>, mut i: usize) -> usize {
    if tokens.get(i + 1).is_some_and(|t| t.kind.is_none()) {
        let next = tokens.remove(i + 1);
        tokens[i].text = format!("{} {}", tokens[i].text, next.text);
    }
    if i > 0 && tokens[i - 1].kind.is_none() {
        let this = tokens.remove(i);
        i -= 1;
        tokens[i].text = format!("{} {}", tokens[i].text, this.text);
    }
    i
}

/// "wh is closed", "wh in HED-GP rolled": how many words of the token that
/// says so it takes, and which that is. Not "wh not closed", nor "wh, 2 reds gone".
fn is_closed_after(tokens: &[Token], i: usize) -> Option<(usize, usize)> {
    const BETWEEN: [&str; 16] = [
        "is", "was", "has", "been", "got", "just", "now", "already", "the", "in", "at", "to",
        "from", "there", "here", "also",
    ];
    if ends_sentence(&tokens[i].text) {
        return None;
    }
    for (at, token) in tokens.iter().enumerate().skip(i + 1) {
        match token.kind {
            None => {}
            Some(Kind::System(_)) if !ends_sentence(&token.text) => continue,
            _ => return None,
        }
        for (n, said) in token.text.split(' ').enumerate() {
            let word = bare(said);
            if CLOSED.contains(&word.as_str()) {
                return Some((at, n + 1));
            }
            let between = word.is_empty() || BETWEEN.contains(&word.as_str());
            if !between || ends_sentence(said) {
                return None;
            }
        }
    }
    None
}

/// "no wh", "rolled the wh": from which word of the token before it.
fn is_closed_before(tokens: &[Token], i: usize) -> Option<usize> {
    const BETWEEN: [&str; 8] = ["a", "an", "the", "that", "this", "more", "longer", "any"];
    let before = tokens[..i].last().filter(|t| t.kind.is_none())?;
    let words: Vec<&str> = before.text.split(' ').collect();
    for (n, said) in words.iter().enumerate().rev() {
        let word = bare(said);
        if ends_sentence(said) {
            return None;
        }
        if word == "no" {
            return Some(n);
        }
        // Not "gone": "2 reds gone wh" went there.
        if CLOSED.contains(&word.as_str()) && word != "gone" {
            let not = n.checked_sub(1).map(|n| bare(words[n]));
            let not = not.is_some_and(|w| ["not", "never", "isnt", "havent"].contains(&w.as_str()));
            return (!not).then_some(n);
        }
        if !(word.is_empty() || BETWEEN.contains(&word.as_str())) {
            return None;
        }
    }
    None
}

struct Reader<'a> {
    words: Vec<&'a str>,
    regions: &'a [String],
    names: &'a Names,
}

impl Reader<'_> {
    fn text(&self, start: usize, end: usize) -> String {
        self.words[start..end].join(" ")
    }

    fn part_text(&self, part: &Part) -> String {
        self.text(part.start, part.end)
    }

    /// The only word of a part, if it has one.
    fn word(&self, part: &Part) -> Option<&str> {
        (part.end == part.start + 1).then(|| self.words[part.start])
    }

    fn pilot(&self, name: &str) -> Option<&Pilot> {
        self.names.get(name)?.as_ref()
    }

    /// What words `start..end` could be by themselves.
    fn part(&self, start: usize, end: usize) -> Part {
        let text = self.text(start, end);
        let (said, link) = match text.strip_suffix('*') {
            Some(said) => (said, true),
            None => (text.as_str(), false),
        };
        let mut kinds = Vec::new();
        let clean = said.replace(['(', ')', ',', '.'], "");
        let shared = (end == start + 1).then(|| Link::said(said)).flatten();
        if let Some(link) = shared {
            kinds.push(Kind::DScan { link, scan: None });
        } else if end == start + 1 && (said.starts_with("https://") || said.starts_with("http://"))
        {
            kinds.push(Kind::Url);
        } else if let Some(keyword) = keyword(&clean.to_lowercase()) {
            kinds.push(Kind::Keyword(keyword));
        } else if !clean.is_empty() {
            let universe = eve_data::universe();
            let system = universe.find_said(said, self.regions);
            let system = system.or_else(|| universe.find_said(&clean, self.regions));
            kinds.extend(system.map(Kind::System));
            let types = eve_data::types();
            let one = clean.strip_suffix('s').filter(|_| said.ends_with('s'));
            let ship = types.ship(&clean).or_else(|| types.ship(one?));
            if let Some(ship) = ship {
                kinds.push(Kind::Ship {
                    ship: ship.id,
                    count: 1,
                });
            } else if let Some(pilot) = self.pilot(said) {
                kinds.push(Kind::Pilot(pilot.id));
            }
        }
        Part {
            start,
            end,
            kinds,
            link,
        }
    }

    /// The ways to read the message: all of them, or the most promising if
    /// there are many.
    fn ways(&self) -> Vec<Vec<Settled>> {
        let end = self.words.len();
        // Those that got as far as each word, in the order they were found.
        let mut ways: Vec<Vec<Way>> = vec![Vec::new(); end + 1];
        ways[0].push(Way::default());
        for start in 0..end {
            let here = self.most_promising(std::mem::take(&mut ways[start]));
            if self.words[start].is_empty() {
                // The second space after a link.
                for mut way in here {
                    if let Some(last) = way.last.last_mut() {
                        last.link = true;
                    }
                    way.last.push(Part {
                        start,
                        end: start + 1,
                        kinds: Vec::new(),
                        link: false,
                    });
                    ways[start + 1].push(way);
                }
                continue;
            }
            for end in start + 1..=end.min(start + MAX_WORDS) {
                if self.words[end - 1].is_empty() {
                    break;
                }
                let part = self.part(start, end);
                for way in &here {
                    let mut way = way.clone();
                    way.last.push(part.clone());
                    self.join(&mut way.last);
                    ways[end].push(way);
                }
            }
        }
        let done = self.most_promising(std::mem::take(&mut ways[end]));
        let mut seen = HashSet::new();
        let ways = done.into_iter().map(|way| {
            let mut way = way.parts();
            self.drop_unlikely_pilots(&mut way);
            self.settle(way)
        });
        ways.filter(|way| seen.insert(way.clone())).collect()
    }

    /// Each of `ways` once, and of too many those that [`Reader::best`] would
    /// take first if the message ended there.
    fn most_promising(&self, mut ways: Vec<Way>) -> Vec<Way> {
        let mut seen = HashSet::with_capacity(ways.len());
        ways.retain_mut(|way| {
            while way.last.len() > JOINED {
                let part = way.last.remove(0);
                way.leave(part, |p| self.promise(p));
            }
            seen.insert(hash(&(way.hash, &way.last)))
        });
        if ways.len() > MAX_WAYS {
            ways.sort_by_cached_key(|way| {
                let last = way.last.iter().map(|p| self.promise(p));
                std::cmp::Reverse(last.fold(way.promise, add))
            });
            ways.truncate(MAX_WAYS);
        }
        ways
    }

    /// What `part` is worth, in the order of [`Reader::best`]: whether it's a
    /// kill or was a link, and how much of the message is known by it, is a
    /// ship or is a question.
    fn promise(&self, part: &Part) -> Promise {
        let text = self.part_text(part);
        if matches!(part.kinds[..], [Kind::Question(_)]) {
            return [0, 0, 0, 0, text.len()];
        }
        let counts = |kind: &Kind| match kind {
            Kind::Pilot(_) => {
                let pilot = self.pilot(text.strip_suffix('*').unwrap_or(&text));
                pilot.is_some_and(|p| p.activity != Activity::Dormant)
            }
            _ => true,
        };
        if !part.kinds.iter().any(counts) {
            return Promise::default();
        }
        let is_kill = matches!(part.kinds[..], [Kind::Kill { .. }]);
        let ship = if part.has_ship() { text.len() } else { 0 };
        [is_kill.into(), part.link.into(), text.len(), ship, 0]
    }

    /// Make one part of the last ones where they belong together.
    fn join(&self, way: &mut Vec<Part>) {
        self.join_kill(way);
        self.join_gate(way);
        self.join_movement(way);
        self.join_ship_count(way);
        self.find_count(way);
        let last = way.last_mut().expect("a part was just added");
        if let Some(question) = question(&self.part_text(last).to_lowercase()) {
            last.kinds = vec![Kind::Question(question)];
            last.link = false;
        }
        // Plain words are the same in one part or several: merging those
        // that no rule above looks at any more leaves fewer ways.
        if way.len() >= 4 {
            let settled = way.len() - 2;
            let mut merged: Vec<Part> = Vec::with_capacity(way.len());
            for (i, part) in way.drain(..).enumerate() {
                match merged.last_mut() {
                    Some(last) if i < settled && last.plain() && part.plain() => {
                        last.end = part.end;
                    }
                    _ => merged.push(part),
                }
            }
            *way = merged;
        }
    }

    /// "Kill: Some Pilot (Sabre)"
    fn join_kill(&self, way: &mut Vec<Part>) {
        let [.., kill, victim, ship] = &way[..] else {
            return;
        };
        if !matches!(self.word(kill), Some("Kill:" | "Abschuss:")) {
            return;
        }
        let ship_text = self.part_text(ship);
        let ship_text = ship_text.strip_suffix('*').unwrap_or(&ship_text);
        let Some(lost) = (ship_text.strip_prefix('(')).and_then(|s| s.strip_suffix(')')) else {
            return;
        };
        let name = self.part_text(victim);
        let kind = Kind::Kill {
            pilot: self.pilot(&name).map(|p| p.id),
            victim: name,
            ship: lost.to_string(),
        };
        self.replace(way, 3, kind);
    }

    /// Make one part, only `kind`, of the last `n`.
    fn replace(&self, way: &mut Vec<Part>, n: usize, kind: Kind) {
        let at = way.len() - n;
        let end = way[way.len() - 1].end;
        way.truncate(at + 1);
        way[at].end = end;
        way[at].kinds = vec![kind];
        way[at].link = false;
    }

    /// "HED-GP gate", "ansi HED-GP"
    fn join_gate(&self, way: &mut Vec<Part>) {
        let [.., a, b] = &way[..] else {
            return;
        };
        let (to, other) = match (a.system(), b.system()) {
            (Some(to), None) => (to, b),
            (None, Some(to)) => (to, a),
            _ => return,
        };
        let word = self.word(other).unwrap_or_default().to_lowercase();
        let ansiblex = match word.trim_end_matches([',', '.']) {
            "gate" => false,
            "ansiblex" | "ansi" => true,
            _ => return,
        };
        self.replace(way, 2, Kind::Gate { to, ansiblex });
    }

    /// "jumped HED-GP", "going to the HED-GP gate"
    fn join_movement(&self, way: &mut Vec<Part>) {
        let verb = |part: &Part| {
            let text = self.part_text(part).to_lowercase();
            let verb = text.strip_suffix(" to").unwrap_or(&text);
            matches!(verb, "going" | "jumped" | "jumping")
        };
        let gate = |part: &Part| {
            part.kinds.iter().find_map(|k| match k {
                Kind::Gate { to, .. } => Some(*to),
                _ => None,
            })
        };
        let at_end = way.last().is_some_and(|p| p.end == self.words.len());
        match &way[..] {
            [.., a, b] if verb(a) && gate(b).is_some() => {
                let to = gate(b).unwrap_or_default();
                self.replace(way, 2, Kind::Movement { to });
            }
            // "gate" may still come after the system.
            [.., a, b] if at_end && verb(a) && b.system().is_some() => {
                let to = b.system().unwrap_or_default();
                self.replace(way, 2, Kind::Movement { to });
            }
            [.., a, b, _] if verb(a) && b.system().is_some() => {
                let to = b.system().unwrap_or_default();
                let last = way.pop().expect("three parts");
                self.replace(way, 2, Kind::Movement { to });
                way.push(last);
            }
            _ => {}
        }
    }

    /// "3x Sabre", "2 sabres", "Sabre x3"
    fn join_ship_count(&self, way: &mut Vec<Part>) {
        let [.., a, b] = &way[..] else {
            return;
        };
        let number = |part, read: fn(&str) -> Option<u32>| self.word(part).and_then(read);
        let (n, ship) = if let Some(n) = b.has_ship().then(|| number(a, ship_count)).flatten() {
            (n, b)
        } else if let Some(n) = a.has_ship().then(|| number(b, times)).flatten() {
            (n, a)
        } else {
            return;
        };
        let mut joined = ship.clone();
        (joined.start, joined.end) = (a.start, b.end);
        for kind in &mut joined.kinds {
            if let Kind::Ship { count, .. } = kind {
                *count = n;
            }
        }
        way.truncate(way.len() - 2);
        way.push(joined);
    }

    fn find_count(&self, way: &mut [Part]) {
        let last = way.last_mut().expect("a part was just added");
        if let Some(count) = count(&self.part_text(last)) {
            last.kinds = vec![count];
            last.link = false;
        }
    }

    /// Plain talk, and things, are often some pilot's name as well: drop
    /// the pilots that are more likely that, again until none is.
    fn drop_unlikely_pilots(&self, way: &mut [Part]) {
        loop {
            let unlikely = |&i: &usize| way[i].has_pilot() && !self.is_likely_pilot(way, i);
            let drop: Vec<usize> = (0..way.len()).filter(unlikely).collect();
            if drop.is_empty() {
                return;
            }
            for i in drop {
                way[i].kinds.retain(|k| !matches!(k, Kind::Pilot(_)));
            }
        }
    }

    fn is_likely_pilot(&self, way: &[Part], i: usize) -> bool {
        let part = &way[i];
        let name = self.part_text(part);
        let name = name.strip_suffix('*').unwrap_or(&name);
        match self.pilot(name).map(|p| p.activity) {
            Some(Activity::Active) => return true,
            Some(Activity::Dormant) | None => return false,
            Some(Activity::Inactive) => {}
        }
        if eve_data::types().is_type_name(name) {
            return false;
        }
        let words = &self.words[part.start..part.end];
        if !words.iter().all(|w| is_word(w)) {
            return true;
        }
        let talk = |word: &str| word.chars().all(|c| c.is_lowercase() || "'?".contains(c));
        let next = way.get(i + 1).filter(|p| p.is_talk());
        let next = next.map(|p| self.words[p.start]);
        if words.iter().all(|w| is_lowercase(w)) {
            let last = i.checked_sub(1).map(|i| &way[i]).filter(|p| p.is_talk());
            let last = last.map(|p| self.words[p.end - 1]);
            // Between lowercase words, part of the sentence.
            return ![last, next]
                .into_iter()
                .flatten()
                .any(|w| talk(w) || w == "I");
        }
        // Only the first letter is a capital, and lowercase words come
        // after: the beginning of a sentence.
        let sentence = words.concat().chars().skip(1).all(char::is_lowercase);
        !(sentence && next.is_some_and(talk))
    }

    /// Settle what each part is, with the rest of the message in view.
    fn settle(&self, way: Vec<Part>) -> Vec<Settled> {
        let systems = way.iter().filter(|p| p.system().is_some()).count();
        let mut settled: Vec<Settled> = Vec::with_capacity(way.len());
        for part in way {
            let find = |f: fn(&Kind) -> bool| part.kinds.iter().find(|k| f(k)).cloned();
            let kind = match part.system() {
                // A ship's name that's a system's too: a message has one
                // system, most often.
                Some(_) if part.has_ship() && systems > 1 => {
                    find(|k| matches!(k, Kind::Ship { .. }))
                }
                Some(i) if part.has_pilot() && !part.has_ship() && !self.in_regions(i) => {
                    find(|k| matches!(k, Kind::Pilot(_)))
                }
                Some(i) => Some(Kind::System(i)),
                None => part.kinds.first().cloned(),
            };
            match settled.last_mut() {
                Some(last) if last.kind.is_none() && kind.is_none() => last.end = part.end,
                _ => settled.push(Settled {
                    start: part.start,
                    end: part.end,
                    link: part.link && kind.is_some(),
                    kind,
                }),
            }
        }
        settled
    }

    fn in_regions(&self, system: usize) -> bool {
        let universe = eve_data::universe();
        let region = universe.region(universe.systems[system].region);
        region.is_some_and(|r| self.regions.contains(&r.name))
    }

    /// The best way to read the message: each rule keeps those that do
    /// best by it, and leaves the rest to the next.
    fn best(&self, mut ways: Vec<Vec<Settled>>) -> Vec<Settled> {
        // The same message always reads the same.
        ways.sort_by_cached_key(|way| way.iter().map(|t| (t.start, t.end)).collect::<Vec<_>>());
        let len = |t: &Settled| self.text(t.start, t.end).len();
        let sum = |way: &[Settled], f: fn(&Settled) -> bool| -> usize {
            way.iter().filter(|t| f(t)).map(len).sum()
        };
        let known = |t: &Settled| t.kind.is_some();
        let is_pilot = |t: &Settled| matches!(t.kind, Some(Kind::Pilot(_)));
        let is_ship = |t: &Settled| matches!(t.kind, Some(Kind::Ship { .. }));
        let is_question = |t: &Settled| matches!(t.kind, Some(Kind::Question(_)));
        let has_counted_ship = |way: &[Settled]| {
            let counts = |t: &Settled| matches!(t.kind, Some(Kind::Count { .. }));
            way.windows(2).any(|w| counts(&w[0]) && is_ship(&w[1]))
        };
        let count = |way: &[Settled], f: fn(&Settled) -> bool| way.iter().filter(|t| f(t)).count();

        keep(&mut ways, |w| {
            count(w, |t| matches!(t.kind, Some(Kind::Kill { .. })))
        });
        keep(&mut ways, |w| count(w, |t| t.link));
        // As much of the message as possible means something.
        keep(&mut ways, |w| sum(w, known) - sum(w, is_question));
        // "Navy Hookbill" rather than the Hookbill after Navy.
        keep(&mut ways, |w| sum(w, is_ship));
        // "Drake Navy" "Sabre" rather than "Drake" "Navy Sabre".
        keep(&mut ways, |w| -> usize {
            let navy = |t: &Settled| {
                let words = &self.words[t.start..t.end];
                let at = words.iter().position(|w| w.eq_ignore_ascii_case("navy"));
                at.map_or(0, |i| i + 1)
            };
            w.iter().filter(|t| is_ship(t)).map(navy).sum()
        });
        keep(&mut ways, |w| w.last().is_some_and(known));
        keep(&mut ways, |w| {
            count(w, |t| matches!(t.kind, Some(Kind::Keyword(_))))
        });
        keep(&mut ways, |w| !w.iter().any(is_pilot));
        keep(&mut ways, has_counted_ship);
        keep(&mut ways, |w| {
            1 == count(w, |t| {
                matches!(t.kind, Some(Kind::Count { more: true, .. }))
            })
        });
        // Not one that leaves as plain text what another recognised.
        let recognised: HashSet<String> = (ways.iter().flatten())
            .filter(|t| known(t))
            .map(|t| self.text(t.start, t.end))
            .collect();
        keep(&mut ways, |w| {
            !w.iter().filter(|t| !known(t)).any(|t| {
                let text = self.text(t.start, t.end);
                recognised.iter().any(|r| text.contains(r.as_str()))
            })
        });
        keep(&mut ways, |w| sum(w, is_pilot));
        keep(&mut ways, |w| sum(w, is_question));
        keep(&mut ways, |w| {
            0 < count(w, |t| matches!(t.kind, Some(Kind::System(_))))
        });
        // "Sabre Sabre" is two of them.
        keep(&mut ways, |w| count(w, known));
        ways.swap_remove(0)
    }
}

/// Keep the ways that score highest.
fn keep<S: Ord>(ways: &mut Vec<Vec<Settled>>, score: impl Fn(&[Settled]) -> S) {
    if ways.len() < 2 {
        return;
    }
    let scores: Vec<S> = ways.iter().map(|w| score(w)).collect();
    let best = scores.iter().max();
    let mut best = scores.iter().map(|s| Some(s) == best);
    ways.retain(|_| best.next().unwrap_or(true));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{types, universe};

    /// Who has a name here, and how active they are.
    fn names() -> Names {
        use Activity::*;
        [
            ("Ana Prime", Active),
            ("Bob", Active),
            ("Moon Child", Inactive),
            ("Going", Inactive),
            ("Two", Inactive),
            ("The Camp", Inactive),
            ("jumped", Inactive),
            ("Sabre", Inactive),
            ("Drake Navy", Dormant),
            ("HED", Inactive),
            ("Zo'e de-Lune Xqz", Inactive),
            ("at gate", Dormant),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (name, activity))| {
            let (id, name) = (i as u64 + 1, name.to_string());
            let pilot = Pilot {
                id,
                name: name.clone(),
                activity,
            };
            (name, Some(pilot))
        })
        .collect()
    }

    /// A message as read: its words, with what's known of them.
    fn said(text: &str) -> String {
        let tokens = read(text, &["Catch".into()], &names());
        let system = |i: usize| universe().systems[i].name.as_str();
        let show = |t: &Token| {
            let text = &t.text;
            Some(match t.kind.as_ref()? {
                Kind::System(i) => format!("[{}]", system(*i)),
                Kind::Pilot(_) => format!("<{text}>"),
                Kind::Ship { ship, count } => {
                    format!("{{{count} {}}}", types().get(*ship).unwrap().name)
                }
                Kind::Keyword(k) => format!("{k:?}"),
                Kind::Count { count, more } => format!("{}{count}", if *more { "+" } else { "=" }),
                Kind::Question(q) => format!("{q:?}?"),
                Kind::Kill { victim, ship, .. } => format!("Kill({victim}, {ship})"),
                Kind::Url => "Url".into(),
                Kind::DScan { link, .. } => format!("Scan({})", link.url()),
                Kind::Gate { to, ansiblex } => {
                    format!(
                        "{}({})",
                        if *ansiblex { "Ansi" } else { "Gate" },
                        system(*to)
                    )
                }
                Kind::Movement { to } => format!("To({})", system(*to)),
            })
        };
        let words: Vec<String> = tokens
            .iter()
            .map(|t| show(t).unwrap_or_else(|| t.text.trim().to_string()))
            .filter(|t| !t.is_empty())
            .collect();
        words.join(" ")
    }

    #[test]
    fn reads_intel() {
        for (text, read) in [
            ("HED-GP  clr", "[HED-GP] Clear"),
            ("hed nv", "[HED-GP] NoVisual"),
            (
                "HED-GP  Ana Prime  Sabre*",
                "[HED-GP] <Ana Prime> {1 Sabre}",
            ),
            ("Ana Prime HED sabre", "<Ana Prime> [HED-GP] {1 Sabre}"),
            ("Ana Prime  Bob  +3 HED-GP", "<Ana Prime> <Bob> +3 [HED-GP]"),
            ("3x Sabre HED-GP", "{3 Sabre} [HED-GP]"),
            ("2 sabres on HED-GP gate", "{2 Sabre} on Gate(HED-GP)"),
            ("kiki x2 hed", "{2 Kikimora} [HED-GP]"),
            ("Sabre* *2 Loki*", "{2 Sabre} {1 Loki}"),
            (
                "drake navy and navy drake",
                "{1 Drake Navy Issue} and {1 Drake Navy Issue}",
            ),
            ("12 hostiles 36N-HZ", "=12 [36N-HZ]"),
            ("HED-GP  1 hostile", "[HED-GP] =1"),
            ("HED-GP  120 hostiles", "[HED-GP] =120"),
            ("HED-GP  Bob  +120", "[HED-GP] <Bob> +120"),
            ("HED-GP  2 on grid", "[HED-GP] 2 on grid"),
            ("36n 10+", "[36N-HZ] +10"),
            ("gate camp hed, bubbles", "GateCamp [HED-GP] Bubbles"),
            ("Bob jumped HED-GP", "<Bob> To(HED-GP)"),
            ("Bob going to HED-GP gate", "<Bob> To(HED-GP)"),
            ("Bob took the ansi HED-GP", "<Bob> took the Ansi(HED-GP)"),
            ("HED-GP  status?", "[HED-GP] Status?"),
            ("clr?", "Status?"),
            ("loc ?", "Location?"),
            (
                "Kill: Zo'e de-Lune Xqz (Sabre) in HED-GP",
                "Kill(Zo'e de-Lune Xqz, Sabre) in [HED-GP]",
            ),
            ("https://example.com/a HED-GP", "Url [HED-GP]"),
            (
                "HED-GP https://dscan.info/v/0123456789ab",
                "[HED-GP] Scan(https://dscan.info/v/0123456789ab)",
            ),
            ("J105934 wh", "[J105934] Wormhole"),
            ("HED-GP  wh closed", "[HED-GP] WormholeClosed"),
            ("wh in HED-GP rolled", "WormholeClosed in [HED-GP] rolled"),
            ("no wh in HED-GP", "WormholeClosed in [HED-GP]"),
            ("we rolled the wh HED-GP", "we WormholeClosed [HED-GP]"),
            (
                "HED-GP wh is gone, thanks",
                "[HED-GP] WormholeClosed thanks",
            ),
            // Still there, or nobody knows.
            ("HED-GP wh not closed", "[HED-GP] Wormhole not closed"),
            ("HED-GP wh closing soon", "[HED-GP] Wormhole closing soon"),
            ("HED-GP wh closed?", "[HED-GP] Wormhole closed?"),
            ("HED-GP wh, Bob gone", "[HED-GP] Wormhole <Bob> gone"),
            ("HED-GP wh to 36N-HZ", "[HED-GP] Wormhole to [36N-HZ]"),
            // Who's from one isn't one.
            ("HED-GP wh guys on gate", "[HED-GP] wh guys on gate"),
            ("HED-GP they are a wh corp", "[HED-GP] they are a wh corp"),
            ("HED-GP wh?", "[HED-GP] wh?"),
            ("сlr hed", "Clear [HED-GP]"),
            ("HED-GP*  Bob (剑齿虎级)", "[HED-GP] <Bob> {1 Sabre}"),
        ] {
            assert_eq!(said(text), read, "{text}");
        }
    }

    #[test]
    fn plain_talk_stays_plain() {
        for text in [
            "Two of them went that way",
            "he jumped out already",
            "ok",
            "o7",
            "thanks for the fleet everyone",
        ] {
            assert_eq!(said(text), text);
        }
        // The name of an item, and of a pilot nobody has seen for long.
        assert_eq!(said("HED-GP at gate"), "[HED-GP] at gate");
        // But a name of plain words is one when linked or written so.
        assert_eq!(said("Moon Child  HED-GP"), "<Moon Child> [HED-GP]");
    }

    #[test]
    fn long_lists_are_read_to_the_end() {
        let pairs = [
            ("Ana Prime", "<Ana Prime>"),
            ("Stabber Fleet Issue", "{1 Stabber Fleet Issue}"),
            ("Zo'e de-Lune Xqz", "<Zo'e de-Lune Xqz>"),
            ("Sabre", "{1 Sabre}"),
        ];
        for space in ["  ", " "] {
            let all = || (0..40).map(|i| pairs[i % pairs.len()]);
            let text: Vec<&str> = all().map(|(text, _)| text).collect();
            let read: Vec<&str> = all().map(|(_, read)| read).collect();
            let text = format!("HED-GP{space}{}{space}+7", text.join(space));
            assert_eq!(said(&text), format!("[HED-GP] {} +7", read.join(" ")));
        }
        // No chat message has so many words.
        let long = "HED ".repeat(MOST_WORDS);
        let tokens = read(&long, &["Catch".into()], &names());
        assert_eq!((tokens.len(), &tokens[0].text), (1, &long));
    }

    #[test]
    fn every_word_is_kept() {
        for text in [
            "",
            " ",
            "a  b",
            "HED-GP  ",
            "  x",
            "Ana Prime   Bob",
            "so no  wh",
            "a wh guys b",
            "wh  closed  x",
        ] {
            let tokens = read(text, &[], &names());
            let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
            assert_eq!(words.join(" "), text);
        }
    }

    #[test]
    fn asks_about_few_names() {
        let names = possible_names("Ana Prime  is at the gate in HED-GP");
        assert!(names.contains(&"Ana Prime".to_string()));
        assert!(names.contains(&"HED-GP".to_string()));
        assert!(!names.contains(&"gate".to_string()));
        assert!(!names.contains(&"at the gate".to_string()));
        // Across the end of a link there's no name.
        assert!(!names.iter().any(|n| n.contains("Prime is")));
        assert_eq!(
            possible_names("the camp  "),
            ["the", "the camp", "camp"][1..]
        );
    }

    /// `DOPAMISK_TEST_LOGS=<Chatlogs> DOPAMISK_TEST_INTEL=<how the channels'
    /// names start> cargo test real_intel -- --ignored --nocapture`
    #[test]
    #[ignore = "reads this computer's chat logs and asks EVE's servers"]
    fn real_intel() {
        let logs = std::env::var("DOPAMISK_TEST_LOGS").unwrap();
        let start = std::env::var("DOPAMISK_TEST_INTEL").unwrap();
        let mut messages = super::super::chat_log::ChatLogs::new(logs.into()).poll(0, i64::MAX);
        messages.retain(|m| m.channel.starts_with(&start));
        let mut asked: Vec<String> = Vec::new();
        for m in &messages {
            asked.extend(possible_names(&m.text));
        }
        asked.sort();
        asked.dedup();
        let names = crate::eve_api::Api::shared().pilots(&asked);
        println!("{} messages, {} names asked", messages.len(), asked.len());
        let (mut plain, mut slowest) = (0, (0., String::new()));
        let began = std::time::Instant::now();
        for m in &messages {
            let at = std::time::Instant::now();
            let tokens = read(&m.text, &[], &names);
            let ms = at.elapsed().as_secs_f64() * 1000.;
            if ms > slowest.0 {
                slowest = (ms, m.text.clone());
            }
            plain += usize::from(tokens.iter().all(|t| t.kind.is_none()));
            let show = |t: &Token| match &t.kind {
                Some(kind) => format!(
                    "<{}|{}>",
                    t.text,
                    format!("{kind:?}").split(' ').next().unwrap()
                ),
                None => t.text.clone(),
            };
            println!(
                "  {}",
                tokens.iter().map(show).collect::<Vec<_>>().join(" ")
            );
        }
        println!(
            "{plain} all plain, {:?} in all, slowest {slowest:?}",
            began.elapsed()
        );
    }
}
