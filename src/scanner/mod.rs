//! The Intel Scanner, without its window (see `panel::screens::scanner`):
//! pilots copied from Local's member list, or a d-scan, and what can be
//! found out about them.
//!
//! - `parse`: whether a text is one of the two, and what's in it.
//! - `dscan`: a d-scan by ship class, ship, structure and the rest.
//! - `pilots`: who the pilots are, the table's columns, the totals.
//! - `fleet`: whom the player left out as their fleet.
//! - `load`: asks EVE's public API and zKillboard, in steps (with
//!   `crate::pilots`).
//! - `clipboard`: tells when a list or a d-scan is copied in the game.
//! - `probes`: the Probe Scanner's results.
//! - `picture`: a scan as an image, to share.
//!
//! Based on Rift's Intel Scanner.

pub mod clipboard;
pub mod dscan;
pub mod fleet;
pub mod focus;
pub mod load;
pub mod parse;
pub mod picture;
pub mod pilots;
pub mod probes;

/// `n` with a comma every three digits, as in the game.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_apart() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (1234567, "1,234,567"),
        ] {
            assert_eq!(thousands(n), text);
        }
    }
}
