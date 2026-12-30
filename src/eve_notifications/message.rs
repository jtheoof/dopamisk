//! One of EVE's notifications, read and in words. After Rift's
//! `EveNotificationTemplates` and `EveNotificationReferencedIdsExtractor`.
//!
//! What isn't known isn't said: a field that's missing, or a name EVE didn't
//! give, is left out. Names and parts of the texts are strangers', so all of
//! them are tidied here.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::Deserialize;

use super::kinds::{self, Group};
use super::text::{self, Value};
use super::words::Words;
use crate::clock::LocalTime;
use crate::eve_api::Affiliation;
use crate::eve_data;
use crate::notifications::tidy;
use crate::pilots::pictures::Picture;
use crate::pilots::Page;
use crate::standings::Standings;

/// The longest name of somebody or something.
pub(super) const LONGEST: usize = 100;
/// Only structures have IDs from here on.
const HIGHEST: u64 = 1 << 32;
/// The most things listed, such as ores.
const MOST: usize = 6;
/// Between 1601, where the game's own times begin, and 1970, in seconds.
const EPOCH: i64 = 11_644_473_600;
/// The game counts in so many parts of a second.
const TICKS: i64 = 10_000_000;
/// The corporation whose loyalty points are EverMarks.
const EVERMARKS: i64 = 1_000_419;

/// A notification, as ESI has it. `Debug` says nothing of what's in it.
#[derive(Clone, Deserialize)]
pub struct Raw {
    #[serde(rename = "notification_id")]
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "timestamp")]
    pub at: String,
    #[serde(default)]
    pub text: String,
    #[serde(rename = "sender_id", default)]
    pub sender: u64,
}

impl fmt::Debug for Raw {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a notification of EVE's")
    }
}

impl Timer {
    /// After how long it takes still: "until attackable".
    pub fn until(&self) -> &'static str {
        match self.what {
            "Attackable again" => "until attackable",
            "Command nodes appear" => "until nodes appear",
            "Counts from" => "until it counts",
            "Goes off" => "until it goes off",
            "Breaks up" => "until it breaks up",
            "Fighting starts" => "until fighting starts",
            "Fighting ends" => "until fighting ends",
            "Ready" => "until ready",
            "Gone" => "until gone",
            "Ends" => "until it ends",
            "Open until" => "left to answer",
            "Expires" => "until it expires",
            "Complete by" => "to complete",
            _ => "until due",
        }
    }
}

impl Raw {
    /// When it was sent, in Unix time.
    pub fn time(&self) -> Option<i64> {
        unix_time(&self.at)
    }
}

/// A time as ESI writes it, "2026-12-19T20:20:00Z", in Unix time.
pub fn unix_time(at: &str) -> Option<i64> {
    let (date, time) = at.split_once('T')?;
    let mut date = date.splitn(3, '-').map(|n| n.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.get(..8)?.splitn(3, ':').map(|n| n.parse::<i64>().ok());
    let (h, m, s) = (time.next()??, time.next()??, time.next()??);
    let fits = (2000..3000).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&h)
        && (0..60).contains(&m)
        && (0..=60).contains(&s);
    if !fits {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's algorithm).
    let year = year - i64::from(month <= 2);
    let (era, yoe) = (year.div_euclid(400), year.rem_euclid(400));
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + h * 3600 + m * 60 + s)
}

/// The names of what texts only have the IDs of.
#[derive(Clone, Default)]
pub struct Names {
    /// Pilots, corporations, alliances, stations, planets...
    pub all: HashMap<u64, String>,
    /// What each is, if ESI said so: the numbers of some old IDs don't.
    pub is: HashMap<u64, Is>,
    /// The structures of players.
    pub structures: HashMap<u64, String>,
}

/// What an ID is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    Pilot,
    Corporation,
    Alliance,
    /// It has no page anywhere: a faction, a station.
    Other,
}

impl Is {
    /// As ESI says it.
    pub fn of(category: &str) -> Option<Is> {
        Some(match category {
            "" => return None,
            "character" => Is::Pilot,
            "corporation" => Is::Corporation,
            "alliance" => Is::Alliance,
            _ => Is::Other,
        })
    }
}

impl Names {
    /// The page of whoever has this ID, if there's one. Agents and factions
    /// have none.
    pub fn page(&self, id: u64) -> Option<Page> {
        let by_number = || match picture_of(id)? {
            Picture::Corporation(_) => Some(Is::Corporation),
            Picture::Alliance(_) => Some(Is::Alliance),
            Picture::Pilot(_) => Some(Is::Pilot),
            _ => None,
        };
        let is = self.is.get(&id).copied().or_else(by_number);
        match is? {
            Is::Pilot if AGENTS.contains(&id) => None,
            Is::Corporation if FACTIONS.contains(&id) => None,
            Is::Pilot => Some(Page::Pilot(id)),
            Is::Corporation => Some(Page::Corporation(id)),
            Is::Alliance => Some(Page::Alliance(id)),
            Is::Other => None,
        }
    }

    /// Whoever has this ID, by name.
    pub fn of(&self, id: u64) -> Option<Words> {
        Words::named(self.all.get(&id)?, self.page(id))
    }
}

const FACTIONS: std::ops::Range<u64> = 500_000..600_000;
const AGENTS: std::ops::Range<u64> = 3_000_000..4_000_000;

/// Who did it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Party {
    /// "Jorin Vask (Example Raiders)".
    pub name: Words,
    pilot: u64,
    corporation: u64,
    alliance: Option<u64>,
}

impl Party {
    /// With whether they're a friend.
    pub fn words(&self, who: &Standings) -> Words {
        let them = Affiliation {
            pilot: self.pilot,
            corporation: self.corporation,
            alliance: self.alliance,
            faction: None,
        };
        let known = self.pilot > 0 || self.corporation > 0;
        let standing = who.of_one(&them).filter(|_| known);
        let mut words = self.name.clone();
        if standing.is_some_and(|s| s.flag.is_friend()) {
            words.add(" (friendly)");
        }
        words
    }
}

/// A time that matters, such as when a structure can be attacked again.
#[derive(Clone, PartialEq, Eq)]
pub struct Timer {
    /// "Attackable again".
    pub what: &'static str,
    pub at: i64,
}

/// `Debug` says nothing of what's in it.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    pub id: u64,
    pub time: i64,
    pub group: Group,
    /// The type, as EVE calls it.
    pub kind: String,
    /// "Shields lost".
    pub short: String,
    /// It says by itself that one's own is in danger.
    pub danger: bool,
    /// What it's about: "Astrahus", or a corporation.
    pub what: Option<Words>,
    /// The name somebody gave it, or where in the system it is.
    pub name: Option<String>,
    /// By its index in the universe.
    pub system: Option<usize>,
    pub timer: Option<Timer>,
    /// "Shield", and how much is left.
    pub left: Option<(&'static str, String)>,
    pub by: Option<Party>,
    /// EVE has a pilot there, but not their name.
    pub by_unnamed: bool,
    /// The rest, a few words each.
    pub more: Vec<Words>,
    /// Its text couldn't be read.
    pub unread: bool,
    /// What tells one structure, or one applicant, from another.
    pub about: Option<u64>,
    /// The corporation that a structure is handed over to.
    pub new_owner: Option<Words>,
    /// How much a standing changed, in thousandths.
    pub change: Option<i32>,
    /// What it's about, as EVE draws it.
    pub picture: Option<Picture>,
    /// What's in a contract, if it's more than `what` says.
    pub contents: Vec<String>,
    /// A mail that was read in the game.
    pub is_read: bool,
    /// Those of my characters it was told to.
    pub to: Vec<(u64, String)>,
    /// The IDs of the same, as told to others of them.
    pub also: Vec<u64>,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "a notification of EVE's, of {:?}", self.group)
    }
}

const SYSTEM: &[&str] = &["solarSystemID", "solar_system_id", "systemID"];
const STRUCTURE: &[&str] = &["structureID"];
const THING: &[&str] = &["structureTypeID", "typeID"];
const PILOT: &[&str] = &["aggressorID", "aggressorCharID", "aggressorCharacterID"];
const CORPORATION: &[&str] = &["aggressorCorpID", "aggressorCorporationID"];
const ALLIANCE: &[&str] = &["aggressorAllianceID"];
const DECLARED_BY: &[&str] = &["declaredByID"];
const AGAINST: &[&str] = &["againstID"];
const OWN: &[&str] = &["corpID", "corporationID", "corporation_id"];

/// Whose name ESI's `universe/names` has.
const NAMED: &[&[&str]] = &[
    PILOT,
    CORPORATION,
    ALLIANCE,
    DECLARED_BY,
    AGAINST,
    OWN,
    &["charID", "characterID"],
    &["allianceID"],
    &["attackerID"],
    &["aggressor"],
    &["defenderID"],
    &["allyID"],
    &["enemyID"],
    &["entityID"],
    &["mercID"],
    &["owner1", "ownerID"],
    &["newCeoID"],
    &["oldOwnerCorpID"],
    &["newOwnerCorpID"],
    &["creditorID"],
    &["debtorID"],
    &["startedBy"],
    &["firedBy"],
    &["cancelledBy"],
    &["stationID"],
    &["station_id"],
];

/// What has to be asked of EVE to say what a text does.
#[derive(Default)]
pub struct Asks {
    pub names: HashSet<u64>,
    pub planets: HashSet<u64>,
    pub structures: HashSet<u64>,
}

impl Asks {
    pub fn add(&mut self, raw: &Raw) {
        let Some(text) = text::read(&raw.text) else {
            return;
        };
        let named = NAMED.iter().filter_map(|fields| text.id(fields));
        // ESI refuses them all for one that nobody can have.
        self.names.extend(named.filter(|id| *id < HIGHEST));
        self.names.extend(corporation_shown(&text));
        if is_standing(&raw.kind) || is_contact(&raw.kind) {
            self.names.extend((raw.sender > 0).then_some(raw.sender));
        }
        let planet = text.id(&["planetID"]).filter(|id| *id < HIGHEST);
        self.planets.extend(planet);
        if structure_name(&text).is_none() {
            self.structures.extend(text.id(STRUCTURE));
        }
    }
}

fn is_standing(kind: &str) -> bool {
    kind.starts_with("NPCStandings")
}

/// Its sender is who added them.
fn is_contact(kind: &str) -> bool {
    ["ContactAdd", "ContactEdit", "BuddyConnectContactAdd"].contains(&kind)
}

/// How much a standing changed, in thousandths, and how many others did. After
/// Rift's `formatNpcStandingChange`. None if that isn't what it says.
fn standing_change(text: &Value) -> Option<(i32, usize)> {
    let Value::List(changes) = text else {
        return None;
    };
    let Value::List(first) = changes.first()? else {
        return None;
    };
    // A tenth of what the game shows.
    let change = first.get(2)?.as_number()? * 10.;
    let fits = change.abs() <= 10.;
    let change = (change * 1000.).round() as i32;
    (fits && change != 0).then_some((change, changes.len() - 1))
}

/// "+0.12", from thousandths.
pub fn signed(change: i32) -> String {
    let said = format!("{:.3}", f64::from(change.abs()) / 1000.);
    let said = said.trim_end_matches('0').trim_end_matches('.');
    match change < 0 {
        true => format!("−{said}"),
        false => format!("+{said}"),
    }
}

/// The logo or portrait of a pilot, corporation or alliance, where the ID says
/// which it is.
pub fn picture_of(id: u64) -> Option<Picture> {
    match id {
        // Factions have theirs among the corporations.
        500_000..600_000 | 1_000_000..2_000_000 | 98_000_000..99_000_000 => {
            Some(Picture::Corporation(id))
        }
        99_000_000..100_000_000 => Some(Picture::Alliance(id)),
        3_000_000..4_000_000 | 90_000_000..98_000_000 | 2_100_000_000..HIGHEST => {
            Some(Picture::Pilot(id))
        }
        _ => None,
    }
}

/// The corporation in `corpLinkData`: "showinfo", 2 and its ID.
fn corporation_shown(text: &Value) -> Option<u64> {
    text.list(&["corpLinkData"]).get(2)?.as_id()
}

/// The name a text has for its structure.
fn structure_name(text: &Value) -> Option<String> {
    text.words(&["structureName", "structureLink"])
}

/// One that the game counts from 1601, in Unix time.
fn moment(ticks: i64) -> Option<i64> {
    let at = ticks / TICKS - EPOCH;
    // From 2003 to 2100.
    (1_041_379_200..4_102_444_800).contains(&at).then_some(at)
}

/// The name of a type, by its ID.
pub fn type_name(id: u64) -> Option<String> {
    match id {
        // Not among those we have, or called defunct there.
        2233 => return Some("Customs Office".into()),
        32226 => return Some("Territorial Claim Unit".into()),
        _ => {}
    }
    let kind = eve_data::types().get(u32::try_from(id).ok()?)?;
    Some(kind.name.clone())
}

fn name(text: String) -> Option<String> {
    Some(tidy(&text, LONGEST)).filter(|t| !t.is_empty())
}

/// "2026-12-21 18:20 EVE time".
pub fn clock(at: i64) -> String {
    let t = LocalTime::from_secs(at);
    let (date, time) = ((t.year, t.month, t.day), (t.hour, t.minute));
    let ((y, m, d), (h, min)) = (date, time);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02} EVE time")
}

/// "12-21 18:20 EVE", where there's little room.
fn short_clock(at: i64) -> String {
    let t = LocalTime::from_secs(at);
    format!(
        "{:02}-{:02} {:02}:{:02} EVE",
        t.month, t.day, t.hour, t.minute
    )
}

/// "1,234,567".
pub fn grouped(n: f64) -> String {
    let digits = format!("{:.0}", n.abs());
    let mut said = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            said.push(',');
        }
        said.push(c);
    }
    match n < 0. && digits != "0" {
        true => format!("-{said}"),
        false => said,
    }
}

/// So much of something, with how much there is of it.
fn amounts(list: &[Value]) -> Vec<String> {
    let of = |item: &Value| {
        let (count, id) = match item {
            Value::List(pair) => (pair.first()?.as_number()?, pair.get(1)?.as_id()?),
            fields => (fields.number(&["quantity"])?, fields.id(&["typeID"])?),
        };
        // Its name is that of one: "30 × Hydrogen Fuel Block".
        Some(format!("{} × {}", grouped(count), type_name(id)?))
    };
    list.iter().filter_map(of).take(MOST).collect()
}

/// "Shield", and how much of it is left.
fn left(text: &Value) -> Option<(&'static str, String)> {
    let parts = [
        ("Shield", ["shieldPercentage", "shieldValue", "shieldLevel"]),
        ("Armor", ["armorPercentage", "armorValue", "armorLevel"]),
        ("Hull", ["hullPercentage", "hullValue", "hullLevel"]),
    ];
    let mut last = None;
    for (part, [whole, value, level]) in parts {
        let parts = text.number(&[value, level]);
        // Most count to 1, and some old ones to 100.
        let parts = parts.map(|n| if n <= 1. { n * 100. } else { n });
        let Some(percent) = text.number(&[whole]).or(parts) else {
            continue;
        };
        let percent = percent.clamp(0., 100.);
        last = Some((part, format!("{percent:.0}%")));
        if percent >= 0.5 {
            break;
        }
    }
    last
}

/// A part of a text that says who did it, by name.
struct Who<'a> {
    pilot: &'a [&'a str],
    corporation: &'a [&'a str],
    alliance: &'a [&'a str],
}

const AGGRESSOR: Who = Who {
    pilot: PILOT,
    corporation: CORPORATION,
    alliance: ALLIANCE,
};
/// Where the pilot that's named is who did it.
const PILOT_NAMED: Who = Who {
    pilot: &["charID", "characterID"],
    corporation: &["attackerCorpID"],
    alliance: &["allianceID"],
};

impl Message {
    /// One of a type that's known, of which nothing else is yet.
    pub fn bare(id: u64, time: i64, kind: &str, to: (u64, String)) -> Message {
        let known = kinds::find(kind);
        let short = known.map_or_else(|| kinds::in_words(kind), |k| k.short.to_string());
        Message {
            id,
            time,
            group: known.map_or_else(|| kinds::guess(kind), |k| k.group),
            kind: tidy(kind, LONGEST),
            short: name(short).unwrap_or_else(|| "Something EVE doesn't name".into()),
            danger: false,
            what: None,
            name: None,
            system: None,
            timer: None,
            left: None,
            by: None,
            by_unnamed: false,
            more: Vec::new(),
            unread: false,
            about: None,
            new_owner: None,
            change: None,
            picture: None,
            contents: Vec::new(),
            is_read: false,
            to: vec![to],
            also: Vec::new(),
        }
    }

    /// What `raw`, told to `to`, says. None if it has no time.
    pub fn new(raw: &Raw, names: &Names, to: (u64, String)) -> Option<Message> {
        let time = raw.time()?;
        let read = text::read(&raw.text);
        let mut message = Message::bare(raw.id, time, raw.kind.trim(), to);
        message.unread = read.is_none();
        message.danger = message.is_danger();
        let Some(text) = read else {
            return Some(message);
        };
        let fill = Fill {
            text: &text,
            names,
            time,
        };
        message.place(&fill);
        match message.group {
            Group::Wars => message.war(&fill),
            Group::Corporation => message.corporation(&fill),
            Group::Moons => message.moon(&fill),
            Group::Other => message.other(&fill, raw.sender),
            _ => message.structure(&fill),
        }
        message.tidy();
        Some(message)
    }

    /// The icon for it warns.
    fn is_danger(&self) -> bool {
        let contested = matches!(
            self.kind.as_str(),
            "EntosisCaptureStarted"
                | "SovereigntyIHDamageMsg"
                | "SovereigntySBUDamageMsg"
                | "SovereigntyTCUDamageMsg"
                | "SovStructureReinforced"
                | "SovStructureDestroyed"
                | "SovCommandNodeEventStarted"
        );
        self.group == Group::Attacked || contested
    }

    /// Where and what, for any kind.
    fn place(&mut self, fill: &Fill) {
        let text = fill.text;
        let system = text.id(SYSTEM).and_then(|id| u32::try_from(id).ok());
        let station = text.id(&["stationID", "station_id"]);
        let universe = eve_data::universe();
        let there = system.and_then(|id| universe.with_id(id));
        self.system = there.or_else(|| universe.of_station(station?));
        let structure = text.id(STRUCTURE);
        let planet = text.id(&["planetID"]);
        // A starbase has no ID there, but there's one at a moon.
        let moon = text.id(&["moonID"]);
        let moon = moon.filter(|_| self.kind.starts_with("Tower"));
        self.about = structure.or(planet).or(moon);
        let shown = text.list(&["structureShowInfoData"]).get(1);
        let thing = text.id(THING).or_else(|| shown?.as_id());
        self.picture = thing
            .filter(|id| type_name(*id).is_some())
            .and_then(|id| Some(Picture::Item(u32::try_from(id).ok()?)));
        let kind = thing.and_then(type_name);
        let usual = || {
            let of = |start: &str| self.kind.starts_with(start);
            let usual = [
                ("Orbital", "Customs Office"),
                ("Skyhook", "Orbital Skyhook"),
                ("MercenaryDen", "Mercenary Den"),
                ("Tower", "Starbase"),
            ];
            let usual = usual.into_iter().find(|(start, _)| of(start));
            usual.map(|(_, what)| what.to_string())
        };
        self.what = kind.or_else(usual).map(Words::from);
        let given = structure_name(text)
            .or_else(|| fill.names.structures.get(&structure?).cloned())
            .or_else(|| fill.names.all.get(&planet?).cloned())
            .or_else(|| fill.names.all.get(&station?).cloned());
        // The game has "HED-GP - Home": where that is is said already.
        self.name = given.map(|given| match self.system {
            Some(system) => {
                let start = format!("{} - ", universe.systems[system].name);
                given.strip_prefix(&start).unwrap_or(&given).to_string()
            }
            None => given,
        });
    }

    fn structure(&mut self, fill: &Fill) {
        let text = fill.text;
        match self.kind.as_str() {
            // Their pilot, not mine.
            "StructureUnderAttack" | "SkyhookUnderAttack" => {
                self.by = fill.party(&PILOT_NAMED);
                self.by_unnamed = self.by.is_none() && text.id(PILOT_NAMED.pilot).is_some();
            }
            "StructureItemsDelivered" => self.say("From", fill.named(&["charID"])),
            "OwnershipTransferred" => {
                self.new_owner = fill.called(&["newOwnerCorpID"], &["toCorporationName"]);
                self.say("To", self.new_owner.clone());
                let from = fill.called(&["oldOwnerCorpID"], &["fromCorporationName"]);
                self.say("From", from);
                self.say("By", fill.called(&["charID"], &["characterName"]));
            }
            _ => {
                self.by = fill.party(&AGGRESSOR);
                self.by_unnamed = self.by.is_none() && text.id(PILOT).is_some();
            }
        }
        // The others aren't about an attack, or say it's all there.
        if self.danger && self.timer.is_none() {
            self.left = left(text);
        }
        let until = |fields: &[&str]| text.whole(fields).and_then(moment);
        let after = |field: &str| {
            let lasts = text.whole(&[field])?.max(0) / TICKS;
            // Within a year: else it's something else.
            (lasts > 0 && lasts < 366 * 86_400).then_some(fill.time + lasts)
        };
        let timer = match self.kind.as_str() {
            "StructureLostShields" | "StructureLostArmor" | "SkyhookLostShields" => {
                let at = until(&["timestamp"]).or_else(|| after("timeLeft"));
                ("Attackable again", at)
            }
            "OrbitalReinforced" | "MercenaryDenReinforced" => (
                "Attackable again",
                until(&["reinforceExitTime", "timestampExited"]),
            ),
            "StructureAnchoring" | "SkyhookDeployed" => ("Ready", after("timeLeft")),
            "StructureUnanchoring" => ("Gone", after("timeLeft")),
            "StructuresReinforcementChanged" => ("Counts from", until(&["timestamp"])),
            "SovStructureReinforced" | "SovCommandNodeEventStarted" => {
                ("Command nodes appear", until(&["decloakTime"]))
            }
            "SovStationEnteredFreeport" => ("Ends", until(&["freeportexittime"])),
            "SovStructureSelfDestructRequested" => ("Goes off", until(&["destructTime"])),
            _ => ("Due", until(&["dueDate"])),
        };
        self.timer = timer.1.map(|at| Timer { what: timer.0, at });
        if self.timer.is_some() {
            // It's gone, or it's out of reach.
            self.left = None;
        }
        // Sovereignty has it by number.
        if self.what.is_none() {
            let event = text.whole(&["campaignEventType"]);
            let what = match (self.kind.as_str(), event) {
                (_, Some(1)) | ("SovereigntyTCUDamageMsg", _) => "Territorial Claim Unit",
                (_, Some(2)) | ("SovereigntyIHDamageMsg", _) => "Sovereignty Hub",
                (_, Some(3 | 4)) => "Station",
                ("SovereigntySBUDamageMsg", _) => "Sovereignty Blockade Unit",
                _ => "",
            };
            self.what = (!what.is_empty()).then(|| what.into());
        }
        // One of each kind is in a system.
        if self.group == Group::Sovereignty && self.about.is_none() {
            self.about = text.id(SYSTEM);
        }
        let there = amounts(text.list(&["listOfTypesAndQty"]));
        let wanted = amounts(text.list(&["wants"]));
        let some = there.into_iter().chain(wanted);
        let some: Vec<String> = some.collect();
        if self.group == Group::RunningLow && !some.is_empty() {
            self.more.push(format!("{} left", some.join(", ")).into());
        }
        let services = text.list(&["listOfServiceModuleIDs"]).iter();
        let services = services.filter_map(|id| type_name(id.as_id()?));
        self.list("Offline", services.take(MOST).collect());
        if self.kind == "StructureImpendingAbandonmentAssetsAtRisk" {
            let days = text.whole(&["daysUntilAbandon"]);
            let days = days.filter(|d| (0..1000).contains(d));
            self.more.extend(days.map(|days| match days {
                1 => "You have things there. Abandoned in 1 day".into(),
                n => format!("You have things there. Abandoned in {n} days").into(),
            }));
        }
        if self.kind == "SovCorpBillLateMsg" {
            self.say("Days left", text.words(&["dueInDays"]));
        }
    }

    fn moon(&mut self, fill: &Fill) {
        let text = fill.text;
        let at = |field: &str| text.whole(&[field]).and_then(moment);
        let timer = match self.kind.as_str() {
            "MoonminingExtractionStarted" => at("readyTime").map(|at| ("Ready", at)),
            "MoonminingExtractionFinished" => at("autoTime").map(|at| ("Breaks up", at)),
            _ => None,
        };
        self.timer = timer.map(|(what, at)| Timer { what, at });
        if let Some(Value::Fields(ores)) = text.field(&["oreVolumeByType"]) {
            let mut ores: Vec<(f64, String)> = (ores.iter())
                .filter_map(|(id, n)| Some((n.as_number()?, type_name(id.parse().ok()?)?)))
                .collect();
            ores.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let ores = ores.into_iter().map(|(_, name)| name).take(MOST);
            self.list("Ores", ores.collect());
        }
        let who = fill.named(&["startedBy", "firedBy", "cancelledBy"]);
        self.say("By", who);
    }

    fn war(&mut self, fill: &Fill) {
        let text = fill.text;
        let by = fill.called(DECLARED_BY, &["declaredByName", "entityName"]);
        let against = fill.called(AGAINST, &["againstName", "defenderName"]);
        // What tells one war from another.
        self.about = match (text.id(DECLARED_BY), text.id(AGAINST)) {
            (Some(by), Some(against)) => Some(by ^ against.rotate_left(32)),
            (by, against) => by.or(against),
        };
        self.name = None;
        self.picture = text.id(DECLARED_BY).and_then(picture_of);
        match (by, against) {
            (Some(by), Some(against)) => {
                self.what = Some(Words::join([by, against], " against "));
            }
            (by, against) => {
                self.say("By", by);
                self.say("Against", against);
            }
        }
        for (label, fields) in [
            ("Ally", &["allyID"] as &[&str]),
            ("Enemy", &["enemyID"]),
            ("Mercenaries", &["mercID"]),
            ("Offered by", &["owner1"]),
        ] {
            self.say(label, fill.named(fields));
        }
        self.say("Ally", text.words(&["allyName"]));
        self.say("Enemy", text.words(&["enemyName"]));
        self.say("Headquarters", text.words(&["warHQ"]));
        let money = text.number(&["iskValue", "iskOffer", "iskOffered"]);
        let money = money.filter(|n| *n > 0.);
        self.say("For", money.map(|n| format!("{} ISK", grouped(n))));
        let hours = text.whole(&["delayHours"]);
        let hours = hours.filter(|h| (1..=24 * 7).contains(h));
        let at = |fields: &[&str]| text.whole(fields).and_then(moment);
        let timer = match self.short.as_str() {
            "War declared" => hours.map(|h| ("Fighting starts", fill.time + h * 3600)),
            _ => None,
        };
        let timer = timer
            .or_else(|| at(&["endDate"]).map(|at| ("Fighting ends", at)))
            .or_else(|| at(&["expireTimeStamp"]).map(|at| ("Open until", at)));
        self.timer = timer.map(|(what, at)| Timer { what, at });
    }

    fn corporation(&mut self, fill: &Fill) {
        let text = fill.text;
        self.what = fill.called(OWN, &["corpName", "corporationName"]);
        self.name = None;
        self.about = text.id(&["charID", "characterID"]);
        let logo = text.id(OWN).map(Picture::Corporation);
        self.picture = self.about.map(Picture::Pilot).or(logo);
        let who = fill.named(&["charID", "characterID"]);
        let label = match self.kind.as_str() {
            "CorpAppNewMsg" => "From",
            _ => "Pilot",
        };
        self.say(label, who);
        self.say("New CEO", fill.named(&["newCeoID"]));
        self.say("To", fill.named(&["creditorID"]));
        self.say("Alliance", fill.called(&["allianceID"], &["allianceName"]));
        let rate = |field: &str| text.number(&[field]).filter(|n| (0. ..=100.).contains(n));
        if let (Some(before), Some(now)) = (rate("oldTaxRate"), rate("newTaxRate")) {
            let rates = format!("From {before:.1}% to {now:.1}%");
            self.more.push(rates.into());
        }
        self.say("About", text.words(&["subject"]));
        self.paid(text);
        let due = text.whole(&["dueDate"]).and_then(moment);
        self.timer = due.map(|at| Timer { what: "Due", at });
    }

    fn other(&mut self, fill: &Fill, sender: u64) {
        let text = fill.text;
        let from = || fill.names.of(sender);
        if is_standing(&self.kind) {
            self.standing(text, sender);
            self.what = from();
            let others = standing_change(text).map_or(0, |(_, others)| others);
            self.more.extend(match others {
                0 => None,
                1 => Some("1 other changed".into()),
                n => Some(format!("{n} others changed").into()),
            });
            return;
        }
        let pilot = text.id(&["charID", "characterID"]);
        self.say("About", text.words(&["goal_name", "project_name"]));
        match self.kind.as_str() {
            "DailyItemRewardAutoClaimed" => {
                let item = text.id(&["item_type_id"]);
                self.picture = item.and_then(|id| Some(Picture::Item(u32::try_from(id).ok()?)));
                self.what = item.and_then(type_name).map(Words::from);
            }
            "CharMedalMsg" => {
                self.what = text.words(&["title"]).map(Words::from);
                self.say("From", text.words(&["issuerCorp"]));
                self.say("For", text.words(&["reason"]));
            }
            "CustomsMsg" => {
                self.say("By", text.words(&["factionName"]));
                let fine = text.number(&["total"]).filter(|n| *n > 0.);
                let fine = fine.map(|n| format!("Fine {} ISK", grouped(n)).into());
                self.more.extend(fine);
            }
            // The game's words for whose it is differ with each.
            kind if kind.starts_with("KillRight") => {
                let label = match kind {
                    "KillRightEarned" => "Against",
                    "KillRightUsed" => "Killed",
                    _ => "Held by",
                };
                self.say(label, fill.called(&["charID"], &["charName"]));
                self.say("For", text.words(&["availableToName"]));
            }
            "BountyPlacedAlliance" | "BountyPlacedChar" | "BountyPlacedCorp" => {
                self.say("By", text.words(&["bountyPlacer"]));
            }
            kind if is_contact(kind) => {
                self.picture = picture_of(sender);
                self.say("By", from());
            }
            _ => {
                self.picture = self.picture.or(pilot.and_then(picture_of));
                self.say("Pilot", fill.named(&["charID", "characterID"]));
            }
        }
        // Or else whose news it is: a militia's, an insurer's, CONCORD's.
        let corporation = text.id(OWN).or_else(|| text.id(&["factionID"]));
        let theirs = corporation.and_then(picture_of);
        self.picture = self.picture.or(theirs).or_else(|| picture_of(sender));
        self.paid(text);
    }

    /// Whose it is, and how much, if the text says what the title does.
    fn standing(&mut self, text: &Value, sender: u64) {
        self.about = (sender > 0).then_some(sender);
        self.picture = picture_of(sender);
        let change = standing_change(text).map(|(change, _)| change);
        self.change = change.filter(|change| match self.kind.as_str() {
            "NPCStandingsGained" => *change > 0,
            "NPCStandingsLost" => *change < 0,
            _ => true,
        });
        if let Some(change) = self.change {
            let said = if change > 0 { "increased" } else { "decreased" };
            self.short = format!("Standings {said}");
            self.more.push(signed(change).into());
        }
    }

    /// How much was paid: most of it is ISK, but not all.
    fn paid(&mut self, text: &Value) {
        let whole = |fields: &[&str]| text.whole(fields);
        let unit = match self.kind.as_str() {
            // What for isn't known.
            "FacWarLPPayoutEvent" if whole(&["event"]) == Some(371) => return,
            "FacWarLPPayoutEvent" | "FacWarLPPayoutKill" => "LP",
            "LPAutoRedeemed" => match whole(&["issuer_id"]) {
                Some(EVERMARKS) => "EverMarks",
                Some(_) => "LP",
                None => return,
            },
            "SPAutoRedeemed" => "skill points",
            // One of a type that isn't known could be of anything.
            kind if kinds::find(kind).is_none() => return,
            _ => "ISK",
        };
        let paid = text.number(&["amount", "payout", "bounty"]);
        if self.kind == "FacWarLPPayoutEvent" && paid == Some(0.) {
            self.short = "No militia LP".into();
        }
        let paid = paid.filter(|n| *n > 0.);
        self.more
            .extend(paid.map(|n| format!("{} {unit}", grouped(n)).into()));
    }

    /// "From Tess Arkin", if it's known.
    fn say(&mut self, label: &str, what: Option<impl Into<Words>>) {
        let what = what.and_then(|what| what.into().tidied(LONGEST));
        self.more.extend(what.map(|what| what.after(label)));
    }

    fn list(&mut self, label: &str, what: Vec<String>) {
        if !what.is_empty() {
            let all = format!("{label}: {}", what.join(", "));
            self.more.push(all.into());
        }
    }

    fn tidy(&mut self) {
        self.what = self.what.take().and_then(|w| w.tidied(LONGEST));
        self.name = self.name.take().and_then(name);
        let more = std::mem::take(&mut self.more).into_iter();
        self.more = more.filter_map(|w| w.tidied(2 * LONGEST)).collect();
    }

    /// The system's ID.
    pub fn system_id(&self) -> Option<u32> {
        let system = self.system?;
        Some(eve_data::universe().systems[system].id)
    }

    /// What's between it and its system: a courier takes things there.
    pub fn toward(&self) -> &'static str {
        let courier = self.group == Group::Contracts
            && self.what.as_deref() == Some(crate::contracts::COURIER);
        if courier {
            "to"
        } else {
            "in"
        }
    }

    /// It's bad news, for its title to warn.
    pub fn is_bad(&self) -> bool {
        self.danger || self.kind == "ContractFailed"
    }

    pub fn system_name(&self) -> Option<&'static str> {
        let system = self.system?;
        Some(eve_data::universe().systems[system].name.as_str())
    }

    /// "Shields lost: Astrahus in HED-GP".
    pub fn title(&self) -> String {
        let short = &self.short;
        match (&self.what, self.system_name()) {
            (Some(what), Some(system)) => {
                format!("{short}: {what} {} {system}", self.toward())
            }
            (Some(what), None) => format!("{short}: {what}"),
            (None, Some(system)) => format!("{short} in {system}"),
            (None, None) => short.clone(),
        }
    }

    /// "Astrahus attacked in HED-GP", after "Example: ".
    pub fn within_title(&self) -> String {
        let mut short = self.short.clone();
        // Not "CEO", nor what has a name.
        let goes_on = short.chars().nth(1).is_some_and(|c| !c.is_uppercase());
        // Those are somebody's own words.
        let goes_on = goes_on && self.group != Group::Mail;
        let named = ["Low Power", "Full Power", "Blockade Unit", "HyperNet"];
        let goes_on = goes_on && !named.iter().any(|name| short.starts_with(name));
        if let Some(first) = short.get_mut(..1).filter(|_| goes_on) {
            first.make_ascii_lowercase();
        }
        match (&self.what, self.system_name()) {
            (Some(what), Some(system)) => format!("{what} {short} {} {system}", self.toward()),
            (Some(what), None) => format!("{short}, {what}"),
            (None, Some(system)) => format!("{short} in {system}"),
            (None, None) => short,
        }
    }

    /// What's on a card, below its title and when it was: on what it is, or
    /// why nothing's known.
    pub fn words(&self, who: &Standings) -> String {
        if self.unread {
            return "EVE's text couldn't be read. It's in the game, under Notifications.".into();
        }
        let timer = (self.timer.as_ref()).map(|t| format!("{} {}", t.what, clock(t.at)));
        let left = (self.left.as_ref()).map(|(part, n)| format!("{} {n}", part.to_lowercase()));
        let by = self.by_words("by ", who).map(|by| by.to_string());
        let facts = [self.name.clone(), left, by];
        let mut facts = facts.into_iter().flatten().collect::<Vec<_>>().join(", ");
        // Two of them are as good as a sentence.
        if self.name.is_none() {
            if let Some(first) = facts.get_mut(..1) {
                first.make_ascii_uppercase();
            }
        }
        let facts = (!facts.is_empty()).then_some(facts);
        let said: Vec<String> = timer
            .into_iter()
            .chain(facts)
            .chain(self.more.iter().map(Words::to_string))
            .collect();
        said.join(". ")
    }

    fn by_words(&self, start: &str, who: &Standings) -> Option<Words> {
        let by = match &self.by {
            Some(by) => by.words(who),
            None if self.by_unnamed => "a pilot EVE didn't name".into(),
            None => return None,
        };
        let mut words = Words::from(start);
        words.add(by);
        Some(words)
    }

    /// Whom it's about, if it isn't anywhere.
    pub fn owner(&self) -> Option<&str> {
        let named = self.what.as_deref();
        named.filter(|_| self.system.is_none() && self.group == Group::Corporation)
    }

    /// The same for the Intel window, what matters the most first.
    pub fn facts(&self, who: &Standings) -> Vec<String> {
        if self.unread {
            return vec!["EVE's text couldn't be read".into()];
        }
        // Unless the entry begins with it.
        let what = self.what.clone().filter(|_| self.owner().is_none());
        let thing = [what.map(|w| w.to_string()), self.name.clone()];
        let thing = thing.into_iter().flatten().collect::<Vec<_>>().join(" ");
        let thing = (!thing.is_empty()).then_some(thing);
        let facts = self.news(who).into_iter().chain(thing);
        facts
            .chain(self.more.iter().map(Words::to_string))
            .collect()
    }

    /// What's in danger, and where: that's for the Intel window as well.
    pub fn is_intel(&self) -> bool {
        self.danger && self.system.is_some()
    }

    /// What's below its title in a list, without what it's of and its timer.
    pub fn details(&self, who: &Standings) -> Vec<Words> {
        if self.unread {
            return vec!["EVE's text couldn't be read".into()];
        }
        let left = (self.left.as_ref()).map(|(part, n)| format!("{part} {n}"));
        let (name, left) = (self.name.clone().map(Words::from), left.map(Words::from));
        let known = [name, self.by_words("by ", who), left];
        let known = known.into_iter().flatten();
        known.chain(self.more.iter().cloned()).collect()
    }

    /// What happened to it, without what it is.
    fn news(&self, who: &Standings) -> Vec<String> {
        let timer = (self.timer.as_ref()).map(|t| format!("{} {}", t.what, short_clock(t.at)));
        let left = (self.left.as_ref()).map(|(part, n)| format!("{part} {n}"));
        let by = self.by_words("", who).map(|by| by.to_string());
        let news = [timer, left, by];
        news.into_iter().flatten().collect()
    }

    /// What it's about and the first that's known of it, on one line.
    pub fn line(&self, who: &Standings) -> String {
        let first = if self.unread {
            self.facts(who).into_iter().next()
        } else {
            let news = self.news(who).into_iter();
            news.chain(self.more.iter().map(Words::to_string)).next()
        };
        let line = [Some(self.place_words()), first];
        line.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    /// The same for the details, each with what it is.
    pub fn rows(&self, who: &Standings) -> Vec<(&'static str, String)> {
        let what = self.what.as_ref().map(Words::to_string);
        let thing = [what, self.name.clone()];
        let thing = thing.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let label = match self.group {
            Group::Wars => "War",
            Group::Corporation => "Corporation",
            Group::Contracts => "Contract",
            Group::Other | Group::Mail => "About",
            _ => "Structure",
        };
        let mut rows = Vec::new();
        if !thing.is_empty() {
            rows.push((label, thing));
        } else if self.about.is_some() && self.group == Group::Attacked {
            rows.push((label, "Name not known".into()));
        }
        rows.extend(self.left.clone());
        if let Some(by) = self.by_words("", who) {
            rows.push(("Attacker", by.to_string()));
        }
        if let Some(timer) = &self.timer {
            rows.push((in_title_case(timer.what), clock(timer.at)));
        }
        rows
    }

    /// It was told to them as well.
    pub fn tell(&mut self, to: (u64, String)) {
        if !self.to.contains(&to) {
            self.to.push(to);
        }
    }

    /// "Astrahus Example Haven in HED-GP", on one line of a list.
    fn place_words(&self) -> String {
        let what = self.what.as_ref().map(Words::to_string);
        let thing = [what, self.name.clone()];
        let thing = thing.into_iter().flatten().collect::<Vec<_>>().join(" ");
        match (thing.is_empty(), self.system_name()) {
            (false, Some(system)) => format!("{thing} {} {system}", self.toward()),
            (true, Some(system)) => format!("in {system}"),
            (false, None) => thing,
            (true, None) => format!("for {}", self.told_to()),
        }
    }

    pub fn told_to(&self) -> String {
        let names: Vec<&str> = self.to.iter().map(|(_, name)| name.as_str()).collect();
        names.join(", ")
    }

    /// It's the same as `other`: this one is for all who were told.
    pub fn take_in(&mut self, other: Message) {
        other.to.into_iter().for_each(|to| self.tell(to));
        self.is_read |= other.is_read;
        let ids = [other.id].into_iter().chain(other.also);
        for id in ids {
            if !self.has_id(id) {
                self.also.push(id);
            }
        }
    }

    /// Whether EVE has it under this ID, for any of my characters.
    pub fn has_id(&self, id: u64) -> bool {
        self.id == id || self.also.contains(&id)
    }

    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        [self.id].into_iter().chain(self.also.iter().copied())
    }

    /// Whether both are the same, told to two of my characters.
    pub fn is(&self, other: &Message) -> bool {
        if other.ids().any(|id| self.has_id(id)) {
            return true;
        }
        let same = |m: &Message| {
            let by = m.by.as_ref().map(|by| by.pilot);
            (m.kind.clone(), m.time, m.about, by)
        };
        // Without anything to tell it by, two could be of two things: two
        // ships that were insured, but not two wars.
        let shared = self.about.is_some() || self.group != Group::Other;
        // Nobody is told the same thing twice.
        let twice = self.to.iter().any(|to| other.to.contains(to));
        shared && !twice && same(self) == same(other) && self.words_alike(other)
    }

    fn words_alike(&self, other: &Message) -> bool {
        let words = |m: &Message| (m.system, m.timer.clone(), m.unread);
        (&self.what, &self.left, &self.more) == (&other.what, &other.left, &other.more)
            && words(self) == words(other)
    }
}

/// The labels of the timers, for a row of the details.
fn in_title_case(what: &'static str) -> &'static str {
    match what {
        "Attackable again" => "Attackable",
        "Command nodes appear" => "Nodes Appear",
        "Counts from" => "Counts From",
        "Goes off" => "Goes Off",
        "Breaks up" => "Breaks Up",
        "Fighting starts" => "Fight Starts",
        "Fighting ends" => "Fight Ends",
        "Open until" => "Open Until",
        "Complete by" => "Complete By",
        other => other,
    }
}

/// What a message is filled in from.
struct Fill<'a> {
    text: &'a Value,
    names: &'a Names,
    time: i64,
}

impl Fill<'_> {
    /// Whose ID is in one of these fields.
    fn named(&self, fields: &[&str]) -> Option<Words> {
        self.names.of(self.text.id(fields)?)
    }

    /// The same, or else by the name the text has in one of `words`.
    fn called(&self, fields: &[&str], words: &[&str]) -> Option<Words> {
        let page = || self.names.page(self.text.id(fields)?);
        let written = || Words::named(&self.text.words(words)?, page());
        self.named(fields).or_else(written)
    }

    fn party(&self, who: &Who) -> Option<Party> {
        let text = self.text;
        let corporation = text.id(who.corporation).or_else(|| corporation_shown(text));
        let written = text.words(&["corpName", "aggressorCorpName"]);
        let page = corporation.and_then(|id| self.names.page(id));
        let theirs = written.and_then(|name| Words::named(&name, page));
        let theirs = theirs.or_else(|| self.names.of(corporation?));
        let name = match (self.named(who.pilot), theirs) {
            (Some(mut pilot), Some(theirs)) => {
                pilot.add(" (");
                pilot.add(theirs);
                pilot.add(")");
                pilot
            }
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => return None,
        };
        Some(Party {
            name,
            pilot: text.id(who.pilot).unwrap_or(0),
            corporation: corporation.unwrap_or(0),
            alliance: text.id(who.alliance),
        })
    }
}
