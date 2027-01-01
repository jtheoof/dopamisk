//! Who's there: the names in Local and in the overview, read from the
//! watchers' pictures of them.
//!
//! The count's alert never waits for this, nor depends on it. Once it's
//! out, the pictures it's from and those of the next two seconds, when new
//! flags have stopped blinking, go to a thread of their own ([`Feed`]),
//! which reads them, asks EVE who they are and says what it found out as a
//! [`Report`], and again when there's more.
//!
//! - `letters` reads a line of the client's text.
//! - `rows` knows where the names are, and the ships.
//! - `find` tells who they are, and who of them is new.
//! - `nothing` isn't about who: it tells the count that a list is empty. Nor
//!   is `rats`, which tells it how many of a list are rats.

mod find;
pub mod letters;
pub mod nothing;
pub mod rats;
pub mod rows;

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use image::RgbImage;

use super::detect::Flag;
use super::{lock, Shared, Watch};
use crate::eve_data;
use crate::eve_login::Logins;
use crate::eve_settings::accounts::Accounts;
use crate::notify::Urgency;
use find::{Eve, Finder};
use letters::Letters;
use rows::Entry;

/// How long pictures are read after an alert.
const READ_FOR: Duration = Duration::from_millis(2200);
/// How long after that the last of them may take to come.
const LATE: Duration = Duration::from_millis(500);
/// Pictures waiting to be read; what comes on top of them isn't.
const WAITING: usize = 24;
/// Pictures that waited for this long are about what's past.
const PAST: Duration = Duration::from_secs(20);
/// How long to say that EVE didn't answer.
const SILENCE: Duration = Duration::from_secs(5 * 60);
/// Names read in one picture of Local, from the top.
const MOST_LOCAL: usize = 60;

/// How it's known that it's them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sure {
    /// There's a pilot of that very name.
    Name,
    /// And they fly for who it says next to it.
    Tickers,
    /// The name was cut, and theirs is the only one in Local it can be.
    Local,
}

/// Somebody seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    /// Their ID, and their name as EVE has it.
    pub pilot: u64,
    pub name: String,
    /// What they're in, when it's the overview.
    pub ship: Option<u32>,
    pub sure: Sure,
    /// They weren't there at the alert before.
    pub is_new: bool,
}

/// What an alert of the count was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// They're numbered as they come.
    pub alert: u64,
    pub watch: Watch,
    /// The system, or the character who saw it if that isn't known.
    pub place: String,
    pub known_system: bool,
    /// Who saw it.
    pub seen_by: String,
    /// In Unix time.
    pub time: i64,
    /// How many it told of: hostiles, or entries of any kind...
    pub count: u32,
    /// ...and in words: "3 hostiles", "2 entries on Combat".
    pub what: String,
    /// How many of them are known to be rats.
    pub rats: u32,
    /// Who they are is to be looked up. Without, only what was read is said,
    /// and nobody is asked.
    pub names: bool,
    /// What the player asked to be told, a sentence each.
    pub because: Vec<String>,
    /// Others were there already: it's still the same threat.
    pub grows: bool,
    /// The alerts were resting: only the Feed is told.
    pub held_back: bool,
    /// It's to be shown on a card.
    pub card: bool,
    /// The desktop was told as well.
    pub desktop: bool,
    /// For the desktop, if it has to be told in place of a card.
    pub urgency: Urgency,
}

/// What alerts are told apart by: who watched, and where. Each character
/// has its own grid, which is named by it; a system has one Local.
pub type About = (Watch, String, Option<String>);

impl Told {
    pub fn about(&self) -> About {
        let by = (self.watch == Watch::Grid).then(|| self.seen_by.clone());
        (self.watch, self.place.clone(), by)
    }

    /// The system, by its EVE ID.
    pub fn system(&self) -> Option<u32> {
        let universe = eve_data::universe();
        let found = self.known_system.then(|| universe.find(&self.place))?;
        Some(universe.systems[found?].id)
    }
}

/// What there is to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// An alert went off, with the count.
    Counted(Told),
    /// Who it was about, as far as it's known by now.
    Found(Report),
}

/// What's known by now of who an alert was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub told: Told,
    /// Those who are new first.
    pub seen: Vec<Sighting>,
    /// Ships whose pilot isn't known.
    pub ships: Vec<u32>,
    /// How many more pilots there are, those of `ships` included.
    pub others: u32,
    /// How many rats there are as well.
    pub rats: u32,
    /// Nothing comes after it.
    pub is_last: bool,
}

/// Why names can't be read, as far as it's known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    NoFont,
    /// The flags aren't as big as at 100%.
    Scale,
    /// There was nothing to read where the names should be.
    Nothing,
    NoAnswer,
}

impl Trouble {
    pub fn describe(self, watch: Watch) -> &'static str {
        match (self, watch) {
            (Trouble::NoFont, _) => {
                "Names can't be read: EVE's font wasn't found on this computer."
            }
            (Trouble::Scale, _) => {
                "The last names couldn't be read: EVE's UI Scaling has to be at 100%, on a \
                 screen that isn't scaled."
            }
            (Trouble::Nothing, Watch::Local) => {
                "The last names couldn't be read. The region has to hold them whole, next to \
                 their flags, in Local's compact list, with EVE's UI Scaling at 100%."
            }
            (Trouble::Nothing, Watch::Grid) => {
                "The last names couldn't be read. The region has to hold the overview's Name \
                 and Type columns, with EVE's UI Scaling at 100%."
            }
            (Trouble::NoAnswer, _) => {
                "EVE didn't say who the last ones were: it's busy or offline."
            }
        }
    }
}

/// Why each watcher's last names couldn't be read, and since when.
#[derive(Default)]
pub struct Troubles(Mutex<HashMap<Watch, (Instant, Trouble)>>);

impl Troubles {
    pub fn get(&self, watch: Watch) -> Option<Trouble> {
        let (since, trouble) = *lock(&self.0).get(&watch)?;
        let is_over = trouble == Trouble::NoAnswer && since.elapsed() > SILENCE;
        (!is_over).then_some(trouble)
    }

    fn set(&self, watch: Watch, trouble: Option<Trouble>) {
        let mut all = lock(&self.0);
        match trouble {
            Some(trouble) => all.insert(watch, (Instant::now(), trouble)),
            None => all.remove(&watch),
        };
    }

    /// Something was changed that may have ended it.
    pub fn forget(&self, watch: Watch) {
        lock(&self.0).retain(|w, (_, t)| *w != watch || *t == Trouble::NoFont);
    }
}

/// Where the news goes. Nobody is asked about while nobody listens.
static LISTENER: Mutex<Option<UnboundedSender<News>>> = Mutex::new(None);
/// Held by each test that listens or has the scanner alert: there's one
/// listener for all.
#[cfg(test)]
pub static ONE_TEST: Mutex<()> = Mutex::new(());
/// The listener can show cards.
static CARDS: AtomicBool = AtomicBool::new(false);
/// My characters, in lowercase. Nobody is asked about before they're known.
static MINE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Get the news, in place of who did before.
pub fn listen() -> UnboundedReceiver<News> {
    let (send, receive) = unbounded();
    *lock(&LISTENER) = Some(send);
    receive
}

/// Whether cards can be shown on this desktop, as known by now.
pub fn can_show(cards: bool) {
    CARDS.store(cards, Ordering::Relaxed);
}

/// Whether cards are shown.
pub fn has_cards() -> bool {
    let listens = |l: &UnboundedSender<News>| !l.is_closed();
    CARDS.load(Ordering::Relaxed) && lock(&LISTENER).as_ref().is_some_and(listens)
}

/// Tell the listener. It doesn't wait for it.
pub fn tell(news: News) {
    if let Some(listener) = &*lock(&LISTENER) {
        let _ = listener.unbounded_send(news);
    }
}

/// These are my characters: they're never looked up.
pub fn set_mine(names: &HashSet<String>) {
    *lock(&MINE) = Some(names.iter().map(|n| n.to_lowercase()).collect());
}

/// All that's known to be mine, in lowercase, as of now: it may have changed
/// since the panel said. None if it can't be told.
fn mine() -> Option<HashSet<String>> {
    let mut mine = lock(&MINE).clone()?;
    let accounts = Accounts::load();
    let accounts = accounts.map_err(|e| eprintln!("Threats: names aren't looked up: {e}"));
    let on_them = accounts.ok()?.list.into_iter().flat_map(|a| a.characters);
    mine.extend(on_them.map(|c| c.to_lowercase()));
    let known = Logins::shared().known();
    mine.extend(known.logins().iter().map(|l| l.name.to_lowercase()));
    Some(mine)
}

/// A picture to read.
struct Look {
    told: Arc<Told>,
    at: Instant,
    picture: RgbImage,
    /// The flags, or the entries of the overview.
    rows: Vec<Flag>,
    /// The characters played on this computer: mine too.
    clients: Vec<String>,
}

/// An alert whose next pictures are read too.
struct Open {
    told: Arc<Told>,
    /// Whose pictures.
    of: Vec<String>,
    until: Instant,
}

/// The scanner's side: it hands over pictures, and never waits.
#[derive(Default)]
pub struct Feed {
    looks: Option<SyncSender<Look>>,
    open: Vec<Open>,
}

impl Feed {
    /// Have the reader ready before it's needed, which also tells whether
    /// it can read at all.
    pub fn start(&mut self, shared: &Arc<Shared>) {
        if self.looks.is_some() {
            return;
        }
        let (send, receive) = sync_channel(WAITING);
        let shared = Arc::clone(shared);
        let thread = std::thread::Builder::new().name("who".into());
        match thread.spawn(move || run(&receive, &shared)) {
            Ok(_) => self.looks = Some(send),
            Err(e) => eprintln!("Threats: can't read names: {e}"),
        }
    }

    /// An alert went out, about what's in `picture`; more pictures are to
    /// come from the characters `of`.
    pub fn alerted(
        &mut self,
        told: Told,
        of: Vec<String>,
        seen: Option<(&RgbImage, &[Flag])>,
        clients: Vec<String>,
    ) {
        let told = Arc::new(told);
        self.open.retain(|o| o.told.about() != told.about());
        if let Some((picture, rows)) = seen {
            self.hand_over(&told, picture, rows, clients);
        }
        let until = Instant::now() + READ_FOR;
        self.open.push(Open { told, of, until });
    }

    /// Whether the next picture of `character` is to be read.
    pub fn is_open(&mut self, watch: Watch, character: &str) -> bool {
        let now = Instant::now();
        self.open.retain(|o| o.until > now);
        self.find(watch, character).is_some()
    }

    fn find(&self, watch: Watch, character: &str) -> Option<&Open> {
        let mut open = self.open.iter();
        open.find(|o| o.told.watch == watch && o.of.iter().any(|c| c == character))
    }

    /// Another picture of `character`.
    pub fn saw(
        &self,
        watch: Watch,
        character: &str,
        picture: &RgbImage,
        rows: &[Flag],
        clients: Vec<String>,
    ) {
        if let Some(open) = self.find(watch, character) {
            self.hand_over(&open.told, picture, rows, clients);
        }
    }

    fn hand_over(&self, told: &Arc<Told>, picture: &RgbImage, rows: &[Flag], clients: Vec<String>) {
        let Some(looks) = self.looks.as_ref().filter(|_| !rows.is_empty()) else {
            return;
        };
        // With too many waiting, or the reader gone, it's left out.
        let _ = looks.try_send(Look {
            told: Arc::clone(told),
            at: Instant::now(),
            picture: picture.clone(),
            rows: rows.to_vec(),
            clients,
        });
    }
}

/// The file of the font the client writes with.
pub fn font() -> anyhow::Result<Vec<u8>> {
    let path = crate::eve_fonts::resolve("evesansneue-regular")?;
    Ok(std::fs::read(path)?)
}

/// The letters of Local's names, and those of the overview.
struct Fonts {
    local: Letters,
    grid: Letters,
}

impl Fonts {
    /// None, too, for a file that's no font.
    fn load() -> Option<Fonts> {
        catch_unwind(Fonts::read).ok().flatten()
    }

    fn read() -> Option<Fonts> {
        let font = font().map_err(|e| eprintln!("Threats: can't read names: {e:#}"));
        Fonts::of(&font.ok()?)
    }

    fn of(font: &[u8]) -> Option<Fonts> {
        Some(Fonts {
            local: Letters::new(font, rows::SIZE, letters::PILOT)?,
            grid: Letters::new(font, rows::SIZE, letters::ANY)?,
        })
    }
}

/// What was read in a picture.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Read {
    pilots: Vec<rows::Flying>,
    /// Hostiles, or entries, that couldn't be read or were too many to.
    unread: u32,
    /// Entries that aren't pilots, and those of them that are rats.
    others: u32,
    rats: u32,
    trouble: Option<Trouble>,
}

fn read(look: &Look, fonts: &Fonts) -> Read {
    let (picture, all) = (&look.picture, &look.rows);
    let mut read = Read::default();
    match look.told.watch {
        Watch::Local => {
            let is_size =
                |f: &&Flag| rows::FLAG.contains(&f.width) && rows::FLAG.contains(&f.height);
            if all.iter().filter(is_size).count() * 2 < all.len() {
                read.trouble = Some(Trouble::Scale);
                return read;
            }
            for flag in all.iter().take(MOST_LOCAL) {
                let name = rows::in_local(picture, flag, &fonts.local);
                read.pilots.extend(name.map(|name| rows::Flying {
                    ship: None,
                    name: Some(name),
                    tickers: Vec::new(),
                }));
            }
        }
        Watch::Grid => {
            for entry in rows::on_grid(picture, all, &fonts.grid, eve_data::types()) {
                match entry {
                    Entry::Pilot(flying) => read.pilots.push(flying),
                    Entry::Rat => (read.others, read.rats) = (read.others + 1, read.rats + 1),
                    Entry::Other => read.others += 1,
                    Entry::Unread => {}
                }
            }
        }
    }
    read.unread = all.len() as u32 - read.pilots.len() as u32 - read.others;
    if read.pilots.is_empty() && read.others == 0 {
        read.trouble = Some(Trouble::Nothing);
    }
    read
}

fn run(looks: &Receiver<Look>, shared: &Shared) {
    let mut fonts = Fonts::load();
    let say = |watch, trouble| shared.unnamed.set(watch, trouble);
    if fonts.is_none() {
        say(Watch::Local, Some(Trouble::NoFont));
        say(Watch::Grid, Some(Trouble::NoFont));
    }
    let eve = find::Online;
    let mut finder = Finder::default();
    loop {
        let look = match finder.next_end() {
            None => looks.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(end) => looks.recv_timeout(end.saturating_duration_since(Instant::now())),
        };
        let mut new = match look {
            Ok(look) => vec![look],
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        new.extend(looks.try_iter());
        if fonts.is_none() && !new.is_empty() {
            // EVE may have been installed since.
            fonts = Fonts::load();
        }
        // A bug in here must only cost the names.
        let done = catch_unwind(AssertUnwindSafe(|| match &fonts {
            Some(fonts) => {
                // Not once it was turned off.
                let wanted = |watch| shared.reads(watch);
                new.retain(|l| wanted(l.told.watch) && l.at.elapsed() < PAST);
                finder.only(wanted);
                match new.is_empty() {
                    true => work(&mut finder, &new, None, fonts, &eve),
                    false => work(&mut finder, &new, mine(), fonts, &eve),
                }
            }
            None => Vec::new(),
        }));
        match done {
            Ok(said) => said.into_iter().for_each(|(w, t)| say(w, t)),
            Err(_) => {
                eprintln!("Threats: reading names failed; the alerts go on without");
                finder = Finder::default();
            }
        }
    }
}

/// Read the pictures that came, and tell what's found out. Once none come
/// for an alert that's over, say for its watcher what went wrong, if
/// anything.
fn work(
    finder: &mut Finder,
    new: &[Look],
    mine: Option<HashSet<String>>,
    fonts: &Fonts,
    eve: &dyn Eve,
) -> Vec<(Watch, Option<Trouble>)> {
    if (lock(&LISTENER).as_ref()).is_none_or(UnboundedSender::is_closed) {
        *finder = Finder::default();
        return Vec::new();
    }
    let send = |report| tell(News::Found(report));
    if new.is_empty() {
        let now = Instant::now();
        finder.reports(Some(now)).into_iter().for_each(send);
        return finder.end(now);
    }
    let Some(mine) = mine else {
        return Vec::new();
    };
    for (i, look) in new.iter().enumerate() {
        // Only for the last alert about a place, and only the last picture
        // of the overview; in Local, flags that blink are out of some.
        let better = |l: &Look| {
            l.told.alert > look.told.alert
                || (l.told.alert == look.told.alert && look.told.watch == Watch::Grid)
        };
        let about = look.told.about();
        let later = &new[i + 1..];
        if !later.iter().any(|l| better(l) && l.told.about() == about) {
            let mut mine = mine.clone();
            mine.extend(look.clients.iter().map(|c| c.to_lowercase()));
            finder.saw(&look.told, &read(look, fonts), mine, look.at);
        }
    }
    // The ships at once; the names once EVE has answered.
    finder.reports(None).into_iter().for_each(send);
    finder.ask(eve);
    finder.reports(None).into_iter().for_each(send);
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::letters::tests::FONT;
    use super::*;

    fn told(watch: Watch, place: &str) -> Told {
        Told {
            alert: 0,
            watch,
            place: place.into(),
            known_system: true,
            seen_by: "Mia".into(),
            time: 100,
            count: 2,
            what: "2 hostiles".into(),
            rats: 0,
            names: true,
            because: Vec::new(),
            grows: false,
            held_back: false,
            card: true,
            desktop: false,
            urgency: Urgency::Critical,
        }
    }

    fn flag(side: u32, i: u32) -> Flag {
        Flag {
            x: 6,
            y: 8 + 17 * i,
            width: side,
            height: side,
        }
    }

    #[test]
    fn pictures_are_handed_over_only_after_an_alert_and_never_waited_for() {
        let (send, looks) = sync_channel(2);
        let mut feed = Feed {
            looks: Some(send),
            ..Feed::default()
        };
        let picture = RgbImage::new(40, 40);
        let rows = [flag(12, 0)];
        let saw = |feed: &Feed, who: &str, rows: &[Flag]| {
            feed.saw(Watch::Local, who, &picture, rows, Vec::new());
        };
        saw(&feed, "Mia", &rows);
        assert!(looks.try_recv().is_err() && !feed.is_open(Watch::Local, "Mia"));
        let (of, seen) = (vec!["Mia".to_string()], Some((&picture, &rows[..])));
        let numbered = |alert| Told {
            alert,
            ..told(Watch::Local, "Jita")
        };
        feed.alerted(numbered(1), of.clone(), seen, Vec::new());
        assert!(feed.is_open(Watch::Local, "Mia"));
        assert!(!feed.is_open(Watch::Grid, "Mia") && !feed.is_open(Watch::Local, "Ana"));
        saw(&feed, "Ana", &rows);
        saw(&feed, "Mia", &[]);
        saw(&feed, "Mia", &rows);
        // Full: left out.
        saw(&feed, "Mia", &rows);
        assert_eq!(
            looks.try_iter().map(|l| l.told.alert).collect::<Vec<_>>(),
            [1, 1]
        );
        // Another alert about the place takes over.
        feed.alerted(numbered(2), of, None, Vec::new());
        saw(&feed, "Mia", &rows);
        assert_eq!(looks.recv().unwrap().told.alert, 2);
        // The reader is gone.
        drop(looks);
        saw(&feed, "Mia", &rows);
    }

    #[test]
    fn says_why_there_are_no_names() {
        let fonts = Fonts::of(FONT).unwrap();
        let look = |watch, side| Look {
            told: Arc::new(told(watch, "Jita")),
            at: Instant::now(),
            picture: RgbImage::new(200, 60),
            rows: vec![flag(side, 0), flag(side, 1)],
            clients: Vec::new(),
        };
        let trouble = |watch, side| read(&look(watch, side), &fonts).trouble;
        assert_eq!(trouble(Watch::Local, 18), Some(Trouble::Scale));
        assert_eq!(trouble(Watch::Local, 12), Some(Trouble::Nothing));
        assert_eq!(trouble(Watch::Grid, 12), Some(Trouble::Nothing));
        assert_eq!(read(&look(Watch::Local, 12), &fonts).unread, 2);
    }

    /// Says who a name is, after a while.
    struct Slow;

    impl Eve for Slow {
        fn pilots(&self, names: &[String]) -> HashMap<String, Option<(u64, String)>> {
            let id = |n: &String| Some((n.len() as u64, n.clone()));
            names.iter().map(|n| (n.clone(), id(n))).collect()
        }

        fn tickers(&self, _: &[u64]) -> HashMap<u64, Vec<String>> {
            HashMap::new()
        }
    }

    #[test]
    fn a_slow_answer_tells_of_an_alert_once() {
        let _one = lock(&ONE_TEST);
        let mut reports = listen();
        let mut next = || match reports.try_recv().ok()? {
            News::Found(report) => Some(report),
            counted => panic!("{counted:?}"),
        };
        let fonts = Fonts::of(FONT).unwrap();
        let alert = Arc::new(told(Watch::Local, "Jita"));
        let look = |name: &str| {
            let mut picture = RgbImage::from_pixel(240, 40, image::Rgb([20, 24, 30]));
            fonts.local.draw_on(&mut picture, name, (22, 20), 0.745);
            Look {
                told: Arc::clone(&alert),
                // It's over by the time it's read.
                at: Instant::now() - READ_FOR - LATE,
                picture,
                rows: vec![flag(12, 0)],
                clients: vec!["Mia Testpilot".into()],
            }
        };
        let mine = || Some(HashSet::from(["ana testpilot".to_string()]));
        let mut finder = Finder::default();
        let mut work = |looks: &[Look]| super::work(&mut finder, looks, mine(), &fonts, &Slow);
        assert_eq!(work(&[look("Jane Example")]), []);
        let first = next().unwrap();
        assert!(first.seen[0].is_new && !first.is_last);
        // What waited meanwhile adds to it, but for who is mine.
        work(&[
            look("Nobody Example"),
            look("Mia Testpilot"),
            look("Ana Testpilot"),
        ]);
        let second = next().unwrap();
        assert_eq!(second.seen.len(), 2);
        assert!(second.seen.iter().all(|s| s.is_new) && !second.is_last);
        assert_eq!(next(), None);
        assert_eq!(work(&[]), [(Watch::Local, None)]);
        assert!(next().unwrap().is_last);
        assert_eq!((work(&[]), next()), (Vec::new(), None));
        // Without knowing who is mine, nobody is asked about.
        super::work(&mut finder, &[look("Jane Example")], None, &fonts, &Slow);
        assert_eq!(finder.next_end(), None);
    }
}
