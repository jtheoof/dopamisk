//! The pilots of a scan: what's known of each so far, the columns of
//! their table, how they sort, and the totals by alliance and
//! corporation.

use super::load::Update;
use super::thousands;
use crate::eve_api::Affiliation;
use crate::eve_data::types;
use crate::pilots::ask::Details;
use crate::pilots::stats::{self, Space, Stats, GROUPS};
use crate::pilots::tags::Mark;
use crate::pilots::Page;
use crate::standings::{sides, Flag, Standing, Standings};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

const DAY: i64 = 24 * 3600;
/// Ships shown of a pilot's.
pub const SHIPS: usize = 5;

/// A corporation or an alliance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub id: u64,
    pub name: String,
}

impl Found {
    /// Who they fly for, to tell whether they're a friend.
    fn who(&self) -> Option<Affiliation> {
        Some(Affiliation {
            pilot: self.id,
            corporation: self.corporation.as_ref()?.id,
            alliance: self.alliance.as_ref().map(|a| a.id),
            faction: None,
        })
    }
}

/// Who isn't shown.
#[derive(Debug, Clone, Default)]
pub struct LeftOut {
    /// Pilots, corporations, alliances and militias, lowercase.
    pub names: HashSet<String>,
    /// Pilots only, lowercase: a corporation may have the name of one.
    pub pilots: HashSet<String>,
    /// Those who are friends by these.
    pub friends: Option<Standings>,
}

impl LeftOut {
    /// Whether a pilot is by their name alone.
    pub fn has_name(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.names.contains(&name) || self.pilots.contains(&name)
    }

    pub fn has(&self, name: &str, found: Option<&Found>) -> bool {
        let named = |n: &Option<Named>| {
            let name = n.as_ref().map(|n| n.name.to_lowercase());
            name.is_some_and(|name| self.names.contains(&name))
        };
        let groups = found.is_some_and(|f| {
            [&f.corporation, &f.alliance, &f.faction]
                .into_iter()
                .any(named)
        });
        let friend = || {
            let standing = self.friends.as_ref()?.of_one(&found?.who()?)?;
            Some(standing.flag.is_friend())
        };
        self.has_name(name) || groups || friend() == Some(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum State {
    /// EVE is being asked.
    #[default]
    Looking,
    /// No pilot has that name.
    Nobody,
    /// EVE didn't answer.
    NoAnswer,
    Found(Found),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: u64,
    pub corporation: Option<Named>,
    pub alliance: Option<Named>,
    /// The faction they fight for in Faction Warfare.
    pub faction: Option<Named>,
}

/// Something asked for apart from the rest.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Later<T> {
    #[default]
    Loading,
    NoAnswer,
    Known(T),
}

impl<T> Later<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Later::Known(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pilot {
    /// As copied, until EVE says how it's written.
    pub name: String,
    pub state: State,
    pub details: Later<Details>,
    pub stats: Later<Stats>,
    /// Which of the groups that fight together, and how many are in it.
    pub partners: Option<(usize, usize)>,
    /// What they are to me, if that's known.
    pub standing: Option<Standing>,
    /// Left out: neither shown nor asked about.
    hidden: bool,
    /// Somebody's finding out, or has found out, what there is to know.
    asked: bool,
}

impl Pilot {
    /// The web page of who or what's in a column, and what that's called.
    pub fn page<'a>(&'a self, column: Column) -> Option<(Page, &'a str)> {
        let found = self.found()?;
        let named = |of: &'a Option<Named>, page: fn(u64) -> Page| {
            of.as_ref().map(|n| (page(n.id), n.name.as_str()))
        };
        match column {
            Column::Pilot => Some((Page::Pilot(found.id), &self.name)),
            Column::Corporation => named(&found.corporation, Page::Corporation),
            Column::Alliance => named(&found.alliance, Page::Alliance),
            _ => None,
        }
    }

    pub fn found(&self) -> Option<&Found> {
        match &self.state {
            State::Found(found) => Some(found),
            _ => None,
        }
    }

    pub fn stats(&self) -> Option<&Stats> {
        self.found()?;
        self.stats.known()
    }

    fn details(&self) -> Option<&Details> {
        self.found()?;
        self.details.known()
    }

    /// Something about them got no answer.
    fn unanswered(&self) -> bool {
        match self.state {
            State::NoAnswer => true,
            State::Found(_) => self.details == Later::NoAnswer || self.stats == Later::NoAnswer,
            _ => false,
        }
    }

    /// Why there's nothing to say of them, if so.
    fn problem(&self) -> Option<&'static str> {
        match self.state {
            State::Nobody => Some("No such pilot"),
            State::NoAnswer => Some("No answer"),
            _ => None,
        }
    }
}

/// A column of the pilots' table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    /// The flag EVE has before a name.
    Standing,
    Pilot,
    Corporation,
    Alliance,
    Militia,
    Age,
    Security,
    Danger,
    Gang,
    Solo,
    Kills,
    Losses,
    Tags,
    Cynos,
    FleetCommander,
    GroupSize,
    Space,
    RecentShips,
    TopShips,
    Affiliates,
    Partners,
}

impl Column {
    /// In the order they're first listed.
    pub const ALL: [Column; 21] = [
        Column::Standing,
        Column::Pilot,
        Column::Corporation,
        Column::Alliance,
        Column::Tags,
        Column::Danger,
        Column::RecentShips,
        Column::Gang,
        Column::Kills,
        Column::Losses,
        Column::Age,
        Column::Solo,
        Column::Security,
        Column::GroupSize,
        Column::Space,
        Column::Cynos,
        Column::FleetCommander,
        Column::TopShips,
        Column::Affiliates,
        Column::Partners,
        Column::Militia,
    ];

    /// How many of `ALL` show until the user chooses.
    const SHOWN: usize = 11;

    pub fn defaults() -> Vec<Column> {
        Self::ALL[..Self::SHOWN].to_vec()
    }

    /// Its name in config.toml.
    pub fn key(self) -> &'static str {
        match self {
            Column::Standing => "standing",
            Column::Pilot => "pilot",
            Column::Corporation => "corporation",
            Column::Alliance => "alliance",
            Column::Militia => "militia",
            Column::Age => "age",
            Column::Security => "security",
            Column::Danger => "danger",
            Column::Gang => "gang",
            Column::Solo => "solo",
            Column::Kills => "kills",
            Column::Losses => "losses",
            Column::Tags => "tags",
            Column::Cynos => "cynos",
            Column::FleetCommander => "fleet-commander",
            Column::GroupSize => "group-size",
            Column::Space => "space",
            Column::RecentShips => "recent-ships",
            Column::TopShips => "top-ships",
            Column::Affiliates => "affiliates",
            Column::Partners => "partners",
        }
    }

    pub fn from_key(key: &str) -> Option<Column> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// The columns config.toml lists, the pilot's always among them.
    /// Nothing listed: the defaults.
    pub fn from_config(keys: &[String]) -> Vec<Column> {
        if keys.is_empty() {
            return Self::defaults();
        }
        let mut columns: Vec<Column> = Vec::new();
        for column in keys.iter().filter_map(|k| Self::from_key(k)) {
            if !columns.contains(&column) {
                columns.push(column);
            }
        }
        if !columns.contains(&Column::Pilot) {
            columns.insert(0, Column::Pilot);
        }
        columns
    }

    pub fn title(self) -> &'static str {
        match self {
            Column::Standing => "Standing",
            Column::Pilot => "Pilot",
            Column::Corporation => "Corporation",
            Column::Alliance => "Alliance",
            Column::Militia => "Militia",
            Column::Age => "Age",
            Column::Security => "Security",
            Column::Danger => "Danger",
            Column::Gang => "Gang",
            Column::Solo => "Solo",
            Column::Kills => "Kills",
            Column::Losses => "Losses",
            Column::Tags => "Tags",
            Column::Cynos => "Cynos",
            Column::FleetCommander => "FC Score",
            Column::GroupSize => "Group Size",
            Column::Space => "Space",
            Column::RecentShips => "Recent Ships",
            Column::TopShips => "Top Ships",
            Column::Affiliates => "Affiliates",
            Column::Partners => "Partners",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Column::Standing => "The flag EVE shows for the pilot",
            Column::Pilot => "The pilot's name",
            Column::Corporation => "The pilot's corporation",
            Column::Alliance => "The alliance of that corporation",
            Column::Militia => "The faction fought for in Faction Warfare",
            Column::Age => "How long ago the pilot was created",
            Column::Security => "The pilot's security status",
            Column::Danger => "How often the pilot comes out on top",
            Column::Gang => "Kills made in a gang, and its size",
            Column::Solo => "Ships destroyed alone",
            Column::Kills => "Ships the pilot helped destroy",
            Column::Losses => "Ships the pilot lost",
            Column::Tags => "What zKillboard tags the pilot with",
            Column::Cynos => "Ships lost with a cyno fitted",
            Column::FleetCommander => "How likely the pilot commands fleets",
            Column::GroupSize => "Kills by how many took part",
            Column::Space => "Kills by kind of space",
            Column::RecentShips => "Ships flown and lost lately",
            Column::TopShips => "Ships flown and lost most",
            Column::Affiliates => "Alliances the pilot fights alongside",
            Column::Partners => "Pilots of this scan who fight together",
        }
    }

    /// Whether it holds numbers, lined up on the right.
    pub fn is_number(self) -> bool {
        matches!(
            self,
            Column::Age
                | Column::Security
                | Column::Danger
                | Column::Gang
                | Column::Solo
                | Column::Kills
                | Column::Losses
                | Column::Cynos
                | Column::FleetCommander
        )
    }

    /// Whether the largest comes first when its header is first clicked.
    /// Names start at A.
    pub fn largest_first(self) -> bool {
        !matches!(
            self,
            Column::Pilot
                | Column::Corporation
                | Column::Alliance
                | Column::Militia
                | Column::Security
                | Column::Partners
        )
    }
}

/// What a cell says.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    /// Nothing to say.
    Empty,
    /// Not known yet.
    Loading,
    /// The server that knows didn't answer.
    NoAnswer,
    /// Why the whole row is empty.
    Problem(&'static str),
}

impl Cell {
    pub fn text(&self) -> &str {
        match self {
            Cell::Text(text) => text,
            Cell::Empty => "",
            Cell::Loading => "…",
            Cell::NoAnswer => "?",
            Cell::Problem(text) => text,
        }
    }
}

/// How many pilots fly for the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Total {
    pub id: u64,
    pub name: String,
    pub count: usize,
    /// What those are to me, if that's known.
    pub standing: Option<Standing>,
}

/// The pilots of a scan, sorted, with their totals.
#[derive(Debug, Clone, Default)]
pub struct Roster {
    pub pilots: Vec<Pilot>,
    /// Indices into `pilots`, as the table lists them: those left out
    /// aren't there.
    pub order: Vec<usize>,
    pub alliances: Vec<Total>,
    pub corporations: Vec<Total>,
    pub militias: Vec<Total>,
    /// The pointer is over those: they stay as they are.
    keeps_totals: bool,
    /// How many are still waited for.
    pub waiting: usize,
    /// How many got no answer, or not to everything.
    pub unanswered: usize,
    /// What corporations and alliances are to me, by ID.
    groups: HashMap<u64, Standing>,
    /// Names of the alliances fought alongside.
    names: HashMap<u64, String>,
}

impl Roster {
    pub fn new(names: &[String]) -> Roster {
        let pilots: Vec<Pilot> = names
            .iter()
            .map(|name| Pilot {
                name: name.clone(),
                ..Pilot::default()
            })
            .collect();
        Roster {
            order: (0..pilots.len()).collect(),
            waiting: pilots.len(),
            pilots,
            ..Roster::default()
        }
    }

    /// The pilots to ask about, marked as asked: new ones, those no longer
    /// left out, and those that got no answer.
    pub fn take_unanswered(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        for pilot in self.pilots.iter_mut().filter(|p| !p.hidden) {
            if pilot.asked && !pilot.unanswered() {
                continue;
            }
            pilot.asked = true;
            if pilot.state == State::NoAnswer {
                pilot.state = State::Looking;
            }
            if pilot.details == Later::NoAnswer {
                pilot.details = Later::Loading;
            }
            if pilot.stats == Later::NoAnswer {
                pilot.stats = Later::Loading;
            }
            names.push(pilot.name.clone());
        }
        names
    }

    /// Take in what was found out. `settle` once all of it is in.
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Who(answers) => {
                let mut answers: HashMap<String, (String, State)> = answers
                    .into_iter()
                    .map(|(asked, name, state)| (asked.to_lowercase(), (name, state)))
                    .collect();
                for pilot in &mut self.pilots {
                    let Some((name, state)) = answers.remove(&pilot.name.to_lowercase()) else {
                        continue;
                    };
                    pilot.name = name;
                    if state == State::NoAnswer && pilot.found().is_some() {
                        // Asked again for the rest, which won't come now.
                        if pilot.details == Later::Loading {
                            pilot.details = Later::NoAnswer;
                        }
                        if pilot.stats == Later::Loading {
                            pilot.stats = Later::NoAnswer;
                        }
                    } else {
                        pilot.state = state;
                    }
                }
            }
            Update::Details(id, details) => {
                if let Some(pilot) = self.by_id(id) {
                    pilot.details = details.map_or(Later::NoAnswer, Later::Known);
                }
            }
            Update::Stats(id, stats) => {
                if let Some(pilot) = self.by_id(id) {
                    pilot.stats = stats.map_or(Later::NoAnswer, Later::Known);
                }
            }
            Update::Names(names) => self.names.extend(names),
        }
    }

    fn by_id(&mut self, id: u64) -> Option<&mut Pilot> {
        let is = |p: &&mut Pilot| p.found().is_some_and(|f| f.id == id);
        self.pilots.iter_mut().find(is)
    }

    /// Leave out the pilots named, and those of the corporations, alliances
    /// and militias named, and only them.
    pub fn leave_out(&mut self, left_out: &LeftOut) {
        for pilot in &mut self.pilots {
            pilot.hidden = left_out.has(&pilot.name, pilot.found());
            // Nobody goes on asking about them.
            pilot.asked &= !pilot.hidden;
        }
    }

    /// Tell friends from the rest. Whether that's news.
    pub fn tell_apart(&mut self, who: &Standings) -> bool {
        let mut news = false;
        for pilot in &mut self.pilots {
            let found = pilot.found().and_then(Found::who);
            let standing = found.and_then(|found| who.of_one(&found));
            news |= pilot.standing != standing;
            pilot.standing = standing;
        }
        // For the totals, which are counted anew once it's settled.
        let groups = std::mem::take(&mut self.groups);
        for found in self.pilots.iter().filter_map(Pilot::found) {
            let Some(flies) = found.who() else { continue };
            let corporation = who.of_group(Some(flies.corporation), flies.alliance);
            self.groups
                .extend(corporation.map(|s| (flies.corporation, s)));
            if let Some(id) = flies.alliance {
                self.groups
                    .extend(who.of_group(None, Some(id)).map(|s| (id, s)));
            }
        }
        news || groups != self.groups
    }

    fn shown(&self) -> impl Iterator<Item = &Pilot> {
        self.pilots.iter().filter(|p| !p.hidden)
    }

    /// How many are left out.
    pub fn left_out(&self) -> usize {
        self.pilots.len() - self.shown().count()
    }

    /// Leave the totals as they are while the pointer is `over` them.
    pub fn keep_totals(&mut self, over: bool) {
        self.keeps_totals = over;
        if !over {
            self.count();
        }
    }

    fn count(&mut self) {
        let of = &self.groups;
        self.alliances = totals(self.shown().map(|p| p.found()?.alliance.as_ref()), of);
        self.corporations = totals(self.shown().map(|p| p.found()?.corporation.as_ref()), of);
        self.militias = totals(self.shown().map(|p| p.found()?.faction.as_ref()), of);
    }

    /// Work out again what follows from the pilots: groups, totals, and
    /// the order, unless it's to stay as it is.
    pub fn settle(&mut self, sort: Option<(Column, bool)>, now: i64) {
        self.find_partners();
        if !self.keeps_totals || self.corporations.is_empty() {
            self.count();
        }
        let waits = |p: &&Pilot| match p.state {
            State::Looking => true,
            State::Found(_) => p.details == Later::Loading || p.stats == Later::Loading,
            _ => false,
        };
        self.waiting = self.shown().filter(waits).count();
        self.unanswered = self.shown().filter(|p| p.unanswered()).count();
        match sort {
            Some(sort) => self.sort(sort, now),
            None => {
                let shown = |&i: &usize| !self.pilots[i].hidden;
                let mut order: Vec<usize> = self.order.iter().copied().filter(shown).collect();
                let listed: HashSet<usize> = order.iter().copied().collect();
                let new = (0..self.pilots.len()).filter(|i| !listed.contains(i));
                order.extend(new.filter(shown));
                self.order = order;
            }
        }
    }

    /// Sort by a column, largest first or not. Pilots it says nothing of
    /// come last either way, and equals stay as they were copied.
    pub fn sort(&mut self, (column, largest_first): (Column, bool), now: i64) {
        let keys: Vec<Option<Key>> = self
            .pilots
            .iter()
            .map(|p| self.key(p, column, now))
            .collect();
        let shown = |&i: &usize| !self.pilots[i].hidden;
        let mut order: Vec<usize> = (0..self.pilots.len()).filter(shown).collect();
        if column == Column::Standing {
            // Of the same side, the most dangerous first.
            let danger = |i: usize| self.pilots[i].stats().and_then(|s| s.danger);
            order.sort_by_key(|&i| std::cmp::Reverse(danger(i)));
        }
        order.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
            (Some(a), Some(b)) if largest_first => b.cmp(a),
            (Some(a), Some(b)) => a.cmp(b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
        self.order = order;
    }

    fn key(&self, pilot: &Pilot, column: Column, now: i64) -> Option<Key> {
        let number = |n: u32| Some(Key::Number(f64::from(n)));
        let some = |n: u32| number(n).filter(|_| n > 0);
        let stats = pilot.stats();
        match column {
            Column::Standing => {
                pilot.found()?;
                number(against(pilot.standing.map(|s| s.flag)))
            }
            Column::Age => Some(Key::Number((now - pilot.details()?.born) as f64)),
            Column::Security => Some(Key::Number(f64::from(pilot.details()?.security))),
            Column::Danger => number(stats?.danger?),
            Column::Gang => number(stats?.gang?),
            Column::Solo => number(stats?.solo),
            Column::Kills => number(stats?.kills),
            Column::Losses => number(stats?.losses),
            Column::Cynos => some(stats?.cynos.all),
            Column::FleetCommander => some(stats?.fleet_commander),
            // Those that say most first.
            Column::Tags => some(stats?.marks().len() as u32),
            Column::RecentShips => some(uses(&stats?.recent_ships)),
            Column::TopShips => some(uses(&stats?.top_ships)),
            Column::Affiliates => some(stats?.fights_alongside().count() as u32),
            // From alone to with many.
            Column::GroupSize => {
                let sizes = stats?.group_sizes;
                let sizes = sizes.map(u64::from);
                let all: u64 = sizes.iter().sum();
                let sum: u64 = (0..).zip(sizes).map(|(i, n)| i * n).sum();
                (all > 0).then_some(Key::Number(sum as f64 / all as f64))
            }
            Column::Partners => Some(Key::Number(pilot.partners?.0 as f64)),
            _ => match self.cell(pilot, column, now) {
                Cell::Text(text) => Some(Key::Text(text.to_lowercase())),
                _ => None,
            },
        }
    }

    /// The cells of a pilot's row. Why it's empty, if it is, shows in the
    /// first after the name.
    pub fn row(&self, pilot: &Pilot, columns: &[Column], now: i64) -> Vec<Cell> {
        (0..columns.len())
            .map(|i| self.row_cell(pilot, columns, i, now))
            .collect()
    }

    /// One of them.
    pub fn row_cell(&self, pilot: &Pilot, columns: &[Column], i: usize, now: i64) -> Cell {
        match pilot.problem() {
            Some(problem)
                if columns
                    .iter()
                    .position(|c| !matches!(c, Column::Pilot | Column::Standing))
                    == Some(i) =>
            {
                Cell::Problem(problem)
            }
            _ => self.cell(pilot, columns[i], now),
        }
    }

    /// What `column` says of a pilot.
    fn cell(&self, pilot: &Pilot, column: Column, now: i64) -> Cell {
        if column == Column::Pilot {
            return Cell::Text(pilot.name.clone());
        }
        let found = match &pilot.state {
            State::Looking => return Cell::Loading,
            State::Found(found) => found,
            State::Nobody | State::NoAnswer => return Cell::Empty,
        };
        let name = |n: &Option<Named>| match n {
            Some(n) => Cell::Text(n.name.clone()),
            None => Cell::Empty,
        };
        match column {
            Column::Standing => {
                return match pilot.standing {
                    Some(standing) => Cell::Text(sides::words(standing)),
                    None => Cell::Empty,
                }
            }
            Column::Corporation => return name(&found.corporation),
            Column::Alliance => return name(&found.alliance),
            Column::Militia => return name(&found.faction),
            Column::Partners => {
                return match pilot.partners {
                    Some((group, size)) => Cell::Text(format!("{} ({size})", letters(group))),
                    None if pilot.stats == Later::Loading => Cell::Loading,
                    None => Cell::Empty,
                }
            }
            Column::Age | Column::Security => {
                return match &pilot.details {
                    Later::Loading => Cell::Loading,
                    Later::NoAnswer => Cell::NoAnswer,
                    Later::Known(d) if column == Column::Age => Cell::Text(age(d.born, now)),
                    Later::Known(d) => Cell::Text(security(d.security)),
                }
            }
            _ => {}
        }
        let stats = match &pilot.stats {
            Later::Loading => return Cell::Loading,
            Later::NoAnswer => return Cell::NoAnswer,
            Later::Known(stats) => stats,
        };
        let count = |n: u32| Some(thousands(u64::from(n)));
        let text = match column {
            Column::Danger => stats.danger.map(|d| format!("{d}%")),
            Column::Gang => stats.gang.map(|g| match stats.gang_size {
                Some(size) => format!("{g}% ~{}", thousands(u64::from(size))),
                None => format!("{g}%"),
            }),
            Column::Solo => count(stats.solo),
            Column::Kills => count(stats.kills),
            Column::Losses => count(stats.losses),
            Column::Tags => {
                let tags: Vec<String> = stats.marks().into_iter().map(Mark::label).collect();
                (!tags.is_empty()).then(|| tags.join(", "))
            }
            Column::Cynos if stats.cynos.all == 0 => None,
            Column::Cynos if stats.cynos.covert == 0 => count(stats.cynos.all),
            Column::Cynos => Some(format!(
                "{} ({} covert)",
                stats.cynos.all, stats.cynos.covert
            )),
            Column::FleetCommander => count(stats.fleet_commander).filter(|n| n != "0"),
            Column::GroupSize | Column::Space => {
                let parts = parts(column, stats);
                let all = parts.iter().map(|p| u64::from(p.1)).sum();
                let most = parts.into_iter().rev().max_by_key(|p| p.1);
                most.map(|(name, kills)| format!("{name}: {}", percent(kills, all)))
            }
            Column::RecentShips => Some(ships(&stats.recent_ships)),
            Column::TopShips => Some(ships(&stats.top_ships)),
            Column::Affiliates => Some(list(
                (stats.fights_alongside())
                    .filter_map(|id| self.names.get(&id))
                    .map(String::as_str),
            )),
            _ => None,
        };
        match text.filter(|t| !t.is_empty()) {
            Some(text) => Cell::Text(text),
            None => Cell::Empty,
        }
    }

    /// Put in groups the pilots who show up on each other's killmails.
    fn find_partners(&mut self) {
        let ids: HashMap<u64, usize> = self
            .pilots
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.hidden)
            .filter_map(|(i, p)| Some((p.found()?.id, i)))
            .collect();
        let mut leader: Vec<usize> = (0..self.pilots.len()).collect();
        fn lead(leader: &mut [usize], mut i: usize) -> usize {
            while leader[i] != i {
                leader[i] = leader[leader[i]];
                i = leader[i];
            }
            i
        }
        for (i, pilot) in self.pilots.iter().enumerate().filter(|(_, p)| !p.hidden) {
            let associates = pilot.stats().map_or(&[][..], |s| &s.associates);
            for &other in associates.iter().filter_map(|id| ids.get(id)) {
                let (a, b) = (lead(&mut leader, i), lead(&mut leader, other));
                leader[a.max(b)] = a.min(b);
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..self.pilots.len() {
            groups.entry(lead(&mut leader, i)).or_default().push(i);
        }
        for pilot in &mut self.pilots {
            pilot.partners = None;
        }
        let together = groups.into_values().filter(|g| g.len() > 1);
        for (n, group) in together.enumerate() {
            for &i in &group {
                self.pilots[i].partners = Some((n, group.len()));
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Key {
    Number(f64),
    Text(String),
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            (Key::Number(_), Key::Text(_)) => Ordering::Less,
            (Key::Text(_), Key::Number(_)) => Ordering::Greater,
        }
    }
}

fn list<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.collect::<Vec<_>>().join(", ")
}

fn uses(ships: &[stats::Ship]) -> u32 {
    ships.iter().map(|s| s.kills + s.losses).sum()
}

/// The kills in a column that's drawn as a bar, by what it splits them by, in
/// the order of the bar. Only what there is.
pub fn parts(column: Column, stats: &Stats) -> Vec<(&'static str, u32)> {
    let mut parts: Vec<(&str, u32)> = match column {
        Column::GroupSize => {
            let names = GROUPS.iter().map(|(name, _)| *name);
            names.zip(stats.group_sizes).collect()
        }
        Column::Space => {
            let of = |space| stats.space.iter().find(|(s, _)| *s == space);
            let all = Space::ALL.iter();
            all.filter_map(|(space, _)| Some((space.name(), of(*space)?.1)))
                .collect()
        }
        _ => Vec::new(),
    };
    parts.retain(|(_, kills)| *kills > 0);
    parts
}

/// What pilots are sorted by, `by` if it's one of `columns`: nothing else
/// would say why they're in that order.
pub fn sorted_by(columns: &[Column], by: (Column, bool)) -> (Column, bool) {
    if columns.contains(&by.0) {
        by
    } else if columns.contains(&Column::Danger) {
        (Column::Danger, true)
    } else {
        (Column::Pilot, false)
    }
}

/// "71%", and "<1%" for what's there but rounds to none.
pub fn percent(part: u32, all: u64) -> String {
    let all = all.max(1);
    match (u64::from(part) * 100 + all / 2) / all {
        0 if part > 0 => "<1%".into(),
        // Not all of them.
        100 if u64::from(part) < all => "99%".into(),
        n => format!("{n}%"),
    }
}

fn ships(ships: &[stats::Ship]) -> String {
    let data = types();
    list(
        ships
            .iter()
            .take(SHIPS)
            .filter_map(|s| data.get(s.type_id))
            .map(|t| t.name.as_str()),
    )
}

/// How much they're against me, from my own characters on. Those nobody
/// knows count as hostile, after those who are for sure.
fn against(flag: Option<Flag>) -> u32 {
    match flag {
        Some(Flag::Terrible) => 8,
        Some(Flag::Bad) => 7,
        Some(Flag::Neutral) => 6,
        None => 5,
        Some(Flag::Good) => 4,
        Some(Flag::Excellent) => 3,
        Some(Flag::Alliance) => 2,
        Some(Flag::Corporation) => 1,
        Some(Flag::Mine) => 0,
    }
}

/// How many there are of each, most first.
fn totals<'a>(
    of: impl Iterator<Item = Option<&'a Named>>,
    standings: &HashMap<u64, Standing>,
) -> Vec<Total> {
    let mut counts: HashMap<u64, (&str, usize)> = HashMap::new();
    for named in of.flatten() {
        counts.entry(named.id).or_insert((&named.name, 0)).1 += 1;
    }
    let mut totals: Vec<Total> = counts
        .into_iter()
        .map(|(id, (name, count))| Total {
            id,
            name: name.to_string(),
            count,
            standing: standings.get(&id).copied(),
        })
        .collect();
    totals.sort_by(|a, b| (b.count.cmp(&a.count)).then_with(|| a.name.cmp(&b.name)));
    totals
}

/// "New" for the first month, then "5 months", "3 years".
fn age(born: i64, now: i64) -> String {
    let months = (now - born) / (DAY * 365 / 12);
    match (months / 12, months) {
        (_, ..=0) => "New".into(),
        (0, 1) => "1 month".into(),
        (0, n) => format!("{n} months"),
        (1, _) => "1 year".into(),
        (n, _) => format!("{n} years"),
    }
}

/// With one decimal, never rounded up to 0 from below.
fn security(status: f32) -> String {
    let rounded = (status * 10.).round() / 10.;
    if rounded == 0. && status < 0. {
        "-0.0".into()
    } else {
        format!("{:.1}", rounded + 0.)
    }
}

/// A, B, ... Z, AA, AB...
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.iter().rev().map(|&b| b as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pilots::stats::Ship;
    use crate::pilots::tags::{Level, Tag};

    const NOW: i64 = 1_797_600_000; // 2026-12-18

    fn found(id: u64, corporation: &str, alliance: Option<&str>) -> State {
        let named = |name: &str| Named {
            id: name.len() as u64,
            name: name.into(),
        };
        State::Found(Found {
            id,
            corporation: Some(named(corporation)),
            alliance: alliance.map(|name| Named {
                id: name.len() as u64 + 100,
                name: name.into(),
            }),
            faction: None,
        })
    }

    fn roster() -> Roster {
        let mut r = Roster::new(&["ana prime", "Bob", "Cy", "Dee"].map(String::from));
        r.apply(Update::Who(vec![
            (
                "Ana Prime".into(),
                "Ana Prime".into(),
                found(1, "Red", Some("Reds")),
            ),
            ("bob".into(), "Bob".into(), found(2, "Blue", None)),
            ("Cy".into(), "Cy".into(), State::Nobody),
            ("Dee".into(), "Dee".into(), found(4, "Red", Some("Reds"))),
        ]));
        r
    }

    fn counted(totals: &[Total]) -> Vec<(&str, usize)> {
        totals.iter().map(|t| (t.name.as_str(), t.count)).collect()
    }

    fn named(names: &[&str]) -> LeftOut {
        LeftOut {
            names: names.iter().map(|n| n.to_string()).collect(),
            ..LeftOut::default()
        }
    }

    #[test]
    fn hostiles_come_first_and_friends_can_go() {
        let mut who = Standings::default();
        // Bob flies for my corporation, and Dee is one of mine.
        let mine = Affiliation {
            pilot: 99,
            corporation: 4,
            alliance: None,
            faction: None,
        };
        let dee = Affiliation {
            pilot: 4,
            corporation: 8,
            ..mine
        };
        who.set_mine(vec![mine, dee], Some(99));
        let mut r = roster();
        assert!(r.tell_apart(&who));
        assert!(!r.tell_apart(&who), "nothing new");
        r.settle(Some((Column::Standing, true)), NOW);
        assert_eq!(names(&r), ["Ana Prime", "Bob", "Dee", "Cy"]);
        assert_eq!(r.pilots[1].standing.unwrap().flag, Flag::Corporation);
        assert!(r.corporations[1].standing.is_some() && r.alliances[0].standing.is_none());
        r.leave_out(&LeftOut {
            friends: Some(who),
            ..LeftOut::default()
        });
        r.settle(Some((Column::Standing, true)), NOW);
        assert_eq!(names(&r), ["Ana Prime", "Cy"]);
    }

    #[test]
    fn who_has_a_page() {
        let found = Found {
            id: 1,
            corporation: Some(Named {
                id: 2,
                name: "Red Corp".into(),
            }),
            alliance: None,
            faction: Some(Named {
                id: 3,
                name: "Caldari State".into(),
            }),
        };
        let mut pilot = Pilot {
            name: "Ana Prime".into(),
            ..Pilot::default()
        };
        for state in [State::Looking, State::Nobody, State::NoAnswer] {
            pilot.state = state;
            assert!(Column::ALL.iter().all(|c| pilot.page(*c).is_none()));
        }
        pilot.state = State::Found(found);
        let pages: Vec<_> = (Column::ALL.iter())
            .filter_map(|c| pilot.page(*c))
            .collect();
        assert_eq!(
            pages,
            [
                (Page::Pilot(1), "Ana Prime"),
                (Page::Corporation(2), "Red Corp")
            ]
        );
    }

    #[test]
    fn totals_stay_under_the_pointer() {
        let mut r = roster();
        r.settle(None, NOW);
        let before = (r.alliances.clone(), r.corporations.clone());
        let ids = |r: &Roster| r.corporations.iter().map(|t| t.id).collect::<Vec<_>>();
        for total in &r.corporations {
            let of = r
                .pilots
                .iter()
                .filter_map(|p| p.found()?.corporation.as_ref());
            assert!(of
                .clone()
                .any(|c| (c.id, &c.name) == (total.id, &total.name)));
        }
        r.keep_totals(true);
        r.leave_out(&named(&["ana prime", "bob"]));
        r.settle(None, NOW);
        assert_eq!((r.alliances.clone(), r.corporations.clone()), before);
        let kept = ids(&r);
        r.keep_totals(false);
        assert_ne!(ids(&r), kept);
    }

    fn names(r: &Roster) -> Vec<&str> {
        r.order.iter().map(|&i| r.pilots[i].name.as_str()).collect()
    }

    #[test]
    fn fills_in_step_by_step() {
        let mut r = Roster::new(&["ana prime".to_string()]);
        let cell = |r: &Roster, i: usize, c| r.cell(&r.pilots[i], c, NOW);
        assert_eq!(cell(&r, 0, Column::Corporation), Cell::Loading);
        r = roster();
        r.settle(Some((Column::Danger, true)), NOW);
        assert_eq!(r.waiting, 3);
        assert_eq!(r.pilots[0].name, "Ana Prime");
        assert_eq!(cell(&r, 0, Column::Corporation), Cell::Text("Red".into()));
        assert_eq!(cell(&r, 1, Column::Alliance), Cell::Empty);
        let row = r.row(
            &r.pilots[2],
            &[Column::Pilot, Column::Kills, Column::Corporation],
            NOW,
        );
        let row: Vec<&str> = row.iter().map(Cell::text).collect();
        assert_eq!(row, ["Cy", "No such pilot", ""]);
        assert_eq!(cell(&r, 0, Column::Danger), Cell::Loading);
        assert_eq!(counted(&r.alliances), [("Reds", 2)]);
        assert_eq!(counted(&r.corporations), [("Red", 2), ("Blue", 1)]);

        let stats = Stats {
            danger: Some(80),
            gang: Some(91),
            gang_size: Some(13),
            kills: 1589,
            tags: vec![
                Mark {
                    tag: Tag::FleetCommander,
                    count: 0,
                    level: Some(Level::High),
                },
                Mark {
                    tag: Tag::Cyno,
                    count: 4,
                    level: None,
                },
            ],
            recent_ships: vec![Ship {
                type_id: 22456,
                kills: 2,
                losses: 0,
            }],
            affiliates: vec![(9, 5), (10, 1)],
            group_sizes: [1, 0, 0, 1588],
            space: vec![(Space::Nullsec, 900), (Space::Highsec, 689)],
            associates: vec![1, 77],
            ..Stats::default()
        };
        r.apply(Update::Stats(4, Some(stats)));
        r.apply(Update::Stats(1, None));
        r.apply(Update::Names(HashMap::from([(9, "Friends".to_string())])));
        let details = Details {
            born: NOW - 800 * DAY,
            security: -0.04,
        };
        r.apply(Update::Details(4, Some(details)));
        r.settle(Some((Column::Danger, true)), NOW);
        assert_eq!(r.waiting, 2);
        for (column, text) in [
            (Column::Danger, "80%"),
            (Column::Gang, "91% ~13"),
            (Column::Kills, "1,589"),
            (Column::Tags, "Cyno (4), FC (High)"),
            (Column::RecentShips, "Sabre"),
            (Column::Affiliates, "Friends"),
            (Column::GroupSize, "10 or more: 99%"),
            (Column::Space, "Null: 57%"),
            (Column::Age, "2 years"),
            (Column::Security, "-0.0"),
            (Column::Partners, "A (2)"),
        ] {
            assert_eq!(cell(&r, 3, column).text(), text, "{column:?}");
        }
        assert_eq!(cell(&r, 0, Column::Danger), Cell::NoAnswer);
        // Dee's killmails say it for both.
        assert_eq!(cell(&r, 0, Column::Partners).text(), "A (2)");
        // The only one known first, the rest as copied.
        assert_eq!(names(&r), ["Dee", "Ana Prime", "Bob", "Cy"]);
    }

    #[test]
    fn sorts_either_way_with_unknowns_last() {
        let mut r = roster();
        for (id, kills) in [(1, 5), (2, 50), (4, 7)] {
            let stats = Stats {
                kills,
                ..Stats::default()
            };
            r.apply(Update::Stats(id, Some(stats)));
        }
        r.sort((Column::Kills, true), NOW);
        assert_eq!(names(&r), ["Bob", "Dee", "Ana Prime", "Cy"]);
        r.sort((Column::Kills, false), NOW);
        assert_eq!(names(&r), ["Ana Prime", "Dee", "Bob", "Cy"]);
        r.sort((Column::Alliance, false), NOW);
        assert_eq!(names(&r), ["Ana Prime", "Dee", "Bob", "Cy"]);
        r.sort((Column::Pilot, true), NOW);
        assert_eq!(names(&r), ["Dee", "Cy", "Bob", "Ana Prime"]);
    }

    #[test]
    fn a_pilot_left_out_is_no_alliance_of_that_name() {
        let mut r = roster();
        r.leave_out(&LeftOut {
            pilots: ["reds", "bob"].map(String::from).into(),
            ..LeftOut::default()
        });
        r.settle(None, NOW);
        // Dee flies for the alliance Reds.
        assert!(names(&r).contains(&"Dee") && !names(&r).contains(&"Bob"));
        assert!(r.alliances.iter().any(|a| a.name == "Reds"));
    }

    #[test]
    fn leaves_out_by_pilot_or_whom_they_fly_for() {
        let mut r = roster();
        let State::Found(bob) = &mut r.pilots[1].state else {
            panic!("Bob is known");
        };
        bob.faction = Some(Named {
            id: 500_001,
            name: "Caldari State".into(),
        });
        let mut left = |names: &[&str]| {
            r.leave_out(&named(names));
            r.settle(None, NOW);
            assert_eq!(r.left_out() + r.order.len(), 4);
            r.order.len()
        };
        assert_eq!(left(&[]), 4);
        assert_eq!(left(&["bob"]), 3);
        assert_eq!(left(&["reds"]), 2);
        assert_eq!(left(&["caldari state"]), 3);
        assert_eq!(left(&["blue", "red"]), 1);
        // They come back.
        assert_eq!(left(&[]), 4);
        assert_eq!(counted(&r.alliances), [("Reds", 2)]);
    }

    #[test]
    fn asks_again_about_those_without_an_answer() {
        let mut r = roster();
        r.leave_out(&named(&["bob"]));
        assert_eq!(r.take_unanswered(), ["Ana Prime", "Cy", "Dee"]);
        assert!(r.take_unanswered().is_empty());
        // Bob is back, and Ana's record didn't come.
        r.leave_out(&LeftOut::default());
        r.apply(Update::Stats(1, None));
        r.settle(None, NOW);
        assert_eq!(r.unanswered, 1);
        assert_eq!(r.take_unanswered(), ["Ana Prime", "Bob"]);
        r.settle(None, NOW);
        assert_eq!((r.unanswered, r.waiting), (0, 3));
        // What was known of Ana stays if EVE is silent this time.
        let silent = ("Ana Prime".into(), "Ana Prime".into(), State::NoAnswer);
        r.apply(Update::Who(vec![silent]));
        r.settle(None, NOW);
        assert!(r.pilots[0].found().is_some());
        assert_eq!(r.unanswered, 1);
    }

    #[test]
    fn keeps_the_order_when_told() {
        let mut r = roster();
        r.settle(Some((Column::Pilot, true)), NOW);
        assert_eq!(names(&r), ["Dee", "Cy", "Bob", "Ana Prime"]);
        r.leave_out(&named(&["cy"]));
        r.settle(None, NOW);
        assert_eq!(names(&r), ["Dee", "Bob", "Ana Prime"]);
    }

    #[test]
    fn columns_from_the_config() {
        let from = |keys: &[&str]| {
            let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
            Column::from_config(&keys)
        };
        assert_eq!(from(&[]), Column::defaults());
        assert_eq!(
            from(&["kills", "pilot", "later-version", "kills"]),
            [Column::Kills, Column::Pilot]
        );
        assert_eq!(from(&["age"]), [Column::Pilot, Column::Age]);
        for column in Column::ALL {
            assert_eq!(Column::from_key(column.key()), Some(column));
        }
    }

    #[test]
    fn is_sorted_by_what_shows() {
        let by = (Column::Kills, false);
        let shown = |columns: &[Column]| sorted_by(columns, by);
        assert_eq!(shown(&[Column::Pilot, Column::Kills]), by);
        let danger = [Column::Pilot, Column::Danger];
        assert_eq!(shown(&danger), (Column::Danger, true));
        assert_eq!(shown(&[Column::Pilot]), (Column::Pilot, false));
    }

    #[test]
    fn bars_have_what_there_is() {
        let stats = Stats {
            group_sizes: [1, 0, 0, 1588],
            space: vec![(Space::Nullsec, 900), (Space::Highsec, 689)],
            ..Stats::default()
        };
        let sizes = parts(Column::GroupSize, &stats);
        assert_eq!(sizes, [("Solo", 1), ("10 or more", 1588)]);
        assert_eq!(parts(Column::Space, &stats), [("High", 689), ("Null", 900)]);
        assert!(parts(Column::Kills, &stats).is_empty());
        assert_eq!(percent(1, 1589), "<1%");
        assert_eq!(
            (percent(796, 1000), percent(999, 1000)),
            ("80%".into(), "99%".into())
        );
        assert_eq!((percent(0, 0), percent(5, 5)), ("0%".into(), "100%".into()));
    }

    #[test]
    fn words() {
        assert_eq!(age(NOW - 3 * DAY, NOW), "New");
        assert_eq!(age(NOW - 31 * DAY, NOW), "1 month");
        assert_eq!(age(NOW - 200 * DAY, NOW), "6 months");
        assert_eq!(age(NOW - 366 * DAY, NOW), "1 year");
        assert_eq!(security(5.0), "5.0");
        assert_eq!(security(0.0), "0.0");
        assert_eq!(security(-9.96), "-10.0");
        assert_eq!(letters(0), "A");
        assert_eq!(letters(25), "Z");
        assert_eq!(letters(26), "AA");
        assert_eq!(letters(701), "ZZ");
        assert_eq!(letters(702), "AAA");
    }
}
