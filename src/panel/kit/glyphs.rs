//! What stations and structures are, as small outlines: inspired by those of
//! EVE's overview, which players know by heart, and drawn by us of simple
//! shapes on a grid of 14 px (docs/design.md, Context menu).

use gpui_component::Icon;

use crate::structures::kinds;

/// A drawing of 14 by 14, with lines of 1 px.
macro_rules! drawn {
    ($shapes:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="none" stroke="currentColor">"#,
            $shapes,
            "</svg>"
        )
        .as_bytes()
    };
}

/// What Dopamisk doesn't know the type of.
const OTHER: (&str, &[u8]) = (
    "icons/dopamisk/structure.svg",
    drawn!(r#"<path d="M1.500 1.500h11v11h-11z"/>"#),
);

/// On the map as well.
pub const STATION: (&str, &[u8]) = (
    "icons/dopamisk/station.svg",
    drawn!(r#"<path d="M1.500 1.500h11v11h-11z" fill="currentColor" fill-opacity=".35"/>"#),
);

/// By what [`kinds`] calls them.
const KINDS: [(&str, &str, &[u8]); 12] = [
    (
        "Astrahus",
        "icons/dopamisk/astrahus.svg",
        drawn!(
            r#"<path d="M2.500 7.500h9v4h-9z"/><path d="M6 4h2v3H6z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Fortizar",
        "icons/dopamisk/fortizar.svg",
        drawn!(r#"<path d="M1.500 11.500v-5h3v-4h5v4h3v5z"/>"#),
    ),
    (
        "Keepstar",
        "icons/dopamisk/keepstar.svg",
        drawn!(r#"<path d="M.5 12.500v-11h5v5h3v-5h5v11z"/>"#),
    ),
    (
        "Raitaru",
        "icons/dopamisk/raitaru.svg",
        drawn!(
            r#"<path d="M3.500 4.500h7v5h-7z"/><path d="M6 2h2v2H6zM6 10h2v2H6z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Azbel",
        "icons/dopamisk/azbel.svg",
        drawn!(
            r#"<path d="M2.500 4.500h9v5h-9z"/><path d="M2 3h2v1H2zM6 2h2v2H6zM10 3h2v1h-2zM2 10h2v1H2zM6 10h2v2H6zM10 10h2v1h-2z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Sotiyo",
        "icons/dopamisk/sotiyo.svg",
        drawn!(
            r#"<path d="M.5 4.500h13v5H.5z"/><path d="M0 3h2v1H0zM4 1h2v3H4zM8 1h2v3H8zM12 3h2v1h-2zM0 10h2v1H0zM4 10h2v3H4zM8 10h2v3H8zM12 10h2v1h-2z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Athanor",
        "icons/dopamisk/athanor.svg",
        drawn!(
            r#"<path d="M5 8.500H2.500v-5h9v5H9"/><path d="M6 5h2v6H6z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Tatara",
        "icons/dopamisk/tatara.svg",
        drawn!(
            r#"<path d="M5 10.500H2.500v-3h-2v-6h13v6h-2v3H9"/><path d="M6 3h2v10H6z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Ansiblex",
        "icons/dopamisk/ansiblex.svg",
        drawn!(
            r#"<path d="M4 2.500h8.500v9H4"/><path d="M1 4l6 3-6 3z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Metenox",
        "icons/dopamisk/metenox.svg",
        drawn!(
            r#"<circle cx="5" cy="5" r="3.500"/><path d="M6.500 13 13 6.500" stroke-width="3" stroke-dasharray="1.500 .8"/>"#
        ),
    ),
    (
        "Pharolux",
        "icons/dopamisk/pharolux.svg",
        drawn!(
            r#"<path d="M4.500 4V1.500h5V4M4.500 10v2.500h5V10"/><path d="M1 4l5 3-5 3zM13 4 8 7l5 3z" fill="currentColor" stroke="none"/>"#
        ),
    ),
    (
        "Tenebrex",
        "icons/dopamisk/tenebrex.svg",
        drawn!(
            r#"<path d="M4.500 1.500h5M4.500 12.500h5M3.500 4.500v5M10.500 4.500v5M2.500 2l9 10M11.500 2l-9 10"/>"#
        ),
    ),
];

/// What a type looks like, by its name or by [`kinds::STATIONS`].
pub fn of(name: &str) -> Icon {
    Icon::empty().path(drawing(name).0)
}

/// The same as a drawing, for an element that takes one.
pub fn picture(name: &str) -> &'static [u8] {
    drawing(name).1
}

fn drawing(name: &str) -> (&'static str, &'static [u8]) {
    match kinds::of(name).1 {
        Some(kinds::STATIONS) => STATION,
        Some(kind) => {
            let known = KINDS.iter().find(|(name, ..)| *name == kind);
            known.map_or(OTHER, |(_, path, svg)| (path, svg))
        }
        None => OTHER,
    }
}

/// The drawing at a path, if it's one of these.
pub fn at(path: &str) -> Option<&'static [u8]> {
    let kinds = KINDS.iter().map(|(_, path, svg)| (*path, *svg));
    let mut all = kinds.chain([OTHER, STATION]);
    all.find(|(its, _)| *its == path).map(|(_, svg)| svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_own() {
        let mut paths: Vec<&str> = kinds::all().map(|kind| drawing(kind).0).collect();
        paths.push(drawing("Something New").0);
        let count = paths.len();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), count);
        for path in paths {
            assert!(at(path).is_some_and(|svg| !svg.is_empty()), "{path}");
        }
        assert_eq!(drawing("'Moreau' Fortizar"), drawing("Fortizar"));
        assert_eq!(at("icons/map.svg"), None);
    }
}
