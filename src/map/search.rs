//! Systems and regions by what's typed, forgivingly: any case, 0 for O,
//! without the dashes.

use crate::eve_data::universe::{Space, Universe};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// By its index.
    System(usize),
    /// By its ID.
    Region(u32),
}

/// As it's compared: lowercase letters and digits, an O for a 0.
fn plain(text: &str) -> String {
    (text.chars().filter(|c| c.is_alphanumeric()))
        .flat_map(char::to_lowercase)
        .map(|c| if c == '0' { 'o' } else { c })
        .collect()
}

/// The best matches first: the name itself, then names that start so,
/// then names that have it inside; regions before systems.
pub fn search(data: &Universe, text: &str, most: usize) -> Vec<Found> {
    let wanted = plain(text);
    if wanted.is_empty() {
        return Vec::new();
    }
    let exact = data.find_said(text.trim(), &[]);
    let rank = |name: &str| {
        let name = plain(name);
        match name.find(&wanted) {
            Some(0) if name.len() == wanted.len() => Some(1),
            Some(0) => Some(2),
            // A letter or two are inside too many names to be of use.
            Some(_) if wanted.len() > 2 => Some(3),
            _ => None,
        }
    };
    let regions = (data.regions.iter())
        .filter(|r| r.space() == Space::Known)
        .filter_map(|r| Some((rank(&r.name)?, r.name.as_str(), Found::Region(r.id))));
    let systems = (data.systems.iter().enumerate())
        .filter(|(_, s)| s.map.is_some())
        .filter_map(|(i, s)| {
            let rank = if Some(i) == exact { 0 } else { rank(&s.name)? };
            Some((rank, s.name.as_str(), Found::System(i)))
        });
    let mut found: Vec<_> = regions.chain(systems).collect();
    let kind = |f: &Found| matches!(f, Found::System(_));
    found.sort_by(|a, b| (a.0, kind(&a.2), a.1).cmp(&(b.0, kind(&b.2), b.1)));
    found.into_iter().take(most).map(|(_, _, f)| f).collect()
}

/// The one system meant, for a field that takes a system.
pub fn system(data: &Universe, text: &str) -> Option<usize> {
    let on_map = |i: &usize| data.systems[*i].map.is_some();
    data.find_said(text.trim(), &[]).filter(on_map).or_else(|| {
        let mut systems = search(data, text, 2).into_iter().filter_map(|f| match f {
            Found::System(i) => Some(i),
            Found::Region(_) => None,
        });
        let first = systems.next()?;
        let same = plain(&data.systems[first].name) == plain(text);
        (same || systems.next().is_none()).then_some(first)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        let data = crate::eve_data::universe();
        (search(data, text, 8).into_iter())
            .map(|f| match f {
                Found::System(i) => data.systems[i].name.clone(),
                Found::Region(id) => format!("{} region", data.region(id).unwrap().name),
            })
            .collect()
    }

    #[test]
    fn finds_what_is_meant_first() {
        assert_eq!(names("jita")[0], "Jita");
        assert_eq!(names("the forge")[0], "The Forge region");
        assert_eq!(names("dekl"), ["Deklein region"]);
        assert_eq!(names("n2isb")[0], "N2IS-B");
        assert_eq!(names("1dq1a")[0], "1DQ1-A");
        // 0 and O mixed up.
        assert_eq!(names("O-3VW8")[0], "0-3VW8");
        assert!(names("eklei").contains(&"Deklein region".to_string()));
        assert!(names("").is_empty() && names(" - ").is_empty());
        assert!(names("J105934").is_empty(), "a wormhole isn't on the map");
        assert!(names("a").len() == 8);
    }

    #[test]
    fn one_system() {
        let data = crate::eve_data::universe();
        let name = |text| system(data, text).map(|i| data.systems[i].name.as_str());
        assert_eq!(name("jita"), Some("Jita"));
        assert_eq!(name(" n2is "), Some("N2IS-B"));
        assert_eq!(name("1dq1a"), Some("1DQ1-A"));
        assert_eq!(name("ji"), None, "could be several");
        assert_eq!(name("Thera"), None, "not on the map");
        assert_eq!(name(""), None);
    }
}
