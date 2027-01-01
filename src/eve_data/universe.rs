//! New Eden: its systems, regions and gates, from CCP's static data
//! export (SDE): `assets/eve/universe.json`, made by
//! `scripts/eve-data.py`. See `docs/eve-data.md` for where it comes from
//! and how to update it.
//!
//! A system on the game's map has its place there, the SDE's
//! `position2D` (CCP's schematic layout), divided by the file's `scale`,
//! with y pointing down. Every system has its place in space.

use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};

const SDE_JSON: &str = include_str!("../../assets/eve/universe.json");

/// Which SDE release the data comes from.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(test), allow(dead_code))]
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
    /// On the game's map, if it's there: known space is.
    pub map: Option<(f32, f32)>,
    /// In space, in light years.
    pub position: (f32, f32, f32),
}

impl System {
    /// Its place on the map; the corner for one that isn't on it.
    pub fn xy(&self) -> (f32, f32) {
        self.map.unwrap_or_default()
    }

    /// How far away `other` is, in light years.
    pub fn light_years(&self, other: &System) -> f32 {
        let (a, b) = (self.position, other.position);
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
    }
}

/// Whether players would mean a system by only these first letters of its
/// name: not an English word, an alliance (FRT) or a tech level (T2).
fn is_short_name(start: &str) -> bool {
    let digits = start.bytes().filter(u8::is_ascii_digit).count();
    !matches!(start, "frt" | "ooo" | "t1" | "t2")
        && (start.len() > 2 || digits == 1)
        && !super::words::is_word(start)
}

/// What part of EVE a region is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    Known,
    Wormhole,
    /// Abyssal pockets, the Void and others one doesn't travel to.
    Abyssal,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Region {
    pub id: u32,
    pub name: String,
}

impl Region {
    pub fn space(&self) -> Space {
        match self.id / 1_000_000 {
            10 => Space::Known,
            11 => Space::Wormhole,
            _ => Space::Abyssal,
        }
    }
}

#[derive(Deserialize)]
struct File {
    source: Source,
    regions: Vec<Region>,
    systems: Vec<System>,
    gates: Vec<(u32, u32)>,
    stations: Vec<(u32, u32, String)>,
}

pub struct Universe {
    #[cfg_attr(not(test), allow(dead_code))]
    pub source: Source,
    /// Sorted by name.
    pub regions: Vec<Region>,
    pub systems: Vec<System>,
    /// Indices into `systems`, each pair once.
    pub gates: Vec<(usize, usize)>,
    by_name: HashMap<String, usize>,
    by_id: HashMap<u32, usize>,
    /// The system of each NPC station and its name, by the station's ID.
    stations: HashMap<u64, (usize, String)>,
    /// The stations of each system that has any.
    stations_in: HashMap<usize, Vec<u64>>,
    /// The first 2 to 4 letters of names like HED-GP, lowercase, to the
    /// systems that start so.
    by_start: HashMap<String, Vec<usize>>,
    /// Per system, those a gate leads to.
    neighbours: Vec<Vec<usize>>,
}

impl Universe {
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
        let mut stations = HashMap::with_capacity(file.stations.len());
        let mut stations_in: HashMap<usize, Vec<u64>> = HashMap::new();
        for (station, system, name) in file.stations {
            let system = by_id.get(&system);
            let system = system.ok_or(format!("station {station} is in an unknown system"))?;
            stations_in.entry(*system).or_default().push(station.into());
            stations.insert(u64::from(station), (*system, name));
        }
        let by_name = file
            .systems
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.to_lowercase(), i))
            .collect();
        let mut by_start: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in file.systems.iter().enumerate() {
            if s.map.is_none() || !s.name.contains('-') {
                continue;
            }
            for start in (2..=4).filter_map(|n| s.name.get(..n)) {
                let start = start.to_lowercase();
                if is_short_name(&start) {
                    by_start.entry(start).or_default().push(i);
                }
            }
        }
        let mut neighbours = vec![Vec::new(); file.systems.len()];
        for &(a, b) in &gates {
            neighbours[a].push(b);
            neighbours[b].push(a);
        }
        let mut regions = file.regions;
        regions.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self {
            source: file.source,
            regions,
            systems: file.systems,
            gates,
            by_name,
            by_id,
            stations,
            stations_in,
            by_start,
            neighbours,
        })
    }

    /// A system by name, as the Local chat log writes it (case ignored).
    pub fn find(&self, name: &str) -> Option<usize> {
        self.by_name.get(&name.trim().to_lowercase()).copied()
    }

    /// A system by its EVE ID.
    pub fn with_id(&self, id: u32) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    /// The system an NPC station is in.
    pub fn of_station(&self, id: u64) -> Option<usize> {
        self.stations.get(&id).map(|(system, _)| *system)
    }

    /// An NPC station's name.
    pub fn station_name(&self, id: u64) -> Option<&str> {
        self.stations.get(&id).map(|(_, name)| name.as_str())
    }

    /// The system of the NPC station with this name.
    pub fn station_called(&self, name: &str) -> Option<usize> {
        let mut stations = self.stations.values();
        let (system, _) = stations.find(|(_, n)| n == name)?;
        Some(*system)
    }

    /// The NPC stations in a system.
    pub fn stations_in(&self, system: usize) -> &[u64] {
        self.stations_in.get(&system).map_or(&[], Vec::as_slice)
    }

    /// The system a player means: its name in any case, with 0 and O
    /// mixed up, or the first 2 to 4 letters of one like HED-GP. One that
    /// could be several is the only one in `regions` (names), or none.
    pub fn find_said(&self, said: &str, regions: &[String]) -> Option<usize> {
        self.find_start(said, regions)
            .or_else(|| self.find_start(&said.replace('0', "O"), regions))
            .or_else(|| self.find_start(&said.replace('O', "0"), regions))
    }

    fn find_start(&self, said: &str, regions: &[String]) -> Option<usize> {
        if let Some(i) = self.find(said) {
            return Some(i);
        }
        let found = self.by_start.get(&said.to_lowercase())?;
        if let [one] = found[..] {
            return Some(one);
        }
        let there = |i: &usize| {
            let region = self.region(self.systems[*i].region);
            region.is_some_and(|r| regions.contains(&r.name))
        };
        let mut there = found.iter().copied().filter(there);
        there.next().filter(|_| there.next().is_none())
    }

    /// The systems a gate of `system` leads to.
    pub fn next_to(&self, system: usize) -> &[usize] {
        &self.neighbours[system]
    }

    /// How many gates away each system is from the nearest of `from`, up
    /// to `max`.
    pub fn jumps(&self, from: impl IntoIterator<Item = usize>, max: u32) -> HashMap<usize, u32> {
        let mut jumps: HashMap<usize, u32> = from.into_iter().map(|i| (i, 0)).collect();
        let mut queue: VecDeque<usize> = jumps.keys().copied().collect();
        while let Some(at) = queue.pop_front() {
            let next = jumps[&at] + 1;
            if next > max {
                break;
            }
            for &i in &self.neighbours[at] {
                if let std::collections::hash_map::Entry::Vacant(e) = jumps.entry(i) {
                    e.insert(next);
                    queue.push_back(i);
                }
            }
        }
        jumps
    }

    /// The systems that `jumps` to `to` were counted from, of all that are as
    /// near: none if there's no way.
    pub fn nearest(&self, jumps: &HashMap<usize, u32>, to: usize) -> HashSet<usize> {
        let Some(&far) = jumps.get(&to) else {
            return HashSet::new();
        };
        let mut at = HashSet::from([to]);
        for left in (0..far).rev() {
            let next = at.iter().flat_map(|&i| &self.neighbours[i]).copied();
            at = next.filter(|i| jumps.get(i) == Some(&left)).collect();
        }
        at
    }

    /// The systems on a shortest way through gates from `from` to `to`,
    /// both included, if it's at most `max` jumps.
    pub fn route(&self, from: usize, to: usize, max: u32) -> Option<Vec<usize>> {
        let mut came: HashMap<usize, (usize, u32)> = HashMap::from([(from, (from, 0))]);
        let mut queue = VecDeque::from([from]);
        while let Some(at) = queue.pop_front() {
            if at == to {
                let mut route = vec![to];
                while let Some(&last) = route.last().filter(|&&s| s != from) {
                    route.push(came[&last].0);
                }
                route.reverse();
                return Some(route);
            }
            let next = came[&at].1 + 1;
            if next > max {
                continue;
            }
            for &i in self.neighbours.get(at).into_iter().flatten() {
                if let std::collections::hash_map::Entry::Vacant(e) = came.entry(i) {
                    e.insert((at, next));
                    queue.push_back(i);
                }
            }
        }
        None
    }

    pub fn region(&self, id: u32) -> Option<&Region> {
        self.regions.iter().find(|r| r.id == id)
    }
}

/// Checks on the committed data. They also guard an update made with
/// `scripts/eve-data.py`: see `docs/eve-data.md`.
#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Universe {
        Universe::load().expect("assets/eve/universe.json loads")
    }

    fn region_of(data: &Universe, system: &str) -> String {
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
    fn jumps_lead_back_to_where_they_start() {
        let data = data();
        let at = |name| data.find(name).unwrap();
        let (jita, hed, sv5) = (at("Jita"), at("HED-GP"), at("SV5-8N"));
        let jumps = data.jumps([jita, hed], u32::MAX);
        assert_eq!(data.nearest(&jumps, sv5), [hed].into());
        assert_eq!(data.nearest(&jumps, jita), [jita].into());
        // As near to both.
        let way = data.route(hed, jita, 100).unwrap();
        let ends = [way[0], way[2]];
        let jumps = data.jumps(ends, u32::MAX);
        assert_eq!(data.nearest(&jumps, way[1]), ends.into());
        assert!(data.nearest(&HashMap::new(), hed).is_empty());
    }

    #[test]
    fn has_all_of_known_space() {
        let data = data();
        // 5,485 systems in 70 regions in December 2026, and 3,005 more. A big drop means the
        // export changed shape, not New Eden.
        let known = data.systems.iter().filter(|s| s.map.is_some()).count();
        assert!(known > 5000, "{known} systems");
        assert!(data.systems.len() > known + 2600, "wormholes");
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
    fn a_route_is_a_shortest_way_through_gates() {
        let data = data();
        let at = |name: &str| data.find(name).unwrap();
        let (from, to) = (at("HED-GP"), at("36N-HZ"));
        let route = data.route(from, to, 10).unwrap();
        assert_eq!(route.len() as u32 - 1, data.jumps([from], 10)[&to]);
        assert_eq!((route[0], route[route.len() - 1]), (from, to));
        for pair in route.windows(2) {
            assert!(data.neighbours[pair[0]].contains(&pair[1]));
        }
        assert_eq!(data.route(from, from, 0), Some(vec![from]));
        assert_eq!(data.route(from, to, 3), None, "too far");
        assert_eq!(data.route(from, at("J105443"), 100), None, "no gates");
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
            let Some((x, y)) = s.map else { continue };
            assert!(seen.insert((x as i64, y as i64)), "{} overlaps", s.name);
        }
    }

    #[test]
    fn landmarks() {
        let data = data();
        assert_eq!(region_of(&data, "Jita"), "The Forge");
        assert_eq!(region_of(&data, "Amarr"), "Domain");
        assert_eq!(region_of(&data, "HED-GP"), "Catch");
        assert_eq!(region_of(&data, "hed-gp"), "Catch");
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
        // compared with the region. Catch's SV5-8N and HED-GP are
        // neighbours on CCP's map.
        let data = data();
        let a = &data.systems[data.find("SV5-8N").unwrap()];
        let b = &data.systems[data.find("HED-GP").unwrap()];
        let catch: Vec<&System> = data
            .systems
            .iter()
            .filter(|s| s.region == a.region)
            .collect();
        let width = catch.iter().map(|s| s.xy().0).fold(f32::MIN, f32::max)
            - catch.iter().map(|s| s.xy().0).fold(f32::MAX, f32::min);
        let gate = (a.xy().0 - b.xy().0).hypot(a.xy().1 - b.xy().1);
        assert!(gate < width / 4.0, "gate {gate}, region {width}");
    }

    #[test]
    fn systems_as_players_say_them() {
        let data = data();
        let name = |said: &str, regions: &[&str]| {
            let regions: Vec<String> = regions.iter().map(|r| r.to_string()).collect();
            data.find_said(said, &regions)
                .map(|i| data.systems[i].name.as_str())
        };
        assert_eq!(name("hed-gp", &[]), Some("HED-GP"));
        assert_eq!(name("HED", &[]), Some("HED-GP"));
        assert_eq!(name("36N", &["Catch"]), Some("36N-HZ"));
        // An O for the zero; but O-VWPB is there as well as 0-VWPB.
        assert_eq!(name("O-3VW8", &[]), Some("0-3VW8"));
        assert_eq!(name("O-VWPB", &[]), Some("O-VWPB"));
        assert_eq!(name("J105934", &[]), Some("J105934"));
        // Several start with it, unless the region says which.
        assert_eq!(name("JI-", &[]), None);
        assert_eq!(name("jit", &[]), None, "a name with no dash is said whole");
        assert_eq!(name("gate", &[]), None, "not Gateway");
        assert_eq!(name("T2", &[]), None);
        assert_eq!(name("", &[]), None);
    }

    #[test]
    fn distances() {
        let data = data();
        let (jita, amarr) = (data.find("Jita").unwrap(), data.find("Amarr").unwrap());
        let jumps = data.jumps([jita], 3);
        assert_eq!(jumps[&jita], 0);
        assert_eq!(jumps[&data.find("Perimeter").unwrap()], 1);
        assert!(!jumps.contains_key(&amarr) && jumps.values().all(|&n| n <= 3));
        let far = data.jumps([jita], 100);
        assert!((9..60).contains(&far[&amarr]), "{}", far[&amarr]);
        let ly = data.systems[jita].light_years(&data.systems[amarr]);
        assert!((10. ..60.).contains(&ly), "{ly}");
    }

    #[test]
    fn stations_are_in_their_systems() {
        let data = data();
        assert!(data.stations.len() > 5000, "{}", data.stations.len());
        let of = |id| data.of_station(id).map(|i| data.systems[i].name.as_str());
        // Jita IV - Moon 4 - Caldari Navy Assembly Plant.
        assert_eq!(of(60003760), Some("Jita"));
        assert_eq!(of(1), None);
        let name = data.station_name(60003760).unwrap();
        assert_eq!(name, "Jita IV - Moon 4 - Caldari Navy Assembly Plant");
        assert!(data.stations_in(data.find("Jita").unwrap()).len() > 15);
        assert!(data.stations_in(data.find("HED-GP").unwrap()).is_empty());
        // What the menus cut off.
        for (system, name) in data.stations.values() {
            let system = &data.systems[*system].name;
            assert!(name.starts_with(&format!("{system} ")), "{name}");
        }
        assert_eq!(data.with_id(30000142), data.find("Jita"));
    }

    #[test]
    fn rejects_a_gate_to_nowhere() {
        let json = r#"{"source":{"release":"r","buildNumber":1},"scale":1,
            "regions":[[1,"A"]],"systems":[[10,"S",1,2,0.5,[0,0],[0,0,0]]],"gates":[[10,11]],
            "stations":[]}"#;
        assert!(Universe::parse(json).is_err());
        let good = json.replace("[[10,11]]", "[]");
        assert!(Universe::parse(&good).is_ok());
        let lost = good.replace(r#""stations":[]"#, r#""stations":[[60,11,"S I - Dock"]]"#);
        assert!(Universe::parse(&lost).is_err());
    }
}
