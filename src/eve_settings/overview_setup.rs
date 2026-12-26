//! How an account's overview is set up: its tabs, its filters, and what
//! colours a ship by what its pilot is to me. Group `overview` of
//! `core_user_<account id>.dat`, each a setting:
//!
//! - `tabsettings_new`: number -> the tab's name, colour (three numbers from
//!   0 to 1, or None), filter (`overview`), filter for the brackets in space
//!   (`bracket`), and its columns, which stay as they are;
//! - `tabsByWindowInstanceID`: a list of tab numbers for each overview window;
//! - `overviewProfilePresets`: the filters, by name: the groups shown
//!   (`groups`), and the states whose pilots are always (`alwaysShownStates`)
//!   or never (`filteredStates`) shown. `overviewProfilePresets_notSaved` has
//!   those that were changed in the game without saving them;
//! - `applyToStructures`, `applyToOtherObjects`, `useSmallColorTags` and
//!   `useSmallText`: [`OPTIONS`];
//! - `flagOrder2`, `flagStates2`, `backgroundOrder2`, `backgroundStates2`,
//!   `stateColors` and `stateBlinks`: see [`super::overview`].
//!
//! Names may have markup, `<b>` or `<color=0xAARRGGBB>`, as those of overview
//! packs do. A tab's has at most 15 characters with it, so its colour is
//! only ever the number.
//!
//! It's changed here first, then in the file by [`save`], which touches only
//! what's another: what isn't understood stays as it was.

pub mod groups;
pub mod import;
pub mod rebase;
pub mod sample;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::drones::{now, raw, setting, string};
use super::marshal::{Key, Node};
use super::overview::State;

mod own_filters;

/// Red, green and blue, from 0 to 1.
pub type Color = [f64; 3];

/// The brackets of everything, as EVE calls that.
pub const ALL_BRACKETS: &str = "_BracketFilterShowAll";
/// Colours for tabs. EVE takes any.
pub const TAB_COLORS: [(&str, Color); 12] = [
    ("White", [1.0, 1.0, 1.0]),
    ("Grey", [0.7, 0.7, 0.7]),
    ("Red", [1.0, 0.4, 0.4]),
    ("Orange", [1.0, 0.6, 0.2]),
    ("Yellow", [1.0, 1.0, 0.25]),
    ("Green", [0.4, 1.0, 0.4]),
    ("Turquoise", [0.25, 0.9, 0.8]),
    ("Sky Blue", [0.4, 0.8, 1.0]),
    ("Blue", [0.4, 0.55, 1.0]),
    ("Purple", [0.75, 0.5, 1.0]),
    ("Pink", [1.0, 0.5, 0.8]),
    ("Brown", [0.75, 0.55, 0.35]),
];
/// Those EVE has for tags and backgrounds, but for a dark turquoise: its exact
/// value isn't known here.
pub const LOOK_COLORS: [(&str, Color); 11] = [
    ("Red", [0.75, 0.0, 0.0]),
    ("Orange", [1.0, 0.35, 0.0]),
    ("Yellow", [1.0, 0.7, 0.0]),
    ("Green", [0.1, 0.6, 0.1]),
    ("Blue", [0.2, 0.5, 1.0]),
    ("Dark Blue", [0.0, 0.15, 0.6]),
    ("Purple", [0.6, 0.15, 0.9]),
    ("Indigo", [0.3, 0.0, 0.5]),
    ("Turquoise", [0.0, 0.63, 0.57]),
    ("White", [0.7, 0.7, 0.7]),
    ("Black", [0.0, 0.0, 0.0]),
];

/// Something that's on or off for the whole overview.
pub struct Switch {
    key: &'static str,
    pub name: &'static str,
    /// What it does, and what EVE calls it.
    pub about: &'static str,
    /// Without it in the settings.
    is_on: bool,
}

const fn switch(key: &'static str, name: &'static str, is_on: bool, about: &'static str) -> Switch {
    Switch {
        key,
        name,
        is_on,
        about,
    }
}

pub const OPTIONS: [Switch; 4] = [
    switch(
        "applyToStructures",
        "Also on Structures",
        true,
        "Tags and backgrounds are for ships and drones: this gives them to structures too.\n\
         In EVE: Overview Settings > Appearance > Also apply to structures.",
    ),
    switch(
        "applyToOtherObjects",
        "Also on Other Objects",
        false,
        "Tags and backgrounds are for ships and drones: this gives them to other objects in \
         space too.\n\
         In EVE: Overview Settings > Appearance > Also apply to other objects in space.",
    ),
    switch(
        "useSmallColorTags",
        "Small Tags",
        false,
        "Draws the tags smaller.\n\
         In EVE: Overview Settings > Appearance > Use small colortags.",
    ),
    switch(
        "useSmallText",
        "Small Text",
        false,
        "Writes the overview in a smaller font.\n\
         In EVE: Overview Settings > Appearance > Use small font.",
    ),
];

/// How long a tab's name may be, with its markup.
pub const TAB_NAME: usize = 15;

const GROUP: &str = "overview";
const TABS: &str = "tabsettings_new";
const WINDOWS: &str = "tabsByWindowInstanceID";
const FILTERS: &str = "overviewProfilePresets";
const UNSAVED: &str = "overviewProfilePresets_notSaved";
const COLORS: &str = "stateColors";
const BLINKS: &str = "stateBlinks";

/// "name" and "flag" in EVE's string table.
const NAME: u8 = 52;
const FLAG: u8 = 29;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// Tells it from the others, here only.
    pub id: usize,
    /// Its number in the file. None if it isn't there yet.
    key: Option<i128>,
    /// With its markup.
    pub name: String,
    pub color: Option<Color>,
    /// The filter's name.
    pub filter: String,
    /// The filter's of the brackets, or [`ALL_BRACKETS`].
    pub brackets: Option<String>,
}

/// What a filter does with pilots in a state, whatever they fly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Exception {
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// With its markup: what tabs know it by.
    pub name: String,
    /// The name it has in the file. None if it isn't there yet.
    was: Option<String>,
    /// EVE's groups of types.
    pub groups: BTreeSet<i128>,
    pub exceptions: BTreeMap<i128, Exception>,
}

/// What a state does to the ship: gives it a tag, or a background.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub state: i128,
    pub on: bool,
    pub color: Color,
    pub blinks: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    /// The tabs of each overview window.
    pub windows: Vec<Vec<Tab>>,
    /// As in the file: [`label`] says how one is called.
    pub filters: Vec<Filter>,
    /// The first that's on and true of a pilot counts.
    pub tags: Vec<Look>,
    pub backgrounds: Vec<Look>,
    /// As [`OPTIONS`] has them.
    #[serde(deserialize_with = "options")]
    pub options: [bool; OPTIONS.len()],
}

/// Kept by a Dopamisk that knew fewer of them, or more.
fn options<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[bool; OPTIONS.len()], D::Error> {
    let kept = Vec::<bool>::deserialize(from)?;
    let own = |i: usize| kept.get(i).copied().unwrap_or(OPTIONS[i].is_on);
    Ok(std::array::from_fn(own))
}

/// Put one where another is.
pub fn step_look(looks: &mut Vec<Look>, from: usize, to: usize) {
    if from < looks.len() && to < looks.len() {
        let look = looks.remove(from);
        looks.insert(to, look);
    }
}

/// A name without its markup, as EVE shows it: also a tag cut off at the end.
pub fn label(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = match rest[at..].find('>') {
            Some(end) => &rest[at + end + 1..],
            None => "",
        };
    }
    out.push_str(rest);
    let out = out.replace("&lt;", "<").replace("&gt;", ">");
    let out = out.replace("&amp;", "&");
    // Nor what could move or hide the words around it.
    let hidden = |c: &char| {
        c.is_control()
            || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    let out: String = out.chars().filter(|c| !hidden(c)).collect();
    out.trim().to_string()
}

/// A filter's name as EVE shows it. Its own are only numbered in the file.
pub fn filter_label(name: &str) -> String {
    match name.strip_prefix("DefaultPreset_") {
        Some(number) => match own_filters::name(number) {
            Some(name) => name.into(),
            None => format!("EVE's own filter {number}"),
        },
        None => label(name),
    }
}

/// A filter that every account has. Dopamisk leaves them as they are: it isn't
/// known whether EVE would keep a change.
pub fn is_eves(name: &str) -> bool {
    name.starts_with("DefaultPreset_")
}

/// A name for a filter with the markup of another's around it.
pub fn name_like(name: &str, to: &str) -> String {
    let (before, _, after) = parts(name);
    let to: String = to.trim().chars().filter(|c| !"<>".contains(*c)).collect();
    match to.is_empty() || is_eves(name) {
        true => to,
        false => format!("{before}{to}{after}"),
    }
}

/// States that aren't about a pilot, and have no colours: a filter can have
/// exceptions for them all the same.
pub const WRECKS: [i128; 2] = [36, 37];

/// "#FF6666", or that it has none.
fn color_says(name: &str) -> String {
    match color_in(name) {
        Some(c) => {
            let [r, g, b] = c.map(|part| (part * 255.0).round() as u8);
            format!("#{r:02X}{g:02X}{b:02X}")
        }
        None => "no colour".into(),
    }
}

/// The colour that a name's markup gives it.
pub fn color_in(name: &str) -> Option<Color> {
    let (_, rest) = name.split_once("<color=")?;
    let (value, _) = rest.split_once('>')?;
    let digits = value.trim_matches(['"', '\'']);
    let digits = digits.strip_prefix("0x").or(digits.strip_prefix('#'))?;
    let argb = u32::from_str_radix(digits, 16).ok()?;
    let part = |shift: u32| f64::from((argb >> shift) & 0xFF) / 255.0;
    Some([part(16), part(8), part(0)])
}

/// A filter's name with another colour in its markup, or none, as overview
/// packs write it. How strong the colour was stays.
pub fn recolor(name: &str, to: Option<Color>) -> String {
    let hex = |c: Color| {
        let [r, g, b] = c.map(|part| (part * 255.0).round() as u8);
        format!("{r:02X}{g:02X}{b:02X}")
    };
    let tag = name.find("<color=").and_then(|at| {
        let end = at + name[at..].find('>')?;
        Some((at, end))
    });
    match (tag, to) {
        (Some((at, end)), Some(to)) => {
            let value = name[at + "<color=".len()..end].trim_matches(['"', '\'']);
            let digits = value.trim_start_matches("0x").trim_start_matches('#');
            let strong = match digits.len() == 8 && digits.is_ascii() {
                true => &digits[..2],
                false => "FF",
            };
            let (before, after) = (&name[..at], &name[end + 1..]);
            format!("{before}<color=0x{strong}{}>{after}", hex(to))
        }
        (Some((at, end)), None) => {
            format!(
                "{}{}",
                &name[..at],
                name[end + 1..].replacen("</color>", "", 1)
            )
        }
        (None, Some(to)) => format!("<color=0xFF{}>{name}</color>", hex(to)),
        (None, None) => name.into(),
    }
}

/// How a tab's name can be written, by its markup. CCP has all three in its
/// guide to the client's text, though not for the overview's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Underlined,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Bold, Style::Italic, Style::Underlined];

    fn tag(self) -> &'static str {
        match self {
            Style::Bold => "<b>",
            Style::Italic => "<i>",
            Style::Underlined => "<u>",
        }
    }

    pub fn is_in(self, name: &str) -> bool {
        name.contains(self.tag())
    }
}

/// A tab's name in its parts: the markup before it, spaces, what's to be
/// read, and what comes after.
fn parts(name: &str) -> (&str, &str, &str) {
    let mut start = 0;
    while name[start..].starts_with('<') {
        match name[start..].find('>') {
            Some(end) => start += end + 1,
            None => break,
        }
    }
    let end = name[start..].find('<').map_or(name.len(), |at| start + at);
    (&name[..start], &name[start..end], &name[end..])
}

fn count(s: &str) -> usize {
    s.chars().count()
}

/// How long the label of a tab may be, beside its markup.
pub fn label_room(name: &str) -> usize {
    TAB_NAME.saturating_sub(count(parts(name).0))
}

/// `name` with another label, and its markup and the spaces around the label
/// as far as there's room for them.
pub fn relabel(name: &str, to: &str) -> String {
    let (before, old, after) = parts(name);
    let room = label_room(name);
    let to: String = to.trim().chars().filter(|c| !"<>".contains(*c)).collect();
    let to: String = to.chars().take(room).collect();
    let pad = |s: &str| s.chars().take_while(|c| c.is_whitespace()).count();
    let back: String = old.chars().rev().collect();
    let (left, right) = (pad(old), pad(&back));
    let padded = match count(&to) + left + right <= room {
        true => format!("{}{to}{}", " ".repeat(left), " ".repeat(right)),
        false => to,
    };
    let all = format!("{before}{padded}{after}");
    // EVE cuts what comes after as well.
    all.chars().take(TAB_NAME.max(count(name))).collect()
}

/// `name` in a style, or not. None if there's no room for it.
pub fn restyle(name: &str, style: Style, on: bool) -> Option<String> {
    if on == style.is_in(name) {
        return Some(name.into());
    }
    let (before, says, after) = parts(name);
    let before = match on {
        true => format!("{}{before}", style.tag()),
        false => before.replace(style.tag(), ""),
    };
    // The spaces around it only if there's room.
    let says = match count(&before) + count(says) <= TAB_NAME {
        true => says,
        false => says.trim(),
    };
    if on && count(&before) + count(says) > TAB_NAME {
        return None;
    }
    // Each is closed again, as far as EVE keeps that: it cuts the end off.
    let opened: Vec<&str> = before.split_inclusive('>').collect();
    let known = |tag: &&str| Style::ALL.iter().any(|s| s.tag() == *tag);
    let after = match opened.iter().all(known) {
        true => (opened.iter().rev())
            .map(|tag| tag.replace('<', "</"))
            .collect(),
        false => after.to_string(),
    };
    let all = format!("{before}{says}{after}");
    Some(all.chars().take(TAB_NAME.max(count(name))).collect())
}

impl Tab {
    fn same(&self, other: &Tab) -> bool {
        (&self.name, &self.color, &self.filter, &self.brackets)
            == (&other.name, &other.color, &other.filter, &other.brackets)
    }
}

impl Setup {
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.windows.iter().flatten()
    }

    pub fn tab(&self, id: usize) -> Option<&Tab> {
        self.tabs().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: usize) -> Option<&mut Tab> {
        self.windows.iter_mut().flatten().find(|t| t.id == id)
    }

    pub fn window_of(&self, id: usize) -> Option<usize> {
        let has = |w: &Vec<Tab>| w.iter().any(|t| t.id == id);
        self.windows.iter().position(has)
    }

    pub fn looks(&self, of: Surface) -> &[Look] {
        match of {
            Surface::Tag => &self.tags,
            Surface::Background => &self.backgrounds,
        }
    }

    pub fn looks_mut(&mut self, of: Surface) -> &mut Vec<Look> {
        match of {
            Surface::Tag => &mut self.tags,
            Surface::Background => &mut self.backgrounds,
        }
    }

    pub fn filter(&self, name: &str) -> Option<&Filter> {
        self.filters.iter().find(|f| f.name == name)
    }

    /// Add a tab at the end of a window. Its ID.
    pub fn add_tab(&mut self, window: usize, name: &str, filter: &str) -> Option<usize> {
        let id = self.tabs().map(|t| t.id + 1).max().unwrap_or(0);
        self.windows.get_mut(window)?.push(Tab {
            id,
            key: None,
            name: name.into(),
            color: None,
            filter: filter.into(),
            brackets: Some(ALL_BRACKETS.into()),
        });
        Some(id)
    }

    /// Move a tab to a place in a window, or take it out. A window keeps its
    /// last tab: whether it did.
    fn take_tab(&mut self, id: usize) -> Option<Tab> {
        let window = self.window_of(id)?;
        let at = self.windows[window].iter().position(|t| t.id == id)?;
        (self.windows[window].len() > 1).then(|| self.windows[window].remove(at))
    }

    pub fn remove_tab(&mut self, id: usize) -> bool {
        self.take_tab(id).is_some()
    }

    /// Put a tab before another, which may be in another window, or at the
    /// end of one.
    pub fn move_tab(&mut self, id: usize, window: usize, before: Option<usize>) -> bool {
        if before == Some(id) || window >= self.windows.len() {
            return false;
        }
        let tab = match self.window_of(id) {
            // It's only moved to its own end.
            Some(at) if at == window && self.windows[at].len() == 1 => return false,
            _ => self.take_tab(id),
        };
        let Some(tab) = tab else { return false };
        let into = &mut self.windows[window];
        let at = before.and_then(|b| into.iter().position(|t| t.id == b));
        into.insert(at.unwrap_or(into.len()), tab);
        true
    }

    /// A name for a filter, or why it can't have it.
    fn free_filter(&self, name: &str, but: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        let taken = |f: &&Filter| f.name == name && Some(f.name.as_str()) != but;
        match self.filters.iter().find(taken) {
            _ if label(name).is_empty() => Err("A filter needs a name.".into()),
            Some(_) => Err(format!("There is a filter {} already.", label(name))),
            None => Ok(name.into()),
        }
    }

    /// Give a filter another name, also in the tabs that use it.
    pub fn rename_filter(&mut self, name: &str, to: &str) -> Result<(), String> {
        let to = self.free_filter(to, Some(name))?;
        for tab in self.windows.iter_mut().flatten() {
            if tab.filter == name {
                tab.filter.clone_from(&to);
            }
            if tab.brackets.as_deref() == Some(name) {
                tab.brackets = Some(to.clone());
            }
        }
        if let Some(filter) = self.filters.iter_mut().find(|f| f.name == name) {
            filter.name = to;
        }
        Ok(())
    }

    /// Write a filter's name in another colour. It's part of the name: that's
    /// another one then, also in the tabs that use it.
    pub fn color_filter(&mut self, name: &str, to: Option<Color>) -> Result<String, String> {
        let new = recolor(name, to);
        if self.filters.iter().any(|f| f.name == new && f.name != name) {
            let says = label(name);
            return Err(format!("Another filter {says} has this colour already."));
        }
        self.rename_filter(name, &new)?;
        Ok(new)
    }

    /// What each filter is called, by its name. Names may differ only in
    /// their markup, which EVE doesn't show: a pack that was loaded again in
    /// other colours leaves both. Those say what tells them apart.
    pub fn filter_labels(&self) -> BTreeMap<&str, String> {
        let mut twins: BTreeMap<String, Vec<&Filter>> = BTreeMap::new();
        for filter in &self.filters {
            twins
                .entry(filter_label(&filter.name))
                .or_default()
                .push(filter);
        }
        let mut labels = BTreeMap::new();
        for (label, its) in twins {
            let colors: BTreeSet<String> = its.iter().map(|f| color_says(&f.name)).collect();
            for filter in &its {
                let says = match its.len() {
                    1 => label.clone(),
                    n if colors.len() == n => format!("{label} ({})", color_says(&filter.name)),
                    _ => format!("{label} ({})", filter.name),
                };
                labels.insert(filter.name.as_str(), says);
            }
        }
        labels
    }

    /// Add a filter like another.
    pub fn copy_filter(&mut self, name: &str, to: &str) -> Result<(), String> {
        let name = self
            .filter(name)
            .cloned()
            .ok_or("It isn't there any more.")?;
        let to = self.free_filter(to, None)?;
        self.filters.push(Filter {
            name: to,
            was: None,
            ..name
        });
        Ok(())
    }

    /// Take a filter away, unless a tab uses it.
    pub fn remove_filter(&mut self, name: &str) -> Result<(), String> {
        let uses = |t: &&Tab| t.filter == name || t.brackets.as_deref() == Some(name);
        if let Some(tab) = self.tabs().find(uses) {
            return Err(format!("The tab {} uses it.", label(&tab.name)));
        }
        self.filters.retain(|f| f.name != name);
        Ok(())
    }

    /// How many things [`save`] would change in a file that has `before`.
    pub fn changes(&self, before: &Setup) -> usize {
        let changed = |t: &&Tab| !before.tab(t.id).is_some_and(|b| b.same(t));
        let gone = before.tabs().filter(|b| self.tab(b.id).is_none()).count();
        let tabs = self.tabs().filter(changed).count() + gone;
        // Those in both, and where they are.
        let order = |of: &Setup, other: &Setup| -> Vec<Vec<usize>> {
            let ids = |w: &Vec<Tab>| {
                let ids = w.iter().map(|t| t.id);
                ids.filter(|id| other.tab(*id).is_some()).collect()
            };
            of.windows.iter().map(ids).collect()
        };
        let moved = usize::from(order(self, before) != order(before, self));
        let filters = self.filters.iter().filter(|f| !before.filters.contains(f));
        let filters_gone = (before.filters.iter())
            .filter(|b| !self.filters.iter().any(|f| f.was == b.was))
            .count();
        let looks = |now: &[Look], old: &[Look]| {
            let changed = now.iter().filter(|l| !old.contains(l)).count();
            let order = |of: &[Look]| of.iter().map(|l| l.state).collect::<Vec<_>>();
            changed + usize::from(order(now) != order(old))
        };
        tabs + moved
            + filters.count()
            + filters_gone
            + looks(&self.tags, &before.tags)
            + looks(&self.backgrounds, &before.backgrounds)
            + (self.options.iter().zip(&before.options))
                .filter(|(now, old)| now != old)
                .count()
    }

    /// Whether both are what was read from the same settings. The IDs of the
    /// tabs are only Dopamisk's, and the game may put filters in another order.
    fn is_as_read(&self, other: &Setup) -> bool {
        let tabs = |of: &Setup| -> Vec<Vec<Tab>> {
            let its = |w: &Vec<Tab>| w.iter().map(|t| Tab { id: 0, ..t.clone() }).collect();
            of.windows.iter().map(its).collect()
        };
        let filters = |of: &Setup| -> BTreeMap<String, Filter> {
            let its = of.filters.iter();
            its.map(|f| (f.name.clone(), f.clone())).collect()
        };
        tabs(self) == tabs(other)
            && (self.filters.len() == other.filters.len() && filters(self) == filters(other))
            && self.tags == other.tags
            && self.backgrounds == other.backgrounds
            && self.options == other.options
    }

    /// Whether a file that now has `file` has all of this.
    pub fn is_saved(&self, file: &Setup) -> bool {
        let windows = self.windows.len() == file.windows.len()
            && (self.windows.iter().zip(&file.windows))
                .all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)));
        let filters =
            |of: &Setup| -> BTreeMap<String, (BTreeSet<i128>, BTreeMap<i128, Exception>)> {
                let one = |f: &Filter| (f.name.clone(), (f.groups.clone(), f.exceptions.clone()));
                of.filters.iter().map(one).collect()
            };
        windows
            && filters(self) == filters(file)
            && self.tags == file.tags
            && self.backgrounds == file.backgrounds
            && self.options == file.options
    }
}

fn items(node: Option<&Node>) -> &[Node] {
    match node {
        Some(Node::Seq { items, .. }) => items,
        _ => &[],
    }
}

fn int(node: &Node) -> Option<i128> {
    match node.key()? {
        Key::Int(n) => Some(*n),
        _ => None,
    }
}

fn ints(node: Option<&Node>) -> Vec<i128> {
    items(node).iter().filter_map(int).collect()
}

fn text(node: Option<&Node>) -> Option<String> {
    Some(node?.key_str()?.to_string())
}

fn is_name(key: &Node) -> bool {
    key.table() == Some(NAME) || key.key_str() == Some("name")
}

fn color(node: &Node) -> Option<Color> {
    let parts = items(Some(node));
    // One that isn't a number isn't a colour: it couldn't be kept, nor be
    // told to be the same as itself.
    let part = |i: usize| {
        let its = parts.get(i)?.number().filter(|n| n.is_finite())?;
        Some(its.clamp(0.0, 1.0))
    };
    Some([part(0)?, part(1)?, part(2)?])
}

/// A setting of the overview.
fn stored<'a>(root: &'a Node, key: &str) -> Option<&'a Node> {
    Some(root.get(GROUP)?.get(key)?.value())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    Tag,
    Background,
}

impl Surface {
    /// The settings with its order, and those that are on.
    fn keys(self) -> [&'static str; 2] {
        match self {
            Surface::Tag => ["flagOrder2", "flagStates2"],
            Surface::Background => ["backgroundOrder2", "backgroundStates2"],
        }
    }

    /// The state that a key of the colours or the blinks is about, if it's
    /// of this surface.
    fn state(self, key: &Node) -> Option<i128> {
        let [surface, state] = items(Some(key)) else {
            return None;
        };
        let of = match self {
            Surface::Tag => surface.table() == Some(FLAG) || surface.key_str() == Some("flag"),
            Surface::Background => surface.key_str() == Some("background"),
        };
        of.then(|| int(state)).flatten()
    }

    fn key(self, state: i128) -> Node {
        let surface = match self {
            Surface::Tag => Node::Raw {
                bytes: vec![0x11, FLAG],
                key: None,
            },
            Surface::Background => written("background"),
        };
        Node::Seq {
            op: 0x2C,
            items: vec![surface, number(state)],
        }
    }

    fn read(self, root: &Node) -> Vec<Look> {
        let [order, on] = self.keys();
        let own = || State::ALL.iter().map(|s| s.id()).collect();
        let order: Vec<i128> = match stored(root, order) {
            Some(order) => ints(Some(order)),
            None => own(),
        };
        let on: Vec<i128> = match stored(root, on) {
            Some(on) => ints(Some(on)),
            None => (State::ALL.iter().filter(|s| s.is_on()).map(|s| s.id())).collect(),
        };
        let of = |key: &str, state: i128| {
            let Some(Node::Dict(all)) = stored(root, key) else {
                return None;
            };
            let its = all.iter().find(|(k, _)| self.state(k) == Some(state));
            its.map(|(_, v)| v)
        };
        // Those the order hasn't got come last.
        let mut looks: Vec<Look> = Vec::new();
        for &state in order.iter().chain(&on) {
            if looks.iter().any(|l| l.state == state) {
                continue;
            }
            looks.push(Look {
                state,
                on: on.contains(&state),
                color: (of(COLORS, state).and_then(color)).unwrap_or_else(|| own_color(state)),
                blinks: of(BLINKS, state).is_some_and(is_true),
            });
        }
        looks
    }
}

fn is_true(node: &Node) -> bool {
    node.op() == Some(0x1F) || node.number().is_some_and(|n| n != 0.0)
}

/// EVE's own colour of a state, or white for one that isn't known.
fn own_color(state: i128) -> Color {
    let known = State::ALL.into_iter().find(|s| s.id() == state);
    let [r, g, b] = known.map_or([179; 3], State::colour);
    [r, g, b].map(|c| f64::from(c) / 255.0)
}

fn filter(name: &Node, content: &Node) -> Option<Filter> {
    let name = name.key_str()?.to_string();
    let states = |key: &str| ints(content.get(key));
    let mut exceptions: BTreeMap<i128, Exception> = BTreeMap::new();
    exceptions.extend((states("filteredStates").iter()).map(|s| (*s, Exception::Never)));
    exceptions.extend((states("alwaysShownStates").iter()).map(|s| (*s, Exception::Always)));
    Some(Filter {
        was: Some(name.clone()),
        name,
        groups: states("groups").into_iter().collect(),
        exceptions,
    })
}

/// None of an account that never had an overview.
pub fn read(root: &Node) -> Option<Setup> {
    let Some(Node::Dict(tabs)) = stored(root, TABS) else {
        return None;
    };
    let mut all: BTreeMap<i128, Tab> = BTreeMap::new();
    for (id, (key, tab)) in tabs.iter().enumerate() {
        let (Some(key), Node::Dict(fields)) = (int(key), tab) else {
            continue;
        };
        let name = fields.iter().find(|(k, _)| is_name(k));
        all.insert(
            key,
            Tab {
                id,
                key: Some(key),
                name: text(name.map(|(_, v)| v)).unwrap_or_default(),
                color: tab.get("color").and_then(color),
                filter: text(tab.get("overview")).unwrap_or_default(),
                brackets: text(tab.get("bracket")),
            },
        );
    }
    let windows: Vec<Vec<Tab>> = match stored(root, WINDOWS) {
        Some(windows) => (items(Some(windows)).iter())
            .map(|w| {
                let keys = ints(Some(w)).into_iter();
                keys.filter_map(|k| all.remove(&k)).collect()
            })
            .collect(),
        None => vec![std::mem::take(&mut all).into_values().collect()],
    };
    let filters = match stored(root, FILTERS) {
        Some(Node::Dict(all)) => all.iter().filter_map(|(k, v)| filter(k, v)).collect(),
        _ => Vec::new(),
    };
    Some(Setup {
        windows,
        filters,
        tags: Surface::Tag.read(root),
        backgrounds: Surface::Background.read(root),
        options: std::array::from_fn(|i| {
            let on = stored(root, OPTIONS[i].key).map(is_true);
            on.unwrap_or(OPTIONS[i].is_on)
        }),
    })
}

/// Text as the client writes it: 0x2E has what isn't ASCII.
fn written(text: &str) -> Node {
    string(if text.is_ascii() { 0x13 } else { 0x2E }, text)
}

/// A filter's name: the client has those that players give as UTF-8, also in
/// ASCII.
fn filter_name(name: &str) -> Node {
    string(0x2E, name)
}

fn number(n: i128) -> Node {
    let key = Key::Int(n);
    match n {
        0 => raw(0x08, &[], key),
        1 => raw(0x09, &[], key),
        2..=127 => raw(0x06, &[n as u8], key),
        128..=32767 => raw(0x05, &(n as i16).to_le_bytes(), key),
        _ => raw(0x04, &(n as i32).to_le_bytes(), key),
    }
}

fn list(items: Vec<Node>) -> Node {
    let op = match items.len() {
        0 => 0x26,
        1 => 0x27,
        _ => 0x15,
    };
    Node::Seq { op, items }
}

fn numbers(all: impl IntoIterator<Item = i128>) -> Node {
    list(all.into_iter().map(number).collect())
}

fn bare(op: u8) -> Node {
    Node::Raw {
        bytes: vec![op],
        key: None,
    }
}

fn switched(on: bool) -> Node {
    bare(if on { 0x1F } else { 0x20 })
}

fn channels(parts: &[f64]) -> Node {
    let part = |n: &f64| match *n == 0.0 {
        true => bare(0x0B),
        false => {
            let mut bytes = vec![0x0A];
            bytes.extend(n.to_le_bytes());
            Node::Raw { bytes, key: None }
        }
    };
    Node::Seq {
        op: 0x14,
        items: parts.iter().map(part).collect(),
    }
}

const ODD: &str = "its overview isn't as expected; nothing changed";

fn dict(node: Option<&mut Node>) -> Result<&mut Vec<(Node, Node)>, String> {
    match node {
        Some(Node::Dict(items)) => Ok(items),
        _ => Err(ODD.into()),
    }
}

/// The value of a setting, which is made if it isn't there.
fn value_mut<'a>(root: &'a mut Node, key: &str, or: Node) -> Result<&'a mut Node, String> {
    let group = dict(root.get_mut(GROUP))?;
    let at = match group.iter().position(|(k, _)| k.key_str() == Some(key)) {
        Some(at) => at,
        None => {
            group.push((written(key), setting(or, now())));
            group.len() - 1
        }
    };
    match &mut group[at].1 {
        Node::Seq { op: 0x2C, items } if items.len() == 2 => Ok(&mut items[1]),
        _ => Err(ODD.into()),
    }
}

/// Put something in a dict: where it is, or at the end.
fn put(items: &mut Vec<(Node, Node)>, is: impl Fn(&Node) -> bool, key: Node, value: Node) {
    match items.iter_mut().find(|(k, _)| is(k)) {
        Some((_, old)) => *old = value,
        None => items.push((key, value)),
    }
}

fn is(name: &str) -> impl Fn(&Node) -> bool + '_ {
    move |k| k.key_str() == Some(name)
}

/// Change a file that has `before` to have `after`.
pub fn save(root: &mut Node, before: &Setup, after: &Setup) -> Result<(), String> {
    // It was changed since it was shown.
    if !read(root).is_some_and(|there| there.is_as_read(before)) {
        return Err("EVE saved another overview meanwhile; nothing changed".into());
    }
    save_filters(root, before, after)?;
    save_tabs(root, before, after)?;
    save_looks(root, Surface::Tag, &before.tags, &after.tags)?;
    let (old, new) = (&before.backgrounds, &after.backgrounds);
    save_looks(root, Surface::Background, old, new)?;
    for (option, (old, new)) in (OPTIONS.iter()).zip(before.options.iter().zip(&after.options)) {
        if old != new {
            *value_mut(root, option.key, bare(0x20))? = switched(*new);
        }
    }
    match read(root) {
        Some(done) if after.is_saved(&done) => Ok(()),
        _ => Err(ODD.into()),
    }
}

fn save_tabs(root: &mut Node, before: &Setup, after: &Setup) -> Result<(), String> {
    if before.windows == after.windows {
        return Ok(());
    }
    let known: BTreeMap<String, Node> = match stored(root, FILTERS) {
        Some(Node::Dict(all)) => (all.iter())
            .filter_map(|(k, _)| Some((k.key_str()?.to_string(), k.clone())))
            .collect(),
        _ => BTreeMap::new(),
    };
    // As it is among the filters.
    let named = |name: &str| known.get(name).cloned().unwrap_or_else(|| written(name));
    let tabs = dict(Some(value_mut(root, TABS, Node::Dict(Vec::new()))?))?;
    let gone = |k: &Node| {
        let old = int(k).and_then(|key| before.tabs().find(|t| t.key == Some(key)));
        old.is_some_and(|t| after.tab(t.id).is_none())
    };
    tabs.retain(|(k, _)| !gone(k));
    // They're numbered without gaps, also those in no window.
    let mut keys: Vec<i128> = tabs.iter().filter_map(|(k, _)| int(k)).collect();
    keys.sort_unstable();
    let renumbered: BTreeMap<i128, i128> = (0..).zip(&keys).map(|(new, old)| (*old, new)).collect();
    for (key, _) in tabs.iter_mut() {
        let new = int(key).and_then(|k| renumbered.get(&k));
        if let Some(new) = new.filter(|new| Some(**new) != int(key)) {
            *key = number(*new);
        }
    }
    let mut next = keys.len() as i128;
    let mut windows = Vec::new();
    for window in &after.windows {
        let mut its = Vec::new();
        for tab in window {
            let key = tab.key.and_then(|k| renumbered.get(&k).copied());
            let key = key.unwrap_or_else(|| {
                next += 1;
                tabs.push((number(next - 1), Node::Dict(Vec::new())));
                next - 1
            });
            its.push(key);
            let node = tabs.iter_mut().find(|(k, _)| int(k) == Some(key));
            let fields = dict(node.map(|(_, v)| v))?;
            let old = before.tab(tab.id).filter(|_| tab.key.is_some());
            if old.is_none_or(|o| o.name != tab.name) {
                put(fields, is_name, raw_name(), written(&tab.name));
            }
            if old.is_none_or(|o| o.color != tab.color) {
                let color = tab.color.map_or_else(|| bare(0x01), |c| channels(&c));
                put(fields, is("color"), written("color"), color);
            }
            if old.is_none_or(|o| o.filter != tab.filter) {
                put(
                    fields,
                    is("overview"),
                    written("overview"),
                    named(&tab.filter),
                );
            }
            if old.is_none_or(|o| o.brackets != tab.brackets) {
                let its = tab.brackets.as_deref();
                let brackets = its.map_or_else(|| bare(0x01), named);
                put(fields, is("bracket"), written("bracket"), brackets);
            }
        }
        windows.push(numbers(its));
    }
    *value_mut(root, WINDOWS, list(Vec::new()))? = list(windows);
    Ok(())
}

fn raw_name() -> Node {
    Node::Raw {
        bytes: vec![0x11, NAME],
        key: None,
    }
}

fn save_filters(root: &mut Node, before: &Setup, after: &Setup) -> Result<(), String> {
    if before.filters == after.filters {
        return Ok(());
    }
    let filters = dict(Some(value_mut(root, FILTERS, Node::Dict(Vec::new()))?))?;
    let gone = |k: &Node| {
        let old = before.filters.iter().find(|b| k.key_str() == Some(&b.name));
        old.is_some_and(|b| !after.filters.iter().any(|f| f.was == b.was))
    };
    filters.retain(|(k, _)| !gone(k));
    // Where they are, before one takes the name that another had.
    let places: BTreeMap<String, usize> = (filters.iter().enumerate())
        .filter_map(|(i, (k, _))| Some((k.key_str()?.to_string(), i)))
        .collect();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for filter in &after.filters {
        let old = filter.was.as_ref().and_then(|was| before.filter(was));
        if old == Some(filter) {
            continue;
        }
        let at = filter.was.as_ref().and_then(|was| places.get(was).copied());
        let at = at.unwrap_or_else(|| {
            filters.push((filter_name(&filter.name), Node::Dict(Vec::new())));
            filters.len() - 1
        });
        if let Some(was) = filter.was.as_ref().filter(|was| **was != filter.name) {
            filters[at].0 = filter_name(&filter.name);
            names.insert(was.clone(), filter.name.clone());
        }
        let content = dict(Some(&mut filters[at].1))?;
        if old.is_none_or(|o| o.groups != filter.groups) {
            let groups = numbers(filter.groups.iter().copied());
            put(content, is("groups"), written("groups"), groups);
        }
        if old.is_none_or(|o| o.exceptions != filter.exceptions) {
            for (key, which) in [
                ("filteredStates", Exception::Never),
                ("alwaysShownStates", Exception::Always),
            ] {
                let its = filter.exceptions.iter().filter(|(_, e)| **e == which);
                let its = numbers(its.map(|(s, _)| *s));
                put(content, is(key), written(key), its);
            }
        }
        if old.is_some_and(|o| (&o.groups, &o.exceptions) != (&filter.groups, &filter.exceptions)) {
            changed.extend(filter.was.clone());
        }
    }
    // What was left unsaved in the game would hide what's changed here.
    if stored(root, UNSAVED).is_some() {
        if let Node::Dict(unsaved) = value_mut(root, UNSAVED, Node::Dict(Vec::new()))? {
            unsaved.retain(|(k, _)| !gone(k) && !k.key_str().is_some_and(|k| changed.contains(k)));
            for (key, _) in unsaved {
                if let Some(new) = key.key_str().and_then(|k| names.get(k)) {
                    *key = filter_name(new);
                }
            }
        }
    }
    // The filter last picked, and the scanner's.
    for (group, key) in [
        (GROUP, "activeOverviewPreset"),
        ("ui", "scanner_presetInUse"),
    ] {
        let its = root.get_mut(group).and_then(|g| g.get_mut(key));
        if let Some(Node::Seq { op: 0x2C, items }) = its {
            if let [_, value] = &mut items[..] {
                if let Some(new) = value.key_str().and_then(|k| names.get(k)) {
                    *value = filter_name(new);
                }
            }
        }
    }
    Ok(())
}

fn save_looks(root: &mut Node, of: Surface, old: &[Look], new: &[Look]) -> Result<(), String> {
    let [order, on] = of.keys();
    let states = |looks: &[Look]| looks.iter().map(|l| l.state).collect::<Vec<_>>();
    if states(old) != states(new) {
        *value_mut(root, order, list(Vec::new()))? = numbers(states(new));
    }
    let lit = |looks: &[Look]| looks.iter().filter(|l| l.on).map(|l| l.state).collect();
    let (was, is_on): (BTreeSet<i128>, BTreeSet<i128>) = (lit(old), lit(new));
    if was != is_on {
        *value_mut(root, on, list(Vec::new()))? = numbers(is_on);
    }
    for look in new {
        let before = old.iter().find(|l| l.state == look.state);
        let its = |k: &Node| of.state(k) == Some(look.state);
        if before.is_none_or(|b| b.color != look.color) {
            let all = dict(Some(value_mut(root, COLORS, Node::Dict(Vec::new()))?))?;
            let [r, g, b] = look.color;
            put(all, its, of.key(look.state), channels(&[r, g, b, 1.0]));
        }
        if before.is_none_or(|b| b.blinks != look.blinks) {
            let all = dict(Some(value_mut(root, BLINKS, Node::Dict(Vec::new()))?))?;
            put(all, its, of.key(look.state), switched(look.blinks));
        }
    }
    Ok(())
}

/// What a state is, in EVE's words. None for one that's newer than this.
pub fn state_name(state: i128) -> Option<&'static str> {
    Some(match state {
        9 => "Pilot has a security status below -5",
        10 => "Pilot has a security status below 0",
        11 => "Pilot is in your fleet",
        12 => "Pilot is in your Capsuleer corporation",
        13 => "Pilot is at war with your corporation/alliance",
        14 => "Pilot is in your alliance",
        15 => "Pilot has Excellent Standing",
        16 => "Pilot has Good Standing",
        17 => "Pilot has Neutral Standing",
        18 => "Pilot has Bad Standing",
        19 => "Pilot has Terrible Standing",
        20 => "Pilot is in your Non Capsuleer corporation",
        21 => "Pilot (agent) is interactable",
        36 => "Wreck is already viewed",
        37 => "Wreck is empty",
        44 => "Pilot is at war with your militia",
        45 => "Pilot is in your militia or allied to your militia",
        48 => "Pilot has No Standing",
        49 => "Pilot is an ally in one or more of your wars",
        50 => "Pilot is a suspect",
        51 => "Pilot is a criminal",
        52 => "Pilot has a limited engagement with you",
        53 => "Pilot has a kill right on them that you can activate",
        68 => "Pilot has retribution timer",
        _ => return None,
    })
}

#[cfg(test)]
pub(super) mod tests;
