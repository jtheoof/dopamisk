//! EVE's own fonts, found in the local EVE install's resource cache.
//!
//! The game keeps its files under `ResFiles/` with hashed names, and
//! `tq/resfileindex.txt` maps each `res:/` path to one of them. Fonts
//! can't be bundled with Dopamisk, so they are looked up there at run
//! time: `eve:<font>` in `preview_font`.

use anyhow::{bail, Result};
use std::path::PathBuf;

/// Look `name` up in each candidate EVE install's resource index and
/// return the cached file. `name` is the file name under `res:/ui/fonts/`,
/// with or without extension (`evesansneue-regular`).
pub fn resolve(name: &str) -> Result<PathBuf> {
    let name = name.to_ascii_lowercase();
    let dirs = eve_install_dirs();
    if dirs.is_empty() {
        bail!("no EVE install found (set DOPAMISK_EVE_DIR to the CCP/EVE directory)");
    }
    for dir in &dirs {
        for index in ["tq/resfileindex.txt", "sisi/resfileindex.txt"] {
            let Ok(contents) = std::fs::read_to_string(dir.join(index)) else {
                continue;
            };
            if let Some(rel) = find_eve_font_in_index(&contents, &name) {
                let path = dir.join("ResFiles").join(rel);
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
    }
    bail!(
        "'{name}' not in the resource index of {}",
        dirs.iter()
            .map(|d| d.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Find `res:/ui/fonts/<name>[.ext]` in a `resfileindex.txt` and return
/// its `ResFiles`-relative path. Lines are `res:/path,rel/path,md5,…`.
fn find_eve_font_in_index<'a>(index: &'a str, name: &str) -> Option<&'a str> {
    index.lines().find_map(|line| {
        let mut fields = line.split(',');
        let res = fields.next()?.strip_prefix("res:/ui/fonts/")?;
        let rel = fields.next()?;
        let res = res.to_ascii_lowercase();
        let stem = res.rsplit_once('.').map_or(res.as_str(), |(s, _)| s);
        (res == name || stem == name).then_some(rel)
    })
}

/// Candidate `…/CCP/EVE` directories: `DOPAMISK_EVE_DIR`, then Steam's
/// Proton prefix for EVE (app 8500) in every Steam library, then a plain
/// Wine prefix.
fn eve_install_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("DOPAMISK_EVE_DIR") {
        out.push(PathBuf::from(dir));
    }
    let home = dirs::home_dir().unwrap_or_default();
    let steam_roots = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in &steam_roots {
        libraries.push(root.clone());
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            libraries.extend(steam_library_paths(&vdf));
        }
    }
    for lib in libraries {
        out.push(lib.join("steamapps/compatdata/8500/pfx/drive_c/CCP/EVE"));
    }
    out.push(home.join(".wine/drive_c/CCP/EVE"));

    let mut seen = Vec::new();
    out.retain(|d| {
        let key = std::fs::canonicalize(d).unwrap_or_else(|_| d.clone());
        let keep = d.is_dir() && !seen.contains(&key);
        seen.push(key);
        keep
    });
    out
}

/// `"path"  "/mnt/games/SteamLibrary"` entries from libraryfolders.vdf.
fn steam_library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
            if parts.next()? != "path" {
                return None;
            }
            Some(PathBuf::from(parts.next()?.replace("\\\\", "\\")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_eve_fonts_in_resfileindex() {
        let index = "res:/ui/fonts/evesansneue-bold.otf,bc/bcf1_4bff,4bff,1,2\n\
                     res:/ui/fonts/evesansneue-regular.otf,78/7875_fa68,fa68,1,2\n\
                     res:/ui/texture/foo.dds,aa/aa_bb,bb,1,2\n";
        assert_eq!(
            find_eve_font_in_index(index, "evesansneue-regular"),
            Some("78/7875_fa68")
        );
        assert_eq!(
            find_eve_font_in_index(index, "evesansneue-bold.otf"),
            Some("bc/bcf1_4bff")
        );
        assert_eq!(find_eve_font_in_index(index, "foo"), None);
    }

    #[test]
    fn parses_steam_library_folders() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"/home/u/.local/share/Steam"
		"label"		""
	}
	"1"
	{
		"path"		"/mnt/games/SteamLibrary"
	}
}"#;
        assert_eq!(
            steam_library_paths(vdf),
            vec![
                PathBuf::from("/home/u/.local/share/Steam"),
                PathBuf::from("/mnt/games/SteamLibrary")
            ]
        );
    }
}
