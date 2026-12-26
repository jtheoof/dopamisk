//! The signs of what isn't drawn elsewhere, on a grid of 16 with lines of
//! 1.3: outlines a little filled, or filled whole.

use super::pictures::Sign;

macro_rules! sign {
    ($name:ident, $shapes:literal) => {
        pub(super) const $name: Sign = Sign::Own(
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.3" stroke-linejoin="round" stroke-linecap="round">"#,
                $shapes,
                "</svg>"
            )
            .as_bytes(),
        );
    };
}

// Rocks.
sign!(
    GEM_S,
    r#"<path d="M5.00 7.25L6.35 5.90L9.65 5.90L11.00 7.25L11.00 8.45L8.00 11.15L5.00 8.45z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    GEM_M,
    r#"<path d="M3.70 6.69L5.63 4.76L10.37 4.76L12.30 6.69L12.30 8.41L8.00 12.29L3.70 8.41z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    GEM_L,
    r#"<path d="M2.00 6.10L4.70 3.40L11.30 3.40L14.00 6.10L14.00 8.50L8.00 13.90L2.00 8.50z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    MOON_ORE,
    r#"<path d="M3.10 3.69L5.30 1.48L10.70 1.48L12.90 3.69L12.90 5.65L8.00 10.05L3.10 5.65z" fill="black" fill-opacity=".3"/><path d="M5.30 10.86L6.51 9.64L9.48 9.64L10.70 10.86L10.70 11.94L8.00 14.37L5.30 11.94z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    MOON_ORE_RING,
    r#"<path d="M3.10 3.69L5.30 1.48L10.70 1.48L12.90 3.69L12.90 5.65L8.00 10.05L3.10 5.65z" fill="black" fill-opacity=".3"/><path d="M5.30 10.86L6.51 9.64L9.48 9.64L10.70 10.86L10.70 11.94L8.00 14.37L5.30 11.94z" fill="black" fill-opacity=".3"/><circle cx="8" cy="5" r="1.3" fill="black" stroke="none"/>"#
);
sign!(
    ICE,
    r#"<path d="M8 1.7000000000000002L11.2 5.165V10.835L8 14.3L4.8 10.835V5.165z" fill="black" fill-opacity=".3"/><path d="M8 3.500v9"/>"#
);
sign!(
    BELT,
    r#"<path d="M1.50 4.35L2.71 3.14L5.69 3.14L6.90 4.35L6.90 5.43L4.20 7.87L1.50 5.43z" fill="black" fill-opacity=".3"/><path d="M9.10 4.35L10.32 3.14L13.29 3.14L14.50 4.35L14.50 5.43L11.80 7.87L9.10 5.43z" fill="black" fill-opacity=".3"/><path d="M5.30 10.46L6.51 9.24L9.48 9.24L10.70 10.46L10.70 11.54L8.00 13.96L5.30 11.54z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    ICE_BELT,
    r#"<path d="M4.6 2.2L6.3 4.29V7.71L4.6 9.8L2.8999999999999995 7.71V4.29z" fill="black" fill-opacity=".3"/><path d="M11.4 2.2L13.1 4.29V7.71L11.4 9.8L9.700000000000001 7.71V4.29z" fill="black" fill-opacity=".3"/><path d="M8 6.8L9.7 8.89V12.309999999999999L8 14.399999999999999L6.3 12.309999999999999V8.89z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    PEBBLES,
    r#"<ellipse cx="8" cy="5.200" rx="4" ry="2.500" fill="black" fill-opacity=".3"/><ellipse cx="4.300" cy="11" rx="2.800" ry="2" fill="black" fill-opacity=".3"/><ellipse cx="11.700" cy="11" rx="2.800" ry="2" fill="black" fill-opacity=".3"/>"#
);
sign!(
    PHASED,
    r#"<path d="M8 1.800 9.800 4 13 3.400 12 6.800 13.500 9.500 10.500 11 8 14.200 5.500 11 2.500 9.500 4 6.800 3 3.400 6.200 4z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    PHASED_FIELD,
    r#"<circle cx="8" cy="8" r="4.6" fill="black" fill-opacity=".3"/><path d="M.8 8h2.600M12.600 8h2.600"/>"#
);
sign!(
    CLOUD,
    r#"<path d="M4.300 3a2.700 2.700 0 0 1 3.700 1.300A2.700 2.700 0 0 1 11.700 3c2.300 1.300 2 4.300-.4 5.200.6 2.800-1 5-3.300 5s-3.900-2.200-3.300-5C2.300 7.300 2 4.300 4.300 3z" fill="black" fill-opacity=".3"/>"#
);

// In space.
sign!(
    SUN,
    r#"<circle cx="8" cy="8" r="3.3" fill="black" stroke="none"/><path d="M8 1.300v1.600M8 13.100v1.600M1.300 8h1.600M13.100 8h1.600M3.300 3.300l1.100 1.100M11.600 11.600l1.100 1.100M12.700 3.300l-1.100 1.100M4.400 11.600l-1.100 1.100"/>"#
);
sign!(
    PLANET,
    r#"<circle cx="8" cy="8" r="4.2" fill="black" stroke="none"/>"#
);
sign!(
    MOON,
    r#"<circle cx="7" cy="8.3" r="4.8" fill="black" fill-opacity=".3"/><circle cx="11.8" cy="5" r="1.9" fill="black" stroke="none"/>"#
);
sign!(
    STARGATE,
    r#"<path d="M4.200 3.300A6 6 0 1 1 4.200 12.700" fill="black" fill-opacity=".3"/><path d="M1.600 4.800 7.400 8l-5.800 3.200z" fill="black" stroke="none"/>"#
);
sign!(
    GATE_SHUT,
    r#"<circle cx="8" cy="8" r="5.8"/><path d="M2.500 6.400h11v3.200h-11z" fill="black" stroke="none"/>"#
);
sign!(
    WARP_GATE,
    r#"<path d="M1.300 3.600h13.400M1.300 12.400h13.400"/><path d="M2.300 5.500 7.300 8l-5 2.500zM8.700 5.500l5 2.500-5 2.500z" fill="black" stroke="none"/>"#
);
sign!(
    SWIRL,
    r#"<path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(0 8 8)"/><path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(60 8 8)"/><path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(120 8 8)"/><path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(180 8 8)"/><path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(240 8 8)"/><path d="M8 8C8.600 5.500 7.600 3.300 5.600 1.900" transform="rotate(300 8 8)"/><circle cx="8" cy="8" r="1.7" fill="black" stroke="none"/>"#
);
sign!(
    CYNO,
    r#"<path d="M8 2L9.3 6.7L14 8L9.3 9.3L8 14L6.7 9.3L2 8L6.7 6.7z" fill="black" stroke="none"/><circle cx="8" cy="8" r="1.2" fill="black" stroke="none"/>"#
);
sign!(
    AGENT,
    r#"<path d="M8 1.4000000000000004L9.6 6.4L14.6 8L9.6 9.6L8 14.6L6.4 9.6L1.4000000000000004 8L6.4 6.4z" fill="black" stroke="none"/><path d="M10.300 2.600a6 6 0 0 1 3.100 3.100M13.400 10.300a6 6 0 0 1-3.100 3.100M5.700 13.400a6 6 0 0 1-3.100-3.100M2.600 5.700a6 6 0 0 1 3.100-3.100"/>"#
);
sign!(
    MAST,
    r#"<circle cx="8" cy="4" r="1.5"/><path d="M8 7.300 11.300 14H4.700z" fill="black" fill-opacity=".3"/><path d="M4.500 1.300 5.700 2.400M11.500 1.300l-1.200 1.100"/>"#
);
sign!(
    BLADES,
    r#"<path d="M8 8 7 2.200 9.300 1.200" transform="rotate(0 8 8)" stroke-width="1.8"/><path d="M8 8 7 2.200 9.300 1.200" transform="rotate(120 8 8)" stroke-width="1.8"/><path d="M8 8 7 2.200 9.300 1.200" transform="rotate(240 8 8)" stroke-width="1.8"/>"#
);
sign!(
    FORCE_FIELD,
    r#"<circle cx="8" cy="8" r="6.300" stroke-dasharray="3.100 1.850" stroke-dashoffset="1.550"/><rect x="6" y="7.2" width="4" height="3" fill="black" stroke="none"/><path d="M6.700 7.200V6.300a1.300 1.300 0 0 1 2.600 0v.9"/>"#
);
sign!(
    POINT,
    r#"<path d="M4.900 13.400A6.200 6.200 0 0 1 1.900 9M14.100 9a6.200 6.200 0 0 1-3 4.400M3.600 3.600a6.200 6.200 0 0 1 8.800 0"/><circle cx="8" cy="8" r="2.8" fill="black" fill-opacity=".3"/>"#
);
sign!(
    NODE,
    r#"<rect x="5.5" y="3.2" width="5" height="9.6" fill="black" fill-opacity=".3" rx="1.500"/><circle cx="8" cy="8" r="1.2" fill="black" stroke="none"/><path d="M5.500 5 3 3.400M10.500 5 13 3.400M5.500 11 3 12.600M10.500 11l2.500 1.600"/>"#
);
sign!(
    ESS,
    r#"<rect x="1.7" y="3" width="3.6" height="3.6"/><rect x="10.7" y="3" width="3.6" height="3.6"/><rect x="6.2" y="9.8" width="3.6" height="3.6"/><path d="M5.300 4.800h5.400M4.200 6.600l2.400 3.200M11.800 6.600 9.400 9.800"/>"#
);
sign!(
    PERSON,
    r#"<circle cx="8" cy="3.4" r="1.4" fill="black" stroke="none"/><path d="M4.800 6.300h6.400M8 6v4M8 10l-2.300 3.800M8 10l2.300 3.800"/>"#
);
sign!(
    PLATFORM,
    r#"<path d="M6 1.800H2.300v12.400H6M2.300 6h2.900M2.300 10h2.900M10 1.800h3.700v12.400H10M13.700 6h-2.900M13.700 10h-2.900"/>"#
);
sign!(
    PLUG,
    r#"<rect x="6.3" y="3" width="7" height="10" fill="black" fill-opacity=".3"/><path d="M6.300 5.200H2.300M6.300 10.800H2.300M6.300 8H4"/>"#
);
sign!(
    SHIPCASTER,
    r#"<path d="M1.200 3.300 5 5M14.800 3.300 11 5"/><path d="M3.600 5.800 8 3.800l4.400 2-.5 5L8 14.200l-3.900-3.400z" fill="black" fill-opacity=".3"/><path d="M8 7.500v6.500M4 6l4 1.700L12 6"/>"#
);
sign!(
    CASTER_BEACON,
    r#"<circle cx="8" cy="8" r="6"/><path d="M8 4.600 11 10.600 8 9 5 10.600z" fill="black" stroke="none"/>"#
);
sign!(
    TRADER,
    r#"<ellipse cx="8" cy="4.300" rx="5" ry="2" fill="black" fill-opacity=".3"/><path d="M3 4.300v7.200c0 1.200 2.200 2.200 5 2.200s5-1 5-2.200V4.300M3 7.900c0 1.200 2.200 2.200 5 2.200s5-1 5-2.200"/>"#
);
sign!(
    BILLBOARD,
    r#"<rect x="2.5" y="4.8" width="11" height="7" fill="black" fill-opacity=".3"/><path d="M5.800 4.800 5 2.300M10.200 4.800l.800-2.500M8 11.800v2.200"/>"#
);
sign!(
    CONTAINER,
    r#"<rect x="3" y="3" width="10" height="10"/><path d="M3 3l10 10"/>"#
);
sign!(
    CONTAINER_FULL,
    r#"<rect x="3" y="3" width="10" height="10" fill="black" fill-opacity=".3"/><path d="M3 3l10 10"/>"#
);
sign!(
    WRECK,
    r#"<path d="M1.300 4.500h3L3.700 7.200zM14.700 4.500h-3l.600 2.700zM6.400 12.200h3.200L8 14.200z" fill="black" stroke="none"/>"#
);
sign!(
    WRECK_FULL,
    r#"<path d="M1.300 4.500h3L3.700 7.200zM14.700 4.500h-3l.600 2.700zM6.400 12.200h3.200L8 14.200z" fill="black" stroke="none"/><rect x="5.6" y="3.6" width="4.8" height="5.6" fill="black" stroke="none"/>"#
);
sign!(
    WRECK_BOX,
    r#"<path d="M1.300 4.500h3L3.700 7.200zM14.700 4.500h-3l.600 2.700zM6.400 12.200h3.200L8 14.200z" fill="black" stroke="none"/><rect x="5.8" y="3.8" width="4.4" height="5.2"/>"#
);
sign!(
    DASHED,
    r#"<path d="M5.6 2.4H10.399999999999999M13.6 5.6V10.399999999999999M10.399999999999999 13.6H5.6M2.4 10.399999999999999V5.6"/>"#
);
sign!(
    RINGS,
    r#"<circle cx="8" cy="8" r="2.3"/><path d="M4 3.600a6.300 6.300 0 0 0 0 8.800M12 3.600a6.300 6.300 0 0 1 0 8.800"/>"#
);
sign!(
    FW_HUB,
    r#"<rect x="2.7" y="2.7" width="10.6" height="10.6" fill="black" fill-opacity=".3"/><path d="M8 2.700v3M8 10.300v3M2.700 8h3M10.300 8h3"/><rect x="6.8" y="6.8" width="2.4" height="2.4" fill="black" stroke="none"/>"#
);
sign!(
    HULL_LESS,
    r#"<path d="M8 1.800v4M8 10.200v4M1.800 8h4M10.200 8h4"/>"#
);

// Drones, bombs and guns.
sign!(
    DRONE,
    r#"<path d="M4 4l2.300 2.300M12 4 9.700 6.300M4 12l2.300-2.300M12 12 9.700 9.700"/>"#
);
sign!(
    SENTRY_DRONE,
    r#"<path d="M2.300 2.300l11.400 11.400M13.700 2.300 2.300 13.700"/>"#
);
sign!(
    EWAR_DRONE,
    r#"<path d="M3.500 4.500 7 8l-3.500 3.500zM12.500 4.500 9 8l3.500 3.500z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    FIGHTER,
    r#"<path d="M5 6.500 8 3.500l3 3M1.500 12l3-3 3 3M8.500 12l3-3 3 3"/>"#
);
sign!(
    BOMB,
    r#"<circle cx="5.2" cy="5.2" r="1.35" fill="black" stroke="none"/><circle cx="5.2" cy="10.8" r="1.35" fill="black" stroke="none"/><circle cx="10.8" cy="5.2" r="1.35" fill="black" stroke="none"/><circle cx="10.8" cy="10.8" r="1.35" fill="black" stroke="none"/>"#
);
sign!(
    PROBE,
    r#"<circle cx="8" cy="8" r="4"/><path d="M8 5v6M5 8h6"/>"#
);
sign!(
    SENTRY,
    r#"<rect x="2.8" y="4.6" width="6.4" height="6.8" fill="black" fill-opacity=".3"/><path d="M9.200 6.700h4.500M9.200 9.300h4.500"/>"#
);
sign!(
    SENTRY_MISSILE,
    r#"<rect x="2.8" y="4.6" width="6.4" height="6.8" fill="black" fill-opacity=".3"/><path d="M10.700 6.700h.8M13.100 6.700h.8M10.700 9.300h.8M13.100 9.300h.8"/>"#
);
sign!(
    BATTERY,
    r#"<path d="M7 4H3.200v8H7"/><path d="M13.500 4.500A3.600 3.600 0 0 0 13.500 11.500M9.900 8h3"/>"#
);

// What pilots put out.
sign!(
    DEN,
    r#"<rect x="1.8" y="6.5" width="6" height="5.8" fill="black" fill-opacity=".3"/><rect x="7.8" y="3.3" width="6.4" height="6" fill="black" fill-opacity=".3"/>"#
);
sign!(
    DEPOT,
    r#"<path d="M2.300 11.500V5h11.400v6.500h-2.700V9H5v2.500z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    SIPHON,
    r#"<path d="M2.300 4h11.400v5h-2v3.500H9.800L8 10.500l-1.800 2H4.300V9h-2z" fill="black" fill-opacity=".3"/><circle cx="8" cy="7" r="1.1" fill="black" stroke="none"/>"#
);
sign!(
    JUMP_UNIT,
    r#"<path d="M13 3.300H3v9.400h10"/><path d="M6 6l4 4M10 6l-4 4M13.300 6l-2 2 2 2"/>"#
);
sign!(
    INHIBITOR,
    r#"<circle cx="8" cy="8" r="3.7"/><path d="M2.500 2.500l3 3M13.500 2.500l-3 3M2.500 13.500l3-3M13.500 13.500l-3-3"/><circle cx="8" cy="8" r="1.1" fill="black" stroke="none"/>"#
);
sign!(
    SCAN_INHIBITOR,
    r#"<path d="M2.6 5.0V2.6H5.0M11.0 2.6H13.4V5.0M13.4 11.0V13.4H11.0M5.0 13.4H2.6V11.0"/><circle cx="8" cy="8" r="2.4" fill="black" stroke="none"/>"#
);
sign!(
    TRACTOR,
    r#"<path d="M2.300 3.800 5 5.500h6l2.700-1.700v8.400L11 10.500H5l-2.700 1.700z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    BUBBLE,
    r#"<rect x="4.4" y="5.7" width="7.2" height="4.6" fill="black" fill-opacity=".3"/><path d="M3 2.800 5 5.700M13 2.800l-2 2.900M3 13.200l2-2.900M13 13.200l-2-2.900M1.500 8h2.900M11.600 8h2.900"/>"#
);
sign!(
    ARCH,
    r#"<path d="M2 13V6.500L5 3.500h6l3 3V13M2 8.300h12M4.800 8.300V13M11.200 8.300V13"/>"#
);

// Starbases.
sign!(
    TOWER,
    r#"<rect x="4.8" y="4.8" width="6.4" height="6.4" fill="black" fill-opacity=".3"/><path d="M8 1.500v3.300M8 11.200v3.300M1.500 8h3.300M11.200 8h3.300"/>"#
);
sign!(
    ASSEMBLY,
    r#"<path d="M2.500 2h11M5 2 3.500 5 5 8l-1.500 3L5 14M11 2l1.500 3L11 8l1.500 3-1.500 3"/>"#
);
sign!(
    COMPRESSION,
    r#"<path d="M3 6.300a5 4 0 0 1 10 0zM3 9.700a5 4 0 0 0 10 0z" fill="black" fill-opacity=".3"/><path d="M1.500 8h13"/>"#
);
sign!(
    HANGAR,
    r#"<path d="M2.4 6.0V2.4H6.0M10.0 2.4H13.6V6.0M13.6 10.0V13.6H10.0M6.0 13.6H2.4V10.0"/><path d="M8 2.400v1.800M8 11.800v1.800M2.400 8h1.800M11.800 8h1.800"/>"#
);
sign!(
    HANGAR_SMALL,
    r#"<path d="M3.6 6.2V3.6H6.2M9.8 3.6H12.4V6.2M12.4 9.8V12.4H9.8M6.2 12.4H3.6V9.8"/><path d="M8 3.600v1.200M8 11.200v1.200M3.600 8h1.200M11.200 8h1.200"/>"#
);
sign!(
    JAMMER,
    r#"<path d="M2.500 2.500l11 11M13.500 2.500l-11 11"/><path d="M8 3.700 12.300 8 8 12.300 3.700 8z"/>"#
);
sign!(
    PORTAL,
    r#"<path d="M4 2.500h9.500v11H4" stroke-dasharray="1.600 1.500"/><path d="M2.500 4.800 9 8l-6.500 3.200z" fill="black" stroke="none"/>"#
);
sign!(
    LABORATORY,
    r#"<path d="M1.700 8 5 4.500h6L14.300 8 11 11.500H5z" fill="black" fill-opacity=".3"/><path d="M6 4.500V2.300M10 4.500V2.300M6 11.500v2.200M10 11.500v2.200"/>"#
);
sign!(
    REACTOR,
    r#"<path d="M6 2.500h4M6.500 2.500v4L3 13.500h10L9.500 6.500v-4"/><path d="M4.700 10.200 3 13.500h10l-1.700-3.300z" fill="black" stroke="none" fill-opacity=".45"/>"#
);
sign!(
    HARVESTER,
    r#"<rect x="4.5" y="2.5" width="7" height="5.5" fill="black" fill-opacity=".3"/><path d="M5 8 2.800 13.500M11 8l2.200 5.500M8 8v3.500"/>"#
);
sign!(
    REPROCESSING,
    r#"<path d="M2.500 3h3v3.500h5V3h3v10h-11z" fill="black" fill-opacity=".3"/>"#
);
sign!(
    SCANNER,
    r#"<circle cx="8" cy="8" r="5.6"/><path d="M8 8V2.400A5.600 5.600 0 0 1 13.600 8z" fill="black" stroke="none"/>"#
);
sign!(
    HARDENER,
    r#"<circle cx="8" cy="8" r="6" stroke-dasharray="7 2.425" stroke-dashoffset="3.500"/><rect x="5.7" y="5.7" width="4.6" height="4.6" fill="black" fill-opacity=".3"/>"#
);
sign!(
    MAINTENANCE,
    r#"<rect x="2.2" y="2.2" width="11.6" height="11.6"/><path d="M4.800 13.500 8 9.800l3.200 3.700z" fill="black" stroke="none"/>"#
);
sign!(
    MAINTENANCE_SMALL,
    r#"<rect x="3.6" y="3.6" width="8.8" height="8.8"/><path d="M5.800 12.200 8 9.600l2.200 2.600z" fill="black" stroke="none"/>"#
);
sign!(
    SILO,
    r#"<path d="M5.800 2v4L4.300 8.500V14h7.400V8.500L10.200 6V2" fill="black" fill-opacity=".3"/>"#
);

// Structures and sovereignty.
sign!(
    ORBITAL,
    r#"<rect x="4.7" y="4.7" width="6.6" height="6.6"/><path d="M6.500 2.900 8 1.200l1.500 1.700zM6.500 13.100 8 14.800l1.500-1.700zM2.900 6.500 1.200 8l1.700 1.500zM13.100 6.500 14.800 8l-1.700 1.500z" fill="black" stroke="none"/>"#
);
sign!(
    SKYHOOK,
    r#"<path d="M10 2h3v12h-3zM10 8H2.500M5 5.800v4.400" fill="black" fill-opacity=".3"/>"#
);
sign!(
    SOV_HUB,
    r#"<path d="M2.500 3v10M5.250 3v10M8 3v10M10.750 3v10M13.500 3v10"/>"#
);
sign!(
    CLAIM,
    r#"<path d="M6.500 1.800h3v8.400h-3z" fill="black" fill-opacity=".3"/><path d="M2.800 9.500 8 14.500l5.200-5"/>"#
);
sign!(
    ANCHOR,
    r#"<circle cx="8" cy="3.2" r="1.5"/><path d="M8 4.700v9.300M5.300 6.900h5.400"/><path d="M2.500 9c.5 3 2.600 4.800 5.500 5 2.900-.2 5-2 5.500-5"/>"#
);
sign!(
    ORBITAL_FULL,
    r#"<rect x="4.7" y="4.7" width="6.6" height="6.6" fill="black" fill-opacity=".3"/><path d="M6.500 2.900 8 1.200l1.500 1.700zM6.500 13.100 8 14.800l1.500-1.700zM2.900 6.500 1.200 8l1.700 1.500zM13.100 6.500 14.800 8l-1.700 1.500z" fill="black" stroke="none"/>"#
);

// Those of NPCs, filled more.
sign!(
    NPC_SENTRY,
    r#"<rect x="2.8" y="4.6" width="6.4" height="6.8" fill="black" fill-opacity=".75"/><path d="M9.200 6.700h4.500M9.200 9.300h4.500"/>"#
);
sign!(
    NPC_SOTIYO,
    r#"<path d="M1.500 5.500h13v5h-13z" fill="black" fill-opacity=".6"/><path d="M1 4h2v1H1zM5 2h2v3H5zM9 2h2v3H9zM13 4h2v1h-2zM1 11h2v1H1zM5 11h2v3H5zM9 11h2v3H9zM13 11h2v1h-2z" fill="black" stroke="none"/>"#
);
