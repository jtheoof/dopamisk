//! The pilots of the player's fleet, left out of scans until they're cleared.
//! Only the user may read their file, and no log ever has a name of them.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::assets::load::write;

const NAME: &str = "scanner-fleet";

pub struct Fleet {
    dir: PathBuf,
    names: Vec<String>,
    /// There's a file, but nobody can tell who's in it.
    unreadable: bool,
}

impl Fleet {
    /// Nobody if there's no file in `dir`.
    pub fn read(dir: &Path) -> Fleet {
        let names = match std::fs::read(file(dir)) {
            Ok(text) => serde_json::from_slice(&text).map_err(|_| "it isn't a list".to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        };
        if let Err(why) = &names {
            eprintln!("Scanner: couldn't read the fleet: {why}");
        }
        Fleet {
            dir: dir.to_path_buf(),
            unreadable: names.is_err(),
            names: names.unwrap_or_default(),
        }
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn is_unreadable(&self) -> bool {
        self.unreadable
    }

    /// Whether there's nothing to clear.
    pub fn is_clear(&self) -> bool {
        self.names.is_empty() && !self.unreadable
    }

    /// Those of `names` who aren't in it, each once.
    pub fn new_ones<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let mut known: HashSet<String> = self.names.iter().map(|n| n.to_lowercase()).collect();
        let new = names.into_iter().filter(|n| known.insert(n.to_lowercase()));
        new.collect()
    }

    pub fn add<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        let new = self.new_ones(names).into_iter().map(String::from);
        self.names.extend(new.collect::<Vec<_>>());
        match write(&self.dir, NAME, &self.names) {
            Ok(()) => self.unreadable = false,
            Err(e) => eprintln!("Scanner: couldn't keep the fleet: {e}"),
        }
    }

    /// They stay if their file can't be deleted: they'd be back at the next
    /// start.
    pub fn clear(&mut self) {
        match std::fs::remove_file(file(&self.dir)) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                eprintln!("Scanner: couldn't clear the fleet: {e}");
            }
            _ => {
                self.names.clear();
                self.unreadable = false;
            }
        }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join(format!("{NAME}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_kept_until_its_cleared() {
        let dir = crate::test_dir::TestDir::new();
        let dir = dir.join("state");
        let mut fleet = Fleet::read(&dir);
        assert!(fleet.names().is_empty());
        fleet.add(["Ana Prime", "Bram Testpilot"]);
        fleet.add(["ana prime", "Cleo Sample"]);
        let names = ["Ana Prime", "Bram Testpilot", "Cleo Sample"];
        assert_eq!(Fleet::read(&dir).names(), names);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = file(&dir).metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fleet.clear();
        assert!(!file(&dir).exists() && fleet.names().is_empty());
        fleet.clear();
        assert!(Fleet::read(&dir).names().is_empty());
    }

    #[test]
    fn counts_who_is_new() {
        let dir = crate::test_dir::TestDir::new();
        let mut fleet = Fleet::read(&dir.join("state"));
        fleet.add(["Ana Prime"]);
        let scan = ["ana prime", "Bram Testpilot", "bram testpilot"];
        assert_eq!(fleet.new_ones(scan), ["Bram Testpilot"]);
        fleet.add(scan);
        assert!(fleet.new_ones(scan).is_empty());
    }

    #[test]
    fn says_it_if_its_file_is_unreadable_or_stays() {
        let dir = crate::test_dir::TestDir::new();
        let dir = dir.join("state");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(file(&dir), "{\"Ana Prime\"").unwrap();
        let mut fleet = Fleet::read(&dir);
        assert!(fleet.is_unreadable() && !fleet.is_clear());
        fleet.clear();
        assert!(fleet.is_clear() && !file(&dir).exists());

        // A folder in its place can't be deleted as a file.
        fleet.add(["Ana Prime"]);
        std::fs::remove_file(file(&dir)).unwrap();
        std::fs::create_dir(file(&dir)).unwrap();
        fleet.clear();
        assert_eq!(fleet.names(), ["Ana Prime"]);
    }
}
