//! What happens to a character, from EVE's game logs, after Rift.
//!
//! Every client writes one `Gamelogs/<date>_<time>_<characterID>.txt` per
//! session, in UTF-8: a header with the character's name, then a line for
//! each thing the game says, in EVE time (UTC):
//!
//! ```text
//!   Listener: Mira Testpilot
//! [ 2026.11.28 01:12:08 ] (combat) <b>84</b> from <b>Guristas Arrogator</b> - Hits
//! ```
//!
//! They're in the client's language: only English is read.

use super::overviews::Overviews;
use crate::intel::chat_log::parse_time;
use crate::log_tail::LogTail;
use crate::tackled::Holder;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often to look for the log of a client that started.
const LOOK: Duration = Duration::from_secs(2);

/// Something that happened, and with what or whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    AttackedBy(String),
    Attacking(String),
    ScrambledBy(String),
    DecloakedBy(String),
    /// The module that needs to be loaded.
    OutOfCharges(String),
    /// The module that has nothing left to mine.
    AsteroidDepleted(String),
    InvitedBy(String),
    /// Through a stargate, to this system.
    JumpedTo(String),
}

/// It happened to one of my characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happened {
    /// Unix time.
    pub time: i64,
    pub character: String,
    pub event: Event,
    /// Their overview has shown more of others than a name: see
    /// [`Holder::read`].
    pub shows_more: bool,
}

/// `[ <date> <time> ] (<kind>) <text>`
fn parse_line(line: &str) -> Option<(i64, Event)> {
    let (stamp, rest) = line.strip_prefix("[ ")?.split_once(" ] (")?;
    let (kind, raw) = rest.split_once(") ")?;
    let event = event(kind, raw)?;
    Some((parse_time(stamp)?, event))
}

/// Whom a line of a fight is about, as the overview calls them.
pub(super) fn opponent_in(line: &str) -> Option<String> {
    let (_, event) = parse_line(line)?;
    event.opponent().map(String::from)
}

fn event(kind: &str, raw: &str) -> Option<Event> {
    match kind {
        "combat" => combat(raw),
        "notify" => notify(&without_tags(raw)),
        "None" => {
            let text = without_tags(raw);
            if let Some(jump) = text.strip_prefix("Jumping from ") {
                let (_, to) = jump.rsplit_once(" to ")?;
                return Some(Event::JumpedTo(to.to_string()));
            }
            let who = text.strip_suffix(" is inviting you to a conversation.")?;
            Some(Event::InvitedBy(who.to_string()))
        }
        _ => None,
    }
}

fn combat(raw: &str) -> Option<Event> {
    let text = without_tags(raw);
    let text = text.as_str();
    if let Some(miss) = text.strip_prefix("Your ") {
        let (_, target) = miss.split_once(" misses ")?;
        let (target, _) = target.split_once(" completely")?;
        return Some(Event::Attacking(opponent(target)));
    }
    if let Some((who, _)) = text.split_once(" misses you completely") {
        return Some(Event::AttackedBy(opponent(who)));
    }
    if let Some(who) = text.strip_prefix("You're jammed by ") {
        return Some(Event::AttackedBy(opponent(who)));
    }
    let tackle = [
        "Warp scramble attempt from ",
        "Warp disruption attempt from ",
    ];
    if let Some(attempt) = tackle.iter().find_map(|t| text.strip_prefix(t)) {
        // Everybody around is told of everybody else's too.
        if let Some(who) = attempt.strip_suffix(" to you!") {
            return Some(Event::ScrambledBy(opponent(who)));
        }
        let whom = attempt.strip_prefix("you to ")?;
        return Some(Event::Attacking(opponent(whom.trim_end_matches('!'))));
    }
    let (amount, rest) = text.split_once(' ')?;
    let amount = amount.trim_start_matches(['-', '+']);
    if amount.is_empty() || !amount.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(energy) = rest.strip_prefix("GJ energy ") {
        // The same words for both sides: what's lost is in red.
        let lost = raw.contains("0xffe57f7f");
        let who = ["neutralized ", "drained to ", "drained from "];
        let who = who.iter().find_map(|w| energy.strip_prefix(w))?;
        let event = if lost {
            Event::AttackedBy
        } else {
            Event::Attacking
        };
        return Some(event(opponent(who)));
    }
    // Repairs read "12 remote armor repaired by".
    if let Some(who) = rest.strip_prefix("from ") {
        return Some(Event::AttackedBy(opponent(who)));
    }
    rest.strip_prefix("to ")
        .map(|whom| Event::Attacking(opponent(whom)))
}

fn notify(text: &str) -> Option<Event> {
    if let Some(module) = text.strip_suffix(" has run out of charges") {
        return Some(Event::OutOfCharges(module.to_string()));
    }
    let near = "Your cloak deactivates due to proximity to a nearby ";
    if let Some(what) = text.strip_prefix(near) {
        return Some(Event::DecloakedBy(what.trim_end_matches('.').to_string()));
    }
    let (module, why) = text.split_once(" deactivates as it")?;
    let depleted = [
        " finds the resource it was harvesting a pale shadow of its former glory.",
        "s target has been depleted.",
    ];
    (depleted.contains(&why)).then(|| Event::AsteroidDepleted(module.to_string()))
}

/// Who it is, from "Loki [CORP] [Ana Prime] - Heavy Missile - Hits": what
/// they're called, as the player's overview says it, without the weapon
/// and the rest. A drone's owner, not the drone.
fn opponent(text: &str) -> String {
    let name = text.split(" - ").next().unwrap_or(text);
    let name = name.split_once(" belonging to ").map_or(name, |(_, o)| o);
    let words: Vec<&str> = name.split_whitespace().collect();
    let name = words.join(" ");
    name.trim_end_matches(" -").to_string()
}

/// A line without its `<color=...>` and other tags.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('>') else { break };
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `<date>_<time>_<characterID>.txt`: when the session began, which sorts
/// by time, and whose it is. The login screen's has no character.
pub(super) fn parse_file_name(name: &str) -> Option<(&str, u64)> {
    let (started, character) = name.strip_suffix(".txt")?.rsplit_once('_')?;
    let (date, time) = started.split_once('_')?;
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    (digits(date, 8) && digits(time, 6)).then_some((started, character.parse().ok()?))
}

struct Follow {
    log: LogTail,
    started: String,
    character: Option<String>,
    shows_more: bool,
}

/// Follows the newest game log of each character.
pub struct GameLogs {
    dir: PathBuf,
    logs: HashMap<u64, Follow>,
    looked: Option<Instant>,
    overviews: Overviews,
}

impl GameLogs {
    /// `overviews`: what's known of those of my characters.
    pub fn new(dir: PathBuf, overviews: Overviews) -> Self {
        GameLogs {
            dir,
            overviews,
            logs: HashMap::new(),
            looked: None,
        }
    }

    /// What the logs gained since the last call. The first time nothing:
    /// what's in them happened before.
    pub fn poll(&mut self) -> Vec<Happened> {
        let first = self.looked.is_none();
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK) {
            self.looked = Some(Instant::now());
            self.look();
            // Those that are new, too.
            self.overviews
                .look_back(&self.dir, self.logs.keys().copied());
        }
        for (character, follow) in &mut self.logs {
            follow.shows_more |= self.overviews.shows_more(*character);
        }
        let mut happened = Vec::new();
        self.logs
            .retain(|_, follow| match follow.read_new(&mut happened) {
                // It was deleted.
                Err(e) if e.kind() == ErrorKind::NotFound => false,
                Err(e) => {
                    eprintln!(
                        "Alerts: could not read {}: {e}",
                        follow.log.path().display()
                    );
                    true
                }
                Ok(()) => true,
            });
        let shown = self.logs.iter().filter(|(_, f)| f.shows_more);
        self.overviews.learned(shown.map(|(c, _)| (*c, true)));
        if first {
            return Vec::new();
        }
        happened.sort_by_key(|h| h.time);
        happened
    }

    /// Find the newest log of each character.
    fn look(&mut self) {
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let file = entry.file_name();
            let Some((started, character)) = file.to_str().and_then(parse_file_name) else {
                continue;
            };
            let newer = |f: &Follow| f.started.as_str() < started;
            let before = self.logs.get(&character);
            if before.is_none_or(newer) {
                // It's the same overview after another login.
                let follow = Follow {
                    log: LogTail::utf8(entry.path()),
                    started: started.to_string(),
                    character: None,
                    shows_more: before.is_some_and(|f| f.shows_more),
                };
                self.logs.insert(character, follow);
            }
        }
    }
}

impl Follow {
    fn read_new(&mut self, out: &mut Vec<Happened>) -> std::io::Result<()> {
        for line in self.log.read_new()? {
            let Some(character) = &self.character else {
                if let Some(name) = line.trim().strip_prefix("Listener:") {
                    self.character = Some(name.trim().to_string());
                }
                continue;
            };
            if let Some((time, event)) = parse_line(&line) {
                self.shows_more |= event.opponent().is_some_and(Holder::shows_more);
                out.push(Happened {
                    time,
                    character: character.clone(),
                    event,
                    shows_more: self.shows_more,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn said(kind: &str, raw: &str) -> Option<Event> {
        event(kind, raw)
    }

    #[test]
    fn combat_with_rats() {
        let by = |n: &str| Some(Event::AttackedBy(n.into()));
        let at = |n: &str| Some(Event::Attacking(n.into()));
        for (raw, event) in [
            (
                "<color=0xffcc0000><b>84</b> <color=0x77ffffff><font size=10>from</font> \
                 <b><color=0xffffffff>Guristas Arrogator</b><font size=10><color=0x77ffffff> - Hits",
                by("Guristas Arrogator"),
            ),
            (
                "<color=0xff00ffff><b>211</b> <color=0x77ffffff><font size=10>to</font> <b>\
                 <color=0xffffffff>Guristas Arrogator</b> - Hornet II - Smashes",
                at("Guristas Arrogator"),
            ),
            (
                "Guristas Arrogator misses you completely",
                by("Guristas Arrogator"),
            ),
            (
                "Your group of 150mm Railgun I misses Guristas Arrogator completely - 150mm \
                 Railgun I",
                at("Guristas Arrogator"),
            ),
            (
                "You're jammed by Guristas Eliminator - Guristas Eliminator",
                by("Guristas Eliminator"),
            ),
            ("<b>120</b> remote armor repaired by Ana Prime - Small Remote", None),
            ("Nothing of the kind", None),
            ("", None),
        ] {
            assert_eq!(said("combat", raw), event, "{raw}");
        }
    }

    #[test]
    fn combat_with_players() {
        let loki = "Loki [CORP] [ALLI] [Ana Prime]";
        for (raw, event) in [
            (
                "<b>84</b> from <b><u>Loki</u> [<b>CORP</b>] [ALLI]  [Ana Prime] -</b> - \
                 Heavy Missile - Hits",
                Event::AttackedBy(loki.into()),
            ),
            (
                "Acolyte II belonging to  Loki [CORP] [ALLI]  [Ana Prime] - misses you \
                 completely - Acolyte II",
                Event::AttackedBy(loki.into()),
            ),
            (
                "<color=0xffffffff><b>Warp scramble attempt</b> from <b> <u>Loki</u> [CORP] \
                 [ALLI]  [Ana Prime] -</b> to <b>you!",
                Event::ScrambledBy(loki.into()),
            ),
            (
                "Warp disruption attempt from Dire Guristas Infiltrator to you!",
                Event::ScrambledBy("Dire Guristas Infiltrator".into()),
            ),
            (
                "Warp disruption attempt from you to  Loki [CORP] [ALLI]  [Ana Prime] -!",
                Event::Attacking(loki.into()),
            ),
            (
                "<color=0xffe57f7f><b>60 GJ</b> energy neutralized Loki [CORP] [ALLI] [Ana \
                 Prime] - Small Energy Neutralizer II",
                Event::AttackedBy(loki.into()),
            ),
            (
                "<color=0xff7fffff><b>60 GJ</b> energy neutralized Guristas Arrogator - Small \
                 Energy Neutralizer II",
                Event::Attacking("Guristas Arrogator".into()),
            ),
            (
                "<color=0xffe57f7f><b>-8 GJ</b> energy drained to Guristas Arrogator - Small \
                 Energy Nosferatu II",
                Event::AttackedBy("Guristas Arrogator".into()),
            ),
        ] {
            assert_eq!(said("combat", raw), Some(event), "{raw}");
        }
        // Somebody else's.
        let other = "Warp scramble attempt from Loki [CORP] - to  Drake [CORP]  [Ben] -!";
        assert_eq!(said("combat", other), None);
    }

    #[test]
    fn notices() {
        for (kind, raw, event) in [
            (
                "notify",
                "Mining Foreman Burst II has run out of charges",
                Event::OutOfCharges("Mining Foreman Burst II".into()),
            ),
            (
                "notify",
                "Your cloak deactivates due to proximity to a nearby Stargate (Jita).",
                Event::DecloakedBy("Stargate (Jita)".into()),
            ),
            (
                "notify",
                "Ice Harvester II deactivates as it finds the resource it was harvesting a pale \
                 shadow of its former glory.",
                Event::AsteroidDepleted("Ice Harvester II".into()),
            ),
            (
                "notify",
                "Miner II deactivates as its target has been depleted.",
                Event::AsteroidDepleted("Miner II".into()),
            ),
            (
                "None",
                "<a href=showinfo:1377//90000001>Ana Prime</a> is inviting you to a conversation.",
                Event::InvitedBy("Ana Prime".into()),
            ),
            (
                "None",
                "Jumping from HED-GP to SV5-8N",
                Event::JumpedTo("SV5-8N".into()),
            ),
        ] {
            assert_eq!(said(kind, raw), Some(event), "{raw}");
        }
        for raw in [
            "Miner II deactivates as the item it was targeted at is no longer present.",
            "Ship stopping",
        ] {
            assert_eq!(said("notify", raw), None, "{raw}");
        }
    }

    #[test]
    fn tags_go_and_the_rest_stays() {
        assert_eq!(without_tags("<b>a</b> > b"), "a > b");
        assert_eq!(without_tags("a < b"), "a < b");
        assert_eq!(without_tags("plain"), "plain");
    }

    #[test]
    fn follows_the_newest_log_from_now_on() {
        let dir = crate::test_dir::TestDir::new();
        let header = |name: &str| format!("-----\r\n  Gamelog\r\n  Listener: {name}\r\n-----\r\n");
        let hit = "[ 2026.11.28 01:12:08 ] (combat) 84 from Guristas Arrogator - Hits\r\n";
        let file = |name: &str, text: &str| {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(name))
                .unwrap();
            f.write_all(text.as_bytes()).unwrap();
        };
        file("20261127_200000_7.txt", &(header("Ana") + hit));
        file("20261128_011200_7.txt", &(header("Ana") + hit));
        file("20261128_011200.txt", "  Gamelog\r\n");
        let mut logs = GameLogs::new(dir.to_path_buf(), Overviews::default());
        assert!(logs.poll().is_empty(), "it was there before");
        file("20261127_200000_7.txt", hit);
        assert!(logs.poll().is_empty(), "an old session's");
        file("20261128_011200_7.txt", hit);
        let happened = logs.poll();
        assert_eq!(happened.len(), 1);
        assert_eq!(happened[0].character, "Ana");
        assert_eq!(happened[0].time, parse_time("2026.11.28 01:12:08").unwrap());
        // Ben logs in: all of theirs is new.
        file("20261128_020000_8.txt", &(header("Ben") + hit));
        logs.looked = Some(Instant::now() - LOOK);
        assert_eq!(logs.poll()[0].character, "Ben");
        std::fs::remove_file(dir.join("20261128_020000_8.txt")).unwrap();
        assert!(logs.poll().is_empty());
        assert_eq!(logs.logs.len(), 1, "Ben's is gone");
    }

    #[test]
    fn what_an_overview_shows_is_learned_from_its_log() {
        let dir = crate::test_dir::TestDir::new();
        let hit = |who: &str| {
            format!("[ 2026.11.28 01:12:08 ] (combat) 84 from {who} - Heavy Missile - Hits\r\n")
        };
        let rat = hit("Guristas Arrogator");
        let file = |name: &str, text: &str| {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(name))
                .unwrap();
            f.write_all(text.as_bytes()).unwrap();
        };
        file("20261128_011200_7.txt", "  Listener: Ana\r\n");
        let mut logs = GameLogs::new(dir.to_path_buf(), Overviews::default());
        let shows = |logs: &mut GameLogs| -> Vec<bool> {
            logs.looked = Some(Instant::now() - LOOK);
            logs.poll().iter().map(|h| h.shows_more).collect()
        };
        logs.poll();
        file("20261128_011200_7.txt", &rat);
        assert_eq!(shows(&mut logs), [false]);
        let player = hit("Loki [CORP] [Rook Dane]");
        file("20261128_011200_7.txt", &(player + &rat));
        assert_eq!(shows(&mut logs), [true, true]);
        // Another character may have another overview, and the same one has it
        // still after the next login.
        file(
            "20261128_020000_8.txt",
            &format!("  Listener: Ben\r\n{rat}"),
        );
        assert_eq!(shows(&mut logs), [false]);
        file(
            "20261128_030000_7.txt",
            &format!("  Listener: Ana\r\n{rat}"),
        );
        assert_eq!(shows(&mut logs), [true]);
    }

    /// The real logs, if there are any: prints counts, not names.
    #[test]
    #[ignore = "reads this computer's game logs"]
    fn real_logs() {
        let layout = crate::eve_settings::layout::Layout::discover(None).unwrap();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for entry in std::fs::read_dir(layout.logs).unwrap().flatten() {
            let mut follow = Follow {
                log: LogTail::utf8(entry.path()),
                started: String::new(),
                character: None,
                shows_more: false,
            };
            let mut happened = Vec::new();
            let _ = follow.read_new(&mut happened);
            for h in happened {
                let what = format!("{:?}", h.event);
                let what = what.split('(').next().unwrap_or_default().to_string();
                *counts.entry(what).or_default() += 1;
            }
        }
        println!("{counts:?}");
    }
}
