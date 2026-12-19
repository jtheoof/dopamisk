//! How long, and until when, as websites write it: "4h 21m", "1200 min",
//! "04:21:33", "2026-12-19 04:21", in the game's languages.

use crate::pilots::stats::date;

const MINUTE: f64 = 60.;
const HOUR: f64 = 3600.;
const DAY: f64 = 24. * HOUR;
/// A longer wait than this is something else.
const LONGEST: f64 = 60. * DAY;

/// What a number with no unit counts in, by its column's title: "Respawn
/// (min)".
pub fn unit_in(title: &str) -> Option<f64> {
    let title = title.to_lowercase();
    let words = title.split(|c: char| !c.is_alphanumeric());
    words
        .filter(|w| w.chars().count() > 1)
        .find_map(seconds_of)
        .filter(|&s| s > 1.)
}

fn seconds_of(unit: &str) -> Option<f64> {
    Some(match unit {
        "w" | "week" | "weeks" | "woche" | "wochen" | "semaine" | "semaines" | "semana"
        | "semanas" | "неделя" | "недели" | "нед" => 7. * DAY,
        "d" | "day" | "days" | "t" | "tag" | "tage" | "tagen" | "j" | "jour" | "jours" | "día"
        | "días" | "dia" | "dias" | "д" | "дн" | "день" | "дня" | "дней" | "日" | "天" | "일" => {
            DAY
        }
        "h" | "hr" | "hrs" | "hour" | "hours" | "std" | "stunde" | "stunden" | "heure"
        | "heures" | "hora" | "horas" | "ч" | "час" | "часа" | "часов" | "時間" | "小时"
        | "小時" | "时" | "시간" => HOUR,
        "m" | "min" | "mins" | "minute" | "minutes" | "minuten" | "minuto" | "minutos" | "м"
        | "мин" | "минута" | "минуты" | "минут" | "分" | "分钟" | "분" => {
            MINUTE
        }
        "s" | "sec" | "secs" | "second" | "seconds" | "sek" | "sekunde" | "sekunden"
        | "seconde" | "secondes" | "segundo" | "segundos" | "с" | "сек" | "секунда" | "секунды"
        | "секунд" | "秒" | "초" => 1.,
        _ => return None,
    })
}

/// "4h 21m 15s", "1,5 h", "4:21" (hours), "1:04:21:33", in seconds. A bare
/// number counts in `unit`. None if there's anything else in `text`.
pub fn duration(text: &str, unit: Option<f64>) -> Option<i64> {
    let text = text.trim().to_lowercase();
    let text = text.strip_prefix("in ").unwrap_or(&text);
    let text = text.trim_start_matches(['~', '≈', '<']).trim();
    if text.is_empty() || text.len() > 60 {
        return None;
    }
    let seconds = clock(text).or_else(|| with_units(text, unit))?;
    (seconds <= LONGEST).then_some(seconds.round() as i64)
}

fn clock(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.split(':').collect();
    let digits = |p: &&str| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if !(2..=4).contains(&parts.len()) || !parts.iter().all(digits) {
        return None;
    }
    let n: Vec<f64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
    Some(match n[..] {
        [h, m] => h * HOUR + m * MINUTE,
        [h, m, s] => h * HOUR + m * MINUTE + s,
        [d, h, m, s] => d * DAY + h * HOUR + m * MINUTE + s,
        _ => return None,
    })
}

fn with_units(text: &str, unit: Option<f64>) -> Option<f64> {
    let mut total = 0.;
    let mut rest = text;
    let mut parts = 0;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','));
        let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
        // "1,200 min" is a thousand, "1,5 h" one and a half.
        let number = number.trim_end_matches(',');
        let number: f64 = match number.split_once(',') {
            Some((whole, part)) if part.len() == 3 => format!("{whole}{part}").parse().ok()?,
            _ => number.replace(',', ".").parse().ok()?,
        };
        let after = after.trim_start();
        if after.is_empty() && parts == 0 {
            return Some(number * unit?);
        }
        let end = after.find(|c: char| !c.is_alphabetic());
        let (word, after) = after.split_at(end.unwrap_or(after.len()));
        total += number * seconds_of(word)?;
        parts += 1;
        let after = after.trim_start_matches(['.', ',', ' ', '\u{a0}']);
        let and = ["and ", "und ", "et ", "y ", "и "];
        rest = and
            .iter()
            .find_map(|a| after.strip_prefix(a))
            .unwrap_or(after)
            .trim_start();
    }
    (parts > 0).then_some(total)
}

/// "2026-12-19 04:21", "2026.12.19 04:21:33", "2026-12-19T04:21:33Z", with
/// an offset or in EVE time, or a Unix time, as Unix time.
pub fn instant(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if digits(text) {
        return match text.len() {
            10 => text.parse().ok(),
            13 => text.parse::<i64>().ok().map(|ms| ms / 1000),
            _ => None,
        };
    }
    let day = date(&text.get(..10)?.replace(['.', '/'], "-"))?;
    let time = text.get(10..)?;
    let time = time
        .strip_prefix(['T', ' '])?
        .trim_end_matches(" UTC")
        .trim_end_matches(" EVE");
    let (time, offset) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], offset(&time[at..])?),
        None => (time, 0),
    };
    let time = time.split('.').next()?.trim();
    let mut parts = time.split(':');
    let mut part = |below: i64| {
        let part = parts.next()?;
        let n: i64 = (digits(part) && part.len() <= 2)
            .then(|| part.parse().ok())
            .flatten()?;
        (n < below).then_some(n)
    };
    let (hour, minute) = (part(24)?, part(60)?);
    let second = part(61).unwrap_or(0);
    Some(day + hour * 3600 + minute * 60 + second - offset)
}

/// "Z", "+02:00" or "-0500", in seconds.
fn offset(text: &str) -> Option<i64> {
    if text == "Z" {
        return Some(0);
    }
    let sign = if text.starts_with('-') { -1 } else { 1 };
    let digits: String = text[1..].chars().filter(|&c| c != ':').collect();
    if digits.len() != 4 {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    Some(sign * (n / 100 * 3600 + n % 100 * 60))
}

/// How long, in two parts: "2d 4h", "4h 21m", "21m", "less than 1m".
pub fn span(secs: i64) -> String {
    let minutes = secs / 60;
    if minutes < 1 {
        return "less than 1m".into();
    }
    let (days, hours, left) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => format!("{left}m"),
        (0, _) => format!("{hours}h {left:02}m"),
        _ => format!("{days}d {hours}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        let hms = |h: i64, m: i64, s: i64| Some(h * 3600 + m * 60 + s);
        for (text, seconds) in [
            ("4h 21m 15s", hms(4, 21, 15)),
            ("4h21m", hms(4, 21, 0)),
            ("in 14 m 56 s", hms(0, 14, 56)),
            ("1200 min", hms(0, 1200, 0)),
            ("1,200 min", hms(0, 1200, 0)),
            ("1.5 h", hms(1, 30, 0)),
            ("1,5 Std.", hms(1, 30, 0)),
            ("2 days, 3 hours and 5 minutes", hms(51, 5, 0)),
            ("1 j 2 h", hms(26, 0, 0)),
            ("4 ч 21 мин", hms(4, 21, 0)),
            ("4時間21分", hms(4, 21, 0)),
            ("4:21", hms(4, 21, 0)),
            ("04:21:33", hms(4, 21, 33)),
            ("1:04:21:33", hms(28, 21, 33)),
            ("0s", Some(0)),
        ] {
            assert_eq!(duration(text, None), seconds, "{text}");
        }
        for text in [
            "",
            "-",
            "12",
            "N/A",
            "Available",
            "5 minutes ago",
            "4h left over",
            "12:30 pm",
            "3 Veldspar",
            "9999 days",
            "2026-12-19 04:21",
            "1.2.3 h",
            "HED-GP",
        ] {
            assert_eq!(duration(text, None), None, "{text}");
        }
    }

    #[test]
    fn a_bare_number_counts_in_the_titles_unit() {
        assert_eq!(unit_in("Respawn (min)"), Some(MINUTE));
        assert_eq!(unit_in("Hours to respawn"), Some(HOUR));
        assert_eq!(unit_in("Respawn Time"), None);
        assert_eq!(unit_in("Today's sites"), None);
        assert_eq!(duration("600", unit_in("Respawn (min)")), Some(36_000));
    }

    #[test]
    fn instants() {
        let at = Some(1_797_654_060); // 2026-12-19 04:21 in EVE.
        for text in [
            "2026-12-19 04:21",
            "2026.12.19 04:21:00",
            "2026-12-19T04:21:00Z",
            "2026-12-19T04:21:00.000Z",
            "2026-12-19T06:21:00+02:00",
            "2026-12-18T23:21:00-0500",
            "2026-12-19 04:21 EVE",
            "1797654060",
            "1797654060000",
        ] {
            assert_eq!(instant(text), at, "{text}");
        }
        for text in [
            "",
            "600",
            "2026-12-19",
            "04:21",
            "2026-13-19 04:21",
            "日本語日本語日本語",
        ] {
            assert_eq!(instant(text), None, "{text}");
        }
    }

    #[test]
    fn spans() {
        let all = [
            (59, "less than 1m"),
            (60, "1m"),
            (3600, "1h 00m"),
            (15_670, "4h 21m"),
        ];
        for (secs, says) in all
            .into_iter()
            .chain([(-5, "less than 1m"), (187_200, "2d 4h")])
        {
            assert_eq!(span(secs), says);
        }
    }
}
