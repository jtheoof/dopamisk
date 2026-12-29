//! Where my characters' home station and jump clones are, as EVE says, and
//! what's kept of it on disk: a file each, that only the user may read,
//! deleted once they log out. The implants in them are of no interest.

use crate::assets::load::{being_written, changing, character, read, write};
use crate::eve_data;
use crate::eve_login::{Logins, Problem, Use};
use crate::intel::positions::now;
use crate::notifications::tidy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Seconds before a character is asked about again: they seldom move.
const EVERY: i64 = 600;
/// The same of a structure's name, and of one they may not see.
const RENAMED: i64 = 7 * 24 * 3600;
const LET_IN: i64 = 30 * 24 * 3600;
/// Names are up to other players: this much of one, on one line.
const LONGEST_NAME: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Station,
    Structure,
    #[serde(other)]
    Unknown,
}

/// A station or a structure, by its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    #[serde(rename = "location_id")]
    pub id: u64,
    #[serde(rename = "location_type")]
    pub kind: Kind,
}

/// What ESI says, but for the implants.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Answer {
    home_location: Option<Spot>,
    #[serde(default)]
    jump_clones: Vec<Spot>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Structure {
    name: String,
    solar_system_id: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Named {
    /// None if they may not see it.
    structure: Option<(String, u32)>,
    asked: i64,
}

/// Those of one character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clones {
    pub id: u64,
    pub name: String,
    pub home: Option<Spot>,
    pub jump: Vec<Spot>,
    structures: BTreeMap<u64, Named>,
    /// When EVE said so, in Unix time.
    asked: i64,
}

impl Clones {
    /// The name of a place of theirs and its system's index, if known.
    pub fn place(&self, spot: Spot) -> Option<(&str, usize)> {
        let universe = eve_data::universe();
        match spot.kind {
            Kind::Station => Some((
                universe.station_name(spot.id)?,
                universe.of_station(spot.id)?,
            )),
            Kind::Structure => {
                let (name, system) = self.structures.get(&spot.id)?.structure.as_ref()?;
                Some((name, universe.with_id(*system)?))
            }
            Kind::Unknown => None,
        }
    }
}

/// What's asked of EVE.
pub trait Eve {
    /// Whether they're still logged in: they may log out meanwhile.
    fn logged_in(&self, character: u64) -> bool;
    fn clones(&self, character: u64) -> Result<Answer, Problem>;
    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem>;
}

/// The real one.
pub struct Esi;

impl Eve for Esi {
    fn logged_in(&self, character: u64) -> bool {
        Logins::shared().still_has(character)
    }

    fn clones(&self, character: u64) -> Result<Answer, Problem> {
        let path = format!("characters/{character}/clones");
        Logins::shared().get(character, Use::Clones, &path)
    }

    fn structure(&self, character: u64, id: u64) -> Result<Structure, Problem> {
        Logins::shared().structure(character, id)
    }
}

/// The folder they're kept in, if there's one.
pub struct Disk(Option<PathBuf>);

impl Disk {
    pub fn shared() -> Disk {
        Disk(dirs::cache_dir().map(|cache| cache.join("dopamisk").join("clones")))
    }

    fn files(&self) -> Vec<PathBuf> {
        let files = self.0.iter().flat_map(std::fs::read_dir).flatten();
        files.flatten().map(|f| f.path()).collect()
    }

    /// What was known last.
    pub fn kept(&self) -> Vec<Clones> {
        let files = self.files().into_iter();
        let mut all: Vec<Clones> = files
            .filter(|path| character(path).is_some())
            .filter_map(|path| read(&path))
            .collect();
        all.sort_by_key(|c| c.name.to_lowercase());
        all
    }

    /// Delete what's kept of all characters but these.
    pub fn keep_only(&self, characters: &[u64]) {
        let _one = changing();
        for path in self.files() {
            let name = path.file_name().and_then(|n| n.to_str());
            let mine = match character(&path) {
                Some(id) => characters.contains(&id),
                None => name.is_some_and(being_written),
            };
            if !mine {
                if let Err(e) = std::fs::remove_file(path) {
                    eprintln!("Couldn't delete a character's clones: {e}");
                }
            }
        }
    }
}

/// Ask EVE about these characters, by ID and name, unless it said lately.
/// What it says is kept on disk. Whether all of them were answered for.
pub fn refresh(eve: &impl Eve, disk: &Disk, characters: &[(u64, String)]) -> bool {
    let kept = disk.kept();
    let mut all = true;
    for (id, name) in characters {
        let last = kept.iter().find(|c| c.id == *id);
        if last.is_some_and(|c| (c.asked..c.asked + EVERY).contains(&now())) {
            continue;
        }
        let Ok(answer) = eve.clones(*id) else {
            all = false;
            continue;
        };
        let mut new = Clones {
            id: *id,
            name: name.clone(),
            home: answer.home_location,
            jump: answer.jump_clones,
            structures: last.map(|c| c.structures.clone()).unwrap_or_default(),
            asked: now(),
        };
        learn_names(eve, &mut new);
        let _one = changing();
        if let (true, Some(dir)) = (eve.logged_in(*id), &disk.0) {
            if let Err(e) = write(dir, &id.to_string(), &new) {
                eprintln!("Couldn't keep a character's clones on disk: {e}");
            }
        }
    }
    all
}

/// The names of the structures they're in.
fn learn_names(eve: &impl Eve, clones: &mut Clones) {
    let spots = clones.jump.iter().chain(&clones.home);
    let structures = spots.filter(|s| s.kind == Kind::Structure).map(|s| s.id);
    let mut structures: Vec<u64> = structures.collect();
    structures.sort_unstable();
    structures.dedup();
    clones.structures.retain(|id, _| structures.contains(id));
    for id in structures {
        let good_for = |named: &Named| match named.structure {
            Some(_) => RENAMED,
            None => LET_IN,
        };
        let known = clones.structures.get(&id);
        if known.is_some_and(|n| now() < n.asked + good_for(n)) {
            continue;
        }
        let structure = match eve.structure(clones.id, id) {
            Ok(s) => Some((tidy(&s.name, LONGEST_NAME), s.solar_system_id)),
            Err(Problem::Forbidden) => None,
            // It's gone, and so is its name: the last one stays.
            Err(Problem::Nothing) => known.and_then(|n| n.structure.clone()),
            // The last name is better than none.
            Err(_) => continue,
        };
        let asked = now();
        clones.structures.insert(id, Named { structure, asked });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU32, Ordering};

    const JITA: u64 = 60003760;
    const FORT: u64 = 1_000_000_000_001;
    const SHUT: u64 = 1_000_000_000_002;

    #[derive(Default)]
    struct Fake {
        asked: RefCell<Vec<String>>,
        /// This one logs out while it's being asked.
        leaves: Option<u64>,
        down: bool,
        /// The structures aren't there any more.
        gone: bool,
    }

    impl Eve for Fake {
        fn logged_in(&self, character: u64) -> bool {
            self.leaves != Some(character)
        }
        fn clones(&self, character: u64) -> Result<Answer, Problem> {
            self.asked.borrow_mut().push(format!("clones {character}"));
            if self.down {
                return Err(Problem::NoAnswer);
            }
            let said = format!(
                r#"{{"home_location": {{"location_id": {JITA}, "location_type": "station"}},
                "jump_clones": [
                  {{"implants": [22118], "jump_clone_id": 1, "location_id": {FORT}, "location_type": "structure"}},
                  {{"implants": [], "jump_clone_id": 2, "location_id": {SHUT}, "location_type": "structure"}},
                  {{"implants": [], "jump_clone_id": 3, "location_id": 5, "location_type": "moon"}}
                ]}}"#
            );
            Ok(serde_json::from_str(&said).unwrap())
        }
        fn structure(&self, _: u64, id: u64) -> Result<Structure, Problem> {
            self.asked.borrow_mut().push(format!("structure {id}"));
            match id {
                _ if self.gone => Err(Problem::Nothing),
                FORT => Ok(Structure {
                    name: "HED-GP - Example\nFort".into(),
                    solar_system_id: 30001161,
                }),
                _ => Err(Problem::Forbidden),
            }
        }
    }

    /// A folder that's gone after the test.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Dir {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("dopamisk-clones-{}-{next}", std::process::id());
            Dir(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ana() -> Vec<(u64, String)> {
        vec![(1, "Ana Prime".into())]
    }

    #[test]
    fn they_are_kept_with_the_names_of_their_places() {
        let dir = Dir::new();
        let disk = Disk(Some(dir.0.join("clones")));
        let eve = Fake::default();
        assert!(refresh(&eve, &disk, &ana()));
        let kept = disk.kept();
        let [ana_s] = &kept[..] else { panic!() };
        let jita = eve_data::universe().find("Jita").unwrap();
        let (name, system) = ana_s.place(ana_s.home.unwrap()).unwrap();
        assert_eq!(system, jita);
        assert!(name.starts_with("Jita IV"));
        let places: Vec<Option<&str>> = (ana_s.jump.iter())
            .map(|s| ana_s.place(*s).map(|(name, _)| name))
            .collect();
        assert_eq!(places.len(), 3);
        assert!(places[0].unwrap().starts_with("HED-GP - Example"));
        assert_eq!(places[1..], [None, None], "shut to them, and unheard of");
        // Nothing of the implants, and only for the user.
        let file = disk.files().pop().unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("22118"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
        }
        // It said so just now.
        let asked = eve.asked.borrow().len();
        assert!(refresh(&eve, &disk, &ana()));
        assert_eq!(eve.asked.borrow().len(), asked);
    }

    #[test]
    fn those_who_log_out_are_forgotten() {
        let dir = Dir::new();
        let disk = Disk(Some(dir.0.clone()));
        let mut two = ana();
        two.push((2, "Ben Sample".into()));
        refresh(&Fake::default(), &disk, &two);
        assert_eq!(disk.kept().len(), 2);
        disk.keep_only(&[2]);
        assert_eq!(disk.kept()[0].name, "Ben Sample");
        let leaving = Fake {
            leaves: Some(1),
            ..Fake::default()
        };
        refresh(&leaving, &disk, &ana());
        assert_eq!(disk.kept().len(), 1, "while it was asked");
    }

    #[test]
    fn a_structure_that_is_gone_is_not_asked_about_again() {
        let dir = Dir::new();
        let disk = Disk(Some(dir.0.clone()));
        refresh(&Fake::default(), &disk, &ana());
        let gone = Fake {
            gone: true,
            ..Fake::default()
        };
        // Asked again after the names' time, and then not for as long.
        let mut old = disk.kept().remove(0);
        old.asked = 0;
        old.structures.get_mut(&FORT).unwrap().asked = 0;
        old.structures.remove(&SHUT);
        write(&dir.0, "1", &old).unwrap();
        for _ in 0..2 {
            refresh(&gone, &disk, &ana());
            let mut kept = disk.kept().remove(0);
            let name = &kept.structures[&FORT].structure.as_ref().unwrap().0;
            assert!(name.starts_with("HED-GP - Example"), "the last name");
            assert_eq!(kept.structures[&SHUT].structure, None);
            kept.asked = 0;
            write(&dir.0, "1", &kept).unwrap();
        }
        let asked = gone.asked.borrow();
        let structures = asked.iter().filter(|a| a.starts_with("structure"));
        assert_eq!(structures.count(), 2, "once for each");
    }

    #[test]
    fn no_answer_leaves_what_was_known() {
        let dir = Dir::new();
        let disk = Disk(Some(dir.0.clone()));
        refresh(&Fake::default(), &disk, &ana());
        let mut old = disk.kept().remove(0);
        old.asked = 0;
        write(&dir.0, "1", &old).unwrap();
        let down = Fake {
            down: true,
            ..Fake::default()
        };
        assert!(!refresh(&down, &disk, &ana()));
        assert_eq!(disk.kept(), [old.clone()]);
        // The names are good for longer than that.
        let up = Fake::default();
        refresh(&up, &disk, &ana());
        assert_eq!(*up.asked.borrow(), ["clones 1"]);
    }
}
