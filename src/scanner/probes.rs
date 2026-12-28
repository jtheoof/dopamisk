//! The Probe Scanner's results, copied in the game: which signatures and
//! anomalies there are, and which of them are wormholes.

/// What the client calls the group of all wormholes, in each of its languages.
const WORMHOLES: [&str; 8] = [
    "Wormhole",
    "Wurmloch",
    "Trou de ver",
    "Agujero de gusano",
    "Червоточина",
    "ワームホール",
    "웜홀",
    "虫洞",
];
/// A longer text isn't looked at.
const LONGEST: usize = 1 << 17;
/// Nor are more results than this: no system has nearly as many.
const MOST: usize = 300;

/// A line of the results: "ABC-123", what it is ("Cosmic Signature"), its
/// group ("Wormhole"), its name, the signal and the distance.
pub struct Line<'a> {
    pub id: &'a str,
    kind: &'a str,
    /// "" until it's scanned some way, as the name is until it's scanned down.
    group: &'a str,
    pub name: &'a str,
    pub distance: &'a str,
}

pub fn line(text: &str) -> Option<Line<'_>> {
    let fields: Vec<&str> = text.split('\t').collect();
    let [id, kind, group, name, _, distance] = fields[..] else {
        return None;
    };
    let id = id.trim();
    let (letters, digits) = id.split_once('-')?;
    let is_id = letters.len() == 3
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && digits.len() == 3
        && digits.bytes().all(|b| b.is_ascii_digit());
    is_id.then_some(Line {
        id,
        kind: kind.trim(),
        group: group.trim(),
        name,
        distance,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    Wormhole,
    /// Not scanned far enough to tell.
    Unknown,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// "ABC-123": the same for everybody, until EVE's downtime.
    pub id: String,
    /// "Cosmic Signature" or "Cosmic Anomaly", in the client's language.
    pub kind: String,
    pub is: Is,
}

/// The results in `text`, if it's nothing else.
pub fn read(text: &str) -> Option<Vec<Found>> {
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    if text.len() > LONGEST || lines.clone().count() > MOST {
        return None;
    }
    let found = |line: Line| Found {
        id: line.id.to_string(),
        kind: line.kind.to_string(),
        is: match line.group {
            "" => Is::Unknown,
            // The client may mark a name it doesn't translate.
            group if WORMHOLES.contains(&group.trim_end_matches('*')) => Is::Wormhole,
            _ => Is::Other,
        },
    };
    let all: Vec<Found> = lines.map(|l| line(l).map(found)).collect::<Option<_>>()?;
    (!all.is_empty()).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::types;

    #[test]
    fn wormholes_in_any_language() {
        let text = "ABC-123\tCosmic Signature\tWormhole\tUnstable Wormhole\t100.0%\t4.21 AU\r\n\
                    DEF-456\tCosmic Signature\tWormhole\t\t41.3%\t9.02 AU\r\n\
                    GHI-789\tCosmic Signature\t\t\t0.0%\t7.50 AU\r\n\
                    JKL-012\tCosmic Anomaly\tCombat Site\tGuristas Haven\t100.0%\t12.01 AU\r\n";
        let is = |text: &str| -> Vec<Is> { read(text).unwrap().iter().map(|f| f.is).collect() };
        let all = [Is::Wormhole, Is::Wormhole, Is::Unknown, Is::Other];
        assert_eq!(is(text), all);
        assert_eq!(is(&text.replace("\tWormhole\t", "\tWurmloch\t")), all);
        assert_eq!(is(&text.replace("\tWormhole\t", "\t虫洞\t")), all);
        assert_eq!(read(text).unwrap()[3].kind, "Cosmic Anomaly");
        // All of it, or it's something else.
        assert_eq!(read(&format!("{text}Bought today")), None);
        assert_eq!(read("587\tRifter\tRifter\t-"), None);
        assert_eq!(read(""), None);
        // No system has so many.
        let line = |n| format!("ABC-{n:03}\tCosmic Signature\tWormhole\t\t41.3%\t9.02 AU\n");
        assert_eq!(
            read(&(0..MOST).map(line).collect::<String>())
                .unwrap()
                .len(),
            MOST
        );
        assert_eq!(read(&(0..=MOST).map(line).collect::<String>()), None);
    }

    #[test]
    fn the_games_data_calls_them_so() {
        let group = types().group_of(30_831).unwrap();
        assert_eq!((group.id, group.name.as_str()), (988, WORMHOLES[0]));
    }
}
