//! A character's window layout with the changes that aren't saved. There's
//! one for each character that has some, until Settings closes.

use std::path::PathBuf;

use super::files::Owner;
use super::{changes_on, Save};
use crate::eve_settings::edit;
use crate::eve_settings::windows::{self, Layout, Win};

/// Steps taken back, at most.
const STEPS: usize = 100;

pub struct Draft {
    pub file: PathBuf,
    /// The [`Files::revision`](super::Files::revision) it was read at.
    pub revision: u64,
    /// As it was in the file when it could last be read.
    base: Option<Layout>,
    /// Why it couldn't be read since.
    pub problem: Option<String>,
    /// As it is after the changes.
    pub layout: Option<Layout>,
    /// As it was before each of them.
    pub steps: Vec<Layout>,
    /// Other characters it's saved for too.
    pub others: Vec<u64>,
}

impl Draft {
    pub fn new(file: PathBuf, revision: u64, read: Result<Layout, String>) -> Self {
        let mut draft = Draft {
            file,
            revision,
            base: None,
            problem: None,
            layout: None,
            steps: Vec::new(),
            others: Vec::new(),
        };
        draft.take(revision, read);
        draft
    }

    /// It was read again: what isn't saved is changed in it too. Whether it's
    /// another than before.
    pub fn take(&mut self, revision: u64, read: Result<Layout, String>) -> bool {
        self.revision = revision;
        let mut layout = match read {
            Ok(layout) => layout,
            Err(e) => {
                self.problem = Some(e);
                return true;
            }
        };
        self.problem = None;
        // Something else was written.
        if self.base.as_ref() == Some(&layout) {
            return false;
        }
        let changed = self.changed();
        self.base = Some(layout.clone());
        for win in changed {
            if let Some(at) = layout.windows.iter_mut().find(|w| w.id == win.id) {
                *at = win;
            }
        }
        self.layout = Some(layout);
        self.steps.clear();
        true
    }

    pub fn changed(&self) -> Vec<Win> {
        match (&self.layout, &self.base) {
            (Some(now), Some(before)) => now.changed(before),
            _ => Vec::new(),
        }
    }

    /// Whether there's something to save: also that it's to be saved for
    /// others.
    pub fn is_changed(&self) -> bool {
        self.layout != self.base || self.layout.is_some() && !self.others.is_empty()
    }

    /// `before` can be gone back to.
    pub fn keep(&mut self, before: Layout) {
        if self.steps.len() == STEPS {
            self.steps.remove(0);
        }
        self.steps.push(before);
    }

    pub fn cancel(&mut self) {
        self.layout = self.base.clone();
        self.steps.clear();
        self.others.clear();
    }

    /// The files of the other characters it's saved for.
    pub fn other_files(&self, characters: &[Owner]) -> Vec<PathBuf> {
        (characters.iter())
            .filter(|o| self.others.contains(&o.id) && o.file != self.file)
            .map(|o| o.file.clone())
            .collect()
    }

    /// Write the changes, and all of it for the other characters.
    pub fn save(&self, characters: &[Owner]) -> Save {
        let (own, changed) = (self.file.clone(), self.changed());
        // Those that may be dialogs stay each character's own.
        let all: Vec<Win> = (self.layout.iter().flat_map(|l| &l.windows))
            .filter(|w| !w.unknown || changed.contains(w))
            .cloned()
            .collect();
        let mut paths = self.other_files(characters);
        if !changed.is_empty() {
            paths.push(own.clone());
        }
        let make = move || {
            edit::stage(&paths, |path, root| match path == own {
                true => windows::write(root, &changed, false),
                false => windows::write(root, &all, true),
            })
        };
        Save {
            reason: "window layout",
            make: Box::new(make),
        }
    }
}

/// "3 changes, on Ana Prime and Bo Second", of drafts with changes: each window
/// that's changed, and each of the others it's saved for.
pub fn says(drafts: &[&Draft], characters: &[Owner]) -> Option<String> {
    let mut count = 0;
    let mut files: Vec<PathBuf> = Vec::new();
    for draft in drafts {
        let (own, others) = (draft.changed().len(), draft.other_files(characters));
        count += own + others.len();
        files.extend((own > 0).then(|| draft.file.clone()));
        files.extend(others);
    }
    let of = |o: &&Owner| files.contains(&o.file);
    let names: Vec<&str> = characters.iter().filter(of).map(|o| &*o.name).collect();
    changes_on(count, &names, "characters")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_settings::windows::tests::settings;
    use crate::eve_settings::windows::Rect;

    fn moved(layout: &mut Layout, id: &str, x: i32) {
        let rect = layout.get(id).unwrap().rect;
        layout.set_rect(id, Rect { x, ..rect });
    }

    fn draft() -> Draft {
        let mut draft = Draft::new("ana".into(), 1, windows::read(&settings()));
        moved(draft.layout.as_mut().unwrap(), "market", 300);
        draft
    }

    #[test]
    fn once_saved_nothing_is_left() {
        let mut draft = draft();
        assert!(draft.is_changed());
        let mut root = settings();
        windows::write(&mut root, &draft.changed(), false).unwrap();
        draft.take(2, windows::read(&root));
        assert!(!draft.is_changed());
    }

    #[test]
    fn to_save_it_for_others_is_a_change() {
        let owner = |id: u64, name: &str, file: &str| Owner::made_up(id, name, file);
        let characters = [
            owner(1, "Ana Prime", "ana"),
            owner(2, "Bo Second", "bo"),
            owner(3, "Cleo Prime", "cleo"),
        ];
        let mut draft = Draft::new("ana".into(), 1, windows::read(&settings()));
        assert!(!draft.is_changed());
        draft.others = vec![2];
        assert!(draft.is_changed() && draft.changed().is_empty());
        let says = |draft: &Draft| says(&[draft], &characters).unwrap();
        assert_eq!(says(&draft), "1 change, on Bo Second");
        moved(draft.layout.as_mut().unwrap(), "market", 300);
        assert_eq!(says(&draft), "2 changes, on Ana Prime and Bo Second");
        draft.others.push(3);
        assert_eq!(says(&draft), "3 changes, on 3 characters");
        // Another look at the file doesn't drop it.
        draft.take(2, windows::read(&settings()));
        assert_eq!(draft.others, [2, 3]);
        draft.cancel();
        assert!(!draft.is_changed());
    }

    #[test]
    fn changes_stay_when_the_file_changes_or_cannot_be_read() {
        let mut draft = draft();
        draft.take(2, Err("gone".into()));
        assert!(draft.problem.is_some());
        assert_eq!(draft.changed().len(), 1);

        // The game moved another one.
        let mut game = windows::read(&settings()).unwrap();
        moved(&mut game, "overview", 1000);
        draft.take(3, Ok(game));
        assert!(draft.problem.is_none());
        assert_eq!(draft.changed().len(), 1);
        let x = |id| draft.layout.as_ref().unwrap().get(id).unwrap().rect.x;
        assert_eq!((x("market"), x("overview")), (300, 1000));
    }
}
