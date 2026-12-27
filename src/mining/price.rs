//! What ore is counted at: EVE's average price of it, compressed or raw, and
//! how much of that the buyer pays.

use crate::eve_data;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::RangeInclusive;

/// In percent.
pub const PAYS: RangeInclusive<u32> = 1..=200;

/// Whose price it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Priced {
    /// One unit for one: that's how ore is traded.
    #[default]
    Compressed,
    /// For who buys it as it's mined.
    Raw,
}

impl Priced {
    pub const ALL: [Priced; 2] = [Priced::Compressed, Priced::Raw];

    pub fn label(self) -> &'static str {
        match self {
            Priced::Compressed => "Compressed",
            Priced::Raw => "Raw",
        }
    }
}

/// What a session's ore is sold at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terms {
    pub prices: Priced,
    /// In percent of the average price.
    pub buyer_pays: u32,
}

impl Default for Terms {
    fn default() -> Self {
        Terms {
            prices: Priced::default(),
            buyer_pays: 100,
        }
    }
}

impl Terms {
    pub fn is_usual(&self) -> bool {
        *self == Terms::default()
    }

    /// Written by hand, it may be anything.
    pub fn pays(&self) -> u32 {
        self.buyer_pays.clamp(*PAYS.start(), *PAYS.end())
    }

    /// "Compressed, 90%".
    pub fn says(&self) -> String {
        match self.pays() {
            100 => self.prices.label().into(),
            pays => format!("{}, {pays}%", self.prices.label()),
        }
    }
}

/// What an ore is worth, by EVE's average prices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worth {
    /// In ISK, for each m³ that's mined.
    pub each_m3: f64,
    /// EVE has no price for what was asked: it's the other one's.
    pub other: bool,
}

/// EVE's average prices by type, and the terms it's sold at.
#[derive(Debug, Clone, Copy)]
pub struct Prices<'a> {
    pub each: &'a HashMap<u32, f64>,
    pub terms: Terms,
}

impl Prices<'_> {
    pub fn worth(&self, ore: u32) -> Option<Worth> {
        let volume = eve_data::types().get(ore)?.volume;
        let price = |id: u32| self.each.get(&id).filter(|p| **p > 0.0 && volume > 0.0);
        // One unit of it is one compressed. What is compressed is only itself.
        let pressed = eve_data::sites().compressed(ore);
        let (raw, pressed_price) = (price(ore), pressed.and_then(price));
        let (asked, other) = match self.terms.prices {
            Priced::Compressed => (pressed_price, raw),
            Priced::Raw => (raw, pressed_price),
        };
        Some(Worth {
            each_m3: asked.or(other)? / volume * f64::from(self.terms.pays()) / 100.,
            other: asked.is_none() && pressed.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ore(name: &str) -> u32 {
        eve_data::sites().ores(name)[0]
    }

    #[test]
    fn compressed_or_raw_and_what_the_buyer_pays() {
        // Nocxite is 4 m³.
        let (nocxite, veldspar) = (ore("Nocxite"), ore("Veldspar"));
        let pressed = |ore| eve_data::sites().compressed(ore).unwrap();
        let each = HashMap::from([
            (nocxite, 2_000.),
            (pressed(nocxite), 8_000.),
            (veldspar, 10.),
            (pressed(ore("Scordite")), 30.),
        ]);
        let worth = |ore, prices, buyer_pays| {
            let terms = Terms { prices, buyer_pays };
            let worth = Prices { each: &each, terms }.worth(ore);
            worth.map(|w| (w.each_m3, w.other))
        };
        let (small, raw) = (Priced::Compressed, Priced::Raw);
        assert_eq!(worth(nocxite, small, 100), Some((2_000., false)));
        assert_eq!(worth(nocxite, raw, 100), Some((500., false)));
        assert_eq!(worth(nocxite, small, 90), Some((1_800., false)));
        assert_eq!(worth(nocxite, small, 0), Some((20., false)));
        assert_eq!(worth(nocxite, small, 900), Some((4_000., false)));
        // With only one of the two, that's it, and it says so.
        assert_eq!(worth(veldspar, small, 100), Some((100., true)));
        assert_eq!(worth(veldspar, raw, 100), Some((100., false)));
        assert!(worth(ore("Scordite"), raw, 100).unwrap().1);
        assert_eq!(worth(ore("Mercoxit"), small, 100), None);
        // What lies compressed in a hold.
        let lies = worth(pressed(nocxite), raw, 100).unwrap();
        assert_eq!(worth(pressed(nocxite), small, 100), Some(lies));
        assert!(!lies.1);
    }

    #[test]
    fn says_the_percentage_only_if_there_is_something_to_say() {
        let mut terms = Terms::default();
        assert_eq!(terms.says(), "Compressed");
        terms.buyer_pays = 90;
        assert_eq!(terms.says(), "Compressed, 90%");
        terms.prices = Priced::Raw;
        assert_eq!(terms.says(), "Raw, 90%");
    }
}
