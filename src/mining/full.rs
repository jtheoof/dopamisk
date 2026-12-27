//! What's said of a site's ores by the m³ and by their names.

use super::tally::Amount;
use crate::mining::words::short;

/// "Kylixium" of "Kylixium II-Grade".
pub fn ungraded(name: &str) -> &str {
    let graded = name.rsplit_once(' ');
    graded
        .filter(|(_, last)| last.ends_with("-Grade"))
        .map_or(name, |(ore, _)| ore)
}

/// "232 ISK per m³".
pub fn each_m3(amount: &Amount) -> Option<String> {
    let each = amount.isk / amount.m3.max(1.);
    (each > 0.).then(|| format!("{} ISK per m³", short(each)))
}
