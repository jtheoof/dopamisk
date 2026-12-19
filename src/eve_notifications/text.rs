//! The text of one of EVE's notifications: YAML, with what it's about by
//! name. Parts of it are written by strangers, such as an application to a
//! corporation, so it's read with tight limits, and what can't be read is
//! None: never a panic, and never a long wait.

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::fmt;

/// The longest text that's read, in bytes. EVE's are a few hundred, and a
/// few thousand with a long application in them.
const LONGEST: usize = 16 << 10;
/// How deep lists may be in lists.
const DEEPEST: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nothing,
    Yes(bool),
    Whole(i64),
    Number(f64),
    Text(String),
    List(Vec<Value>),
    Fields(Vec<(String, Value)>),
}

/// What a text says. Empty for one without any.
pub fn read(text: &str) -> Option<Value> {
    if text.len() > LONGEST {
        return None;
    }
    if text.trim().is_empty() {
        return Some(Value::Nothing);
    }
    let budget = serde_saphyr::budget! {
        max_reader_input_bytes: Some(LONGEST),
        max_events: 4_000,
        max_aliases: 64,
        max_anchors: 64,
        max_depth: DEEPEST,
        max_documents: 1,
        max_nodes: 2_000,
        max_total_scalar_bytes: 2 * LONGEST,
        max_merge_keys: 0,
    };
    let options = serde_saphyr::options! {
        budget: budget,
        alias_limits: serde_saphyr::alias_limits! {
            max_total_replayed_events: 2_000,
            max_replay_stack_depth: 4,
            max_alias_expansions_per_anchor: 16,
        },
        // As in the YAML that EVE writes: the last one counts.
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        emit_comments: false,
        // It would be a copy of the text, in an error that nobody reads.
        with_snippet: false,
        // One odd number doesn't spoil the rest.
        reject_non_finite_typeless_float: false,
    };
    // The reader has checks of its own that stop the program. None is known to
    // be reached, but these texts are others'.
    let read = || serde_saphyr::from_str_with_options(text, options).ok();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok()?
}

impl Value {
    /// The first of these fields that's there, whatever the case: EVE
    /// writes "solarSystemID" and "solarsystemID".
    pub fn field(&self, names: &[&str]) -> Option<&Value> {
        let Value::Fields(fields) = self else {
            return None;
        };
        let named = |name: &&str| {
            let same = |(key, value): &&(String, Value)| {
                key.eq_ignore_ascii_case(name) && *value != Value::Nothing
            };
            fields.iter().find(same).map(|(_, value)| value)
        };
        names.iter().find_map(named)
    }

    /// The ID in one of these fields.
    pub fn id(&self, names: &[&str]) -> Option<u64> {
        self.field(names)?.as_id()
    }

    pub fn number(&self, names: &[&str]) -> Option<f64> {
        self.field(names)?.as_number()
    }

    pub fn whole(&self, names: &[&str]) -> Option<i64> {
        match self.field(names)? {
            Value::Whole(n) => Some(*n),
            Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    /// The words in one of these fields, without the tags of a link.
    pub fn words(&self, names: &[&str]) -> Option<String> {
        let words = match self.field(names)? {
            Value::Text(text) => untagged(text),
            Value::Whole(n) => n.to_string(),
            _ => return None,
        };
        Some(words).filter(|w| !w.is_empty())
    }

    pub fn list(&self, names: &[&str]) -> &[Value] {
        match self.field(names) {
            Some(Value::List(list)) => list,
            _ => &[],
        }
    }

    pub fn as_id(&self) -> Option<u64> {
        let id = match self {
            Value::Whole(n) => u64::try_from(*n).ok(),
            Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        };
        id.filter(|id| *id > 0)
    }

    pub fn as_number(&self) -> Option<f64> {
        let number = match self {
            Value::Whole(n) => *n as f64,
            Value::Number(n) => *n,
            Value::Text(text) => text.trim().parse().ok()?,
            _ => return None,
        };
        number.is_finite().then_some(number)
    }
}

/// `<a href="showinfo:35835//1000">Name</a>` as "Name".
fn untagged(text: &str) -> String {
    let mut words = String::new();
    let mut rest = text;
    while let Some((before, tag)) = rest.split_once('<') {
        words.push_str(before);
        match tag.split_once('>') {
            Some((_, after)) => rest = after,
            None => {
                // Not a tag.
                words.push('<');
                rest = tag;
                break;
            }
        }
    }
    words.push_str(rest);
    words.trim().to_string()
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Any)
    }
}

struct Any;

impl<'de> Visitor<'de> for Any {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("anything")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Nothing)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Nothing)
    }

    fn visit_some<D: Deserializer<'de>>(self, from: D) -> Result<Value, D::Error> {
        from.deserialize_any(Any)
    }

    fn visit_bool<E>(self, yes: bool) -> Result<Value, E> {
        Ok(Value::Yes(yes))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(Value::Whole(n))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(i64::try_from(n).map_or(Value::Number(n as f64), Value::Whole))
    }

    fn visit_i128<E>(self, n: i128) -> Result<Value, E> {
        Ok(Value::Number(n as f64))
    }

    fn visit_u128<E>(self, n: u128) -> Result<Value, E> {
        Ok(Value::Number(n as f64))
    }

    fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
        Ok(Value::Number(n))
    }

    fn visit_str<E>(self, text: &str) -> Result<Value, E> {
        Ok(Value::Text(text.to_string()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = list.next_element()? {
            values.push(value);
        }
        Ok(Value::List(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut fields = Vec::new();
        while let Some((key, value)) = map.next_entry::<Value, Value>()? {
            let key = match key {
                Value::Text(key) => key,
                Value::Whole(id) => id.to_string(),
                _ => continue,
            };
            fields.push((key, value));
        }
        Ok(Value::Fields(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn reads_what_eve_writes() {
        let text = "allianceName: Example Raiders\ncharID: 90000002\nshieldPercentage: 94.5\n\
                    solarsystemID: 30001161\nstructureID: &id001 1000000000001\n\
                    structureShowInfoData:\n- showinfo\n- 35832\n- *id001\n\
                    isCorpOwned: true\nempty: null\n\
                    oreVolumeByType:\n  45490: 1500.5\n  45491: 20\n\
                    structureLink: <a href=\"showinfo:35832//1\">HED-GP - Home</a>\n";
        let read = read(text).unwrap();
        assert_eq!(read.id(&["nothing", "solarSystemID"]), Some(30_001_161));
        assert_eq!(read.number(&["shieldPercentage"]), Some(94.5));
        assert_eq!(read.words(&["allianceName"]).unwrap(), "Example Raiders");
        assert_eq!(read.words(&["structureLink"]).unwrap(), "HED-GP - Home");
        assert!(read.field(&["isCorpOwned"]).is_some() && read.field(&["empty"]).is_none());
        // An alias stands for what it names.
        let shown = read.list(&["structureShowInfoData"]);
        assert_eq!(shown[2].as_id(), Some(1_000_000_000_001));
        let Some(Value::Fields(ores)) = read.field(&["oreVolumeByType"]) else {
            panic!("{read:?}");
        };
        assert_eq!(ores[0], ("45490".into(), Value::Number(1500.5)));
        assert_eq!(super::read(" \n"), Some(Value::Nothing));
    }

    #[test]
    fn tags_go_and_what_only_looks_like_one_stays() {
        for (text, words) in [
            ("<b>Example</b> Haven", "Example Haven"),
            ("a < b", "a < b"),
            ("<a href=\"x", "<a href=\"x"),
            ("<><>", ""),
            ("é<é>é", "éé"),
        ] {
            assert_eq!(untagged(text), words);
        }
    }

    #[test]
    fn broken_or_hostile_text_is_none_at_once() {
        // Each names the one before it many times.
        let mut bomb = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x]\n");
        for i in 1..12 {
            let before = format!("*a{}", i - 1);
            let many = vec![before; 9].join(", ");
            bomb.push_str(&format!("a{i}: &a{i} [{many}]\n"));
        }
        let hostile = [
            bomb,
            "a: &a [*a]".into(),
            "[".repeat(10_000),
            "{a: ".repeat(3_000),
            "- ".repeat(5_000),
            "a: \"never closed".into(),
            "a: b: c".into(),
            "\t- x\n a".into(),
            "x".repeat(LONGEST + 1),
            "a: 1\n---\nb: 2".into(),
            "<<: {a: 1}".into(),
            "*nobody".into(),
        ];
        let started = Instant::now();
        for text in hostile {
            let start: String = text.chars().take(20).collect();
            assert_eq!(read(&text), None, "{start}");
        }
        // Odd, but no harm in them.
        for text in [
            "\0",
            "\u{feff}a: 1",
            "? [a, b]\n: c\n: d",
            "!!python/object:os.system {}",
            "a: 1e999",
            "%YAML 9",
        ] {
            let _ = read(text);
        }
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn numbers_that_are_none() {
        let read = read("a: .nan\nb: 99999999999999999999\nc: -5\nd: '12'\ne: 0").unwrap();
        assert_eq!(read.number(&["a"]), None);
        assert_eq!((read.id(&["b"]), read.id(&["c"])), (None, None));
        assert_eq!((read.id(&["d"]), read.id(&["e"])), (Some(12), None));
    }
}
