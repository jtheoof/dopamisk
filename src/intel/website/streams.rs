//! The streams format: a list of the systems a website watches, each with
//! what it knows of its Local. Only what Dopamisk needs is read, and none of
//! it is trusted: names and words are short, and so many pilots of a system
//! are, the others are counted.

use super::{gather, Clock, Kind, Local, Named, Told, OTHERS};
use crate::eve_api::is_pilot_name;
use crate::eve_data::{types, universe};
use serde_json::Value;

/// The longest name or word read: a longer one isn't one.
const TEXT: usize = 64;
/// The pilots read of a system. The others count, without their names.
const PILOTS: usize = 50;
/// A read older than this, in seconds, is as old as this: it's long unknown.
const OLDEST: f64 = 86_400.0;

/// What `streams` tell, received at `now`, by our clock.
pub fn read(streams: Vec<Value>, now: i64) -> Told {
    let all = streams.len();
    let (watched, unread) = gather(streams.iter().map(|s| stream(s, now)), all);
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

/// Short text, without the spaces around it.
fn text(value: Option<&Value>) -> Option<&str> {
    let text = value?.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= TEXT).then_some(text)
}

fn count(value: Option<&Value>) -> u32 {
    let count = value.and_then(Value::as_u64).unwrap_or(0);
    count.min(u64::from(OTHERS)) as u32
}

/// Who is in a system's Local, and since when. Not what isn't read now and
/// doesn't say when it was, nor what isn't said to be clear or not: it's
/// unknown.
fn stream(stream: &Value, now: i64) -> Option<(usize, Local)> {
    let name = text(stream.get("name")).or_else(|| text(stream.get("system")))?;
    let system = universe().find(name)?;
    let local = (stream.get("local")).filter(|l| l.is_object());
    let field = |name: &str| local.and_then(|l| l.get(name)).or(stream.get(name));
    let age = (field("age_s").and_then(Value::as_f64)).filter(|a| a.is_finite() && *a >= 0.0);
    let live = stream.get("live").and_then(Value::as_bool);
    if live == Some(false) && age.is_none() {
        return None;
    }
    let read = now - age.map_or(0, |age| age.min(OLDEST).ceil() as i64);
    let condition = text(stream.get("condition"))?.to_ascii_lowercase();
    if matches!(condition.as_str(), "green" | "clear") {
        let (pilots, others) = (Vec::new(), 0);
        return Some((
            system,
            Local {
                read,
                pilots,
                others,
            },
        ));
    }
    if !condition.starts_with("red") {
        return None;
    }
    let sent: &[Value] =
        (stream.get("pilots").and_then(Value::as_array)).map_or(&[], Vec::as_slice);
    let hostile: Vec<&Value> = sent.iter().filter(|p| !is_friend(p)).collect();
    let mut pilots: Vec<Named> = Vec::new();
    for pilot in hostile.iter().take(PILOTS).filter_map(|p| named(p)) {
        if !(pilots.iter()).any(|p| p.name.eq_ignore_ascii_case(&pilot.name)) {
            pilots.push(pilot);
        }
    }
    let counts = field("counts");
    let counted = |of: &str| count(counts.and_then(|c| c.get(of)));
    let sent = hostile.len().min(OTHERS as usize) as u32;
    // It's red: somebody is there, whether they're named or counted or not.
    let there = (counted("red") + counted("neut")).max(sent).max(1);
    let others = there.saturating_sub(pilots.len() as u32);
    let local = Local {
        read,
        pilots,
        others,
    };
    Some((system, local))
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
    })
}

/// A ship by its English name or its type ID: not what isn't one.
fn ship(flies: &Value) -> Option<u32> {
    match flies.as_u64() {
        Some(id) => u32::try_from(id).ok().filter(|&id| types().is_ship(id)),
        None => types().ship(text(Some(flies))?).map(|t| t.id),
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
