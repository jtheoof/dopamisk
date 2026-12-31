//! Who of mine is held (`crate::tackled`), for all who show it: the alerts'
//! card, the Intel window, the map and the Intel Scanner. It's told what
//! happens by the alerts, asks what my characters fly, and copies the texts.
//! Nothing is sent, and no client is given a key or a click.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::{prelude::*, App, ClipboardItem, Context, Entity, Subscription, Task};

use super::crew::Crew;
use super::intel::Intel;
use super::kit::Act;
use super::logins::Logins;
use super::store::Store;
use crate::alerts::game_log::{Event, Happened};
use crate::eve_data::universe;
use crate::eve_focus::{self, Front};
use crate::eve_login::{Known as LoggedIn, Reach, Use};
use crate::intel::positions::now;
use crate::scanner::clipboard::{Asking, Put};
use crate::tackled::held::{exactly, Held};
use crate::tackled::message::{self, fill, To};
use crate::tackled::{Holder, New, Stage, Tackle, Tackled as Settings, Tackles, Warning, LATELY};

/// Seconds count in what's said.
const TICK: Duration = Duration::from_secs(1);
/// How old a D-Scan's link may be to be of this fight, in seconds.
const SHARED: i64 = 600;
/// How long a sample is there, if nobody closes it.
const SAMPLE: i64 = 30;

pub struct Tackled {
    store: Entity<Store>,
    intel: Entity<Intel>,
    logins: Entity<Logins>,
    crew: Entity<Crew>,
    tackles: Tackles,
    /// Made up, for who tries it, and since when.
    sample: Option<Tackle>,
    /// What the cards say now, the one that's nearest the edge first.
    cards: Vec<Warning>,
    /// How many texts were copied for a tackle, here or in the Intel Scanner. What
    /// takes longer to make mustn't take their place on the clipboard.
    texts: Arc<AtomicUsize>,
    /// Whose text was copied last, which, and how far its button is.
    copied: Option<(String, To, Act)>,
    /// Whose other texts for Discord are listed.
    listed: Option<String>,
    /// What was said last of those the intel has, to tell when it changes.
    said: Vec<(String, String)>,
    /// The link to a D-Scan the player shared, of whose tackle, and when.
    dscan: Option<Shared>,
    /// The way to the clipboard for a window that never has the focus.
    clipboard: Option<Asking>,
    tick: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

/// A link to a D-Scan that was copied while `pilot` was held.
struct Shared {
    pilot: String,
    link: String,
    at: i64,
}

impl Shared {
    /// Whether it's of this fight: not of another's, nor of the one before.
    fn is_of(&self, held: &Held) -> bool {
        self.pilot == held.pilot() && (self.at - held.last()).abs() <= SHARED
    }
}

/// What became of something that happened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Told {
    pub new: Option<New>,
    /// Their card tells of it: no other has to be there.
    pub has_card: bool,
    /// Whom a player held jumped, and their card is still there.
    pub got_away: bool,
}

impl Tackled {
    pub fn start(
        store: &Entity<Store>,
        intel: &Entity<Intel>,
        logins: &Entity<Logins>,
        crew: &Entity<Crew>,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Tackled {
            store: store.clone(),
            intel: intel.clone(),
            logins: logins.clone(),
            crew: crew.clone(),
            tackles: Tackles::default(),
            sample: None,
            cards: Vec::new(),
            texts: Arc::default(),
            copied: None,
            listed: None,
            said: Vec::new(),
            dscan: None,
            clipboard: None,
            tick: None,
            _subs: vec![
                cx.observe(store, |this: &mut Self, _, cx| {
                    if !this.is_on(cx) {
                        this.tackles.clear();
                    }
                    this.look(cx);
                }),
                // What they fly came, or somebody else's client is in front.
                cx.observe(crew, |this, _, cx| this.look(cx)),
            ],
        })
    }

    fn is_on(&self, cx: &App) -> bool {
        self.store.read(cx).config().alerts.is_tackled_on()
    }

    fn settings<'a>(&self, cx: &'a App) -> &'a Settings {
        &self.store.read(cx).config().alerts.tackled
    }

    /// Whether `pilot` has a card for being held.
    fn has_card(&self, pilot: &str) -> bool {
        let is_theirs = |c: &Warning| c.held.pilot() == pilot && c.stage != Stage::Away;
        self.cards.iter().any(is_theirs)
    }

    /// Something happened to one of my characters just now.
    pub fn happened(&mut self, happened: &Happened, cx: &mut Context<Self>) -> Told {
        let settings = self.settings(cx);
        if !self.is_on(cx) {
            return Told::default();
        }
        let (now, pilot) = (now(), &happened.character);
        let holder = |who: &str| Holder::read(who, happened.shows_more);
        let who = match &happened.event {
            Event::ScrambledBy(who) => holder(who),
            Event::AttackedBy(who) | Event::Attacking(who) => {
                let is_theirs = self.tackles.is_held_by(pilot, holder(who), now);
                return Told {
                    has_card: is_theirs && self.has_card(pilot),
                    ..Told::default()
                };
            }
            Event::JumpedTo(system) => {
                let got_away = self.tackles.jumped(pilot, system, now);
                self.look(cx);
                return Told {
                    got_away,
                    ..Told::default()
                };
            }
            _ => return Told::default(),
        };
        if settings.only_players && who.is_rat {
            return Told::default();
        }
        let system = self.system_of(pilot, cx);
        let new = self.tackles.held(pilot, who, system, now);
        if new.is_some() {
            self.copied.take_if(|(whose, ..)| whose == pilot);
        }
        self.look(cx);
        Told {
            new,
            has_card: self.has_card(pilot),
            got_away: false,
        }
    }

    /// Where `pilot`, one of mine, is, as an index in the universe's systems.
    pub fn place_of(&self, pilot: &str, cx: &App) -> Option<usize> {
        let positions = &self.intel.read(cx).positions;
        let there = positions.iter().find(|(name, _)| name == pilot)?;
        Some(there.1)
    }

    fn system_of(&self, pilot: &str, cx: &App) -> Option<String> {
        let there = self.place_of(pilot, cx)?;
        Some(universe().systems[there].name.clone())
    }

    /// Work out what's said, and tell those who show it if that's something
    /// else.
    fn look(&mut self, cx: &mut Context<Self>) {
        let now = now();
        let held: Vec<(String, i64)> = (self.tackles.held_now(now))
            .map(|t| (t.pilot.clone(), t.since))
            .collect();
        self.crew.update(cx, |c, cx| c.ask_ships(&held, cx));
        let ships = self.crew.read(cx);
        self.tackles
            .fly(|t| ships.ships().of(&t.pilot, t.since), now);
        self.sample.take_if(|sample| now - sample.since >= SAMPLE);
        if let Some(sample) = &mut self.sample {
            sample.last = now;
        }

        let settings = self.settings(cx);
        let front = eve_focus::front();
        let shown = self.sample.iter().map(|t| (Stage::Held, t));
        // Good news may be off: the card just goes then.
        let says_away = self.store.read(cx).config().alerts.good_news.show;
        let is_said = |(stage, _): &(Stage, &Tackle)| says_away || *stage != Stage::Away;
        let shown = shown.chain(self.tackles.shown(now).into_iter().filter(is_said));
        let cards = shown.enumerate().map(|(i, (stage, tackle))| {
            let is_full = i == 0 && stage == Stage::Held;
            let steps = settings.steps_in(tackle.ship.as_ref().map(|s| s.name.as_str()));
            let in_front = Front::Eve(Some(tackle.pilot.clone()));
            let held = Held::new(tackle, None);
            Warning {
                has_line: stage == Stage::Away || is_full && held.has_ships(),
                held,
                stage,
                steps: if is_full { steps.to_vec() } else { Vec::new() },
                is_full,
                when: match stage {
                    Stage::Held | Stage::Rat => exactly(now - tackle.since),
                    Stage::Quiet => format!("last {} ago", exactly(now - tackle.last)),
                    Stage::Away => "got away".into(),
                },
                is_in_front: front == Some(in_front),
            }
        });
        let is_on = settings.popup || self.sample.is_some();
        let cards: Vec<Warning> = cards.filter(|_| is_on).collect();
        let said = self.tackles.by_players().filter(|t| now - t.last < LATELY);
        let said: Vec<_> = said
            .map(|t| (t.pilot.clone(), Held::new(t, None).when_about(now)))
            .collect();
        if cards != self.cards || said != self.said {
            (self.cards, self.said) = (cards, said);
            cx.notify();
        }
        self.keep_time(cx);
    }

    /// Look again each second, for as long as time changes what's said.
    fn keep_time(&mut self, cx: &mut Context<Self>) {
        if self.cards.is_empty() && self.said.is_empty() {
            self.tick = None;
        } else if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |t, cx| t.look(cx)).is_err() {
                    break;
                }
            }));
        }
    }

    pub fn cards(&self) -> &[Warning] {
        &self.cards
    }

    pub fn close(&mut self, pilot: &str, cx: &mut Context<Self>) {
        match self.sample.take_if(|sample| sample.pilot == pilot) {
            Some(_) => {}
            None => self.tackles.close(pilot),
        }
        self.look(cx);
    }

    /// Made up, with the user's own names, as if it had just begun.
    pub fn show_sample(&mut self, cx: &mut Context<Self>) {
        let config = self.store.read(cx).config();
        let known = &self.logins.read(cx).known;
        let with_ship = *known != LoggedIn::Unread && Reach::of(known, Use::Ship).anybody();
        self.sample = Some(Tackle::sample(&config.characters, with_ship, now()));
        self.copied = None;
        self.look(cx);
        cx.notify();
    }

    /// Those a player held in `system` lately, the last one first.
    pub fn lately(&self, system: usize) -> Vec<Held> {
        let (now, system) = (now(), &universe().systems[system].name);
        let here = |t: &&Tackle| now - t.last < LATELY && t.system.as_ref() == Some(system);
        let mut here: Vec<Held> = (self.tackles.by_players().filter(here))
            .map(|t| Held::new(t, None))
            .collect();
        here.sort_by_key(|held| std::cmp::Reverse(held.last()));
        here
    }

    /// Who of mine a player holds where a d-scan was just copied: the one who
    /// copied it, or else one in the same system. `system` is what the scan
    /// itself tells of it.
    pub fn held(&self, copied_by: Option<&str>, system: Option<&str>, cx: &App) -> Option<Held> {
        let now = now();
        let own = |t: &&Tackle| Some(t.pilot.as_str()) == copied_by;
        let there = copied_by.and_then(|who| self.system_of(who, cx));
        let there = system.map(str::to_string).or(there);
        let near = |t: &&Tackle| there.is_some() && self.system_of(&t.pilot, cx) == there;
        let mut held = self.tackles.held_now(now);
        let tackle = held
            .find(own)
            .or_else(|| self.tackles.held_now(now).find(near))?;
        Some(Held::new(tackle, copied_by))
    }

    /// What became of `held` since.
    pub fn follow(&self, held: &mut Held) {
        if let Some(tackle) = self.tackles.of(held.pilot()) {
            held.follow(tackle);
        }
    }

    // ---- what's copied ----------------------------------------------------

    /// The link to a D-Scan the player shared, with `held` over it.
    pub fn shared_dscan(&mut self, held: &Held, link: String) {
        self.dscan = Some(Shared {
            pilot: held.pilot().to_string(),
            link,
            at: now(),
        });
    }

    pub fn use_clipboard(&mut self, clipboard: Asking) {
        self.clipboard = Some(clipboard);
    }

    /// The user's text for it, with what's known.
    pub fn message(&self, known: &message::Known, to: To, cx: &App) -> String {
        fill(self.template(to, cx), known, to)
    }

    fn template<'a>(&self, to: To, cx: &'a App) -> &'a str {
        let settings = self.settings(cx);
        match to {
            To::Fleet => &settings.fleet_message,
            To::Discord => &settings.discord_message,
        }
    }

    /// Whether the text for Discord has room for the link to a d-scan.
    pub fn has_link(&self, cx: &App) -> bool {
        self.template(To::Discord, cx).contains("{dscan}")
    }

    /// The names of the other texts for Discord.
    pub fn others<'a>(&self, cx: &'a App) -> impl ExactSizeIterator<Item = &'a str> {
        let others = self.settings(cx).more_discord.iter();
        others.map(|t| t.name.as_str())
    }

    /// Whether they're listed under the buttons of `pilot`.
    pub fn is_listed(&self, pilot: &str) -> bool {
        self.listed.as_deref() == Some(pilot)
    }

    pub fn list(&mut self, pilot: &str, cx: &mut Context<Self>) {
        let is_listed = self.is_listed(pilot);
        self.listed = (!is_listed).then(|| pilot.to_string());
        cx.notify();
    }

    /// Copy the other text for Discord with that number.
    pub fn copy_other(&mut self, held: &Held, which: usize, cx: &mut Context<Self>) {
        self.listed = None;
        let others = &self.settings(cx).more_discord;
        if let Some(text) = others.get(which).map(|t| t.text.clone()) {
            self.put(held, To::Discord, &text, cx);
        }
        cx.notify();
    }

    /// See the field.
    pub fn texts(&self) -> Arc<AtomicUsize> {
        self.texts.clone()
    }

    /// How far the button is that copies that of `pilot`.
    pub fn copied(&self, pilot: &str, to: To) -> Act {
        let copied = self.copied.as_ref();
        let copied = copied.filter(|(whose, which, _)| whose == pilot && *which == to);
        copied.map(|(.., act)| *act).unwrap_or_default()
    }

    /// Put its message on the clipboard, for the player to paste.
    pub fn copy(&mut self, held: &Held, to: To, cx: &mut Context<Self>) {
        let template = self.template(to, cx).to_string();
        self.put(held, to, &template, cx);
    }

    fn put(&mut self, held: &Held, to: To, template: &str, cx: &mut Context<Self>) {
        let now = now();
        let dscan = self.dscan.as_ref().filter(|d| d.is_of(held));
        let dscan = dscan.map(|d| d.link.clone());
        let text = fill(template, &held.known(dscan, now), to);
        let asking = self.clipboard.clone();
        let words = text.clone();
        let put = cx.background_spawn(async move {
            asking.is_some_and(|a| a.put(Put::Text(words.as_str().into())).is_ok())
        });
        self.texts.fetch_add(1, Ordering::Relaxed);
        let pilot = held.pilot().to_string();
        let act = self.copied(&pilot, to).begin();
        self.copied = Some((pilot.clone(), to, act));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = put.await;
            let _ = this.update(cx, |t, cx| {
                if !done {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                t.copied = Some((pilot, to, Act::done()));
                cx.notify();
            });
        })
        .detach();
    }

    /// As a click on their preview: only the focus goes there.
    pub fn switch_to(&self, pilot: &str, cx: &mut Context<Self>) {
        let pilot = pilot.to_string();
        cx.background_spawn(async move {
            if let Err(e) = crate::waypoint::focus_client(&pilot) {
                eprintln!("Tackled: couldn't switch to the client: {e:#}");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_scan_is_of_one_tackle() {
        let mut tackles = Tackles::default();
        let sabre = "Sabre [CORP] [Rook Dane]";
        tackles.held("Mia Hart", sabre, None, 1_000);
        tackles.held("Ben Holt", sabre, None, 1_000);
        let of = |pilot: &str| Held::new(tackles.of(pilot).unwrap(), None);
        let shared = |at| Shared {
            pilot: "Mia Hart".into(),
            link: String::new(),
            at,
        };
        assert!(shared(1_010).is_of(&of("Mia Hart")));
        assert!(!shared(1_010).is_of(&of("Ben Holt")), "another's");
        assert!(!shared(1_001 + SHARED).is_of(&of("Mia Hart")));
    }
}
