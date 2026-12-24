//! Filters the player makes: conditions on a thing, all or any of them, under
//! a name. How they're kept in config.toml, what they say in words, and what
//! they let through.

use super::tree::{Blueprint, Place, Thing, Tree};
use crate::eve_data;
use crate::scanner::thousands;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// With several filters on, whether a thing has to get through all of them,
/// as in EVE's inventory, where Drones and Ice ticked together find nothing.
/// False: through any. The help beside New Filter says the same
/// ([`SEVERAL`]), and tooltips join their names with [`JOINED`].
const ALL_OF_THEM: bool = true;
pub const SEVERAL: &str = match ALL_OF_THEM {
    true => "With several filters on, only what all of them let through is shown.",
    false => "With several filters on, what any of them lets through is shown.",
};
pub const JOINED: &str = if ALL_OF_THEM { " and " } else { " or " };

/// `[assets]` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct AssetSettings {
    /// The strip with the filters is shown.
    pub show_filters: bool,
    /// `[[assets.filters]]`, each with a name of its own.
    pub filters: Vec<Filter>,
    /// Those there that make no sense, from a typo or a later version.
    /// They're kept, to be written back as they are.
    pub unread: Vec<toml::Value>,
}

/// [`AssetSettings`] as it's written. Without `filters` it has those there are
/// to begin with, so an empty list is written, too: who removed them all
/// doesn't get them again.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Written {
    show_filters: bool,
    filters: Vec<WrittenFilter>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenFilter {
    Read(Filter),
    Unread(toml::Value),
}

impl Default for Written {
    fn default() -> Self {
        AssetSettings::default().into()
    }
}

impl From<Written> for AssetSettings {
    fn from(written: Written) -> Self {
        let mut settings = AssetSettings {
            show_filters: written.show_filters,
            filters: Vec::new(),
            unread: Vec::new(),
        };
        for filter in written.filters {
            match filter {
                WrittenFilter::Read(filter)
                    if filter.trouble().is_none() && settings.named(&filter.name).is_none() =>
                {
                    settings.filters.push(filter)
                }
                WrittenFilter::Read(filter) => {
                    settings.unread.extend(toml::Value::try_from(filter))
                }
                WrittenFilter::Unread(value) => settings.unread.push(value),
            }
        }
        settings
    }
}

impl From<AssetSettings> for Written {
    fn from(settings: AssetSettings) -> Self {
        let filters = settings.filters.into_iter().map(WrittenFilter::Read);
        let unread = settings.unread.into_iter().map(WrittenFilter::Unread);
        Written {
            show_filters: settings.show_filters,
            filters: filters.chain(unread).collect(),
        }
    }
}

impl Default for AssetSettings {
    fn default() -> Self {
        AssetSettings {
            show_filters: true,
            filters: to_begin_with(),
            unread: Vec::new(),
        }
    }
}

impl AssetSettings {
    pub fn named(&self, name: &str) -> Option<&Filter> {
        self.filters.iter().find(|f| same(&f.name, name))
    }

    /// By name, as they're shown.
    pub fn in_order(&self) -> Vec<&Filter> {
        let mut filters: Vec<&Filter> = self.filters.iter().collect();
        filters.sort_by_cached_key(|f| f.name.to_lowercase());
        filters
    }

    /// Add `filter`, or put it in the place of the one named `instead_of`.
    pub fn keep(&mut self, instead_of: Option<&str>, filter: &Filter) {
        let at = |name: &str| self.filters.iter().position(|f| same(&f.name, name));
        match at(instead_of.unwrap_or(&filter.name)) {
            Some(i) => self.filters[i] = filter.clone(),
            None => self.filters.push(filter.clone()),
        }
    }

    pub fn switch(&mut self, name: &str, on: bool) {
        for filter in self.filters.iter_mut().filter(|f| same(&f.name, name)) {
            filter.on = on;
        }
    }

    pub fn switch_all_off(&mut self) {
        self.filters.iter_mut().for_each(|f| f.on = false);
    }

    pub fn remove(&mut self, name: &str) {
        self.filters.retain(|f| !same(&f.name, name));
    }

    /// What's wrong with those that can't be read, a line each.
    pub fn troubles(&self) -> Vec<String> {
        let because = |value: &toml::Value| {
            let name = value.get("name").and_then(|n| n.as_str());
            let which = name.map_or("A filter".to_string(), |n| format!("The filter “{n}”"));
            let why = match read(value) {
                Err(why) => why,
                Ok(_) => "there are two with this name".into(),
            };
            format!("{which} in config.toml can't be read: {why}")
        };
        self.unread.iter().map(because).collect()
    }
}

/// Names that differ in case only are the same.
pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn read(value: &toml::Value) -> Result<Filter, String> {
    let filter: Filter = (value.clone().try_into()).map_err(|e: toml::de::Error| {
        // Without all that could have been there instead.
        let says = e.message().lines().next().unwrap_or_default();
        let says = says.split(", expected").next().unwrap_or(says);
        match says.strip_prefix("unknown variant ") {
            Some(what) => format!("Dopamisk doesn't know {what}"),
            None => says.to_string(),
        }
    })?;
    filter.trouble().map_or(Ok(filter), Err)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub name: String,
    #[serde(default, rename = "match")]
    pub matches: Match,
    /// The list goes by it. Kept, so that it's still so the next time.
    #[serde(default)]
    pub on: bool,
    pub conditions: Vec<Condition>,
}

/// How many of the conditions have to be so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Match {
    #[default]
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub what: What,
    pub how: How,
    /// A name, or a number as it was typed ("1.5b").
    #[serde(deserialize_with = "text_or_number")]
    pub value: String,
}

/// By hand one may write `5` as well as `"5"`.
fn text_or_number<'de, D: serde::Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Text(String),
        Whole(i64),
        Number(f64),
    }
    Ok(match Either::deserialize(from)? {
        Either::Text(text) => text,
        Either::Whole(n) => n.to_string(),
        Either::Number(n) => n.to_string(),
    })
}

/// What's compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    Name,
    Category,
    Group,
    Blueprint,
    Packaged,
    Quantity,
    Volume,
    Value,
    ValueOfOne,
    Character,
    System,
    Region,
    Jumps,
}

impl What {
    /// In the groups they're offered in.
    pub const GROUPS: [(&'static str, &'static [What]); 3] = [
        (
            "What It Is",
            &[
                What::Name,
                What::Category,
                What::Group,
                What::Blueprint,
                What::Packaged,
            ],
        ),
        (
            "How Much",
            &[What::Quantity, What::Volume, What::Value, What::ValueOfOne],
        ),
        (
            "Whose and Where",
            &[What::Character, What::System, What::Region, What::Jumps],
        ),
    ];

    pub fn label(self) -> &'static str {
        match self {
            What::Name => "Name",
            What::Category => "Category",
            What::Group => "Group",
            What::Blueprint => "Blueprint",
            What::Packaged => "Packaged",
            What::Quantity => "Quantity",
            What::Volume => "Volume",
            What::Value => "Est. Value",
            What::ValueOfOne => "Est. Value of One",
            What::Character => "Character",
            What::System => "System",
            What::Region => "Region",
            What::Jumps => "Jumps",
        }
    }

    /// How it can be compared, the usual way first.
    pub fn hows(self) -> &'static [How] {
        match self {
            What::Name => &[How::Contains, How::DoesntContain, How::Is, How::Isnt],
            What::Category | What::Group | What::Character | What::System | What::Region => {
                &[How::Is, How::Isnt]
            }
            What::Blueprint | What::Packaged => &[How::Is],
            What::Quantity | What::Volume | What::Value | What::ValueOfOne => {
                &[How::MoreThan, How::LessThan]
            }
            What::Jumps => &[How::Within, How::Beyond],
        }
    }

    /// What to do for its value, where that's picked.
    pub fn asks(self) -> String {
        match self {
            What::Blueprint => "Pick original or copy".into(),
            What::Packaged => "Pick yes or no".into(),
            _ => format!("Pick a {}", self.label().to_lowercase()),
        }
    }

    /// After a number.
    pub fn unit(self) -> &'static str {
        match self {
            What::Volume => " m³",
            What::Value | What::ValueOfOne => " ISK",
            What::Jumps => " jumps",
            _ => "",
        }
    }

    /// Whether it's compared with a number.
    pub fn is_number(self) -> bool {
        let how = self.hows()[0];
        matches!(how, How::MoreThan | How::Within)
    }

    /// The few values it can have, if it's one of those.
    pub fn values(self) -> Option<[&'static str; 2]> {
        match self {
            What::Blueprint => Some([ORIGINAL, COPY]),
            What::Packaged => Some([YES, NO]),
            _ => None,
        }
    }
}

const ORIGINAL: &str = "Original";
const COPY: &str = "Copy";
const YES: &str = "Yes";
const NO: &str = "No";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    Is,
    Isnt,
    Contains,
    DoesntContain,
    MoreThan,
    LessThan,
    Within,
    Beyond,
}

impl How {
    pub fn label(self) -> &'static str {
        match self {
            How::Is => "Is",
            How::Isnt => "Isn't",
            How::Contains => "Contains",
            How::DoesntContain => "Doesn't Contain",
            How::MoreThan => "More Than",
            How::LessThan => "Less Than",
            How::Within => "Within",
            How::Beyond => "Beyond",
        }
    }
}

impl Condition {
    pub fn new(what: What, how: How, value: &str) -> Condition {
        Condition {
            what,
            how,
            value: value.into(),
        }
    }

    /// What keeps it from meaning something.
    pub fn problem(&self) -> Option<String> {
        let (what, value) = (self.what, self.value.trim());
        let label = what.label();
        if !what.hows().contains(&self.how) {
            return Some(format!("{label} can't be compared that way"));
        }
        if value.is_empty() {
            return Some(match what {
                _ if what.is_number() => format!("Type a number for {label}"),
                What::Name => "Type a name to look for".into(),
                _ => what.asks(),
            });
        }
        if what.is_number() && self.number().is_none() {
            return Some(format!("“{value}” isn't a number"));
        }
        let strange = what.values().is_some_and(|all| !all.contains(&value));
        strange.then(|| format!("{label} can't be “{value}”"))
    }

    /// The number it compares with.
    pub fn number(&self) -> Option<f64> {
        let number = number(&self.value)?;
        // There's no half a jump.
        (self.what != What::Jumps || number.fract() == 0.).then_some(number)
    }

    /// "Group is Ice", "Within 5 jumps".
    /// Its number as it was understood, with its unit: "1,500,000 ISK".
    pub fn amount(&self) -> String {
        let of = self.number().map(said).unwrap_or_default();
        let unit = match self.what {
            What::Jumps if of == "1" => " jump",
            what => what.unit(),
        };
        format!("{of}{unit}")
    }

    pub fn says(&self) -> String {
        let (label, value) = (self.what.label(), self.value.trim());
        let how = self.how.label().to_lowercase();
        match self.what {
            What::Packaged if value == YES => "Packaged".into(),
            What::Packaged => "Not packaged".into(),
            What::Jumps => format!("{} {}", self.how.label(), self.amount()),
            what if what.is_number() => format!("{label} {how} {}", self.amount()),
            _ => format!("{label} {how} {value}"),
        }
    }
}

impl Filter {
    /// Why it can't be one of those in the config.
    fn trouble(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("it has no name".into());
        }
        if self.conditions.is_empty() {
            return Some("it has no conditions".into());
        }
        self.conditions.iter().find_map(Condition::problem)
    }

    /// For the list, where two that let the same through are the same:
    /// without its name, whether it's on, and the conditions that mean
    /// nothing yet.
    pub fn complete(mut self) -> Filter {
        self.name.clear();
        self.on = true;
        self.conditions.retain(|c| c.problem().is_none());
        self
    }

    /// "Category is Asteroid or Group is Mineral".
    pub fn says(&self) -> String {
        let says: Vec<String> = self.conditions.iter().map(Condition::says).collect();
        says.join(match self.matches {
            Match::All => " and ",
            Match::Any => " or ",
        })
    }
}

/// A number with its thousands apart, and no more behind the point than
/// there is.
pub fn said(number: f64) -> String {
    let rest = format!("{:.2}", number.fract());
    let rest = rest.trim_start_matches('0').trim_end_matches('0');
    format!("{}{}", thousands(number as u64), rest.trim_end_matches('.'))
}

/// "1,500,000", "1.5b", "20 m", "300k ISK". None if it's no such thing, or
/// could be two.
pub fn number(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    let text = ["isk", "m³", "m3", "jumps", "jump"]
        .iter()
        .find_map(|unit| text.strip_suffix(unit))
        .unwrap_or(&text)
        .trim_end();
    let times = [("k", 1e3), ("m", 1e6), ("b", 1e9), ("t", 1e12)];
    let (digits, times) = times
        .iter()
        .find_map(|(short, times)| Some((text.strip_suffix(short)?.trim_end(), *times)))
        .unwrap_or((text, 1.));
    let (whole, rest) = digits.split_once('.').unwrap_or((digits, "0"));
    let are_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let apart = whole.contains(',');
    let fine = are_digits(first)
        && (!apart || first.len() <= 3)
        && groups.all(|g| g.len() == 3 && are_digits(g))
        && are_digits(rest);
    let number: f64 = format!("{}.{rest}", whole.replace(',', ""))
        .parse()
        .ok()
        .filter(|_| fine)?;
    // Beyond that a number isn't what was typed any more.
    Some(number * times).filter(|n| *n < 1e18)
}

/// Those there are before the player makes any.
fn to_begin_with() -> Vec<Filter> {
    let filter = |name: &str, matches, conditions: &[(What, How, &str)]| Filter {
        name: name.into(),
        matches,
        on: false,
        conditions: (conditions.iter())
            .map(|(what, how, value)| Condition::new(*what, *how, value))
            .collect(),
    };
    vec![
        filter(
            "Blueprint Originals",
            Match::All,
            &[(What::Blueprint, How::Is, ORIGINAL)],
        ),
        filter(
            "Ore and Minerals",
            Match::Any,
            &[
                (What::Category, How::Is, "Asteroid"),
                (What::Group, How::Is, "Mineral"),
            ],
        ),
        filter("Ships", Match::All, &[(What::Category, How::Is, "Ship")]),
        filter(
            "Worth Over 100M ISK",
            Match::All,
            &[(What::Value, How::MoreThan, "100m")],
        ),
    ]
}

/// The filters that are on, ready to go through thousands of things.
#[derive(Debug, Clone, Default)]
pub struct Sieve {
    filters: Vec<(Match, Vec<Test>)>,
    /// From where the player counts, by system.
    jumps: HashMap<usize, u32>,
    /// Only what's in this one, by its index.
    system: Option<usize>,
}

#[derive(Debug, Clone)]
struct Test {
    what: What,
    how: How,
    /// Lowercase.
    text: String,
    number: f64,
}

impl Sieve {
    /// Conditions without a value yet, and filters with none else, let all
    /// through. `jumps` is asked for only if a filter is about them.
    pub fn new<'a>(
        filters: impl IntoIterator<Item = &'a Filter>,
        jumps: impl FnOnce() -> HashMap<usize, u32>,
    ) -> Sieve {
        let test = |c: &Condition| Test {
            what: c.what,
            how: c.how,
            text: c.value.trim().to_lowercase(),
            number: c.number().unwrap_or_default(),
        };
        let filters: Vec<(Match, Vec<Test>)> = (filters.into_iter())
            .map(|filter| {
                let complete = filter.conditions.iter().filter(|c| c.problem().is_none());
                (filter.matches, complete.map(test).collect::<Vec<_>>())
            })
            .filter(|(_, tests)| !tests.is_empty())
            .collect();
        let mut sieve = Sieve {
            filters,
            jumps: HashMap::new(),
            system: None,
        };
        if sieve.counts_jumps() {
            sieve.jumps = jumps();
        }
        sieve
    }

    /// Only what's in a system, if there's one.
    pub fn within(mut self, system: Option<usize>) -> Sieve {
        self.system = system;
        self
    }

    /// Whether anything in this place may get through.
    pub fn has(&self, place: &Place) -> bool {
        self.system.is_none() || place.system == self.system
    }

    /// Whether what it lets through changes as characters move.
    pub fn counts_jumps(&self) -> bool {
        let mut tests = self.filters.iter().flat_map(|(_, tests)| tests);
        tests.any(|t| t.what == What::Jumps)
    }

    /// It lets all through.
    pub fn is_open(&self) -> bool {
        self.filters.is_empty()
    }

    pub fn lets_through(&self, thing: &Thing, place: &Place, tree: &Tree) -> bool {
        let is = |test: &Test| self.is(test, thing, place, tree) == Some(true);
        let mut filters = self.filters.iter().map(|(matches, tests)| match matches {
            Match::All => tests.iter().all(is),
            Match::Any => tests.iter().any(is),
        });
        match ALL_OF_THEM || self.is_open() {
            true => filters.all(|through| through),
            false => filters.any(|through| through),
        }
    }

    /// None if it isn't known: then it's neither so nor not so.
    fn is(&self, test: &Test, thing: &Thing, place: &Place, tree: &Tree) -> Option<bool> {
        let name = |name: &str| {
            let is = !name.is_empty() && name.to_lowercase() == test.text;
            (!name.is_empty()).then_some(is == (test.how == How::Is))
        };
        let number = |n: f64| match test.how {
            How::MoreThan | How::Beyond => n > test.number,
            How::Within => n <= test.number,
            _ => n < test.number,
        };
        let system = || Some(&eve_data::universe().systems[place.system?]);
        match test.what {
            What::Name => {
                let is = thing.names().any(|name| match test.how {
                    How::Is | How::Isnt => name == test.text,
                    _ => name.contains(&test.text),
                });
                Some(is == matches!(test.how, How::Is | How::Contains))
            }
            What::Category => name(thing.category),
            What::Group => name(thing.group),
            What::Blueprint => Some(match thing.blueprint {
                Some(Blueprint::Original) => test.text == ORIGINAL.to_lowercase(),
                Some(Blueprint::Copy) => test.text == COPY.to_lowercase(),
                None => false,
            }),
            What::Packaged => Some(thing.packaged == (test.text == YES.to_lowercase())),
            What::Quantity => Some(number(thing.quantity as f64)),
            What::Volume => Some(number(thing.volume)),
            What::Value => thing.worth.map(number),
            What::ValueOfOne => thing.each.map(number),
            What::Character => name(&tree.owners[thing.owner]),
            What::System => name(&system()?.name),
            What::Region => name(&eve_data::universe().region(system()?.region)?.name),
            What::Jumps => Some(number((*self.jumps.get(&place.system?)?).into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::load::tests::item;
    use super::super::load::{Holding, Item, Kept, Names, Prices};
    use super::*;
    use crate::config::Config;
    use std::sync::Arc;

    const JITA: u64 = 60003760;
    const FORT: u64 = 1_000_000_000_001;

    /// Ana has a Rifter with minerals in it, an ore, and a blueprint and a
    /// copy of one in Jita; Ben has minerals in HED-GP, and something nobody
    /// knows where.
    fn tree() -> Tree {
        let holding = |id: u64, name: &str, items: Vec<Item>| {
            Arc::new(Holding {
                id,
                name: name.into(),
                items,
                given: HashMap::from([(10, "Lucky".to_string())]),
                ..Holding::default()
            })
        };
        let copy = Item {
            copy: true,
            ..item(13, 691, 1, JITA, "station", "Hangar")
        };
        let ana = vec![
            item(10, 587, 1, JITA, "station", "Hangar"),
            item(11, 34, 1000, 10, "item", "Cargo"),
            item(12, 19, 50, JITA, "station", "Hangar"),
            copy,
            item(14, 691, 1, JITA, "station", "Hangar"),
        ];
        let ben = vec![
            item(20, 34, 5, FORT, "item", "Hangar"),
            item(21, 35, 8, 2004, "other", "AssetSafety"),
        ];
        let prices = r#"{"each":{"34":4.0,"587":500000.0,"691":1.0},"until":0}"#;
        let hed = eve_data::universe().find("HED-GP").unwrap();
        let hed = eve_data::universe().systems[hed].id;
        let names = format!(
            r#"{{"structures":{{"{FORT}":{{"name":"Fort","solar_system_id":{hed}}}}},
                "stations":{{}},"types":{{}},"closed":{{}}}}"#
        );
        Tree::of(&Kept {
            holdings: vec![holding(1, "Ana Prime", ana), holding(2, "Ben Prime", ben)],
            names: Arc::new(serde_json::from_str::<Names>(&names).unwrap()),
            prices: Arc::new(serde_json::from_str::<Prices>(prices).unwrap()),
            troubles: Vec::new(),
        })
    }

    fn filter(matches: Match, conditions: &[(What, How, &str)]) -> Filter {
        let new = |(what, how, value): &(What, How, &str)| Condition::new(*what, *how, value);
        Filter {
            name: "Test".into(),
            matches,
            on: false,
            conditions: conditions.iter().map(new).collect(),
        }
    }

    /// The IDs of what the filters let through by itself.
    fn through(tree: &Tree, filters: &[Filter]) -> Vec<u64> {
        let universe = eve_data::universe();
        let jumps = || HashMap::from([(universe.find("Jita").unwrap(), 5)]);
        let found = tree.find("", None, &Sieve::new(filters, jumps));
        let all = tree
            .things
            .iter()
            .zip(found.shown.iter().zip(&found.around));
        let mut ids: Vec<u64> = all
            .filter_map(|(t, (shown, around))| (*shown && !around).then_some(t.id))
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn each_condition_lets_through_what_it_says() {
        use {How::*, What::*};
        let tree = tree();
        // What's in the ship comes with it: 11 with 10.
        for (condition, ids) in [
            ((Name, Contains, "trit"), &[11, 20][..]),
            ((Name, Contains, "LUCK"), &[10, 11]),
            ((Name, Is, "rifter"), &[10, 11]),
            ((Name, Is, "rift"), &[]),
            ((Name, Isnt, "Rifter"), &[11, 12, 13, 14, 20, 21]),
            ((Name, DoesntContain, "i"), &[]),
            ((Category, Is, "Ship"), &[10, 11]),
            ((Category, Isnt, "Material"), &[10, 11, 12, 13, 14]),
            ((Group, Is, "Mineral"), &[11, 20, 21]),
            ((Group, Is, "Gone Since"), &[]),
            ((Group, Isnt, "Gone Since"), &[10, 11, 12, 13, 14, 20, 21]),
            ((Blueprint, Is, "Copy"), &[13]),
            ((Blueprint, Is, "Original"), &[14]),
            ((Packaged, Is, "Yes"), &[11, 12, 20, 21]),
            ((Packaged, Is, "No"), &[10, 11, 13, 14]),
            ((Quantity, MoreThan, "50"), &[11]),
            ((Quantity, LessThan, "8"), &[10, 11, 13, 14, 20]),
            ((Volume, MoreThan, "100 m3"), &[10, 11, 12]),
            // With what's in it: the ship alone is 500,000.
            ((Value, MoreThan, "503k"), &[10, 11]),
            ((ValueOfOne, MoreThan, "500,000"), &[]),
            // A copy has no price, and neither has the ore here.
            ((ValueOfOne, LessThan, "5"), &[11, 14, 20]),
            ((Character, Is, "Ben Prime"), &[20, 21]),
            ((Character, Isnt, "Ben Prime"), &[10, 11, 12, 13, 14]),
            ((Character, Is, "Cleo Prime"), &[]),
            ((System, Is, "HED-GP"), &[20]),
            // Nobody knows where 21 is.
            ((System, Isnt, "HED-GP"), &[10, 11, 12, 13, 14]),
            ((Region, Is, "The Forge"), &[10, 11, 12, 13, 14]),
            ((Jumps, Within, "5"), &[10, 11, 12, 13, 14]),
            ((Jumps, Within, "4"), &[]),
            ((Jumps, Beyond, "4"), &[10, 11, 12, 13, 14]),
        ] {
            let found = through(&tree, &[filter(Match::All, &[condition])]);
            assert_eq!(found, ids, "{condition:?}");
        }
    }

    #[test]
    fn all_or_any_of_the_conditions_and_all_of_the_filters() {
        let tree = tree();
        let mineral = (What::Group, How::Is, "Mineral");
        let ana = (What::Character, How::Is, "Ana Prime");
        let of = |matches| [filter(matches, &[mineral, ana])];
        assert_eq!(through(&tree, &of(Match::All)), [11]);
        assert_eq!(
            through(&tree, &of(Match::Any)),
            [10, 11, 12, 13, 14, 20, 21]
        );
        // As in EVE: only what each of them lets through.
        let ores = filter(Match::All, &[(What::Category, How::Is, "Asteroid")]);
        let minerals = filter(Match::All, &[mineral]);
        let anas = filter(Match::All, &[ana]);
        assert!(through(&tree, &[ores, minerals.clone()]).is_empty());
        assert_eq!(through(&tree, &[minerals, anas]), [11]);
    }

    #[test]
    fn what_is_not_complete_lets_all_through() {
        let tree = tree();
        let nothing_yet = (What::Group, How::Is, "");
        let typing = (What::Quantity, How::MoreThan, "1.5x");
        let all = through(&tree, &[]);
        assert_eq!(through(&tree, &[filter(Match::All, &[])]), all);
        assert_eq!(through(&tree, &[filter(Match::Any, &[nothing_yet])]), all);
        let some = [nothing_yet, typing, (What::Group, How::Is, "Mineral")];
        assert_eq!(through(&tree, &[filter(Match::All, &some)]), [11, 20, 21]);
    }

    #[test]
    fn together_with_the_search_and_whose_it_is() {
        let tree = tree();
        let minerals = filter(Match::All, &[(What::Group, How::Is, "Mineral")]);
        let sieve = Sieve::new([&minerals], HashMap::new);
        let found = tree.find("rifter", None, &sieve);
        // Those in the ship, which doesn't count itself.
        assert_eq!((found.all.items, found.all.value), (1, 4000.));
        assert!(found.searched);
        let ben = tree.find("", Some(1), &sieve);
        assert_eq!(ben.all.items, 2);
        assert!(!tree.find("", None, &Sieve::default()).searched);
    }

    #[test]
    fn numbers_as_they_are_typed() {
        for (text, is) in [
            ("1500000", Some(1_500_000.)),
            ("1,500,000", Some(1_500_000.)),
            (" 1.5B ", Some(1_500_000_000.)),
            ("20 m ISK", Some(20_000_000.)),
            ("300k", Some(300_000.)),
            ("2t", Some(2e12)),
            ("0.5 m³", Some(0.5)),
            ("1.5x", None),
            ("1,5", None),
            ("1,5000", None),
            ("1234,567", None),
            ("-5", None),
            ("1.2.3", None),
            (".5", None),
            ("", None),
            ("m", None),
            ("NaN", None),
            ("1e9", None),
        ] {
            assert_eq!(number(text), is, "{text}");
        }
        assert_eq!(number(&"9".repeat(400)), None);
        assert_eq!(
            Condition::new(What::Jumps, How::Within, "2.5").number(),
            None
        );
        assert_eq!(said(1_500_000.), "1,500,000");
        assert_eq!(
            (said(0.5).as_str(), said(1234.25).as_str()),
            ("0.5", "1,234.25")
        );
    }

    #[test]
    fn says_what_it_is_in_words() {
        let says = |matches, conditions: &[_]| filter(matches, conditions).says();
        let ore = [
            (What::Category, How::Is, "Asteroid"),
            (What::Group, How::Isnt, "Ice"),
        ];
        assert_eq!(
            says(Match::Any, &ore),
            "Category is Asteroid or Group isn't Ice"
        );
        let rest = [
            (What::Value, How::MoreThan, "1.5b"),
            (What::Jumps, How::Within, "1"),
            (What::Packaged, How::Is, "No"),
        ];
        assert_eq!(
            says(Match::All, &rest),
            "Est. Value more than 1,500,000,000 ISK and Within 1 jump and Not packaged"
        );
    }

    fn written(config: &Config) -> String {
        toml::to_string_pretty(config).unwrap()
    }

    /// A config from before there were any.
    fn older() -> Config {
        let text = written(&Config::build_default(1920, 1080));
        let mut table: toml::Table = toml::from_str(&text).unwrap();
        table.remove("assets").unwrap();
        toml::from_str(&toml::to_string(&table).unwrap()).unwrap()
    }

    #[test]
    fn an_older_config_gets_those_to_begin_with_once() {
        let config = older();
        assert_eq!(config.assets.filters.len(), 4);
        assert!(config.assets.show_filters);
        let again: Config = toml::from_str(&written(&config)).unwrap();
        assert_eq!(again.assets, config.assets);
        for filter in &config.assets.filters {
            assert!(read(&toml::Value::try_from(filter).unwrap()).is_ok());
        }
    }

    #[test]
    fn those_removed_never_come_back() {
        let mut config = older();
        let names: Vec<String> = (config.assets.filters.iter())
            .map(|f| f.name.clone())
            .collect();
        for (i, name) in names.iter().enumerate() {
            config.assets.remove(name);
            config = toml::from_str(&written(&config)).unwrap();
            // The last one, too.
            assert_eq!(config.assets.filters.len(), names.len() - i - 1);
        }
    }

    #[test]
    fn one_that_makes_no_sense_is_kept_and_harms_nothing() {
        let text = r#"
            [[filters]]
            name = "Fine"
            match = "any"
            conditions = [{ what = "jumps", how = "within", value = 5 }]
            [[filters]]
            name = "Later"
            conditions = [{ what = "meta-group", how = "is", value = "Tech II" }]
            [[filters]]
            name = "Typo"
            conditions = [{ what = "quantity", how = "more-than", value = "1,5" }]
            [[filters]]
            name = "fine"
            conditions = [{ what = "group", how = "is", value = "Ice" }]
        "#;
        let settings: AssetSettings = toml::from_str(text).unwrap();
        assert_eq!(settings.filters.len(), 1);
        assert_eq!(settings.filters[0].conditions[0].value, "5");
        assert!(!settings.filters[0].on, "it doesn't say");
        assert_eq!(settings.unread.len(), 3);
        let says = settings.troubles();
        assert!(
            says[0].contains("“Later”") && says[0].contains("meta-group"),
            "{says:?}"
        );
        assert!(says[1].ends_with("“1,5” isn't a number"), "{says:?}");
        let again = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(toml::from_str::<AssetSettings>(&again).unwrap(), settings);
    }

    #[test]
    fn kept_by_name() {
        let mut settings = AssetSettings::default();
        let mut ice = filter(Match::All, &[(What::Group, How::Is, "Ice")]);
        settings.keep(None, &ice);
        assert_eq!(settings.filters.len(), 5);
        ice.name = "Another Name".into();
        settings.keep(Some("test"), &ice);
        assert_eq!((settings.filters.len(), &settings.filters[4]), (5, &ice));
        assert_eq!(settings.in_order()[0].name, "Another Name");
        settings.remove("another name");
        assert!(settings.named("Another Name").is_none());
    }

    #[test]
    fn those_on_are_still_on_the_next_time() {
        let mut config = older();
        let on = |config: &Config| -> Vec<String> {
            let filters = config.assets.in_order().into_iter();
            filters.filter(|f| f.on).map(|f| f.name.clone()).collect()
        };
        assert!(on(&config).is_empty(), "none to begin with");
        let again = |config: &Config| toml::from_str::<Config>(&written(config)).unwrap();
        config.assets.switch("ships", true);
        config.assets.switch("Blueprint Originals", true);
        config.assets.switch("Not One of Them", true);
        config = again(&config);
        assert_eq!(on(&config), ["Blueprint Originals", "Ships"]);
        config.assets.switch("Ships", false);
        config = again(&config);
        assert_eq!(on(&config), ["Blueprint Originals"]);
        // Removed and put back.
        let removed = config.assets.named("Blueprint Originals").unwrap().clone();
        config.assets.remove(&removed.name);
        assert!(on(&again(&config)).is_empty());
        config.assets.keep(None, &removed);
        assert_eq!(on(&again(&config)), ["Blueprint Originals"]);
        config.assets.switch_all_off();
        assert!(on(&again(&config)).is_empty());
        assert_eq!(config.assets.filters.len(), 4);
    }
}
