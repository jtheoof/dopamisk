//! The streams format: a list of the systems a website watches, each with
//! what it knows of its Local. Only what Dopamisk needs is read, and none of
//! it is trusted: names and words are short, and so many pilots of a system
//! are, the others are counted.

use super::{gather, Clock, Kind, Local, Named, Side, Told, OTHERS};
use crate::eve_api::is_pilot_name;
use crate::eve_data::{types, universe};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::Mutex;

/// The longest name or word read: a longer one isn't one.
const TEXT: usize = 64;
/// The pilots read of a system. The others count, without their names.
const PILOTS: usize = 50;
/// A read older than this, in seconds, is as old as this: it's long unknown.
const OLDEST: f64 = 86_400.0;

/// The lines said of the streams left out of an answer, and in all.
const LINES: usize = 5;
const ALL_LINES: u32 = 500;

/// What `streams` tell, received at `now`, by our clock.
pub fn read(streams: Vec<Value>, now: i64) -> Told {
    let all = streams.len();
    let mut dropped = Vec::new();
    let read = (streams.iter()).map(|s| stream(s, now).map_err(|d| dropped.push(d)).ok());
    let (watched, unread) = gather(read, all);
    log(&watched, &dropped);
    Told {
        watched,
        unread,
        every: None,
        // Its reads say how old they are: nothing to set a clock by.
        clock: Clock {
            site: now,
            behind: 0,
        },
        kind: Kind::Streams,
    }
}

/// Why a stream was left out, and of which system, when that's known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Dropped {
    system: Option<usize>,
    why: &'static str,
}

/// Why streams were left out, as was said last.
#[derive(Default)]
struct Said {
    /// By system: until it's read, or left out for another reason.
    systems: BTreeMap<usize, &'static str>,
    /// Of no system Dopamisk knows.
    unnamed: BTreeSet<&'static str>,
    /// Lines said so far.
    lines: u32,
}

/// Says why streams were left out, once for each system and reason, until
/// that changes: a website is asked every few seconds. A few lines an
/// answer, and so many in all: a website could change its reasons each time.
fn log(watched: &BTreeMap<usize, Local>, dropped: &[Dropped]) {
    static SAID: Mutex<Option<Said>> = Mutex::new(None);
    let lines = {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        let said = said.get_or_insert_with(Said::default);
        let new = news(said, watched, dropped);
        let room = (ALL_LINES - said.lines).min(LINES as u32) as usize;
        if new.is_empty() || room == 0 {
            return;
        }
        let mut lines: Vec<String> = (new.iter().take(room)).map(line).collect();
        if new.len() > room {
            lines.push(format!(
                "Intel: and {} more streams left out",
                new.len() - room
            ));
        }
        said.lines += lines.len() as u32;
        if said.lines >= ALL_LINES {
            lines.push("Intel: nothing more said of streams left out".into());
        }
        lines
    };
    // Nothing to do when it can't be written.
    let mut stderr = std::io::stderr().lock();
    for line in lines {
        let _ = writeln!(stderr, "{line}");
    }
}

fn line(dropped: &Dropped) -> String {
    match dropped.system {
        Some(system) => {
            let system = &universe().systems[system].name;
            format!("Intel: a watcher's {system} left unknown: {}", dropped.why)
        }
        None => format!("Intel: a watcher's stream left out: {}", dropped.why),
    }
}

/// Which of `dropped` weren't said already: not those of a system that's
/// `watched` all the same, and only the first of each system.
fn news(said: &mut Said, watched: &BTreeMap<usize, Local>, dropped: &[Dropped]) -> Vec<Dropped> {
    for system in watched.keys() {
        said.systems.remove(system);
    }
    let mut seen = BTreeSet::new();
    let mut new = Vec::new();
    for &d in dropped {
        let fresh = match d.system {
            Some(s) if watched.contains_key(&s) || !seen.insert(s) => false,
            Some(s) => said.systems.insert(s, d.why) != Some(d.why),
            None => said.unnamed.insert(d.why),
        };
        if fresh {
            new.push(d);
        }
    }
    new
}

/// Short text, without the spaces around it.
fn text(value: Option<&Value>) -> Option<&str> {
    let text = value?.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= TEXT).then_some(text)
}

fn count(value: Option<&Value>) -> u32 {
    let count = value.and_then(Value::as_u64).unwrap_or(0);
    count.min(u64::from(OTHERS)) as u32
}

/// What a stream's condition says of its Local.
#[derive(Debug, PartialEq)]
enum Condition {
    Clear,
    Hostile,
    /// Not a word Dopamisk knows, or none.
    Unsaid,
}

fn condition(said: Option<&str>) -> Condition {
    let Some(said) = said.map(str::to_ascii_lowercase) else {
        return Condition::Unsaid;
    };
    if matches!(said.as_str(), "green" | "clear") {
        return Condition::Clear;
    }
    let hostile = ["red", "neut", "cyno", "hostile", "blops", "enemy", "danger"];
    match hostile.iter().any(|h| said.starts_with(h)) {
        true => Condition::Hostile,
        false => Condition::Unsaid,
    }
}

/// Who is in a system's Local, and since when. Not what isn't read now and
/// doesn't say when it was, nor what isn't said to be clear or not: it's
/// unknown.
fn stream(stream: &Value, now: i64) -> Result<(usize, Local), Dropped> {
    let dropped = |system, why| Dropped { system, why };
    let name = text(stream.get("name")).or_else(|| text(stream.get("system")));
    let name = name.ok_or(dropped(None, "no system named"))?;
    let system = (universe().find(name)).ok_or(dropped(None, "not a system Dopamisk knows"))?;
    let dropped = |why| Dropped {
        system: Some(system),
        why,
    };
    let local = (stream.get("local")).filter(|l| l.is_object());
    let field = |name: &str| local.and_then(|l| l.get(name)).or(stream.get(name));
    // Its reader waits, is off, or doesn't see Local.
    let status = text(field("status")).map(str::to_ascii_lowercase);
    if let Some("idle" | "off" | "unread" | "unconf" | "nolist") = status.as_deref() {
        return Err(dropped("its Local isn't read now"));
    }
    let age = (field("age_s").and_then(Value::as_f64)).filter(|a| a.is_finite() && *a >= 0.0);
    let live = stream.get("live").and_then(Value::as_bool);
    if live == Some(false) && age.is_none() {
        return Err(dropped("not live, and not said since when"));
    }
    let read = now - age.map_or(0, |age| age.min(OLDEST).ceil() as i64);
    let condition = condition(text(stream.get("condition")));
    if condition == Condition::Clear {
        let (pilots, others) = (Vec::new(), 0);
        let local = Local {
            read,
            pilots,
            others,
        };
        return Ok((system, local));
    }
    let sent: &[Value] =
        (stream.get("pilots").and_then(Value::as_array)).map_or(&[], Vec::as_slice);
    let hostile: Vec<&Value> = sent.iter().filter(|p| !is_friend(p)).collect();
    let counts = field("counts");
    let counted = |of: &str| count(counts.and_then(|c| c.get(of)));
    let sent = hostile.len().min(OTHERS as usize) as u32;
    let counted = (counted("red") + counted("neut")).max(counted("hostiles"));
    // A word it doesn't know, but somebody hostile is there all the same.
    if condition == Condition::Unsaid && sent == 0 && counted == 0 {
        return Err(dropped("neither clear nor hostile"));
    }
    let mut pilots: Vec<Named> = Vec::new();
    for pilot in hostile.iter().take(PILOTS).filter_map(|p| named(p)) {
        if !(pilots.iter()).any(|p| p.name.eq_ignore_ascii_case(&pilot.name)) {
            pilots.push(pilot);
        }
    }
    // It's hostile: somebody is there, whether they're named or counted or not.
    let there = counted.max(sent).max(1);
    let others = there.saturating_sub(pilots.len() as u32);
    let local = Local {
        read,
        pilots,
        others,
    };
    Ok((system, local))
}

/// Whether the website says a pilot is one of its own.
fn is_friend(pilot: &Value) -> bool {
    let said = |field: &str| text(pilot.get(field)).map(str::to_ascii_lowercase);
    let friend = |s: String| matches!(s.as_str(), "blue" | "friend" | "friendly" | "ours");
    pilot.get("ours").and_then(Value::as_bool) == Some(true)
        || ["standing", "kind"]
            .into_iter()
            .filter_map(said)
            .any(friend)
}

fn named(pilot: &Value) -> Option<Named> {
    let name = text(pilot.get("name"))?;
    let id = (pilot.get("character_id").or(pilot.get("id"))).and_then(Value::as_u64);
    let said = |field: &str| pilot.get(field).filter(|v| !v.is_null());
    let flies = said("flies").or_else(|| said("ship"));
    is_pilot_name(name).then(|| Named {
        name: name.to_string(),
        // EVE has no higher ones, and refuses to be asked.
        id: id.filter(|&id| id > 0 && id <= i32::MAX as u64),
        ship: flies.and_then(ship),
        side: text(pilot.get("standing")).and_then(Side::said),
    })
}

/// A ship by its English name or its type ID, or what has either: not what
/// isn't one.
fn ship(flies: &Value) -> Option<u32> {
    let by_id = |id: &Value| {
        u32::try_from(id.as_u64()?)
            .ok()
            .filter(|&id| types().is_ship(id))
    };
    let by_name = |name| types().ship(text(name)?).map(|t| t.id);
    match flies.is_object() {
        true => (flies.get("type_id").and_then(by_id)).or_else(|| by_name(flies.get("name"))),
        false => by_id(flies).or_else(|| by_name(Some(flies))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::read as answer;
    use super::*;
    use crate::source::ask::Trouble;

    const NOW: i64 = 1_797_869_129;

    fn at(system: &str) -> usize {
        universe().find(system).unwrap()
    }

    fn streams(streams: &str) -> Told {
        answer(&format!(r#"{{"streams": [{streams}]}}"#), NOW, None).unwrap()
    }

    #[test]
    fn tells_a_format_from_the_other() {
        let told = streams(r#"{"name": "HED-GP", "condition": "green", "live": true}"#);
        assert_eq!(told.kind, Kind::Streams);
        assert_eq!(told.every, None);
        let empty = Local {
            read: NOW,
            pilots: Vec::new(),
            others: 0,
        };
        assert_eq!(told.watched[&at("HED-GP")], empty);
        let unknown = answer(r#"{"systems": {}}"#, NOW, None);
        assert_eq!(unknown, Err(Trouble::Unknown("intel")));
        assert_eq!(
            unknown.unwrap_err().to_string(),
            "This address doesn't give intel Dopamisk can read."
        );
        assert_eq!(answer("[1]", NOW, None), Err(Trouble::Unknown("intel")));
        // None that can be read is nothing wrong: nobody watches now.
        let told = streams(r#"{"name": "HED-GP", "condition": "?"}"#);
        assert!(told.watched.is_empty());
        assert_eq!(told.unread, 1);
    }

    #[test]
    fn who_is_there_when_it_is_red() {
        let told = streams(
            r#"{"name": "HED-GP", "condition": "red", "live": true,
                "extra": {"what": "ever"}, "note": "any words",
                "local": {"age_s": 4.2, "counts": {"red": 2, "neut": 1, "total": 9}},
                "pilots": [
                  {"name": "Ana Prime", "character_id": 1001, "flies": "Sabre",
                   "extra": {"what": ["ever"]}},
                  {"name": "Bo Second", "character_id": 0, "kind": "neutral"},
                  {"name": "Cy Friend", "standing": "blue"},
                  {"name": "Di Ours", "ours": true},
                  {"name": "ana prime"},
                  {"name": "x"}
                ]}"#,
        );
        let local = &told.watched[&at("HED-GP")];
        assert_eq!(local.read, NOW - 5);
        let names: Vec<_> = local.pilots.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Ana Prime", "Bo Second"]);
        assert_eq!(local.pilots[0].id, Some(1001));
        assert_eq!(local.pilots[0].ship, types().ship("Sabre").map(|t| t.id));
        assert_eq!(local.pilots[1].id, None);
        // Red and neutral: 3, of whom 2 are named. Four were sent who aren't
        // friends, but one twice and one with a name that can't be one.
        assert_eq!(local.others, 2);
        // By its type ID too, but no ship that doesn't exist.
        let sabre = types().ship("Sabre").unwrap().id;
        let told = streams(&format!(
            r#"{{"name": "HED-GP", "condition": "red", "pilots": [
                {{"name": "Ana Prime", "flies": {sabre}}},
                {{"name": "Bo Second", "flies": 1}},
                {{"name": "Cy Third", "flies": "Bicycle"}}]}}"#
        ));
        let flies: Vec<_> = (told.watched[&at("HED-GP")].pilots.iter())
            .map(|p| p.ship)
            .collect();
        assert_eq!(flies, [Some(sabre), None, None]);
        // Red, and nobody said who: somebody is there.
        let told = streams(r#"{"name": "HED-GP", "condition": "red"}"#);
        assert_eq!(told.watched[&at("HED-GP")].others, 1);
    }

    #[test]
    fn a_cyno_or_a_neutral_is_hostile() {
        let told = streams(
            r#"{"name": "HED-GP", "condition": "cyno", "live": true,
                "kinds": {"blops": 1, "cyno": 1, "hostile": 1},
                "local": {"age_s": 0.2, "status": "ok", "current": true, "empty": false,
                          "counts": {"blue": 4, "hostiles": 5, "neut": 0, "red": 3, "total": 9}},
                "pilots": [
                  {"name": "Ana Prime", "kind": "cyno", "cyno": true, "standing": "red",
                   "flies": {"name": "Sabre", "type_id": 22456, "seen": "anything"}},
                  {"name": "Bo Second", "kind": "blops", "standing": "red",
                   "flies": {"name": "Widow"}},
                  {"name": "Cy Third", "kind": "hostile", "standing": "purple", "flies": null},
                  {"name": "Di Fourth", "flies": {"type_id": 1, "name": "Bicycle"}}
                ]}"#,
        );
        let local = &told.watched[&at("HED-GP")];
        assert_eq!(local.read, NOW - 1);
        let flies: Vec<_> = (local.pilots.iter())
            .map(|p| (p.name.as_str(), p.ship))
            .collect();
        let ship = |name: &str| types().ship(name).map(|t| t.id);
        assert_eq!(
            flies,
            [
                ("Ana Prime", ship("Sabre")),
                ("Bo Second", ship("Widow")),
                ("Cy Third", None),
                ("Di Fourth", None)
            ]
        );
        let sides: Vec<_> = local.pilots.iter().map(|p| p.side).collect();
        assert_eq!(sides, [Some(Side::Red), Some(Side::Red), None, None]);
        // Hostiles counts 5, more than red and neutral together.
        assert_eq!(local.others, 1);
        for condition in ["neut", "Neutral", "hostile", "blops", "red_cyno"] {
            let told = streams(&format!(
                r#"{{"name": "HED-GP", "condition": "{condition}"}}"#
            ));
            assert_eq!(told.watched[&at("HED-GP")].others, 1, "{condition}");
        }
    }

    #[test]
    fn an_unknown_word_with_hostiles_is_hostile() {
        let told = streams(
            r#"{"name": "HED-GP", "condition": "purple", "local": {"counts": {"hostiles": 2}}},
               {"name": "GE-8JV", "pilots": [{"name": "Ana Prime", "standing": "red"}]},
               {"name": "Jita", "condition": "purple",
                "pilots": [{"name": "Cy Friend", "standing": "blue"}],
                "local": {"counts": {"blue": 1, "red": 0}}},
               {"name": "Amarr", "condition": "purple"}"#,
        );
        assert_eq!(told.watched[&at("HED-GP")].others, 2);
        let named = &told.watched[&at("GE-8JV")];
        assert_eq!(
            (named.pilots[0].name.as_str(), named.others),
            ("Ana Prime", 0)
        );
        // Only friends, or nobody: it can't be told.
        assert_eq!(told.watched.len(), 2);
        assert_eq!(told.unread, 2);
    }

    #[test]
    fn a_reader_that_does_not_read_is_unknown() {
        for status in ["idle", "off", "unread", "unconf", "nolist", "IDLE"] {
            let told = streams(&format!(
                r#"{{"name": "HED-GP", "condition": "cyno", "live": true,
                     "local": {{"status": "{status}", "age_s": 1, "counts": {{"red": 3}}}}}}"#
            ));
            assert!(told.watched.is_empty(), "{status}");
            assert_eq!(told.unread, 1);
        }
        let told = streams(
            r#"{"name": "HED-GP", "condition": "green", "local": {"status": "ok", "age_s": 1}}"#,
        );
        assert_eq!(told.watched[&at("HED-GP")].others, 0);
    }

    #[test]
    fn says_why_a_stream_is_left_out_once() {
        let mut said = Said::default();
        let (hed, jita) = (Some(at("HED-GP")), Some(at("Jita")));
        let none = BTreeMap::new();
        let off = Dropped {
            system: hed,
            why: "off",
        };
        let other = Dropped {
            why: "other",
            ..off
        };
        let jita_off = Dropped {
            system: jita,
            ..off
        };
        assert_eq!(news(&mut said, &none, &[off, jita_off]), [off, jita_off]);
        assert_eq!(news(&mut said, &none, &[off]), []);
        // Until it changes.
        assert_eq!(news(&mut said, &none, &[other]), [other]);
        let local = Local {
            read: NOW,
            pilots: Vec::new(),
            others: 0,
        };
        let read = BTreeMap::from([(at("HED-GP"), local)]);
        assert_eq!(news(&mut said, &read, &[]), []);
        assert_eq!(news(&mut said, &none, &[other]), [other]);
        assert_eq!(news(&mut said, &none, &[other]), []);
        // A system read in the same answer, or left out twice in it, isn't
        // news each time.
        for _ in 0..3 {
            assert_eq!(news(&mut said, &read, &[off]), []);
        }
        assert_eq!(news(&mut said, &none, &[off, other]), [off]);
        assert_eq!(news(&mut said, &none, &[off, other]), []);
        // Of no system: once for each reason.
        let unknown = Dropped {
            system: None,
            why: "unknown",
        };
        let unnamed = Dropped {
            why: "unnamed",
            ..unknown
        };
        assert_eq!(
            news(&mut said, &none, &[unknown, unnamed]),
            [unknown, unnamed]
        );
        assert_eq!(news(&mut said, &none, &[unknown]), []);
    }

    #[test]
    fn what_is_not_read_now_is_unknown() {
        let told = streams(
            r#"{"name": "HED-GP", "condition": "green", "live": false},
               {"name": "GE-8JV", "condition": "red", "live": false, "local": {"age_s": 600}},
               {"name": "Nowhere", "condition": "green"},
               {"condition": "green"},
               "HED-GP", 7, null"#,
        );
        assert_eq!(told.watched.len(), 1);
        assert_eq!(told.watched[&at("GE-8JV")].read, NOW - 600);
        assert_eq!(told.unread, 6);
    }

    #[test]
    fn nothing_it_says_is_too_much() {
        let long = "A".repeat(TEXT + 1);
        let pilots: Vec<String> = (0..300)
            .map(|n| format!(r#"{{"name": "Pilot {n:03}", "character_id": {}}}"#, n + 1))
            .collect();
        let text = format!(
            r#"{{"name": "HED-GP", "condition": "red", "pilots": [{}],
                 "local": {{"counts": {{"red": 1e30, "neut": -1}}, "age_s": 1e300}}}},
               {{"name": "{long}", "condition": "red"}}"#,
            pilots.join(",")
        );
        let told = streams(&text);
        let local = &told.watched[&at("HED-GP")];
        assert_eq!(local.pilots.len(), PILOTS);
        assert_eq!(local.others, 300 - PILOTS as u32);
        assert_eq!(local.read, NOW - OLDEST as i64);
        assert_eq!(told.unread, 1);
    }
}
