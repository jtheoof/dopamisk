//! The local date and time, without a date library: the system clock,
//! shifted by the C library's zone rules (Linux; UTC elsewhere), turned
//! into a civil date.

use std::time::SystemTime;

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "2026-12-26", of a Unix time, in UTC.
pub fn day(secs: i64) -> String {
    let LocalTime {
        year, month, day, ..
    } = LocalTime::from_secs(secs);
    format!("{year}-{month:02}-{day:02}")
}

/// A local date and time, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl LocalTime {
    /// Now.
    pub fn now() -> Self {
        Self::at(SystemTime::now())
    }

    /// When something was, as a file's date.
    pub fn at(time: SystemTime) -> Self {
        let secs = time
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        #[cfg(unix)]
        let secs = {
            // Shift to local time with the C library's zone rules.
            let t = secs as nix::libc::time_t;
            let mut tm: nix::libc::tm = unsafe { std::mem::zeroed() };
            if unsafe { !nix::libc::localtime_r(&t, &mut tm).is_null() } {
                secs + tm.tm_gmtoff as i64
            } else {
                secs
            }
        };
        Self::from_secs(secs)
    }

    /// The civil date and time `secs` seconds after 1970-01-01 00:00.
    pub fn from_secs(secs: i64) -> Self {
        let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        LocalTime {
            year: yoe + era * 400 + i64::from(month <= 2),
            month,
            day,
            hour: rem / 3600,
            minute: rem % 3600 / 60,
            second: rem % 60,
        }
    }

    /// "Today at 14:05", "24 December at 20:31" and "24 December 2025 at 20:31".
    pub fn said(&self, now: &LocalTime) -> String {
        let at = format!("at {:02}:{:02}", self.hour, self.minute);
        let month = MONTHS[(self.month - 1).clamp(0, 11) as usize];
        match (self.year == now.year, self.month == now.month) {
            (true, true) if self.day == now.day => format!("Today {at}"),
            (true, _) => format!("{} {month} {at}", self.day),
            (false, _) => format!("{} {month} {} {at}", self.day, self.year),
        }
    }

    /// `YYYYmmdd-HHMMSS`.
    pub fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// What [`Self::compact`] wrote, with anything after it.
    pub fn of_compact(text: &str) -> Option<Self> {
        let part = |at: std::ops::Range<usize>| -> Option<i64> {
            let part = text.get(at)?;
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            part.parse().ok().filter(|_| digits)
        };
        let (month, day) = (part(4..6)?, part(6..8)?);
        let there = (1..=12).contains(&month) && (1..=31).contains(&day);
        (there && text.get(8..9) == Some("-")).then_some(LocalTime {
            year: part(0..4)?,
            month,
            day,
            hour: part(9..11)?,
            minute: part(11..13)?,
            second: part(13..15)?,
        })
    }

    /// `YYYY-mm-ddTHH-MM-SS`: ISO 8601 with dashes for colons, for file
    /// names.
    pub fn file_stamp(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}-{:02}-{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// How long ago, in a word: "12s", "3m", "1h 05m", and from two days on "3d".
pub fn ago(secs: i64) -> String {
    match secs.max(0) {
        s @ ..60 => format!("{s}s"),
        s @ ..3600 => format!("{}m", s / 60),
        s @ ..172_800 => format!("{}h {:02}m", s / 3600, s / 60 % 60),
        s => format!("{}d", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_ago() {
        // The first is a clock a little behind.
        let said = [-3, 0, 59, 60, 3599, 3660].map(ago);
        assert_eq!(said, ["0s", "0s", "59s", "1m", "59m", "1h 01m"]);
        assert_eq!(
            [172_799, 172_800, 300_000].map(ago),
            ["47h 59m", "2d", "3d"]
        );
    }

    #[test]
    fn says_when_something_was() {
        let at = |text: &str| LocalTime::of_compact(text).unwrap();
        let now = at("20261226-153000");
        assert_eq!(at("20261226-090507").said(&now), "Today at 09:05");
        assert_eq!(at("20261126-203100").said(&now), "26 November at 20:31");
        assert_eq!(
            at("20251226-203100").said(&now),
            "26 December 2025 at 20:31"
        );
        for odd in ["", "20261326-090507", "2026-12-26 09:05", "20261226-0905é"] {
            assert_eq!(LocalTime::of_compact(odd), None, "{odd}");
        }
    }

    #[test]
    fn formats_a_known_instant() {
        // 2026-11-29 21:46:03 UTC.
        let t = LocalTime::from_secs(1_795_988_763);
        assert_eq!(t.compact(), "20261129-214603");
        assert_eq!(t.file_stamp(), "2026-11-29T21-46-03");
        // A leap day, and the epoch.
        assert_eq!(
            LocalTime::from_secs(951_782_400).compact(),
            "20000229-000000"
        );
        assert_eq!(LocalTime::from_secs(0).file_stamp(), "1970-01-01T00-00-00");
    }
}
