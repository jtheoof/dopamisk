//! The map, behind the `map` feature: what it knows and works out, with
//! no gpui. Its window is `panel::screens::map`.
//!
//! - `about`: whom or what Nearby is about.
//! - `chart`: what's shown (all of New Eden, a region, or the systems
//!   around one), where, and the camera over it.
//! - `bridges`: the lines of Ansiblexes over it.
//! - `colors`: what systems are coloured by, and the legends.
//! - `mining`: the sites to mine, and the colours for them.
//! - `status`: jumps, kills and sovereignty, from EVE's public API.
//! - `jump_range`: where a ship with a jump drive can go.
//! - `intel`: the intel, system by system.
//! - `popup`: where the popup over a system with intel goes.
//! - `regions`: New Eden as its regions, and the way to and from there.
//! - `rows`: the systems around one as a row per jump.
//! - `ships`: the symbols around one.
//! - `search`: systems and regions by name.
//! - `watch`: the eyes on systems somebody watches.

pub mod about;
pub mod bridges;
pub mod chart;
pub mod colors;
pub mod intel;
pub mod jump_range;
pub mod mining;
pub mod popup;
pub mod regions;
pub mod rows;
pub mod search;
pub mod ships;
pub mod status;
pub mod watch;

use crate::eve_data::universe::Space;

/// What `dopamisk map NAME` asks for: a region's or a system's EVE ID.
pub fn find(name: &str) -> Option<u32> {
    let data = crate::eve_data::universe();
    let region = (data.regions.iter())
        .find(|r| r.space() == Space::Known && r.name.eq_ignore_ascii_case(name));
    region
        .map(|r| r.id)
        .or_else(|| match search::search(data, name, 1).first()? {
            search::Found::System(i) => Some(data.systems[*i].id),
            search::Found::Region(id) => Some(*id),
        })
}
