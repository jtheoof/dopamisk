//! The names of all ships in space beside their brackets, which EVE has no
//! switch for: a line of `prefs.ini`, in each settings profile.

use std::path::{Path, PathBuf};

use super::sync::Staged;

const KEY: &str = "bracketsAlwaysShowShipText";

/// The `prefs.ini` of every profile in `root` that has one.
fn files(root: &Path) -> Vec<PathBuf> {
    let dirs = std::fs::read_dir(root).into_iter().flatten().flatten();
    let profiles = dirs.filter(|d| d.file_name().to_string_lossy().starts_with("settings_"));
    let mut files: Vec<PathBuf> = profiles
        .map(|d| d.path().join("prefs.ini"))
        .filter(|f| f.is_file())
        .collect();
    files.sort();
    files
}

fn value(line: &str) -> Option<&str> {
    let (key, value) = line.split_once('=')?;
    (key.trim() == KEY).then(|| value.trim())
}

/// Whether each profile shows them.
pub fn read(root: &Path) -> Result<Vec<bool>, String> {
    let files = files(root);
    if files.is_empty() {
        return Err("No settings profile has a prefs.ini yet: log in once.".into());
    }
    let is_on = |file: &PathBuf| {
        let text = std::fs::read_to_string(file)
            .map_err(|e| format!("can't read {}: {e}", file.display()))?;
        Ok(text.lines().filter_map(value).next_back() == Some("1"))
    };
    files.iter().map(is_on).collect()
}

/// `text` with it on or off, its other lines and their ends as they were.
fn with(text: &str, on: bool) -> String {
    let new = format!("{KEY}={}", on as u8);
    let mut found = false;
    let mut out = String::with_capacity(text.len() + new.len() + 2);
    for line in text.split_inclusive('\n') {
        if value(line).is_some() {
            found = true;
            out.push_str(&new);
            out.push_str(&line[line.trim_end_matches(['\r', '\n']).len()..]);
        } else {
            out.push_str(line);
        }
    }
    if !found {
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(end);
        }
        out.push_str(&new);
    }
    out
}

/// Turn it on or off in every profile.
pub fn stage(root: &Path, on: bool) -> Result<Staged, String> {
    let mut staged = Staged::default();
    for file in files(root) {
        staged.watch(&file);
        let old = std::fs::read_to_string(&file)
            .map_err(|e| format!("can't read {}: {e}", file.display()))?;
        let new = with(&old, on);
        if new != old {
            staged.write(file, new.into_bytes());
        }
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_line_changes() {
        let on = with("a=1\r\nb=2", true);
        assert_eq!(on, "a=1\r\nb=2\r\nbracketsAlwaysShowShipText=1");
        assert_eq!(with(&on, true), on);
        let off = with("a=1\r\nbracketsAlwaysShowShipText=1\r\nb=2\r\n", false);
        assert_eq!(off, "a=1\r\nbracketsAlwaysShowShipText=0\r\nb=2\r\n");
        assert_eq!(with("", true), "bracketsAlwaysShowShipText=1");
    }
}
