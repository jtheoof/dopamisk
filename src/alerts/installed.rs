//! The sounds installed on the system, for the user to choose from: the
//! files of the desktops' sound themes, in `sounds/` of the XDG data
//! folders, and those the user put there.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

/// Enough for many themes: a folder of music isn't what's looked for.
const MOST: usize = 1000;
/// What reads text out loud, and GNOME's links to the sounds of other
/// themes that replace its bell.
const NOT_THEMES: [&str; 2] = ["speech-dispatcher", "__custom"];
/// Those are to test the speakers.
const TESTS: [&str; 2] = ["audio-channel-", "audio-test-"];
/// What the players can read, by extension, and how each starts.
const FORMATS: [(&[&str], &[&[u8]]); 5] = [
    (&["oga", "ogg", "opus"], &[b"OggS"]),
    (&["wav"], &[b"RIFF"]),
    (&["flac"], &[b"fLaC"]),
    (&["aif", "aiff"], &[b"FORM"]),
    (
        &["mp3"],
        &[b"ID3", b"\xff\xfb", b"\xff\xfa", b"\xff\xf3", b"\xff\xf2"],
    ),
];

/// The sounds of one theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    /// Each file, and what it's called.
    pub sounds: Vec<(PathBuf, String)>,
}

/// Where themes are, the user's own first.
static ROOTS: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
    let system = std::env::var_os("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty());
    let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let dirs = dirs::data_dir().into_iter();
    let dirs = dirs.chain(std::env::split_paths(&system));
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in dirs.filter(|d| d.is_absolute()).map(|d| d.join("sounds")) {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
});

/// All there are. Reads folders and files: not for the UI thread.
pub fn themes() -> Vec<Theme> {
    themes_in(&ROOTS)
}

/// The theme a file is in and what it's called, by its path alone, if
/// it's where installed sounds are.
pub fn locate(path: &Path) -> Option<(String, String)> {
    locate_in(&ROOTS, path)
}

fn locate_in(roots: &[PathBuf], path: &Path) -> Option<(String, String)> {
    let (which, within) = roots
        .iter()
        .enumerate()
        .find_map(|(i, root)| Some((i, path.strip_prefix(root).ok()?)))?;
    let mut parts = within.components();
    let Some(Component::Normal(first)) = parts.next() else {
        return None;
    };
    let theme = match parts.next() {
        Some(_) => readable(&first.to_string_lossy()),
        // Beside the themes.
        None if which == 0 => "Your Sounds".into(),
        None => "Other Sounds".into(),
    };
    Some((theme, readable(&path.file_stem()?.to_string_lossy())))
}

/// "phone-incoming-call": "Phone Incoming Call".
fn readable(name: &str) -> String {
    if name == "gnome" {
        return "GNOME".into();
    }
    let words = name.split(|c: char| "-_.".contains(c) || c.is_whitespace());
    let words = words.filter(|w| !w.is_empty()).map(|word| {
        let (first, rest) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
        format!("{}{rest}", first.to_uppercase())
    });
    let words: Vec<String> = words.collect();
    if words.is_empty() {
        return name.to_string();
    }
    words.join(" ")
}

fn themes_in(roots: &[PathBuf]) -> Vec<Theme> {
    let mut themes: Vec<Theme> = Vec::new();
    // A theme's file in the user's folder is instead of the system's.
    let mut seen = HashSet::new();
    for root in roots {
        let mut files = Vec::new();
        collect(root, &mut Vec::new(), &mut files);
        files.sort();
        for path in files {
            let within = path.strip_prefix(root).unwrap_or(&path).with_extension("");
            let Some((theme, mut name)) = locate_in(roots, &path) else {
                continue;
            };
            if !seen.insert((theme.clone(), within)) {
                continue;
            }
            let at = themes.iter().position(|t| t.name == theme);
            let at = at.unwrap_or_else(|| {
                themes.push(Theme {
                    name: theme,
                    sounds: Vec::new(),
                });
                themes.len() - 1
            });
            let sounds = &mut themes[at].sounds;
            if sounds.iter().any(|(_, other)| *other == name) {
                let folder = path.parent().and_then(Path::file_name);
                let folder = folder.map(|f| readable(&f.to_string_lossy()));
                name = format!("{name} ({})", folder.unwrap_or_default());
            }
            sounds.push((path, name));
        }
    }
    for theme in &mut themes {
        theme.sounds.sort_by(|a, b| a.1.cmp(&b.1));
    }
    themes
}

/// The sound files in `dir` and its folders. `above`: those it's in.
fn collect(dir: &Path, above: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
    // Links can go round in circles.
    let Ok(real) = dir.canonicalize() else {
        return;
    };
    if above.contains(&real) {
        return;
    }
    let is_root = above.is_empty();
    above.push(real);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        // Through links: themes have many.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if name.starts_with('.') || files.len() >= MOST {
            continue;
        } else if meta.is_dir() {
            if !is_root || !NOT_THEMES.contains(&&*name) {
                collect(&path, above, files);
            }
        } else if meta.is_file()
            && !TESTS.iter().any(|t| name.starts_with(t))
            && can_be_played(&path)
        {
            files.push(path);
        }
    }
    above.pop();
}

/// Whether it can be read, and is what its extension says.
fn can_be_played(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let extension = extension.to_lowercase();
    let format = FORMATS.iter().find(|(e, _)| e.contains(&&*extension));
    let Some((_, starts)) = format else {
        return false;
    };
    let mut start = [0; 4];
    let read = File::open(path).and_then(|mut f| f.read_exact(&mut start));
    read.is_ok() && starts.iter().any(|s| start.starts_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_from_file_names() {
        assert_eq!(readable("phone-incoming-call"), "Phone Incoming Call");
        assert_eq!(readable("__custom"), "Custom");
        assert_eq!(readable("élan_vital"), "Élan Vital");
        assert_eq!(readable("gnome"), "GNOME");
        assert_eq!(readable("--"), "--");
        let roots = [PathBuf::from("/home/ana/sounds"), "/usr/sounds".into()];
        let locate = |path: &str| locate_in(&roots, Path::new(path));
        let found = |theme: &str, name: &str| Some((theme.to_string(), name.to_string()));
        assert_eq!(
            locate("/usr/sounds/freedesktop/stereo/bell.oga"),
            found("Freedesktop", "Bell")
        );
        assert_eq!(
            locate("/home/ana/sounds/horn.mp3"),
            found("Your Sounds", "Horn")
        );
        assert_eq!(
            locate("/usr/sounds/horn.ogg"),
            found("Other Sounds", "Horn")
        );
        assert_eq!(locate("/home/ana/horn.ogg"), None);
        assert_eq!(locate("/usr/sounds"), None);
        assert_eq!(locate(""), None);
    }

    #[test]
    fn themes_leave_out_what_is_no_alert_sound() {
        let dir = std::env::temp_dir().join(format!("dopamisk-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let put = |path: &str, what: &[u8]| {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, what).unwrap();
        };
        put("mine/horn.mp3", b"ID3\x04 and so on");
        put("mine/ocean/stereo/bell.ogg", b"OggS");
        put("all/ocean/stereo/bell.oga", b"OggS");
        put("all/ocean/stereo/phone-incoming-call.oga", b"OggS");
        put("all/ocean/stereo/audio-channel-front-left.oga", b"OggS");
        put("all/ocean/stereo/audio-test-signal.oga", b"OggS");
        put("all/ocean/stereo/broken.oga", b"<html>");
        put("all/ocean/stereo/empty.oga", b"");
        put("all/ocean/index.theme", b"[Sound Theme]");
        put("all/ocean/alarms/click.wav", b"RIFF");
        put("all/ocean/alerts/click.wav", b"RIFF");
        put("all/speech-dispatcher/test.wav", b"RIFF");
        let gone = dir.join("all/ocean/stereo/gone.oga");
        std::os::unix::fs::symlink("/nowhere.oga", gone).unwrap();
        std::os::unix::fs::symlink(dir.join("all"), dir.join("all/ocean/round")).unwrap();

        let roots = [dir.join("mine"), dir.join("all"), dir.join("none")];
        let themes = themes_in(&roots);
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<_> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Your Sounds", "Ocean"]);
        assert_eq!(themes[0].sounds[0].1, "Horn");
        assert_eq!(themes[1].sounds.len(), 4);
        let ocean: Vec<_> = themes[1].sounds.iter().map(|s| s.1.as_str()).collect();
        for name in ["Bell", "Click", "Click (Alerts)", "Phone Incoming Call"] {
            assert!(ocean.contains(&name), "{name} in {ocean:?}");
        }
        let bell = themes[1].sounds.iter().find(|s| s.1 == "Bell").unwrap();
        assert!(bell.0.starts_with(&roots[0]), "the user's comes first");
    }

    /// What's installed here: `cargo test -- --ignored --nocapture installed_here`.
    #[test]
    #[ignore]
    fn installed_here() {
        let start = std::time::Instant::now();
        let themes = themes();
        println!("in {:?}", start.elapsed());
        for theme in themes {
            println!("{}", theme.name);
            for (path, name) in theme.sounds {
                println!("  {name}: {}", path.display());
            }
        }
    }
}
