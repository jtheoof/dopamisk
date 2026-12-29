//! The drawings of the Opportunities window, our own: what there is to do,
//! the paths, and the large faint shapes behind a card.

use gpui::{svg, Svg};
use gpui_component::Icon;

/// Drawings by name, each `$wide` by `$high`.
macro_rules! drawings {
    ($at:ident, $size:literal: $($name:ident = $shapes:literal;)*) => {
        $(pub const $name: &str = concat!("icons/dopamisk/opportunities/", stringify!($name), ".svg");)*

        fn $at(path: &str) -> Option<&'static [u8]> {
            match path {
                $($name => Some(concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" fill="currentColor" viewBox=""#,
                    $size, "\">", $shapes, "</svg>"
                ).as_bytes()),)*
                _ => None,
            }
        }
    };
}

#[rustfmt::skip]
drawings! { icon_at, "0 0 16 16":
    BACK = r##"<path fill="none" stroke="currentColor" stroke-width="1.800" d="M7.500 3.500L3 8l4.500 4.500M13 3.500L8.500 8l4.500 4.500"/>"##;
    FORWARD = r##"<path fill="none" stroke="currentColor" stroke-width="1.800" d="M3 3.500L7.500 8 3 12.500M8.500 3.500L13 8l-4.500 4.500"/>"##;
    SEARCH = r##"<path fill="none" stroke="currentColor" stroke-width="1.700" d="M7 2.500a4.300 4.300 0 1 0 0 8.600 4.300 4.300 0 0 0 0-8.600zM10.200 10.200L14 14"/>"##;
    WINDOW = r##"<circle cx="8" cy="8" r="1.770"/><path d="M7.880 1.100A6.900 6.900 0 0 1 12.710 2.950L11.460 4.290A5.080 5.080 0 0 0 7.910 2.930zM13.650 4.040A6.900 6.900 0 0 1 12.150 13.510L10.750 11.280L11.650 11.530A5.080 5.080 0 0 0 12.520 5.700zM10.470 14.440A6.900 6.900 0 0 1 2.950 12.710L4.290 11.460A5.080 5.080 0 0 0 8.880 13.000L9.320 12.070zM2.150 11.660A6.900 6.900 0 0 1 6.210 1.340L6.890 3.870L5.860 3.400A5.080 5.080 0 0 0 3.890 10.980z"/>"##;
    ALL = r##"<path d="M2 8l6-5 6 5v6h-4v-4H6v4H2z"/>"##;
    PROJECTS = r##"<path d="M8 1l1.6 3.3 3.6.4-2.7 2.4.8 3.6L8 8.9 4.7 10.7l.8-3.6L2.8 4.7l3.6-.4z"/><path d="M1.6 8.5c0 3.7 2.9 6 6.4 6s6.4-2.3 6.4-6l-1.8.6c-.2 2.4-2 3.7-4.6 3.7s-4.400-1.300-4.600-3.700z"/>"##;
    ENFORCER = r##"<path d="M2.500 2h11v7L8 14.500 2.500 9z"/>"##;
    EXPLORER = r##"<path fill-rule="evenodd" d="M7.500 2a6 6 0 1 0 4.300 10.200A5 5 0 0 1 11.800 3.800 6 6 0 0 0 7.500 2z"/><circle cx="12.600" cy="8" r="2.100"/>"##;
    INDUSTRIALIST = r##"<path fill-rule="evenodd" d="M4.700 2h6.600L14.600 8l-3.300 6H4.700L1.400 8zM8 5.300a2.700 2.700 0 1 0 0 5.400 2.700 2.700 0 0 0 0-5.400z"/>"##;
    SOLDIER = r##"<path fill-rule="evenodd" d="M8 1.500l5.500 3v5L10.500 12v2.500h-5V12l-3-2.500v-5zM4.600 6.500l2.700 1.200v1.600L4.600 8.400zM11.400 6.500L8.700 7.700v1.600l2.700-.9z"/>"##;
    SCAN = r##"<path fill="none" stroke="currentColor" stroke-width="1.500" d="M13.500 8A5.500 5.500 0 1 1 8 2.500M10.700 8A2.700 2.700 0 1 1 8 5.300M8 8l5-5"/>"##;
    MINE = r##"<path d="M3 6l4-3.500 5 1L14 8l-2.500 4.500-5.500.500L2.500 10z"/>"##;
    DELIVER = r##"<path d="M2 3h3v5h6V3h3v11H2z"/><path d="M6.200 2h3.600v4H6.200z"/>"##;
    RATS = r##"<path fill="none" stroke="currentColor" stroke-width="1.500" d="M8 2.700a5.300 5.300 0 1 0 0 10.600A5.300 5.300 0 0 0 8 2.700zM8 .8v4M8 11.200v4M.8 8h4M11.200 8h4"/>"##;
    MAKE = r##"<path d="M2 14V7l3.500 2.500V7L9 9.500V3h4.500v11z"/>"##;
    BOOST = r##"<path fill="none" stroke="currentColor" stroke-width="1.600" d="M2.500 11a5.500 5.500 0 0 1 11 0M5.300 11a2.700 2.700 0 0 1 5.400 0M8 11v3"/>"##;
    ISK = r##"<path d="M3.500 3h9v1.600L6.500 11.300h6V13h-9v-1.600L9.400 4.700h-5.900zM5 7.300h6v1.300H5z"/>"##;
    SHIPS = r##"<path d="M8 1l2 5 4.500 5v2L10 11.500 9 15H7l-1-3.500L1.500 13v-2L6 6z"/>"##;
    WHOM = r##"<circle cx="8" cy="5" r="3"/><path d="M2.500 14.500a5.500 5.500 0 0 1 11 0z"/>"##;
    COMPLEX = r##"<path fill="none" stroke="currentColor" stroke-width="1.600" d="M3 14V2M3 3h9l-2.500 3L12 9H3"/>"##;
    SALVAGE = r##"<path fill="none" stroke="currentColor" stroke-width="1.700" d="M3 13l6-6M9 7a3 3 0 0 1 4-4l-2 2 1 1 2-2a3 3 0 0 1-4 4"/>"##;
    POINTS = r##"<path fill-rule="evenodd" d="M8 1.500a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13zM6 4.500h1.700v5.300H10.500v1.700H6z"/>"##;
    OTHER = r##"<path d="M8 1.500l5.500 3v7L8 14.500l-5.500-3v-7z"/>"##;
    PLACE = r##"<path fill-rule="evenodd" d="M8 1.500a4.500 4.500 0 0 1 4.500 4.500c0 3-4.500 8.500-4.500 8.500S3.500 9 3.500 6A4.500 4.500 0 0 1 8 1.500zM8 4.300a1.700 1.700 0 1 0 0 3.400 1.700 1.700 0 0 0 0-3.400z"/>"##;
    CLOCK = r##"<path d="M4 1.500h8v2.500L9.300 8 12 12v2.500H4V12l2.700-4L4 4z"/>"##;
    SORT = r##"<path d="M2 3h6v1.600H2zM2 7.200h9v1.600H2zM2 11.400h12V13H2z"/>"##;
    ROWS = r##"<path d="M2 3h2v2H2zM6 3h9v2H6zM2 7.200h2v2H2zM6 7.200h9v2H6zM2 11.400h2v2H2zM6 11.400h9v2H6z"/>"##;
}

#[rustfmt::skip]
drawings! { motif_at, "0 0 328 176":
    BEHIND_EXPLORER = r##"<circle cx="70" cy="60" r="5"/><circle cx="105" cy="38" r="12"/><circle cx="30" cy="74" r="6"/><circle cx="85" cy="78" r="12"/><circle cx="10" cy="104" r="10"/><circle cx="60" cy="140" r="17"/><circle cx="150" cy="48" r="17"/><circle cx="48" cy="108" r="7"/>"##;
    BEHIND_INDUSTRIALIST = r##"<path fill="none" stroke="currentColor" stroke-width="15" d="M42-12h74l37 64-37 64H42L5 52z"/>"##;
    BEHIND_ENFORCER = r##"<path d="M60 176L50 60l22-20 8 136zM100 176l4-150 24 14-8 136zM10 176L-4 90l20-14 14 100zM146 176l20-110 18 22-18 88z"/>"##;
    BEHIND_SOLDIER = r##"<path d="M20 20l60 20 0 26-60-24zM170 10l-60 26 0 26 60-28zM60 90h70l-14 60H74z"/>"##;
}

/// The drawing at a path, for the panel's assets.
pub fn at(path: &str) -> Option<&'static [u8]> {
    icon_at(path).or_else(|| motif_at(path))
}

pub fn icon(drawing: &'static str) -> Icon {
    Icon::empty().path(drawing)
}

/// What's behind a card, to be given its size.
pub fn behind(drawing: &'static str) -> Svg {
    svg().path(drawing)
}
