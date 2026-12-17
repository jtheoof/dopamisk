//! EVE's own fonts, found in the local EVE install's resource cache.
//!
//! The game keeps its files under `ResFiles/` with hashed names, and
//! `tq/resfileindex.txt` maps each `res:/` path to one of them. Fonts
//! can't be bundled with Dopamisk, so they are looked up there at run
//! time: `eve:<font>` in `preview_font` on Linux, and the region map's
//! EVE Sans Neue.

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

/// Look `name` up in each candidate EVE install's resource index and
/// return the cached file. `name` is the file name under `res:/ui/fonts/`,
/// with or without extension (`evesansneue-regular`).
pub fn resolve(name: &str) -> Result<PathBuf> {
    let name = name.to_ascii_lowercase();
    let dirs = eve_install_dirs();
    if dirs.is_empty() {
        bail!("no EVE install found (set DOPAMISK_EVE_DIR to the folder holding ResFiles)");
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

/// Candidate EVE shared caches (the folders holding `ResFiles/` and
/// `tq/`): `DOPAMISK_EVE_DIR`, then where the launcher says it put the
/// cache, then the usual places. On Linux those are in Steam's Proton
/// prefix for EVE (app 8500) in every Steam library, and a plain Wine
/// prefix; on Windows, the launcher's defaults and Steam.
fn eve_install_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("DOPAMISK_EVE_DIR") {
        out.push(PathBuf::from(dir));
    }
    let home = dirs::home_dir().unwrap_or_default();

    #[cfg(unix)]
    {
        let steam_roots = [
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ];
        let libraries = steam_libraries(&steam_roots);
        let mut drives: Vec<PathBuf> = libraries
            .iter()
            .map(|lib| lib.join("steamapps/compatdata/8500/pfx/drive_c"))
            .collect();
        drives.push(home.join(".wine/drive_c"));
        // Lutris' default prefix.
        drives.push(home.join("Games/eve-online/drive_c"));
        for drive in &drives {
            for user in ["steamuser", whoami().as_str()] {
                let launcher = drive
                    .join("users")
                    .join(user)
                    .join("AppData/Roaming/EVE Online");
                out.extend(launcher_caches(&launcher, Some(drive)));
            }
        }
        for drive in &drives {
            out.push(drive.join("CCP/EVE"));
            out.push(drive.join("CCP/EVE/SharedCache"));
            out.push(drive.join("CCP/EVE Online"));
            out.push(drive.join("EVE/SharedCache"));
            out.push(drive.join("Program Files/CCP/EVE/SharedCache"));
            out.push(drive.join("Program Files (x86)/CCP/EVE/SharedCache"));
        }
        for lib in &libraries {
            out.push(lib.join("steamapps/common/Eve Online/SharedCache"));
        }
    }

    #[cfg(windows)]
    {
        if let Some(roaming) = dirs::config_dir() {
            out.extend(launcher_caches(&roaming.join("EVE Online"), None));
        }
        let drive = PathBuf::from("C:\\");
        out.push(drive.join("EVE\\SharedCache"));
        out.push(drive.join("CCP\\EVE"));
        out.push(drive.join("CCP\\EVE\\SharedCache"));
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(dir) = std::env::var_os(var).map(PathBuf::from) {
                out.push(dir.join("CCP\\EVE\\SharedCache"));
            }
        }
        out.push(home.join("AppData\\Local\\CCP\\EVE\\SharedCache"));
        let steam_roots: Vec<PathBuf> = ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(|var| std::env::var_os(var).map(|d| PathBuf::from(d).join("Steam")))
            .collect();
        for lib in steam_libraries(&steam_roots) {
            out.push(lib.join("steamapps\\common\\Eve Online\\SharedCache"));
            out.push(lib.join("steamapps\\common\\Eve Online"));
        }
    }

    let mut seen = Vec::new();
    out.retain(|d| {
        let key = std::fs::canonicalize(d).unwrap_or_else(|_| d.clone());
        let keep = d.join("ResFiles").is_dir() && !seen.contains(&key);
        seen.push(key);
        keep
    });
    out
}

#[cfg(unix)]
fn whoami() -> String {
    std::env::var("USER").unwrap_or_default()
}

/// Each Steam root and the libraries its `libraryfolders.vdf` lists.
fn steam_libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in roots {
        libraries.push(root.clone());
        if let Ok(vdf) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            libraries.extend(steam_library_paths(&vdf));
        }
    }
    libraries
}

/// The shared caches the EVE launcher records in its
/// `launcher-data.json`. Under Wine, `wine_drive` is the prefix's
/// `drive_c`, to turn the launcher's Windows paths into ours.
fn launcher_caches(launcher_dir: &Path, wine_drive: Option<&Path>) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(launcher_dir.join("launcher-data.json")) else {
        return Vec::new();
    };
    launcher_cache_paths(&text)
        .into_iter()
        .filter_map(|path| match wine_drive {
            None => Some(PathBuf::from(path)),
            Some(drive) => wine_path(&path, drive),
        })
        .collect()
}

/// `state.shared-cache.eve-online.location.path` and
/// `state.settings.sharedCacheDirectory` from `launcher-data.json`.
fn launcher_cache_paths(json: &str) -> Vec<String> {
    let Ok(data) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let state = &data["state"];
    [
        &state["shared-cache"]["eve-online"]["location"]["path"],
        &state["settings"]["sharedCacheDirectory"],
    ]
    .into_iter()
    .filter_map(|v| v.as_str())
    .filter(|p| !p.trim().is_empty())
    .map(str::to_string)
    .collect()
}

/// `C:\EVE\SharedCache` inside a Wine prefix whose `drive_c` is
/// `drive`. Other drive letters go through the prefix's `dosdevices`.
fn wine_path(path: &str, drive: &Path) -> Option<PathBuf> {
    let bytes = path.as_bytes();
    if bytes.len() < 3 || bytes[1] != b':' || !matches!(bytes[2], b'\\' | b'/') {
        return None;
    }
    let letter = (bytes[0] as char).to_ascii_lowercase();
    let root = if letter == 'c' {
        drive.to_path_buf()
    } else {
        drive
            .parent()?
            .join("dosdevices")
            .join(format!("{letter}:"))
    };
    Some(root.join(path[3..].replace('\\', "/")))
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

    #[test]
    fn reads_the_launcher_cache_location() {
        let json = r#"{"state":{"shared-cache":{"eve-online":{"location":{"path":"D:\\EVE\\SharedCache"}}},
            "settings":{"sharedCacheDirectory":""}}}"#;
        assert_eq!(
            launcher_cache_paths(json),
            vec!["D:\\EVE\\SharedCache".to_string()]
        );
        assert!(launcher_cache_paths("not json").is_empty());
        assert!(launcher_cache_paths("{}").is_empty());
    }

    // Wine prefixes only exist on Unix; Windows paths also join drive
    // letters differently ("x".join("d:") is "d:" there).
    #[cfg(unix)]
    #[test]
    fn maps_windows_paths_into_a_wine_prefix() {
        let drive = Path::new("/p/pfx/drive_c");
        assert_eq!(
            wine_path("C:\\EVE\\SharedCache", drive),
            Some(PathBuf::from("/p/pfx/drive_c/EVE/SharedCache"))
        );
        assert_eq!(
            wine_path("d:/Games/EVE", drive),
            Some(PathBuf::from("/p/pfx/dosdevices/d:/Games/EVE"))
        );
        assert_eq!(wine_path("relative", drive), None);
    }
}
