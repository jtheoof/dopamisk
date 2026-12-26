//! An overview as a file has it: also its columns, its ship labels and what
//! else isn't understood here. It takes the place of another account's, as
//! when Sync copies it, and what's changed here goes on top.

use std::path::Path;

use super::{read, Setup};
use crate::eve_settings::choose::{self, Group};
use crate::eve_settings::marshal::{self, Node};
use crate::eve_settings::{edit, sync};

/// Whether `root` has the overview of `from`, or none if that has none.
pub fn is_in(from: &Node, root: &Node) -> bool {
    sync::same(&choose::copy(from, root, Group::Overview), root)
}

/// Give a file the overview of `from` as it is, or none if that has none.
/// Nothing changes if it's the same.
pub fn restore(from: &Node, root: &mut Node) {
    if !is_in(from, root) {
        *root = choose::copy(from, root, Group::Overview);
    }
}

pub struct Whole {
    root: Node,
    pub setup: Setup,
}

impl Whole {
    /// None of an account that never had an overview.
    pub fn read(file: &Path) -> Result<Option<Whole>, String> {
        Ok(Whole::of(edit::read(file)?))
    }

    pub fn of(root: Node) -> Option<Whole> {
        Some(Whole {
            setup: read(&root)?,
            root,
        })
    }

    /// Only the overview of it, to be kept in memory.
    pub fn only(self) -> Whole {
        let nothing = Node::Dict(Vec::new());
        Whole {
            root: choose::copy(&self.root, &nothing, Group::Overview),
            ..self
        }
    }

    /// The same, with its tabs known by other IDs.
    pub fn known_as(&self, setup: Setup) -> Whole {
        Whole {
            root: self.root.clone(),
            setup,
        }
    }

    /// Put it in a file, in the place of the one that's there.
    fn put(&self, root: &mut Node) {
        *root = choose::copy(&self.root, root, Group::Overview);
    }

    /// Only the overview of it, for a file of Dopamisk's own.
    pub fn keep(&self) -> Vec<u8> {
        let nothing = Node::Dict(Vec::new());
        marshal::dump(&choose::copy(&self.root, &nothing, Group::Overview))
    }

    /// What [`Self::keep`] made.
    pub fn kept(data: &[u8]) -> Result<Whole, String> {
        let root = marshal::load(data).map_err(|e| e.to_string())?;
        Whole::of(root).ok_or_else(|| "there's no overview in it".into())
    }

    /// Whether a file has the same already, whenever it was used last.
    pub fn is_in(&self, other: &Whole) -> bool {
        is_in(&self.root, &other.root)
    }

    /// Put it in a file, changed to `now`.
    pub fn save(&self, root: &mut Node, now: &Setup) -> Result<(), String> {
        self.put(root);
        super::save(root, &self.setup, now)
    }
}
