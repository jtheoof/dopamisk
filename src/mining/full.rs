//! What ore is worth by the m³.

use super::tally::Amount;
use crate::mining::words::short;

/// "232 ISK per m³".
pub fn each_m3(amount: &Amount) -> Option<String> {
    let each = amount.isk / amount.m3.max(1.);
    (each > 0.).then(|| format!("{} ISK per m³", short(each)))
}
