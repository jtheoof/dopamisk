//! The names and tickers of corporations and alliances, remembered on
//! disk: they hardly ever change.

use super::ask::Asker;
use super::now;
use crate::eve_api::Api;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// How long an answer is good for, in seconds.
const AGE: i64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupId {
    Corporation(u64),
    Alliance(u64),
}

impl GroupId {
    pub fn id(self) -> u64 {
        match self {
            GroupId::Corporation(id) | GroupId::Alliance(id) => id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub ticker: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    asked: i64,
    #[serde(flatten)]
    group: Group,
}

pub struct Groups {
    path: PathBuf,
    known: Mutex<HashMap<u64, Known>>,
}

impl Groups {
    pub fn shared() -> &'static Groups {
        static GROUPS: OnceLock<Groups> = OnceLock::new();
        GROUPS.get_or_init(|| {
            let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
            Groups::open(&dir.join("dopamisk").join("groups.json"))
        })
    }

    /// Nothing if the file isn't there or can't be read: it's only a cache.
    fn open(path: &Path) -> Groups {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Groups {
            path: path.to_path_buf(),
            known: Mutex::new(serde_json::from_str(&text).unwrap_or_default()),
        }
    }

    /// None: no answer.
    pub fn get(&self, id: GroupId, ask: &Asker) -> Option<Group> {
        self.get_by(id, |path| ask.insist(|| ask.api.get(path)))
    }

    /// The same, asking once at most, and not while EVE wants to be left
    /// alone: for who can't wait.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn get_now(&self, id: GroupId, api: &Api) -> Option<Group> {
        self.get_by(id, |path| api.get(path))
    }

    fn get_by(&self, id: GroupId, ask: impl Fn(&str) -> Option<Group>) -> Option<Group> {
        if let Some(group) = self.known(id, now()) {
            return Some(group);
        }
        let path = match id {
            GroupId::Corporation(id) => format!("corporations/{id}"),
            GroupId::Alliance(id) => format!("alliances/{id}"),
        };
        let group = ask(&path)?;
        self.keep(id, &group, now());
        Some(group)
    }

    fn known(&self, id: GroupId, now: i64) -> Option<Group> {
        let known = self.known.lock().unwrap();
        let known = known.get(&id.id()).filter(|k| now - k.asked < AGE)?;
        Some(known.group.clone())
    }

    fn keep(&self, id: GroupId, group: &Group, now: i64) {
        let known = Known {
            asked: now,
            group: group.clone(),
        };
        self.known.lock().unwrap().insert(id.id(), known);
    }

    /// Forget what's too old, and write the rest.
    pub fn save(&self) {
        let mut known = self.known.lock().unwrap();
        let now = now();
        known.retain(|_, k| now - k.asked < AGE);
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
            eprintln!("Couldn't remember the corporations and alliances: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_for_a_month() {
        let dir = crate::test_dir::TestDir::new();
        let groups = Groups::open(&dir.join("cache/groups.json"));
        let group = Group {
            name: "Some Corporation".into(),
            ticker: "SOME".into(),
        };
        let (here, gone) = (GroupId::Corporation(7), GroupId::Alliance(8));
        groups.keep(here, &group, now());
        groups.keep(gone, &group, now() - 2 * AGE);
        groups.save();
        let groups = Groups::open(&groups.path);
        assert_eq!(groups.known(here, now()), Some(group));
        assert_eq!(groups.known(gone, now()), None);
        assert_eq!(groups.known.lock().unwrap().len(), 1);
    }
}
