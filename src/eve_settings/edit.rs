//! Changing single settings of an account or a character: the new files are
//! built in memory, then written by `sync::apply`, with its backup and its
//! checks.

use std::path::{Path, PathBuf};

use super::marshal::{self, Node};
use super::sync::Staged;

/// Decode a settings file.
pub fn read(file: &Path) -> Result<Node, String> {
    let data = std::fs::read(file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
    marshal::load(&data).map_err(|e| format!("can't read {}: {e}", file.display()))
}

/// Have `change` change the settings in each of `files`, and stage those
/// that aren't the same then. Nothing is staged if it fails for one.
pub fn stage(
    files: &[PathBuf],
    change: impl Fn(&Path, &mut Node) -> Result<(), String>,
) -> Result<Staged, String> {
    let mut staged = Staged::default();
    for file in files {
        staged.watch(file);
        let before = read(file)?;
        let mut after = before.clone();
        change(file, &mut after)?;
        if after != before {
            let data = marshal::dump_checked(&after, "changed").map_err(|e| e.to_string())?;
            staged.write(file.clone(), data);
        }
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::super::marshal::test_util::*;
    use super::*;

    #[test]
    fn only_what_changed_is_staged() {
        let dir = std::env::temp_dir().join(format!("dopamisk-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = [dir.join("core_user_1.dat"), dir.join("core_user_2.dat")];
        for (n, file) in files.iter().enumerate() {
            let ui = dict(vec![(s("scale"), setting(i(n as i32)))]);
            std::fs::write(file, marshal::dump(&dict(vec![(s("ui"), ui)]))).unwrap();
        }
        let staged = stage(&files, |_, root| {
            let ui = root.get_mut("ui").ok_or("no ui")?;
            *ui.get_mut("scale").ok_or("no scale")? = setting(i(1));
            Ok(())
        })
        .unwrap();
        assert_eq!(staged.writes.len(), 1);
        assert_eq!(staged.writes[0].0, files[0]);
        assert!(stage(&files, |_, _| Err("no".into())).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
