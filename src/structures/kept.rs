//! What's known of the structures in the systems looked at, kept to be shown
//! at once the next time: a file per system in the cache folder, and one for
//! the Ansiblexes of all of them, for the user's eyes only. Which characters
//! found each, and whom EVE told what it is, are kept with it: what only one
//! who logged out saw goes with them.

use super::{Structure, GOOD, UNKNOWN};
use crate::assets::load::{being_written, changing, read, write};
use crate::eve_data;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Systems that EVE wasn't asked about for that long are dropped, and the
/// oldest of more than so many.
const FORGOTTEN: Duration = Duration::from_secs(60 * 24 * 3600);
const SYSTEMS: usize = 200;

/// What's known of a system.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// When EVE was asked, in Unix time, and until when that's good.
    pub(super) asked: i64,
    pub(super) until: i64,
    /// The characters it was asked as.
    pub(super) by: BTreeSet<u64>,
    /// All that the search found, by ID.
    pub(super) seen: BTreeMap<u64, Seen>,
}

/// One that EVE's search found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Seen {
    /// Empty if it isn't in this system.
    pub name: String,
    pub kind: Option<u32>,
    /// None if nobody was told.
    pub system: Option<u32>,
    /// The characters whose search found it, and those who may not see it.
    pub who: BTreeSet<u64>,
    pub closed: BTreeSet<u64>,
    /// Whom EVE told all this.
    pub told: Option<u64>,
    /// 0 if EVE never said anything of it.
    pub asked: i64,
}

impl Seen {
    /// Whether any of these characters may see it.
    pub fn is_open_to(&self, able: &[u64]) -> bool {
        let may = |w: &u64| self.who.contains(w) && !self.closed.contains(w);
        able.iter().any(may)
    }
}

impl Kept {
    /// When EVE was asked, in Unix time, if it answered everything.
    pub fn read(&self) -> Option<i64> {
        (self.until - self.asked >= GOOD).then_some(self.asked)
    }

    /// Whether EVE needn't be asked again as these characters.
    pub fn is_good(&self, able: &[u64], now: i64) -> bool {
        // A clock set back doesn't make it good for longer.
        (self.asked..self.until).contains(&now) && able.iter().all(|id| self.by.contains(id))
    }

    /// Those in the system (an index) that any of these characters may see,
    /// by name. One whose search found it may never have been asked as:
    /// another was told first. It's shown for them too, as that one is the
    /// same player's and still logged in, or [`Self::keep_only`] would have
    /// left no name.
    pub fn there(&self, able: &[u64], system: usize) -> Vec<Structure> {
        let system = eve_data::universe().systems[system].id;
        let is_here = |s: &Seen| s.system == Some(system) && s.is_open_to(able);
        let here = self.seen.iter().filter(|(_, s)| is_here(s));
        let mut there: Vec<Structure> = here
            .map(|(id, s)| {
                let kind = s.kind.and_then(|kind| eve_data::types().get(kind));
                Structure {
                    id: *id,
                    name: s.name.clone(),
                    kind: kind.map_or(UNKNOWN.into(), |k| k.name.to_string()),
                }
            })
            .collect();
        there.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id));
        there
    }

    /// Forget what only other characters found, or were told. Of what those
    /// who stay found as well, only that is left, and EVE is to be asked as
    /// them.
    pub(super) fn keep_only(&mut self, stays: impl Fn(u64) -> bool) {
        self.by.retain(|id| stays(*id));
        self.seen.retain(|_, s| {
            s.who.retain(|id| stays(*id));
            s.closed.retain(|id| stays(*id));
            !s.who.is_empty()
        });
        for s in self.seen.values_mut() {
            if s.system.is_some() && !s.told.is_some_and(&stays) {
                *s = Seen {
                    who: std::mem::take(&mut s.who),
                    closed: std::mem::take(&mut s.closed),
                    ..Seen::default()
                };
                self.until = 0;
            }
        }
    }
}

/// The folder it's kept in, if there's one.
#[derive(Clone)]
pub struct Disk(Option<PathBuf>);

/// Which system's file it is, by its ID.
fn system(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    name.strip_suffix(".json")?.parse().ok()
}

impl Disk {
    pub fn shared() -> Disk {
        Disk(dirs::cache_dir().map(|cache| cache.join("dopamisk").join("structures")))
    }

    #[cfg(test)]
    pub fn at(dir: PathBuf) -> Disk {
        Disk(Some(dir))
    }

    fn files(&self) -> Vec<PathBuf> {
        let files = self.0.iter().flat_map(std::fs::read_dir).flatten();
        files.flatten().map(|f| f.path()).collect()
    }

    fn file(&self, system: u32) -> Option<PathBuf> {
        Some(self.0.as_ref()?.join(format!("{system}.json")))
    }

    /// What these characters knew last of a system, by its ID. The file may
    /// still have what one who just logged out was told.
    pub fn read(&self, system: u32, able: &[u64]) -> Option<Kept> {
        let mut kept: Kept = read(&self.file(system)?)?;
        kept.keep_only(|id| able.contains(&id));
        Some(kept)
    }

    /// Without anyone left that it's of, there's no file. Call it with
    /// [`changing`] held.
    pub(super) fn write(&self, system: u32, kept: &Kept) {
        let (Some(dir), Some(file)) = (&self.0, self.file(system)) else {
            return;
        };
        if kept.by.is_empty() {
            remove(&file);
        } else if let Err(e) = write(dir, &system.to_string(), kept) {
            eprintln!("Couldn't keep structures on disk: {e}");
        }
        self.drop_old(SystemTime::now());
    }

    /// Delete what only other characters found, and what's old.
    pub fn keep_only(&self, characters: &[u64]) {
        let _one = changing();
        self.drop_old(SystemTime::now());
        for path in self.files() {
            let kept = system(&path).and_then(|id| Some((id, read::<Kept>(&path)?)));
            let Some((id, before)) = kept else {
                // Broken, or left by a Dopamisk that ended as it wrote.
                let name = path.file_name().and_then(|n| n.to_str());
                if !name.is_some_and(being_written) {
                    remove(&path);
                }
                continue;
            };
            let mut left = before.clone();
            left.keep_only(|id| characters.contains(&id));
            if left != before || left.by.is_empty() {
                let asked = path.metadata().and_then(|m| m.modified());
                self.write(id, &left);
                // Nobody asked EVE now: it's as old as it was.
                let file = std::fs::File::options().write(true).open(&path);
                if let (Ok(asked), Ok(file)) = (asked, file) {
                    let _ = file.set_modified(asked);
                }
            }
        }
    }

    fn drop_old(&self, now: SystemTime) {
        let files = self.files().into_iter().filter(|f| system(f).is_some());
        let written = |f: &PathBuf| f.metadata().and_then(|m| m.modified()).ok();
        let mut files: Vec<_> = files.filter_map(|f| Some((written(&f)?, f))).collect();
        files.sort_unstable_by(|a, b| b.cmp(a));
        let old = |at: SystemTime| now.duration_since(at).is_ok_and(|age| age > FORGOTTEN);
        for (i, (at, path)) in files.iter().enumerate() {
            if i >= SYSTEMS || old(*at) {
                remove(path);
            }
        }
    }
}

fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("Couldn't delete structures kept on disk: {e}");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(who: &[u64]) -> Kept {
        let seen = who.iter().map(|&w| {
            let one = Seen {
                name: format!("Example {w}"),
                system: Some(30001161),
                who: BTreeSet::from([w]),
                told: Some(w),
                asked: 1,
                ..Seen::default()
            };
            (w * 10, one)
        });
        Kept {
            asked: 1,
            until: 2,
            by: who.iter().copied().collect(),
            seen: seen.collect(),
        }
    }

    /// A folder of its own, that isn't there yet.
    fn folder(name: &str) -> PathBuf {
        let name = format!("dopamisk-structures-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn what_only_one_who_logged_out_saw_goes() {
        let folder = folder("logout");
        let disk = Disk::at(folder.clone());
        disk.write(1, &kept(&[1, 2]));
        disk.write(2, &kept(&[2]));
        std::fs::write(folder.join("3.json"), "{\"asked\":").unwrap();
        assert_eq!(disk.read(3, &[1]), None, "broken is as good as none");
        let file = folder.join("1.json");
        let written = SystemTime::now() - Duration::from_secs(3600);
        let open = std::fs::File::options().write(true).open(&file).unwrap();
        open.set_modified(written).unwrap();
        // Before it's deleted, it isn't given either.
        assert_eq!(disk.read(1, &[1]), Some(kept(&[1])));
        disk.keep_only(&[1, 3]);
        assert_eq!(read(&file), Some(kept(&[1])));
        assert_eq!(file.metadata().unwrap().modified().unwrap(), written);
        assert_eq!(disk.files().len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&folder.join("1.json")), 0o600);
        }
        disk.keep_only(&[]);
        assert!(disk.files().is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn old_ones_and_too_many_are_dropped() {
        let folder = folder("old");
        std::fs::create_dir_all(&folder).unwrap();
        let disk = Disk::at(folder.clone());
        let now = SystemTime::now();
        for n in 0..SYSTEMS as u32 + 5 {
            let file = folder.join(format!("{n}.json"));
            std::fs::write(&file, "{}").unwrap();
            let file = std::fs::File::options().write(true).open(file).unwrap();
            let age = Duration::from_secs(3600 * u64::from(n));
            file.set_modified(now - age).unwrap();
        }
        disk.drop_old(now);
        let mut left: Vec<u32> = disk.files().iter().filter_map(|f| system(f)).collect();
        left.sort_unstable();
        assert_eq!(left, (0..SYSTEMS as u32).collect::<Vec<_>>());
        disk.drop_old(now + FORGOTTEN - Duration::from_secs(3600 * 3 - 60));
        assert_eq!(disk.files().len(), 3);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
