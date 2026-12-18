//! What one region's map shows, and the camera over it. No gpui here:
//! the view draws what this module works out.

use crate::eve_data::universe::Universe;

/// A gate leaving the region, drawn as a short dashed stub from
/// `inside` towards `outside`, which is in another region.
#[derive(Debug, Clone, PartialEq)]
pub struct Stub {
    pub inside: usize,
    pub outside: usize,
    /// Unit vector from `inside` towards `outside`, in map units (y down).
    pub dir: (f32, f32),
}

/// A gate between two systems of the region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    pub a: usize,
    pub b: usize,
    /// Dashed: the systems are in different constellations.
    pub crosses_constellation: bool,
}

pub struct RegionMap {
    pub region: u32,
    /// Indices into `Universe::systems`.
    pub systems: Vec<usize>,
    pub gates: Vec<Gate>,
    pub stubs: Vec<Stub>,
    /// min x, min y, max x, max y of the region's systems, in map units.
    pub bounds: (f32, f32, f32, f32),
}

impl RegionMap {
    pub fn new(data: &Universe, region: u32) -> Self {
        let systems: Vec<usize> = (0..data.systems.len())
            .filter(|&i| data.systems[i].region == region)
            .collect();
        let inside = |i: usize| data.systems[i].region == region;
        let mut gates = Vec::new();
        let mut stubs = Vec::new();
        for &(a, b) in &data.gates {
            match (inside(a), inside(b)) {
                (true, true) => gates.push(Gate {
                    a,
                    b,
                    crosses_constellation: data.systems[a].constellation
                        != data.systems[b].constellation,
                }),
                (true, false) => stubs.push(stub(data, a, b)),
                (false, true) => stubs.push(stub(data, b, a)),
                (false, false) => {}
            }
        }
        let mut bounds = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &i in &systems {
            let s = &data.systems[i];
            let (x, y) = s.xy();
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
        if systems.is_empty() {
            bounds = (0.0, 0.0, 1.0, 1.0);
        }
        Self {
            region,
            systems,
            gates,
            stubs,
            bounds,
        }
    }
}

fn stub(data: &Universe, inside: usize, outside: usize) -> Stub {
    let (a, b) = (&data.systems[inside], &data.systems[outside]);
    let ((ax, ay), (bx, by)) = (a.xy(), b.xy());
    let (dx, dy) = (bx - ax, by - ay);
    let len = (dx * dx + dy * dy).sqrt();
    let dir = if len > 0.0 {
        (dx / len, dy / len)
    } else {
        (1.0, 0.0)
    };
    Stub {
        inside,
        outside,
        dir,
    }
}

/// Where the map looks: `centre` in map units, `scale` in pixels per
/// map unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub centre: (f32, f32),
    pub scale: f32,
}

/// Room left around the region when fitting it, in pixels: enough for
/// stubs and labels at the edges.
const FIT_MARGIN: f32 = 110.0;
/// How far one can zoom in or out from the fitted view.
const ZOOM_RANGE: (f32, f32) = (0.25, 12.0);

impl Camera {
    /// The whole region in a `w` × `h` pixel view.
    pub fn fit(bounds: (f32, f32, f32, f32), w: f32, h: f32) -> Self {
        let (x0, y0, x1, y1) = bounds;
        let (dw, dh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let scale =
            ((w - 2.0 * FIT_MARGIN).max(50.0) / dw).min((h - 2.0 * FIT_MARGIN).max(50.0) / dh);
        Self {
            centre: ((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            scale,
        }
    }

    pub fn to_screen(self, (x, y): (f32, f32), w: f32, h: f32) -> (f32, f32) {
        (
            w / 2.0 + (x - self.centre.0) * self.scale,
            h / 2.0 + (y - self.centre.1) * self.scale,
        )
    }

    /// Move the map by a drag of `dx`, `dy` pixels.
    pub fn pan(self, dx: f32, dy: f32) -> Self {
        Self {
            centre: (
                self.centre.0 - dx / self.scale,
                self.centre.1 - dy / self.scale,
            ),
            ..self
        }
    }

    /// Zoom by `factor`, keeping the map point under pixel (`px`, `py`)
    /// in place, within `ZOOM_RANGE` of `fitted`.
    pub fn zoom_at(self, factor: f32, (px, py): (f32, f32), w: f32, h: f32, fitted: f32) -> Self {
        let scale = (self.scale * factor).clamp(fitted * ZOOM_RANGE.0, fitted * ZOOM_RANGE.1);
        let (mx, my) = (
            self.centre.0 + (px - w / 2.0) / self.scale,
            self.centre.1 + (py - h / 2.0) / self.scale,
        );
        Self {
            centre: (mx - (px - w / 2.0) / scale, my - (py - h / 2.0) / scale),
            scale,
        }
    }
}

/// Rift's region colours (`RegionColors`): empire regions by faction,
/// Pochven red, everything else null-sec magenta. RGB.
pub fn region_color(name: &str) -> u32 {
    const CALDARI: [&str; 4] = ["Lonetrek", "Black Rise", "The Citadel", "The Forge"];
    const GALLENTE: [&str; 6] = [
        "Placid",
        "Essence",
        "Verge Vendor",
        "Everyshore",
        "Sinq Laison",
        "Solitude",
    ];
    const AMARR: [&str; 8] = [
        "Aridia",
        "Khanid",
        "Kor-Azor",
        "Kador",
        "Tash-Murkon",
        "Domain",
        "Devoid",
        "The Bleak Lands",
    ];
    const MINMATAR: [&str; 4] = ["Derelik", "Heimatar", "Molden Heath", "Metropolis"];
    match name {
        n if CALDARI.contains(&n) => 0x9AD2E3,
        n if GALLENTE.contains(&n) => 0x6DB09E,
        n if AMARR.contains(&n) => 0xFFEE93,
        n if MINMATAR.contains(&n) => 0x9D452D,
        "Pochven" => 0xBC1113,
        "Yasna Zakh" => 0xFFFFFF,
        _ => 0x8F3068,
    }
}

/// Security status as the game shows it: rounded to one decimal, except
/// that anything above 0.0 and up to 0.05 shows as 0.1.
pub fn rounded_security(security: f32) -> f32 {
    if security > 0.0 && security <= 0.05 {
        0.1
    } else {
        (security * 10.0).round() / 10.0
    }
}

/// Rift's security colours (`SecurityColors`). RGB.
pub fn security_color(security: f32) -> u32 {
    // Tenths, so 0.5 compares as 5 without float trouble.
    match (rounded_security(security) * 10.0).round() as i32 {
        10.. => 0x2C75E1,
        9 => 0x399AEB,
        8 => 0x4ECEF8,
        7 => 0x60DBA3,
        6 => 0x71E754,
        5 => 0xF5FF83,
        4 => 0xDC6C06,
        3 => 0xCE440F,
        2 => 0xBB1116,
        1 => 0x731F1F,
        _ => 0x8D3163,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> &'static Universe {
        crate::eve_data::universe()
    }

    fn region_id(data: &Universe, name: &str) -> u32 {
        data.regions.iter().find(|r| r.name == name).unwrap().id
    }

    #[test]
    fn deklein_has_its_systems_gates_and_stubs() {
        let data = data();
        let map = RegionMap::new(data, region_id(data, "Deklein"));
        let names: Vec<&str> = map
            .systems
            .iter()
            .map(|&i| data.systems[i].name.as_str())
            .collect();
        assert!(names.contains(&"N2IS-B"));
        assert!(!names.contains(&"Y-1918"), "Y-1918 is in Branch");
        // Every stub leads to another region, and Y-1918 is one of them.
        assert!(map
            .stubs
            .iter()
            .all(|s| data.systems[s.outside].region != map.region));
        assert!(map
            .stubs
            .iter()
            .any(|s| data.systems[s.outside].name == "Y-1918"));
        assert!(map
            .gates
            .iter()
            .all(|g| data.systems[g.a].region == map.region
                && data.systems[g.b].region == map.region));
        assert!(map.gates.iter().any(|g| g.crosses_constellation));
        assert!(map.gates.iter().any(|g| !g.crosses_constellation));
    }

    #[test]
    fn stubs_point_away_from_the_region() {
        let data = data();
        let map = RegionMap::new(data, region_id(data, "Deklein"));
        for s in &map.stubs {
            let len = (s.dir.0 * s.dir.0 + s.dir.1 * s.dir.1).sqrt();
            assert!((len - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn fit_shows_the_whole_region() {
        let bounds = (100.0, 50.0, 300.0, 150.0);
        let cam = Camera::fit(bounds, 1200.0, 800.0);
        for corner in [(100.0, 50.0), (300.0, 150.0)] {
            let (x, y) = cam.to_screen(corner, 1200.0, 800.0);
            assert!(
                (FIT_MARGIN - 0.5..=1200.0 - FIT_MARGIN + 0.5).contains(&x),
                "{x}"
            );
            assert!((0.0..=800.0).contains(&y), "{y}");
        }
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        let cam = Camera {
            centre: (0.0, 0.0),
            scale: 2.0,
        };
        let cursor = (900.0, 200.0);
        let before = cam.to_screen((150.0, -100.0), 1200.0, 800.0);
        assert_eq!(before, cursor);
        let zoomed = cam.zoom_at(1.5, cursor, 1200.0, 800.0, 2.0);
        let after = zoomed.to_screen((150.0, -100.0), 1200.0, 800.0);
        assert!((after.0 - cursor.0).abs() < 1e-3 && (after.1 - cursor.1).abs() < 1e-3);
    }

    #[test]
    fn pan_follows_the_drag() {
        let cam = Camera {
            centre: (10.0, 10.0),
            scale: 4.0,
        };
        let p = cam.to_screen((10.0, 10.0), 100.0, 100.0);
        let moved = cam.pan(20.0, -8.0).to_screen((10.0, 10.0), 100.0, 100.0);
        assert_eq!((moved.0 - p.0, moved.1 - p.1), (20.0, -8.0));
    }

    #[test]
    fn colours_follow_rift() {
        assert_eq!(region_color("The Forge"), 0x9AD2E3);
        assert_eq!(region_color("Deklein"), 0x8F3068);
        assert_eq!(security_color(0.946), 0x399AEB);
        assert_eq!(security_color(0.46), 0xF5FF83);
        assert_eq!(security_color(0.04), 0x731F1F);
        assert_eq!(security_color(0.0), 0x8D3163);
        assert_eq!(security_color(-0.6), 0x8D3163);
        assert_eq!(security_color(1.0), 0x2C75E1);
    }
}
