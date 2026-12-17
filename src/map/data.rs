//! New Eden's known space for the region map, from CCP's static data
//! export (SDE): `assets/map/sde.json`, made by `scripts/map-data.py`.
//! See `docs/map-data.md` for where it comes from and how to update it.
//!
//! Positions are the SDE's `position2D`, CCP's schematic layout of the
//! map, divided by the file's `scale`, with y pointing down.

use serde::Deserialize;
use std::collections::HashMap;

const SDE_JSON: &str = include_str!("../../assets/map/sde.json");

/// Which SDE release the data comes from.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub release: Option<String>,
    pub build_number: Option<u64>,
}

/// Each `systems` row of the file, as a JSON array in this order.
#[derive(Debug, Clone, Deserialize)]
pub struct System {
    pub id: u32,
    pub name: String,
    pub region: u32,
    pub constellation: u32,
    pub security: f32,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Region {
    pub id: u32,
    pub name: String,
}

#[derive(Deserialize)]
struct File {
    source: Source,
    regions: Vec<Region>,
    systems: Vec<System>,
    gates: Vec<(u32, u32)>,
}

pub struct MapData {
    pub source: Source,
    /// Sorted by name.
    pub regions: Vec<Region>,
    pub systems: Vec<System>,
    /// Indices into `systems`, each pair once.
    pub gates: Vec<(usize, usize)>,
    by_name: HashMap<String, usize>,
}

impl MapData {
    /// The data built into this binary.
    pub fn load() -> Result<Self, String> {
        Self::parse(SDE_JSON)
    }

    fn parse(json: &str) -> Result<Self, String> {
        let file: File =
            serde_json::from_str(json).map_err(|e| format!("map data doesn't parse: {e}"))?;
        let by_id: HashMap<u32, usize> = file
            .systems
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, i))
            .collect();
        let mut gates = Vec::with_capacity(file.gates.len());
        for (a, b) in file.gates {
            match (by_id.get(&a), by_id.get(&b)) {
                (Some(&a), Some(&b)) => gates.push((a, b)),
                _ => return Err(format!("map data has a gate to an unknown system: {a}-{b}")),
            }
        }
        let by_name = file
            .systems
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.to_lowercase(), i))
            .collect();
        let mut regions = file.regions;
        regions.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self {
            source: file.source,
            regions,
            systems: file.systems,
            gates,
            by_name,
        })
    }

    /// A system by name, as the Local chat log writes it (case ignored).
    pub fn find(&self, name: &str) -> Option<usize> {
        self.by_name.get(&name.trim().to_lowercase()).copied()
    }

    pub fn region(&self, id: u32) -> Option<&Region> {
        self.regions.iter().find(|r| r.id == id)
    }
}

/// Checks on the committed data. They also guard an update made with
/// `scripts/map-data.py`: see `docs/map-data.md`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn data() -> MapData {
        MapData::load().expect("assets/map/sde.json loads")
    }

    fn region_of(data: &MapData, system: &str) -> String {
        let s = &data.systems[data.find(system).unwrap()];
        data.region(s.region).unwrap().name.clone()
    }

    #[test]
    fn records_its_release() {
        let data = data();
        assert!(
            data.source.release.is_some(),
            "update with the SDE API, not --from"
        );
        assert!(data.source.build_number.is_some());
    }

    #[test]
    fn has_all_of_known_space() {
        let data = data();
        // 5,485 systems in 70 regions in December 2026. A big drop means the
        // export changed shape, not New Eden.
        assert!(data.systems.len() > 5000, "{} systems", data.systems.len());
        assert!(data.regions.len() >= 65, "{} regions", data.regions.len());
        assert!(data.gates.len() > 6500, "{} gates", data.gates.len());
    }

    #[test]
    fn every_system_is_in_a_known_region() {
        let data = data();
        let regions: HashSet<u32> = data.regions.iter().map(|r| r.id).collect();
        for s in &data.systems {
            assert!(
                regions.contains(&s.region),
                "{} in unknown region {}",
                s.name,
                s.region
            );
        }
    }

    #[test]
    fn ids_and_names_are_unique() {
        let data = data();
        let ids: HashSet<u32> = data.systems.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), data.systems.len());
        assert_eq!(data.by_name.len(), data.systems.len());
    }

    #[test]
    fn gates_join_two_different_systems_once() {
        let data = data();
        let mut seen = HashSet::new();
        for &(a, b) in &data.gates {
            assert_ne!(a, b);
            assert!(seen.insert((a.min(b), a.max(b))), "duplicate gate");
        }
    }

    #[test]
    fn no_two_systems_share_a_position() {
        let data = data();
        let mut seen = HashSet::new();
        for s in &data.systems {
            assert!(seen.insert((s.x as i64, s.y as i64)), "{} overlaps", s.name);
        }
    }

    #[test]
    fn landmarks() {
        let data = data();
        assert_eq!(region_of(&data, "Jita"), "The Forge");
        assert_eq!(region_of(&data, "Amarr"), "Domain");
        assert_eq!(region_of(&data, "N2IS-B"), "Deklein");
        assert_eq!(region_of(&data, "n2is-b"), "Deklein");
        let jita = data.find("Jita").unwrap();
        let perimeter = data.find("Perimeter").unwrap();
        assert!(data
            .gates
            .iter()
            .any(|&g| g == (jita, perimeter) || g == (perimeter, jita)));
        let jita = &data.systems[jita];
        assert!(jita.security > 0.9 && jita.security < 1.0);
    }

    #[test]
    fn schematic_layout_keeps_neighbours_close() {
        // position2D is a schematic layout: gates inside a region are short
        // compared with the region. Deklein's 3T7-M8 and N2IS-B are
        // neighbours on CCP's map.
        let data = data();
        let a = &data.systems[data.find("3T7-M8").unwrap()];
        let b = &data.systems[data.find("N2IS-B").unwrap()];
        let deklein: Vec<&System> = data
            .systems
            .iter()
            .filter(|s| s.region == a.region)
            .collect();
        let width = deklein.iter().map(|s| s.x).fold(f32::MIN, f32::max)
            - deklein.iter().map(|s| s.x).fold(f32::MAX, f32::min);
        let gate = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
        assert!(gate < width / 4.0, "gate {gate}, region {width}");
    }

    #[test]
    fn rejects_a_gate_to_nowhere() {
        let json = r#"{"source":{"release":"r","buildNumber":1},"scale":1,
            "regions":[[1,"A"]],"systems":[[10,"S",1,2,0.5,0,0]],"gates":[[10,11]]}"#;
        assert!(MapData::parse(json).is_err());
    }
}
