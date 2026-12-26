//! What an overview can list, as small signs after its name: the ideas EVE has
//! for them, which players know, in drawings of our own. The ships and
//! structures are those drawn elsewhere in Dopamisk. NPCs' ships are filled
//! more, as there. A group whose types look different has several, and one
//! that EVE gives none has none here, nor has one that EVE added since.

use std::collections::HashMap;
use std::sync::LazyLock;

use gpui::{svg, Hsla};

use super::signs::*;
use super::*;
use crate::map::ships::Class;
use crate::panel::kit::glyphs;
use crate::panel::screens::ship_symbols;
use crate::structures::kinds;

#[derive(Clone, Copy)]
pub(super) enum Sign {
    Ship(Class),
    /// The same ship, of an NPC.
    Npc(Class),
    /// As [`glyphs`] calls it.
    Structure(&'static str),
    Own(&'static [u8]),
}

use Sign::{Npc, Own, Ship, Structure};

/// What isn't a kind of structure Dopamisk tells apart.
const OTHER: &str = "";

/// Which groups have which, by the number EVE gives them.
const SIGNS: &[(&[Sign], &[u32])] = &[
    (&[Npc(Class::CapitalIndustrial)], &[4975]),
    (&[Ship(Class::CapitalIndustrial)], &[883]),
    (&[SUN], &[6]),
    (&[PLANET], &[7]),
    (&[MOON], &[8]),
    (&[BELT, ICE_BELT], &[9]),
    (&[STARGATE], &[10]),
    (&[CONTAINER], &[12, 340, 448, 649]),
    (&[PERSON], &[14]),
    (&[Structure(kinds::STATIONS)], &[15]),
    (
        &[
            Ship(Class::Corvette),
            Ship(Class::MiningFrigate),
            Ship(Class::Frigate),
        ],
        &[25],
    ),
    (
        &[Ship(Class::Cruiser)],
        &[
            26, 358, 832, 833, 894, 906, 963, 1790, 1793, 1796, 1799, 1972, 5087, 5097, 5099, 5100,
        ],
    ),
    (
        &[Ship(Class::Battleship)],
        &[27, 898, 900, 1789, 1792, 1795, 1798, 5096],
    ),
    (&[Ship(Class::Hauler)], &[28, 380, 1202]),
    (&[Ship(Class::Capsule)], &[29]),
    (&[Ship(Class::Titan)], &[30]),
    (
        &[Ship(Class::Shuttle)],
        &[31, 675, 1566, 4737, 5265, 5266, 5267, 5268],
    ),
    (&[BOMB], &[90, 863, 864, 1548]),
    (&[NPC_SENTRY], &[99, 336, 383, 495]),
    (&[SENTRY_DRONE, DRONE], &[100]),
    (
        &[DRONE],
        &[101, 182, 288, 301, 337, 640, 761, 806, 1159, 1452, 5239],
    ),
    (
        &[
            Npc(Class::Frigate),
            Npc(Class::Cruiser),
            Npc(Class::Battleship),
        ],
        &[185, 4036, 4105],
    ),
    (&[WRECK, WRECK_FULL, WRECK_BOX], &[186]),
    (&[Ship(Class::Corvette)], &[237, 1022]),
    (
        &[HULL_LESS],
        &[279, 287, 1872, 1879, 4771, 5078, 5079, 5080, 5119],
    ),
    (&[Npc(Class::Corvette), HULL_LESS], &[286]),
    (
        &[Npc(Class::Hauler)],
        &[
            297, 554, 558, 563, 568, 573, 760, 1051, 1767, 1895, 1896, 4577, 4909, 5151,
        ],
    ),
    (
        &[Npc(Class::Frigate)],
        &[
            298, 520, 527, 550, 557, 562, 567, 572, 597, 606, 615, 624, 633, 665, 671, 677, 683,
            687, 693, 699, 759, 789, 792, 800, 805, 810, 814, 818, 819, 826, 847, 983, 985, 987,
            1007, 1053, 1166, 1167, 1168, 1169, 1285, 1414, 1722, 1729, 1734, 4569, 4647, 4652,
            4796, 4798, 4800, 4802, 4804, 5032,
        ],
    ),
    (&[CONTAINER_FULL, WRECK_FULL, WRECK_BOX], &[306]),
    (&[PLATFORM], &[307, 835, 836, 1998]),
    (&[REPROCESSING], &[311]),
    (&[BILLBOARD], &[323]),
    (
        &[Ship(Class::Frigate)],
        &[
            324, 830, 831, 834, 893, 1527, 1791, 1794, 1797, 1800, 2001, 5098, 5101, 5102,
        ],
    ),
    (&[CLOUD], &[335, 711]),
    (&[BUBBLE], &[361, 1149]),
    (&[MAINTENANCE, MAINTENANCE_SMALL], &[363]),
    (&[TOWER], &[365]),
    (&[WARP_GATE], &[366, 1991]),
    (&[ASSEMBLY], &[397]),
    (&[SILO], &[404]),
    (&[FORCE_FIELD], &[411]),
    (&[LABORATORY], &[413]),
    (&[HARVESTER], &[416]),
    (&[SENTRY_MISSILE], &[417]),
    (
        &[Ship(Class::Battlecruiser)],
        &[419, 540, 1201, 4902, 5089, 5090],
    ),
    (
        &[Ship(Class::MiningDestroyer), Ship(Class::Destroyer)],
        &[420, 1534],
    ),
    (&[SENTRY], &[426, 430, 449]),
    (&[REACTOR], &[438]),
    (&[BATTERY], &[439, 440, 441, 443, 837]),
    (&[HARDENER], &[444, 4712]),
    (
        &[GEM_S, GEM_M, GEM_L],
        &[
            450, 451, 452, 453, 454, 455, 456, 457, 458, 459, 460, 461, 462, 467, 468, 469, 4514,
            4755, 4756, 4757, 4758, 4759,
        ],
    ),
    (&[Ship(Class::Miner)], &[463, 543]),
    (&[ICE], &[465]),
    (&[HANGAR], &[471, 494]),
    (
        &[Structure(OTHER)],
        &[473, 1405, 1407, 1409, 1410, 1924, 1981, 2005, 2015, 5198],
    ),
    (&[PROBE], &[479, 492, 548, 4088]),
    (&[Ship(Class::Dreadnought)], &[485, 4594]),
    (&[CONTAINER_FULL, CONTAINER], &[496]),
    (&[Ship(Class::Freighter)], &[513, 902]),
    (&[AGENT], &[517, 715, 1704]),
    (
        &[Npc(Class::Cruiser)],
        &[
            522, 533, 551, 555, 561, 566, 571, 595, 604, 613, 622, 631, 678, 689, 695, 701, 757,
            790, 791, 798, 803, 808, 812, 817, 820, 824, 845, 982, 984, 986, 1006, 1054, 1179,
            1180, 1181, 1182, 1252, 1255, 1259, 1262, 1265, 1286, 1307, 1411, 1413, 1665, 1721,
            1728, 1735, 1813, 1956, 4571, 4649, 4654, 4795, 4797, 4799, 4801, 4803, 5123,
        ],
    ),
    (
        &[Npc(Class::Battleship)],
        &[
            523, 534, 552, 556, 560, 565, 570, 594, 603, 612, 621, 630, 667, 674, 680, 691, 697,
            703, 706, 756, 802, 816, 821, 823, 844, 848, 849, 850, 851, 852, 924, 959, 960, 961,
            1056, 1287, 1310, 1402, 1529, 1530, 1667, 1720, 1727, 1737, 1788, 1814, 4431, 4432,
            4433, 4434, 4574, 4651, 4656, 5125,
        ],
    ),
    (&[Ship(Class::Destroyer)], &[541, 1305]),
    (&[EWAR_DRONE], &[544, 639, 641]),
    (&[Ship(Class::Carrier)], &[547, 5120]),
    (
        &[FIGHTER],
        &[549, 861, 1023, 1537, 1652, 1653, 4777, 4778, 4779],
    ),
    (
        &[Npc(Class::Destroyer)],
        &[
            575, 577, 579, 581, 583, 596, 605, 614, 623, 632, 669, 676, 679, 684, 758, 794, 796,
            799, 804, 809, 813, 825, 829, 846, 1175, 1176, 1177, 1178, 1664, 4570, 4648, 4653,
            5122,
        ],
    ),
    (
        &[Npc(Class::Battlecruiser)],
        &[
            576, 578, 580, 582, 584, 593, 602, 611, 620, 629, 666, 672, 681, 685, 755, 793, 795,
            797, 801, 807, 811, 822, 828, 843, 1183, 1184, 1185, 1186, 1666, 1736, 1909, 4573,
            4650, 4655, 4945, 5124,
        ],
    ),
    (&[Ship(Class::Supercarrier)], &[659]),
    (&[Npc(Class::Hauler), Npc(Class::Cruiser)], &[668, 673, 705]),
    (&[Npc(Class::Miner), Npc(Class::Battleship)], &[670]),
    (&[PORTAL], &[707]),
    (&[SCANNER], &[709]),
    (&[DASHED], &[784, 1978, 2009, 4100, 4548, 4576]),
    (&[ARCH], &[838, 4913]),
    (&[JAMMER], &[839]),
    (
        &[Npc(Class::Carrier)],
        &[865, 866, 867, 868, 1691, 1726, 5186, 5187, 5188, 5189],
    ),
    (&[PLUG], &[874, 4745]),
    (&[Npc(Class::Freighter)], &[875, 1926, 4949]),
    (&[CYNO], &[897, 2020]),
    (&[POINT], &[922, 4494]),
    (&[FW_HUB], &[925]),
    (&[Npc(Class::Hauler), Npc(Class::Miner)], &[927]),
    (&[Ship(Class::IndustrialCommand)], &[941]),
    (&[CONTAINER_FULL], &[952, 1207, 1928]),
    (&[SWIRL], &[988, 1929, 4719]),
    (&[CLAIM], &[1003]),
    (&[SOV_HUB], &[1012]),
    (&[ORBITAL_FULL, ORBITAL], &[1025]),
    (&[ORBITAL], &[1106]),
    (&[HANGAR_SMALL], &[1212]),
    (&[DEPOT], &[1246]),
    (&[SIPHON], &[1247, 4713]),
    (&[INHIBITOR], &[1249]),
    (&[TRACTOR], &[1250]),
    (&[ESS], &[1273, 4079]),
    (&[SCAN_INHIBITOR], &[1275]),
    (&[JUMP_UNIT], &[1276, 4093]),
    (&[COMPRESSION], &[1282]),
    (&[Ship(Class::MiningFrigate)], &[1283]),
    (&[NODE], &[1316]),
    (
        &[
            Structure("Raitaru"),
            Structure("Azbel"),
            Structure("Sotiyo"),
        ],
        &[1404],
    ),
    (&[Structure("Athanor"), Structure("Tatara")], &[1406]),
    (&[Structure("Ansiblex")], &[1408]),
    (&[Npc(Class::Carrier), HULL_LESS], &[1412]),
    (&[SENTRY_DRONE], &[1454]),
    (&[Npc(Class::Supercarrier)], &[1465, 1688, 1692, 1731]),
    (&[Ship(Class::ForceAuxiliary)], &[1538]),
    (&[Npc(Class::Corvette)], &[1567]),
    (&[Npc(Class::Frigate), DRONE], &[1568]),
    (
        &[
            Structure("Astrahus"),
            Structure("Fortizar"),
            Structure("Keepstar"),
        ],
        &[1657],
    ),
    (
        &[Npc(Class::Dreadnought)],
        &[
            1681, 1683, 1685, 1687, 1689, 1724, 1880, 4572, 5154, 5190, 5191, 5192, 5193,
        ],
    ),
    (&[Npc(Class::Titan)], &[1682, 1684, 1686, 1690, 1759, 1878]),
    (&[Npc(Class::MiningFrigate)], &[1761, 1764]),
    (&[Npc(Class::Miner)], &[1762, 1765, 1766]),
    (
        &[
            Npc(Class::Destroyer),
            Npc(Class::Frigate),
            Npc(Class::Cruiser),
            Npc(Class::Battleship),
        ],
        &[1768],
    ),
    (&[Npc(Class::Frigate), Npc(Class::MiningFrigate)], &[1803]),
    (&[Npc(Class::ForceAuxiliary)], &[1804, 1805, 1806, 1807]),
    (&[NPC_SOTIYO], &[1876]),
    (&[MOON_ORE_RING, MOON_ORE], &[1884, 1920, 1921, 1922, 1923]),
    (
        &[GEM_S],
        &[
            1911, 2006, 2022, 2024, 4029, 4030, 4031, 4094, 4161, 4513, 4515, 4516, 4568, 4857,
            5083, 5084, 5085, 5086,
        ],
    ),
    (&[MAST], &[1915, 4107, 4137, 4477, 4499, 4825, 5270]),
    (&[RINGS, ASSEMBLY, DASHED], &[1927]),
    (
        &[DRONE, Npc(Class::Battlecruiser), Npc(Class::Frigate)],
        &[1997],
    ),
    (&[Structure("Tenebrex")], &[2016]),
    (&[Structure("Pharolux")], &[2017]),
    (&[BLADES, DASHED], &[4033]),
    (&[Npc(Class::Cruiser), Npc(Class::Battleship)], &[4035]),
    (&[Npc(Class::Capsule)], &[4053, 4501]),
    (&[RINGS, Structure(OTHER)], &[4073]),
    (&[GATE_SHUT], &[4081]),
    (
        &[Npc(Class::IndustrialCommand), Npc(Class::Cruiser)],
        &[4106],
    ),
    (&[CASTER_BEACON], &[4547]),
    (&[SHIPCASTER], &[4549]),
    (
        &[
            Npc(Class::Cruiser),
            Npc(Class::Frigate),
            Npc(Class::Destroyer),
            Npc(Class::Battleship),
        ],
        &[4636],
    ),
    (
        &[
            Npc(Class::Frigate),
            Npc(Class::Battleship),
            Npc(Class::Hauler),
            Npc(Class::Cruiser),
        ],
        &[4638],
    ),
    (&[ANCHOR], &[4644]),
    (
        &[
            Npc(Class::Freighter),
            Npc(Class::Miner),
            Npc(Class::MiningFrigate),
        ],
        &[4673],
    ),
    (&[SKYHOOK], &[4736]),
    (&[Structure("Metenox")], &[4744]),
    (&[DEN], &[4810]),
    (&[Npc(Class::IndustrialCommand)], &[4917]),
    (&[PHASED], &[4918]),
    (&[BELT], &[4930]),
    (&[ICE_BELT], &[4935]),
    (&[PHASED_FIELD], &[4936]),
    (&[PEBBLES], &[4937, 4938]),
    (
        &[Npc(Class::Freighter), Npc(Class::Hauler)],
        &[5063, 5064, 5065, 5066],
    ),
    (&[TRADER], &[5254]),
];

static BY_GROUP: LazyLock<HashMap<i128, &[Sign]>> = LazyLock::new(|| {
    let each = SIGNS.iter().flat_map(|(signs, groups)| {
        let signs: &[Sign] = signs;
        groups.iter().map(move |id| (i128::from(*id), signs))
    });
    each.collect()
});

fn of(group: i128) -> &'static [Sign] {
    BY_GROUP.get(&group).copied().unwrap_or_default()
}

/// The signs of a group, at the end of its row. Nothing where there are none.
pub fn signs(group: i128, ink: Hsla) -> gpui::Div {
    let each = of(group).iter().map(|sign| {
        let (data, side) = match sign {
            Ship(class) => (ship_symbols::of(*class).1, size::SHIP),
            Npc(class) => (ship_symbols::npc(*class), size::SHIP),
            // On a grid of its own.
            Structure(kind) => (glyphs::picture(kind), size::ICON),
            Own(data) => (*data, size::SHIP),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size::SHIP)
            .child(svg().data(data).size(side).text_color(ink))
    });
    div().flex().flex_none().gap(size::S4).children(each)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_data::{listed, types};

    #[test]
    fn each_listed_group_is_there_once_at_most() {
        let mut all: Vec<u32> = (SIGNS.iter())
            .flat_map(|(_, g)| g.iter().copied())
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
        let listed = &listed().groups;
        for id in &all {
            assert!(listed.contains_key(id), "{id}");
        }
        // Most have one, whatever EVE adds.
        assert!(count * 10 > listed.len() * 8, "{count} of {}", listed.len());
        let few = |signs: &[Sign]| (1..=4).contains(&signs.len());
        assert!(SIGNS.iter().all(|(signs, _)| few(signs)));
    }

    #[test]
    fn a_players_ship_has_that_of_its_class() {
        let types = types();
        for (id, group) in &listed().groups {
            let Some(ship) = types.any_ship_of(&group.name) else {
                continue;
            };
            let class = Class::of(ship, types);
            let its = of(i128::from(*id));
            // NPCs have groups of the same names.
            let players = types.group_of(ship).is_some_and(|g| g.id == *id);
            if players && class != Class::Unknown {
                let has = |s: &Sign| matches!(s, Ship(c) if *c == class);
                assert!(its.iter().any(has), "{}", group.name);
            }
        }
    }

    #[test]
    fn every_drawing_can_be_read() {
        for sign in SIGNS.iter().flat_map(|(signs, _)| signs.iter()) {
            if let Own(data) = sign {
                let text = std::str::from_utf8(data).unwrap();
                assert!(text.starts_with("<svg") && text.ends_with("</svg>"));
                assert_eq!(text.matches('<').count(), text.matches('>').count());
            }
        }
    }
}
