//! The symbols of ships around a system: drawn by us, with the outlines
//! EVE's overview has, so that a player knows them at once. None needs its
//! colour to be told.

use crate::map::ships::Class;
use crate::panel::tokens::{Rgb, Tokens};

/// What it stands for, in the legend.
pub fn label(class: Class) -> &'static str {
    match class {
        Class::Titan => "Titan",
        Class::Supercarrier => "Supercarrier",
        Class::Dreadnought => "Dreadnought",
        Class::Carrier => "Carrier",
        Class::ForceAuxiliary => "Force auxiliary",
        Class::Battleship => "Battleship",
        Class::Battlecruiser => "Battlecruiser",
        Class::Cruiser => "Cruiser",
        Class::Destroyer => "Destroyer",
        Class::Frigate => "Frigate",
        Class::IndustrialCommand => "Industrial command",
        Class::Unknown => "Unknown ship",
        Class::Freighter => "Freighter",
        Class::Hauler => "Hauler",
        Class::Miner => "Miner",
        Class::Shuttle => "Shuttle",
        Class::Capsule => "Capsule",
    }
}

/// What nobody said is quieter than what somebody did.
pub fn ink(class: Class, t: &Tokens) -> Rgb {
    match class {
        Class::Unknown => t.text_secondary,
        _ => t.text_strong,
    }
}

/// Outlines a little filled, in a square of 16.
macro_rules! symbol {
    ($name:literal, $shape:literal) => {
        (
            concat!("dopamisk/ship-", $name),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g stroke="black" stroke-width="1.3" fill-opacity=".3">"#,
                $shape,
                "</g></svg>"
            )
            .as_bytes(),
        )
    };
}

/// A symbol's name in gpui's cache, and its picture.
pub fn of(class: Class) -> (&'static str, &'static [u8]) {
    match class {
        Class::Titan => symbol!(
            "titan",
            r#"<path d="M8 1.200L12.5 5.500v3L8 4.800 3.5 8.500v-3zM8 7.200l4.5 4.300v3L8 10.800l-4.5 3.700v-3z"/>"#
        ),
        Class::Supercarrier => symbol!(
            "supercarrier",
            r#"<path d="M8 1l4.5 4.500L8 10 3.5 5.500z"/><path d="M2.5 9L8 14.5 13.5 9" fill="none"/>"#
        ),
        Class::Dreadnought => symbol!(
            "dreadnought",
            r#"<path d="M8 2l6.300 6.500v3h-4L8 14l-2.300-2.500h-4v-3z"/>"#
        ),
        Class::Carrier => symbol!("carrier", r#"<path d="M8 2l5 5v2l-5 5-5-5V7z"/>"#),
        Class::ForceAuxiliary => symbol!(
            "force-auxiliary",
            r#"<path d="M4.5 2h7l2 2.800L10.5 8l3 3.200-2 2.800h-7l-2-2.800L5.5 8l-3-3.200z"/>"#
        ),
        Class::Battleship => symbol!("battleship", r#"<path d="M8 2l4.5 5v7L8 10.5 3.5 14V7z"/>"#),
        Class::Battlecruiser => symbol!(
            "battlecruiser",
            r#"<path d="M8 1.500L12.5 6v5h-9V6zM3.5 13.800h9"/>"#
        ),
        Class::Cruiser => symbol!("cruiser", r#"<path d="M8 3l4.5 4.500V13h-9V7.500z"/>"#),
        Class::Destroyer => symbol!("destroyer", r#"<path d="M8 3l5 5.500H3zM3 11.500h10"/>"#),
        Class::Frigate => symbol!("frigate", r#"<path d="M8 5l5 5.5H3z"/>"#),
        Class::IndustrialCommand => symbol!(
            "industrial-command",
            r#"<path d="M5 2.5h6l2 2V14l-2-2.5H5L3 14V4.5z"/>"#
        ),
        Class::Unknown => symbol!(
            "unknown-ship",
            r#"<path d="M8 2l1.5 4.500L13.5 10v1.500l-4-.8V13h-3v-2.300l-4 .8V10l4-3.500z" fill-opacity="0"/>"#
        ),
        Class::Freighter => symbol!(
            "freighter",
            r#"<path d="M4.5 1.500h7l2 2v4.700h-11V3.500zM5.200 10.500h5.600l1.700 1.800-1.700 1.800H5.200l-1.700-1.800z"/>"#
        ),
        Class::Hauler => symbol!(
            "hauler",
            r#"<path d="M5.5 3.500h5l2 2V10h-9V5.500zM3.5 12.800h9"/>"#
        ),
        Class::Miner => symbol!("miner", r#"<path d="M5.5 5h5l2 2v4.500h-9V7z"/>"#),
        Class::Shuttle => symbol!(
            "shuttle",
            r#"<path d="M2 10h2.800L8 6.500l3.200 3.500H14" fill="none"/>"#
        ),
        Class::Capsule => symbol!(
            "capsule",
            r#"<path d="M6 11.500V7.200l2-2.200 2 2.200v4.300l-2-2z"/>"#
        ),
    }
}
