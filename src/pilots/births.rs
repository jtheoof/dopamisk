//! When characters were created, which never changes: each is asked about
//! once, and remembered on disk for good.

use super::ask::Asker;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub struct Births {
    path: PathBuf,
    /// By the character's ID, in seconds since 1970.
    known: Mutex<HashMap<u64, i64>>,
}

impl Births {
    pub fn shared() -> &'static Births {
        static BIRTHS: OnceLock<Births> = OnceLock::new();
        BIRTHS.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Births::open(&dir.join("dopamisk").join("births.json"))
        })
    }

    /// Nothing if the file isn't there or can't be read: it's only a cache.
    fn open(path: &Path) -> Births {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Births {
            path: path.to_path_buf(),
            known: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    pub fn known(&self) -> HashMap<u64, i64> {
        self.known.lock().unwrap().clone()
    }

    /// Ask about those that aren't known, one after the other: call it from
    /// a worker thread. Whether there was news.
    pub fn learn(&self, characters: &[u64], ask: &Asker) -> bool {
        self.learn_by(characters, |id| ask.details(id).map(|d| d.born))
    }

    fn learn_by(&self, characters: &[u64], born: impl Fn(u64) -> Option<i64>) -> bool {
        let mut news = false;
        for &id in characters {
            if self.known.lock().unwrap().contains_key(&id) {
                continue;
            }
            if let Some(born) = born(id) {
                self.known.lock().unwrap().insert(id, born);
                news = true;
            }
        }
        if news {
            self.save();
        }
        news
    }

    fn save(&self) {
        let known = self.known.lock().unwrap();
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, serde_json::to_string(&*known)?)?;
            std::fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            eprintln!("Couldn't remember when characters were created: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_about_each_once() {
        let dir = crate::test_dir::TestDir::new();
        let births = Births::open(&dir.join("cache/births.json"));
        // 8 has no answer.
        assert!(births.learn_by(&[7, 8], |id| (id == 7).then_some(1000)));
        let births = Births::open(&births.path);
        assert_eq!(births.known(), HashMap::from([(7, 1000)]));
        let news = births.learn_by(&[7, 8], |id| {
            assert_eq!(id, 8);
            None
        });
        assert!(!news);
    }
}
