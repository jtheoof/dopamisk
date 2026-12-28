//! What the channels said of wormholes before Dopamisk was started: they're
//! there for hours, and the rest of the intel is only read from an hour back.
//! Nothing else is told of what's that old.

use super::chat_log::{self, Message, EVE_SYSTEM};
use super::read;
use super::source::{Mention, Source};
use super::state::{Hole, Report, State, CONTEXT, CONTEXT_WITHIN};
use crate::config::IntelSettings;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

/// How many names are asked about at most: those said last. A pilot whose name
/// isn't known to be one costs a report little.
const NAMES: usize = 500;

/// That there's a wormhole in a system, or that it's closed.
#[derive(Debug, Clone, PartialEq)]
pub struct OfWormhole {
    pub system: usize,
    pub says: Hole,
    pub said: Mention,
}

/// All that was said of wormholes in the intel channels from `since` to `now`
/// (Unix time), the oldest first. It's read as when it's new: with who the pilots
/// are, and with what was said just before it.
pub fn wormholes(
    logs: &Path,
    intel: &IntelSettings,
    since: i64,
    now: i64,
    ask: impl Fn(&[String]) -> read::Names,
) -> Vec<OfWormhole> {
    let wanted = |channel: &str| intel.channels.iter().any(|c| c.name == channel);
    let mut messages = chat_log::said_since(logs, since - CONTEXT_WITHIN, now, wanted);
    messages.retain(|m| m.author != EVE_SYSTEM);
    let messages = of_wormholes(messages);
    let mut names: Vec<String> = Vec::new();
    let mut known = HashSet::new();
    let last_first = messages.iter().rev();
    let possible = last_first.flat_map(|m| read::possible_names(&m.text));
    names.extend(possible.filter(|n| known.insert(n.clone())).take(NAMES));
    let names = match names.is_empty() {
        true => read::Names::new(),
        false => ask(&names),
    };

    let mut state = State::default();
    let mut reports: Vec<Report> = Vec::new();
    let mut all = Vec::new();
    for m in messages {
        let tokens = read::read(&m.text, &intel.regions_of(&m.channel), &names);
        let report = Report::new(m.time, m.channel, m.author, tokens);
        let near = reports.partition_point(|r| r.time <= report.time - CONTEXT_WITHIN);
        state.forget(report.time - i64::from(intel.expire_secs));
        let (sense, about) = state.report(&report, &reports[near..]);
        let says = sense.wormhole_in(about).filter(|_| report.time >= since);
        all.extend(says.map(|(system, says)| OfWormhole {
            system,
            says,
            said: Mention::new(Source::channel(&report.channel), report.time),
        }));
        reports.push(report);
    }
    all
}

/// Those that may tell of a wormhole, and those just before them in their
/// channel: "wh rolled" is of the system that was spoken of.
fn of_wormholes(messages: Vec<Message>) -> Vec<Message> {
    let mut wanted = BTreeSet::new();
    for (i, m) in messages.iter().enumerate() {
        if !read::may_tell_of_wormhole(&m.text) {
            continue;
        }
        wanted.insert(i);
        let before = messages[..i].iter().enumerate().rev();
        let before = before.take_while(|(_, b)| m.time - b.time < CONTEXT_WITHIN);
        let before = before.filter(|(_, b)| b.channel == m.channel);
        wanted.extend(before.take(CONTEXT).map(|(i, _)| i));
    }
    let messages = messages.into_iter().enumerate();
    let messages = messages.filter(|(i, _)| wanted.contains(i));
    messages.map(|(_, m)| m).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IntelChannel;
    use crate::eve_data::universe;
    use crate::intel::chat_log::parse_time;
    use crate::intel::wormholes::Wormholes;
    use Hole::{Closed, Open};

    const NOW: &str = "28 23:59:59";

    /// What a client logs from a login on: day and time of each message.
    fn log(dir: &Path, channel: &str, started: &str, character: u64, lines: &[&str]) {
        let mut text = format!(
            "\u{feff}\r\n  Channel Name:    {channel}\r\n  Listener:        Main{character}\r\n"
        );
        for line in lines {
            let (time, said) = line.split_at("27 10:00:00".len());
            text += &format!("\u{feff}[ 2026.12.{time} ]{said}\r\n");
        }
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let name = format!(
            "{}_202612{started}_{character}.txt",
            channel.replace(' ', "+")
        );
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    fn at(time: &str) -> i64 {
        parse_time(&format!("2026.12.{time}")).unwrap()
    }

    fn settings(channels: &[&str]) -> IntelSettings {
        let mut intel = IntelSettings::default();
        let channel = |name: &&str| IntelChannel {
            name: name.to_string(),
            region: None,
        };
        intel.channels = channels.iter().map(channel).collect();
        intel
    }

    /// The system, what's said of it and when.
    fn said(dir: &Path, channels: &[&str], since: &str) -> Vec<(String, Hole, i64)> {
        let nobody = |_: &[String]| read::Names::new();
        let all = wormholes(dir, &settings(channels), at(since), at(NOW), nobody);
        let name = |s: usize| universe().systems[s].name.clone();
        let all = all.into_iter();
        all.map(|w| (name(w.system), w.says, w.said.time)).collect()
    }

    fn told(system: &str, says: Hole, time: &str) -> (String, Hole, i64) {
        (system.to_string(), says, at(time))
    }

    #[test]
    fn reads_all_logs_of_yesterday_and_today_in_order() {
        let dir = crate::test_dir::TestDir::new();
        let yesterday = [
            "27 09:00:00 Scout > V-3YG7 wh",
            "27 20:00:00 Scout > HED-GP wh",
            "27 20:00:30 Scout > SV5-8N  Bob  +3",
            "27 21:00:00 Scout > GE-8JV wh",
        ];
        log(&dir, "some intel", "27_080000", 1, &yesterday);
        // Another client heard it too, a little later.
        let same = [
            "27 20:00:02 Scout > HED-GP wh",
            "27 21:00:01 Scout > GE-8JV wh",
        ];
        log(&dir, "some intel", "27_190000", 2, &same);
        // Both were started again since.
        let today = [
            "28 01:00:00 EVE System > Channel MOTD: 36N-HZ wh",
            "28 02:00:00 Bob > HED-GP wh closed",
            "28 08:00:00 Bob > SV5-8N clr",
        ];
        log(&dir, "some intel", "28_010000", 1, &today);
        log(&dir, "some intel", "28_013000", 2, &today[1..]);
        log(
            &dir,
            "other intel",
            "28_010000",
            1,
            &["28 03:00:00 Bob > HED-GP wh"],
        );
        log(
            &dir,
            "Corp",
            "28_010000",
            1,
            &["28 03:00:00 Bob > 9KOE-A wh"],
        );

        let hed = told("HED-GP", Open, "27 20:00:00");
        let ge = told("GE-8JV", Open, "27 21:00:00");
        let closed = told("HED-GP", Closed, "28 02:00:00");
        let all = said(&dir, &["some intel"], "27 12:00:00");
        assert_eq!(all, [hed.clone(), ge.clone(), closed.clone()]);
        // Over all the channels, in the order it was said.
        let all = said(&dir, &["some intel", "other intel"], "27 12:00:00");
        let again = told("HED-GP", Open, "28 03:00:00");
        assert_eq!(all, [hed, ge, closed.clone(), again]);
        // Only as far back as they're kept.
        assert_eq!(said(&dir, &["some intel"], "28 00:00:00"), [closed]);
        assert!(said(&dir, &[], "27 12:00:00").is_empty());
    }

    #[test]
    fn a_closed_one_without_its_system_is_of_the_one_just_spoken_of() {
        let dir = crate::test_dir::TestDir::new();
        // A login between the two, and what's said elsewhere.
        log(
            &dir,
            "some intel",
            "27_190000",
            1,
            &["27 23:59:00 Scout > HED-GP wh"],
        );
        log(
            &dir,
            "some intel",
            "28_000010",
            1,
            &["28 00:01:00 Scout > wh rolled"],
        );
        log(
            &dir,
            "other intel",
            "28_000010",
            1,
            &["28 00:00:30 Bob > GE-8JV wh"],
        );
        let channels = ["some intel", "other intel"];
        let closed = told("HED-GP", Closed, "28 00:01:00");
        let all = said(&dir, &channels, "27 12:00:00");
        assert_eq!(all.last(), Some(&closed));
        assert_eq!(all.len(), 3);
        // Also if it was reported just before they're read from.
        let all = said(&dir, &channels, "28 00:00:45");
        assert_eq!(all, [closed]);
    }

    #[test]
    fn who_the_pilots_are_is_only_asked_for_wormholes() {
        let dir = crate::test_dir::TestDir::new();
        let lines = [
            "27 14:00:00 Scout > HED-GP  Ana Prime  +2",
            "27 20:00:00 Scout > HED-GP  Mira Testpilot  wh",
        ];
        log(&dir, "some intel", "27_120000", 1, &lines);
        let intel = settings(&["some intel"]);
        let all = wormholes(&dir, &intel, at("27 12:00:00"), at(NOW), |names| {
            assert!(names.iter().any(|n| n == "Mira Testpilot"));
            assert!(!names.iter().any(|n| n.contains("Ana")));
            read::Names::new()
        });
        assert_eq!(all.len(), 1);
        let quiet = settings(&["another"]);
        wormholes(&dir, &quiet, 0, at(NOW), |_| {
            unreachable!("nobody was named")
        });
    }

    #[test]
    fn only_the_last_names_are_asked_for() {
        let dir = crate::test_dir::TestDir::new();
        let lines: Vec<String> = (0..2 * NAMES)
            .map(|n| {
                let name: String = (n.to_string().bytes())
                    .map(|digit| char::from(digit - b'0' + b'a'))
                    .collect();
                format!(
                    "27 1{}:{:02}:{:02} Scout > HED-GP  Pilot{name}  wh",
                    n / 3600,
                    n / 60 % 60,
                    n % 60
                )
            })
            .collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        log(&dir, "some intel", "27_100000", 1, &lines);
        let intel = settings(&["some intel"]);
        let all = wormholes(&dir, &intel, at("27 10:00:00"), at(NOW), |names| {
            assert_eq!(names.len(), NAMES);
            assert!(names.iter().any(|n| n == "Pilotjjj"), "the last");
            assert!(!names.iter().any(|n| n == "Pilota"), "the first");
            read::Names::new()
        });
        assert_eq!(all.len(), 2 * NAMES, "each still tells of its wormhole");
    }

    #[test]
    fn a_line_from_the_future_is_not_true() {
        let dir = crate::test_dir::TestDir::new();
        let lines = [
            "27 14:00:00 Scout > HED-GP wh",
            "31 14:00:00 Scout > GE-8JV wh",
            "28 14:00:00 Scout > HED-GP wh closed",
        ];
        log(&dir, "some intel", "27_120000", 1, &lines);
        let open = told("HED-GP", Open, "27 14:00:00");
        let closed = told("HED-GP", Closed, "28 14:00:00");
        assert_eq!(said(&dir, &["some intel"], "27 12:00:00"), [open, closed]);
    }

    #[test]
    fn what_was_said_since_counts_more() {
        let dir = crate::test_dir::TestDir::new();
        let lines = [
            "27 14:00:00 Scout > HED-GP wh",
            "27 15:00:00 Scout > GE-8JV wh",
            "27 16:00:00 Scout > GE-8JV wh closed",
        ];
        log(&dir, "some intel", "27_120000", 1, &lines);
        let find = |name: &str| universe().find(name).unwrap();
        let (hed, ge) = (find("HED-GP"), find("GE-8JV"));
        // The last hour is taken in first.
        let mut known = Wormholes::default();
        let new = |time| Mention::new(Source::channel("some intel"), at(time));
        known.said(hed, Open, &new("27 18:00:00"));
        known.said(ge, Closed, &new("27 16:00:00"));
        let nobody = |_: &[String]| read::Names::new();
        let intel = settings(&["some intel"]);
        for told in wormholes(&dir, &intel, at("27 12:00:00"), at(NOW), nobody) {
            known.said(told.system, told.says, &told.said);
        }
        let open: Vec<_> = known.open(0).map(|(s, hole)| (s, hole.time)).collect();
        assert_eq!(open, [(hed, at("27 18:00:00"))]);
        assert!(known.at(ge, 0).is_some_and(|hole| !hole.is_open()));
    }

    /// A day of busy channels, made up: prints how long it takes.
    #[test]
    #[ignore = "takes a while, and only prints"]
    fn a_busy_day() {
        let dir = crate::test_dir::TestDir::new();
        let mut channels = Vec::new();
        for channel in 0..3 {
            channels.push(format!("intel {channel}"));
            for (login, hours) in [("28_000000", 0..12), ("28_120000", 12..24)] {
                let lines: Vec<String> = hours
                    .flat_map(|h| (0..600).map(move |n| (h, n / 10, n % 10 * 6, n)))
                    .map(|(h, m, s, n)| {
                        let said = match n % 60 {
                            0 => "HED-GP wh",
                            _ => "SV5-8N  Rook Mockup  Loki  Sabre  +3",
                        };
                        format!("28 {h:02}:{m:02}:{s:02} Scout > {said}")
                    })
                    .collect();
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                for client in 1..=12 {
                    log(&dir, &channels[channel], login, client, &lines);
                }
            }
        }
        // Those of other channels are only looked at.
        for n in 0..3000 {
            log(
                &dir,
                "Local",
                "28_000000",
                100 + n,
                &["28 01:00:00 Bob > hi"],
            );
        }
        let channels: Vec<&str> = channels.iter().map(String::as_str).collect();
        let start = std::time::Instant::now();
        let all = said(&dir, &channels, "28 00:00:00");
        println!("{} of wormholes, {:?}", all.len(), start.elapsed());
    }
}
