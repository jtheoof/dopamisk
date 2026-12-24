//! What's by the systems' names of my characters (docs/design.md, Map):
//! where they are, and where their things are.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{svg, RenderImage, Styled as _, Svg};

use crate::config::MapSettings;
use crate::eve_data;
use crate::panel::theme::color;
use crate::panel::tokens::Tokens;
use crate::places::{short_isk, Place, Places};
use crate::scanner::thousands;

/// The most portraits by a system.
pub const FACES: usize = 4;
/// In place of a portrait that isn't there.
pub const PILOT: (&str, &[u8]) = (
    "dopamisk/own-pilot",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7.200" fill="none" stroke="black" stroke-width="1.200"/><circle cx="8" cy="6.300" r="2.500"/><path d="M3.300 12.800c.5-2.300 2.300-3.400 4.700-3.400s4.200 1.100 4.700 3.400A6.800 6.800 0 0 1 8 15a6.800 6.800 0 0 1-4.700-2.200z"/></svg>"#,
);
/// The most places a tooltip tells of.
const TOLD: usize = 6;

/// An icon after a system's name, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Own {
    Assets,
    Home,
    Clone,
    Station,
}

/// A character's portrait, if there's one.
pub type Face = Option<Arc<RenderImage>>;

impl Own {
    pub const ALL: [Own; 4] = [Own::Assets, Own::Home, Own::Clone, Own::Station];

    pub fn picture(self) -> (&'static str, &'static [u8]) {
        match self {
            Own::Assets => (
                "dopamisk/own-assets",
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.300" stroke-linejoin="round"><path d="M8 1.200 11.200 3v3.600L8 8.400 4.800 6.600V3zM4.800 3 8 4.800 11.200 3M8 4.800v3.600M4.600 7.600 7.800 9.400V13l-3.200 1.800L1.400 13V9.400zM1.400 9.400l3.200 1.800 3.200-1.800M4.600 11.200v3.600M11.400 7.600l3.200 1.800V13l-3.200 1.800L8.200 13V9.400zM8.200 9.400l3.200 1.800 3.200-1.800M11.400 11.200v3.600"/></svg>"#,
            ),
            Own::Home => (
                "dopamisk/own-home",
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 1.500 15 7.600h-2V14H9.600v-3.800H6.400V14H3V7.600H1z"/></svg>"#,
            ),
            Own::Clone => (
                "dopamisk/own-clone",
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="5.700" cy="4.300" r="2.500"/><path d="M1.500 13.500c0-3.400 1.500-5.200 4.200-5.200s4.200 1.800 4.200 5.200z"/><path d="M9.700 2.100a2.500 2.500 0 0 1 0 4.500M11.400 8.700c2 .5 3.100 2.200 3.100 4.800" fill="none" stroke="black" stroke-width="1.500"/></svg>"#,
            ),
            Own::Station => (
                "dopamisk/own-station",
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 1v14M3 5.500h10M4.500 10.500h7" stroke="black" stroke-width="1.500" fill="none"/><path d="M5.500 4h5v3h-5zM6 9h4v3H6z"/></svg>"#,
            ),
        }
    }

    /// What it stands for, in the legend.
    pub fn label(self) -> &'static str {
        match self {
            Own::Assets => "Assets",
            Own::Home => "Home Station",
            Own::Clone => "Jump Clone",
            Own::Station => "NPC Stations",
        }
    }

    pub fn drawn(self, t: &Tokens) -> Svg {
        svg().data(self.picture().1).text_color(color(t.text))
    }

    pub fn is_at(self, place: &Place) -> bool {
        match self {
            Own::Assets => place.items > 0 && !place.hidden,
            Own::Home => !place.home.is_empty(),
            Own::Clone => !place.clones.is_empty(),
            Own::Station => false,
        }
    }

    /// Where it is in a system, and whose: a line for each place.
    pub fn says(self, system: usize, places: &[Place]) -> String {
        if self == Own::Station {
            return match eve_data::universe().stations_in(system).len() {
                1 => "1 NPC station".into(),
                n => format!("{n} NPC stations"),
            };
        }
        let there: Vec<&Place> = places.iter().filter(|p| self.is_at(p)).collect();
        let line = |p: &&Place| match self {
            Own::Home => format!("Home station of {}: {}", p.home.join(", "), p.name),
            Own::Clone => format!("Jump clone of {}: {}", p.clones.join(", "), p.name),
            _ => format!(
                "{}: {}, {} ({})",
                p.name,
                count(p.items),
                short_isk(p.value),
                p.owners.join(", ")
            ),
        };
        if there.is_empty() {
            return String::new();
        }
        let mut lines: Vec<String> = there.iter().take(TOLD).map(line).collect();
        if there.len() > TOLD {
            lines.push(format!("+{} more", there.len() - TOLD));
        }
        lines.join("\n")
    }
}

fn count(items: usize) -> String {
    match items {
        1 => "1 item".into(),
        n => format!("{} items", thousands(n as u64)),
    }
}

/// Which icons are on.
pub fn wanted(settings: &MapSettings) -> Vec<Own> {
    let on = |own: &Own| match own {
        Own::Assets => settings.assets,
        Own::Home | Own::Clone => settings.homes,
        Own::Station => settings.stations,
    };
    Own::ALL.into_iter().filter(on).collect()
}

/// The icons of each system that has any of those `wanted`.
pub fn icons(wanted: &[Own], places: &Places) -> HashMap<usize, Vec<Own>> {
    let mut all: HashMap<usize, Vec<Own>> = HashMap::new();
    for (system, there) in places.all() {
        let has = |own: &&Own| there.iter().any(|p| own.is_at(p));
        let icons: Vec<Own> = wanted.iter().filter(has).copied().collect();
        if !icons.is_empty() {
            all.insert(system, icons);
        }
    }
    if wanted.contains(&Own::Station) {
        let universe = eve_data::universe();
        for system in 0..universe.systems.len() {
            if !universe.stations_in(system).is_empty() {
                all.entry(system).or_default().push(Own::Station);
            }
        }
    }
    all
}

/// Who's in each system, the main first.
pub fn there<'a>(
    positions: &'a [(String, usize)],
    main: Option<&str>,
) -> HashMap<usize, Vec<&'a str>> {
    let mut there: HashMap<usize, Vec<&str>> = HashMap::new();
    for (name, system) in positions {
        let names = there.entry(*system).or_default();
        match Some(name.as_str()) == main {
            true => names.insert(0, name),
            false => names.push(name),
        }
    }
    there
}

/// What the card says of a system's places: how much is where, and whose.
pub fn facts(
    wanted: &[Own],
    system: usize,
    places: &[Place],
) -> Vec<(&'static str, Option<Own>, String)> {
    let mut facts = Vec::new();
    let of = |own: Own| places.iter().filter(move |p| own.is_at(p));
    if wanted.contains(&Own::Assets) && of(Own::Assets).next().is_some() {
        let items: usize = of(Own::Assets).map(|p| p.items).sum();
        let value: f64 = of(Own::Assets).map(|p| p.value).sum();
        let noun = if items == 1 { "Item" } else { "Items" };
        let said = format!("{} {noun}, {}", thousands(items as u64), short_isk(value));
        facts.push(("Assets", Some(Own::Assets), said));
    }
    let who = |own: Own, names: fn(&Place) -> &Vec<String>| {
        let mut all: Vec<&str> = Vec::new();
        for name in of(own).flat_map(names) {
            if !all.contains(&name.as_str()) {
                all.push(name);
            }
        }
        all.join(", ")
    };
    if wanted.contains(&Own::Home) {
        let home = who(Own::Home, |p| &p.home);
        let clones = who(Own::Clone, |p| &p.clones);
        for (label, own, said) in [
            ("Home Station", Own::Home, home),
            ("Jump Clones", Own::Clone, clones),
        ] {
            if !said.is_empty() {
                facts.push((label, Some(own), said));
            }
        }
    }
    let stations = eve_data::universe().stations_in(system).len();
    if stations > 0 {
        facts.push(("NPC Stations", None, stations.to_string()));
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_of_what_is_wanted_and_not_hidden() {
        let jita = eve_data::universe().find("Jita").unwrap();
        let fort = |hidden, home: &[&str]| Place {
            id: 7,
            name: "Example Fort".into(),
            items: 2,
            value: 1.2e6,
            owners: vec!["Ana Prime".into()],
            hidden,
            home: home.iter().map(|n| n.to_string()).collect(),
            ..Place::default()
        };
        let both = Places::from([(jita, vec![fort(false, &["Ben Sample"])])]);
        let icons_of = |wanted: &[Own], places: &Places| {
            icons(wanted, places)
                .get(&jita)
                .cloned()
                .unwrap_or_default()
        };
        assert_eq!(
            icons_of(&Own::ALL, &both),
            [Own::Assets, Own::Home, Own::Station]
        );
        assert_eq!(icons_of(&[Own::Home, Own::Clone], &both), [Own::Home]);
        let hidden = Places::from([(jita, vec![fort(true, &[])])]);
        assert!(icons_of(&[Own::Assets, Own::Home], &hidden).is_empty());
        assert!(facts(&[Own::Assets], jita, &[fort(true, &[])]).len() == 1);
        let says = Own::Assets.says(jita, &[fort(false, &[])]);
        assert_eq!(says, "Example Fort: 2 items, 1.2m ISK (Ana Prime)");
    }

    #[test]
    fn the_main_is_first() {
        let at = |name: &str, system| (name.to_string(), system);
        let positions = [at("Ana Prime", 3), at("Ben Sample", 3), at("Cid Solace", 4)];
        let there = there(&positions, Some("Ben Sample"));
        assert_eq!(there[&3], ["Ben Sample", "Ana Prime"]);
        assert_eq!(there[&4], ["Cid Solace"]);
    }
}
