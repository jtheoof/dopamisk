//! Draws a message in the Intel window: when it came and from whom, and what
//! it says, with the systems, pilots, ships and the rest standing out.

use gpui::{div, prelude::*, AnyElement, SharedString};
use gpui_component::Icon;

use super::model::{Message, Words, SCANNED};
use super::systems::say_event;
use super::Drawing;
use crate::alerts::rules::Sees;
use crate::clock::LocalTime;
use crate::dscan_site::{Link as ScanLink, Scan};
use crate::eve_data;
use crate::feed::entry::{Entry, Watched, What};
use crate::intel::kills::Kill;
use crate::intel::read::{Keyword, Kind, Token};
use crate::intel::state::Found;
use crate::panel::intel_sources::mark;
use crate::panel::kit::{flag, icons, Link, Tip as _};
use crate::panel::screens::intel_card::bell;
use crate::panel::screens::intel_pictures::{self, line, marked};
use crate::panel::screens::intel_rows::{
    self, alert, known_pilot, part, pilot_link, pilot_name, ship_name, so_many, source_mark, system,
};
use crate::panel::theme::{color, size};
use crate::panel_bridge::{self, UiRequest};
use crate::scanner::thousands;

/// The most kinds of ship the tooltip of a scan's rest lists.
const LISTED: usize = 20;

/// EVE time, as in the game's chat.
pub fn clock(time: i64) -> String {
    let t = LocalTime::from_secs(time);
    format!("{:02}:{:02}", t.hour, t.minute)
}

impl Drawing<'_> {
    /// A message: when, from whom, and what it says. `new`: the player hasn't
    /// seen it.
    pub fn message(&self, message: &Message, new: bool) -> AnyElement {
        let t = self.t;
        let aside = |text: String| part(color(t.text_secondary), text);
        let author = match &message.what {
            Words::Heard(heard) => Some(heard.report.author.clone()),
            Words::Kill(_) => None,
            Words::Event(entry) => super::model::whose(entry),
        };
        let mut words: Vec<AnyElement> = Vec::new();
        if self.names() {
            words.push(aside(format!("{}:", message.from.name())).into_any_element());
        }
        if let (true, Words::Heard(heard)) = (self.window.show_reporter, &message.what) {
            words.push(aside(format!("{}:", heard.report.author)).into_any_element());
        }
        match &message.what {
            Words::Heard(heard) => {
                for token in &heard.report.tokens {
                    self.say_token(token, &mut words);
                }
            }
            Words::Kill(kill) => self.kill(kill, true, &mut words),
            Words::Event(entry) => self.event(entry, &mut words),
        }
        words.extend(bell(&message.alerts, t).map(|b| b.into_any_element()));
        // Without any picture its lines are those of a text.
        let line = line(self.side().filter(|_| !message.named().is_empty()));
        let dot = new.then(|| {
            div()
                .absolute()
                .left(-size::S8)
                .top((line - size::NEWS_DOT) / 2.)
                .size(size::NEWS_DOT)
                .rounded_full()
                .bg(color(t.primary))
        });
        let ago = Some(self.now - message.time);
        let when = div()
            .relative()
            .flex()
            .flex_none()
            .gap(size::S12)
            .children(dot)
            .child(aside(clock(message.time)).flex_none())
            .child(source_mark("from", &message.from, author.as_deref(), ago, t).h(line));
        intel_rows::row(message.key(), self.window.compact, line, when, words, t)
    }

    /// A kill, which leads to its page, `in_system` with where it was.
    pub fn kill(&self, kill: &Kill, in_system: bool, words: &mut Vec<AnyElement>) {
        let t = self.t;
        if in_system {
            words.push(self.system(0, kill.system, ("", "")));
        }
        let friend = (kill.victim.as_ref()).is_some_and(|v| self.who.is_friend(v.id));
        let (title, ink) = match friend {
            true => ("Loss:", t.negative),
            false => ("Kill:", t.text),
        };
        let lost = super::crowds::lost_name(kill.lost);
        let url = format!("https://zkillboard.com/kill/{}/", kill.id);
        let link = Link::new(("kill", kill.id), url)
            .label(lost)
            .tip("Open on zKillboard");
        let mark = ship_name(kill.lost).map(|_| {
            let id = ("lost", kill.id);
            marked(
                id,
                kill.lost,
                color(t.text_strong),
                self.pictures().as_ref(),
            )
        });
        let piece = (div().flex().flex_none().items_center().gap(size::S4))
            .child(part(color(ink), title).mr(size::S4))
            .children(mark)
            .child(link);
        words.push(piece.into_any_element());
        if let Some(victim) = &kill.victim {
            let place = Some(words.len());
            words.push(match self.pictures() {
                Some(pictures) => pictures.pilot(victim.id, &victim.name, true, place),
                None => (div().flex().min_w_0().items_center().gap(size::S4))
                    .child(flag(self.who.of(victim.id).map(|s| s.flag)))
                    .child(pilot_name(
                        victim.id,
                        victim.name.clone(),
                        true,
                        place,
                        self.who,
                        t,
                    ))
                    .into_any_element(),
            });
        }
    }

    fn event(&self, entry: &Entry, words: &mut Vec<AnyElement>) {
        let data = eve_data::universe();
        match entry.system {
            Some(at) => words.push(self.system(0, at, ("", ""))),
            None => {
                let place = entry.place(data);
                // Its source says it already.
                if !place.is_empty() && place != "Dopamisk" {
                    words.push(part(color(self.t.text_strong), place).into_any_element());
                }
            }
        }
        if let What::Watch(watched) = &entry.what {
            self.watched(watched, words);
            return;
        }
        let said = entry.said(data, eve_data::types(), self.who);
        say_event(&said, entry.is_danger(self.who), self, words);
        // Only while it is.
        let website = match &entry.what {
            What::Dopamisk { website, .. } => website.as_ref(),
            _ => None,
        };
        if let Some(id) = website.filter(|id| self.out.contains(*id)) {
            let mark = mark(id);
            let again = Link::to(("log-in", entry.id), "Log In Again", move |_| {
                panel_bridge::request(UiRequest::LogInAgain(mark));
            });
            words.push(again.into_any_element());
        }
    }

    /// What an intel watcher saw change, with who's there as in Systems.
    fn watched(&self, watched: &Watched, words: &mut Vec<AnyElement>) {
        let t = self.t;
        let ink = match watched.change {
            _ if watched.is_hostile() => t.negative,
            Sees::Clear => t.positive,
            _ => t.text_strong,
        };
        // A watcher gone blind asks for attention.
        let sign = (watched.change == Sees::Blind).then(|| {
            let sign = Icon::new(icons::ALERT).size(size::ICON);
            sign.flex_none().text_color(color(t.warning))
        });
        let first = (div().flex().items_center().gap(size::S4))
            .children(sign)
            .child(part(color(ink), watched.first(self.who)));
        words.push(first.into_any_element());
        let pictures = self.pictures();
        let strong = color(t.text_strong);
        let mut others = 0;
        for found in watched.in_order() {
            let (id, name, ship) = match found {
                Found::Pilot { id, name, ship } => (*id, name, *ship),
                Found::Others(n) => {
                    others += n;
                    continue;
                }
                _ => continue,
            };
            let place = Some(words.len());
            let pilot = match &pictures {
                Some(pictures) => pictures.pilot(id, name, true, place),
                None => known_pilot(id, name.clone(), true, place, self.who, t),
            };
            let Some(ship) = ship else {
                words.push(pilot);
                continue;
            };
            let named = ship_name(ship).unwrap_or("Unknown ship");
            let named =
                intel_pictures::ship(("flies", id), ship, named, 1, strong, pictures.as_ref());
            // Where there's no room, the ship goes under, whole.
            let sign = part(color(t.text_secondary), "·");
            let ship = div().flex().flex_none().items_center().gap(size::S4);
            let ship = ship.child(sign).child(named.whitespace_nowrap());
            let one = div().flex().flex_wrap().items_center().gap(size::S4);
            let one = one.child(div().flex_none().child(pilot)).child(ship);
            words.push(one.into_any_element());
        }
        if others > 0 {
            words.push(part(strong, format!("+{others}")).into_any_element());
        }
    }

    fn system(&self, id: usize, at: usize, around: (&str, &str)) -> AnyElement {
        let jumps = self.jumps.get(&at).copied();
        let far = jumps.filter(|n| *n > 0);
        let name = system(id, at, around, self.window.show_region, far, self.t);
        let here = (jumps == Some(0)).then(|| part(color(self.t.primary), "Here"));
        (div().flex().min_w_0().gap(size::S4))
            .child(name)
            .children(here)
            .into_any_element()
    }

    /// Add what some words say to a message's.
    fn say_token(&self, token: &Token, words: &mut Vec<AnyElement>) {
        let t = self.t;
        let (strong, aside) = (color(t.text_strong), color(t.text_secondary));
        let id = words.len();
        let system = |i: usize, around: (&str, &str)| self.system(id, i, around);
        let text: SharedString = token.text.clone().into();
        let element = match &token.kind {
            None => {
                // Word by word, to wrap like a sentence.
                let plain = token.text.split_whitespace();
                words.extend(plain.map(|w| div().child(w.to_string()).into_any_element()));
                return;
            }
            Some(Kind::System(i)) => system(*i, ("", "")),
            Some(Kind::Gate { to, ansiblex }) => {
                system(*to, ("", if *ansiblex { " Ansiblex" } else { " gate" }))
            }
            Some(Kind::Movement { to }) => {
                let verb = token.text.split_whitespace().next().unwrap_or_default();
                system(*to, (&format!("{verb} "), ""))
            }
            Some(Kind::Pilot(pilot)) => match self.pictures() {
                Some(pictures) => pictures.pilot(*pilot, &token.text, true, Some(id)),
                None => known_pilot(*pilot, text, true, Some(id), self.who, t),
            },
            Some(Kind::Ship { ship, count }) => {
                let name = ship_name(*ship).unwrap_or(&token.text);
                let pictures = self.pictures();
                let id = ("ship", id);
                intel_pictures::ship(id, *ship, name, *count, strong, pictures.as_ref())
                    .into_any_element()
            }
            Some(Kind::Count { .. }) => part(strong, text).into_any_element(),
            Some(Kind::Keyword(Keyword::Clear)) => intel_rows::clear(t),
            Some(Kind::Keyword(Keyword::NoVisual)) => part(aside, text).into_any_element(),
            Some(Kind::Keyword(Keyword::Wormhole)) => intel_rows::wormhole(text, false, t),
            Some(Kind::Keyword(Keyword::WormholeClosed)) => intel_rows::wormhole(text, true, t),
            Some(Kind::Keyword(_)) => alert(text, t),
            Some(Kind::Question(_)) => part(strong, text).into_any_element(),
            Some(Kind::Kill {
                victim,
                pilot: Some(pilot),
                ..
            }) if token.text.contains(victim.as_str()) => {
                let (before, after) = token.text.split_once(victim.as_str()).unwrap_or_default();
                let name = part(color(t.negative), victim.clone());
                let link = pilot_link(("pilot", id), *pilot, victim, self.who, name);
                // Their spaces would go at the ends of a piece.
                (div().flex().flex_wrap().gap(size::S4))
                    .text_color(color(t.negative))
                    .child(before.trim().to_string())
                    .child(link.tab_stop())
                    .child(after.trim().to_string())
                    .into_any_element()
            }
            Some(Kind::Kill { .. }) => part(color(t.negative), text).into_any_element(),
            Some(Kind::DScan {
                link,
                scan: Some(scan),
            }) => return self.scan(link, scan, words),
            Some(Kind::DScan { link, .. }) => {
                Link::new(("link", words.len()), link.url()).into_any_element()
            }
            Some(Kind::Url) => Link::new(("link", words.len()), text).into_any_element(),
        };
        words.push(element);
    }

    /// "12 ships: 5 × Sabre, 4 × Loki, 2 × Drake +1": the first words are the
    /// link, and what's counted is in a tooltip.
    fn scan(&self, link: &ScanLink, scan: &Scan, words: &mut Vec<AnyElement>) {
        let t = self.t;
        let strong = color(t.text_strong);
        let count = match scan.all() {
            0 => "No ships".to_string(),
            1 => "1 ship".to_string(),
            n => format!("{} ships", thousands(n.into())),
        };
        let open = Link::new(("scan", words.len()), link.url())
            .label(count)
            .tip(format!("Open on {}", link.site.name()));
        let colon = (!scan.ships.is_empty()).then(|| part(color(t.text), ":"));
        let first = div().flex().flex_none().child(open).children(colon);
        words.push(first.into_any_element());
        let named = |ship: u32| ship_name(ship).unwrap_or("Unknown ship");
        let (shown, rest) = scan.ships.split_at(scan.ships.len().min(SCANNED));
        for &(ship, count) in shown {
            let id = ("scanned", words.len());
            let pictures = self.pictures();
            let ship =
                intel_pictures::ship(id, ship, named(ship), count, strong, pictures.as_ref());
            words.push(ship.into_any_element());
        }
        let more = scan.others + rest.iter().map(|(_, count)| count).sum::<u32>();
        if more == 0 || shown.is_empty() {
            return;
        }
        let mut names: Vec<String> = (rest.iter().take(LISTED))
            .map(|&(ship, count)| so_many(named(ship), count))
            .collect();
        let listed: u32 = rest.iter().take(LISTED).map(|(_, count)| count).sum();
        if more > listed {
            names.push(format!(
                "{} of other types",
                thousands((more - listed).into())
            ));
        }
        let more = part(strong, format!("+{}", thousands(more.into())))
            .id(("scanned-more", words.len()))
            .tip(names.join("\n"));
        words.push(more.into_any_element());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eve_time() {
        assert_eq!(clock(1_797_588_060), "10:01");
    }
}
