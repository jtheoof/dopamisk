//! What a character mines, from the lines of EVE's game logs
//! (`crate::alerts::game_log` follows them), without their tags:
//!
//! ```text
//! (mining) You mined 132 units of Ueganite III-Grade
//! (mining) Additional 45 units depleted from asteroid as residue
//! (mining) Critical mining success! You mined an additional 264 units of Mercoxit
//! (notify) Your Miner II has completed operations. Ship's cargo hold is full.
//! (notify) Successfully compressed Ueganite into 9,000 Compressed Ueganite.
//! (notify) 3 items were moved to your hangar in Example Station
//! (None) Jumping from HED-GP to SV5-8N
//! (notify) Following Ana Prime in warp
//! ```
//!
//! They're in the client's language: only English is read.

use super::survey::units;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Out of the rock and into the hold.
    Yield {
        ore: String,
        units: u64,
    },
    /// Out of the rock and lost. Of what the same character's last yield
    /// was: the line doesn't say.
    Residue {
        units: u64,
    },
    /// Into the hold, but not out of the rock.
    Crit {
        ore: String,
        units: u64,
    },
    HoldFull,
    /// Unit for unit. `by`: a pilot who used this character's compression,
    /// or none if it's the character's own ore.
    Compressed {
        by: Option<String>,
        ore: String,
        units: u64,
    },
    /// Moved out of the ship, into the hangar of a station or a structure: so
    /// many stacks. It doesn't say of what, nor out of which hold.
    Unloaded {
        stacks: u64,
    },
    /// Through a gate, to this system.
    Jumped {
        to: String,
    },
    /// With the fleet, somewhere: the line doesn't say where. There's none for
    /// a warp of one's own.
    Warped,
}

/// One of my characters did it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mined {
    /// Unix time.
    pub time: i64,
    pub character: String,
    pub line: Line,
}

/// `text` is without tags.
pub fn read(kind: &str, text: &str) -> Option<Line> {
    match kind {
        "mining" => mining(text),
        "notify" => notify(text),
        "None" => {
            let (_, to) = text.strip_prefix("Jumping from ")?.split_once(" to ")?;
            Some(Line::Jumped { to: to.to_string() })
        }
        _ => None,
    }
}

fn mining(text: &str) -> Option<Line> {
    if let Some(rest) = text.strip_prefix("Additional ") {
        let units = units(rest.strip_suffix(" units depleted from asteroid as residue")?)?;
        return Some(Line::Residue { units });
    }
    let of = |rest: &str| {
        let (n, ore) = rest.split_once(" units of ")?;
        Some((ore.trim().to_string(), units(n)?))
    };
    let crit = "Critical mining success! You mined an additional ";
    if let Some(rest) = text.strip_prefix(crit) {
        let (ore, units) = of(rest)?;
        return Some(Line::Crit { ore, units });
    }
    let (ore, units) = of(text.strip_prefix("You mined ")?)?;
    Some(Line::Yield { ore, units })
}

fn notify(text: &str) -> Option<Line> {
    if text.ends_with(" has completed operations. Ship's cargo hold is full.") {
        return Some(Line::HoldFull);
    }
    let to_hangar = [
        " items were moved to your hangar in ",
        " item was moved to your hangar in ",
    ];
    if let Some((n, _)) = to_hangar.iter().find_map(|says| text.split_once(says)) {
        return units(n).map(|stacks| Line::Unloaded { stacks });
    }
    if text.starts_with("Following ") && text.ends_with(" in warp") {
        return Some(Line::Warped);
    }
    if let Some(rest) = text.strip_prefix("Successfully compressed ") {
        let (ore, into) = rest.split_once(" into ")?;
        let (n, _) = into.split_once(' ')?;
        return Some(Line::Compressed {
            by: None,
            ore: ore.to_string(),
            units: units(n)?,
        });
    }
    let text = text.strip_suffix(" using your compression services.")?;
    let (who, what) = text.split_once(" compressed ")?;
    let (n, ore) = what.split_once(' ')?;
    Some(Line::Compressed {
        by: Some(who.to_string()),
        ore: ore.to_string(),
        units: units(n)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_mined() {
        let ore = |s: &str| s.to_string();
        for (kind, text, line) in [
            (
                "mining",
                "You mined 132 units of Ueganite III-Grade",
                Line::Yield {
                    ore: ore("Ueganite III-Grade"),
                    units: 132,
                },
            ),
            (
                "mining",
                "Additional 45 units depleted from asteroid as residue",
                Line::Residue { units: 45 },
            ),
            (
                "mining",
                "Critical mining success! You mined an additional 1,264 units of Mercoxit",
                Line::Crit {
                    ore: ore("Mercoxit"),
                    units: 1264,
                },
            ),
            (
                "notify",
                "Your Modulated Strip Miner II has completed operations. Ship's cargo hold is \
                 full.",
                Line::HoldFull,
            ),
            (
                "notify",
                "Successfully compressed Ueganite into 9,000 Compressed Ueganite.",
                Line::Compressed {
                    by: None,
                    ore: ore("Ueganite"),
                    units: 9000,
                },
            ),
            (
                "notify",
                "Ana Prime compressed 9,000 Blue Ice using your compression services.",
                Line::Compressed {
                    by: Some("Ana Prime".into()),
                    ore: ore("Blue Ice"),
                    units: 9000,
                },
            ),
            (
                "None",
                "Jumping from HED-GP to SV5-8N",
                Line::Jumped {
                    to: "SV5-8N".into(),
                },
            ),
            ("notify", "Following Ana Prime in warp", Line::Warped),
            (
                "notify",
                "1,023 items were moved to your hangar in Example Station",
                Line::Unloaded { stacks: 1023 },
            ),
            (
                "notify",
                "1 item was moved to your hangar in HED-GP - Made Up Refinery",
                Line::Unloaded { stacks: 1 },
            ),
        ] {
            assert_eq!(read(kind, text), Some(line), "{text}");
        }
    }

    #[test]
    fn other_lines() {
        for (kind, text) in [
            ("mining", "You mined some units of Veldspar"),
            ("mining", ""),
            ("notify", "Ship stopping"),
            ("notify", "3 items were moved to your cargo hold"),
            (
                "notify",
                "Your Mining Foreman Burst II has applied bonuses to 3 fleet members.",
            ),
            ("combat", "You mined 132 units of Veldspar"),
        ] {
            assert_eq!(read(kind, text), None, "{text}");
        }
    }
}
