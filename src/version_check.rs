use anyhow::{Context, Result};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::Duration;

/// Set by build.rs: the release tag's version, not Cargo.toml's.
pub const CURRENT_VERSION: &str = env!("DOPAMISK_VERSION");
const GITHUB_API_URL: &str = "https://api.github.com/repos/jtheoof/dopamisk/releases/latest";
const TIMEOUT_SECS: u64 = 5;

/// Three-state update status. `None`-wrapped at the cache layer to
/// represent the additional "haven't checked yet / check failed" case;
/// the UI renders nothing in that situation, "LATEST VERSION" for
/// `UpToDate`, and "NEW VERSION AVAILABLE" for `Outdated`.
#[derive(Clone, Debug)]
pub enum UpdateStatus {
    UpToDate,
    Outdated { version: String, url: String },
}

/// Whether checking is on, and what the last check found.
#[derive(Debug, Default)]
struct Checks {
    /// Unset until somebody says.
    on: Option<bool>,
    /// Counts the times it was turned on or off: an answer to a check from
    /// before the last one is dropped.
    round: u64,
    status: Option<UpdateStatus>,
}

impl Checks {
    /// Turn it on or off. The round to check for, if one is due.
    fn turn(&mut self, on: bool) -> Option<u64> {
        if self.on == Some(on) {
            return None;
        }
        self.on = Some(on);
        self.round += 1;
        self.status = None;
        on.then_some(self.round)
    }

    fn found(&mut self, round: u64, status: UpdateStatus) {
        if self.round == round {
            self.status = Some(status);
        }
    }
}

static CHECKS: Mutex<Checks> = Mutex::new(Checks {
    on: None,
    round: 0,
    status: None,
});

/// At startup: with `on` (`check_for_new_versions`), ask GitHub on a
/// background thread. Without it, nothing is asked.
pub fn start(on: bool) {
    if let Some(round) = CHECKS.lock().unwrap().turn(on) {
        spawn_check(round);
    }
}

/// Follow the setting while Dopamisk runs: turned on, it checks at once.
/// Turned off, what was found is forgotten. Does nothing before [`start`],
/// so a window alone (`dopamisk panel`) never checks.
pub fn follow(on: bool) {
    let mut checks = CHECKS.lock().unwrap();
    if checks.on.is_none() {
        return;
    }
    if let Some(round) = checks.turn(on) {
        spawn_check(round);
    }
}

fn spawn_check(round: u64) {
    std::thread::spawn(move || {
        if let Ok(status) = fetch_status() {
            CHECKS.lock().unwrap().found(round, status);
        }
    });
}

/// What the last check found. `None` means "off", "haven't checked yet"
/// or "check failed" — render nothing. `Some(UpToDate)` → green
/// "LATEST VERSION". `Some(Outdated { url, .. })` → red link to the
/// new release.
pub fn get_update_status() -> Option<UpdateStatus> {
    CHECKS.lock().unwrap().status.clone()
}

/// Hits the GitHub API and returns whichever update status applies.
/// Errors (network down, parse failure, etc.) bubble up so the caller
/// can decide whether to surface them or stay silent.
fn fetch_status() -> Result<UpdateStatus> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .user_agent("dopamisk")
        .build()
        .context("Failed to build HTTP client")?;

    let response = client
        .get(GITHUB_API_URL)
        .send()
        .context("Failed to fetch latest release from GitHub")?;

    if !response.status().is_success() {
        anyhow::bail!("GitHub API returned {}", response.status());
    }

    let release: GithubRelease = response
        .json()
        .context("Failed to parse GitHub API response")?;
    let latest = release.tag_name.trim_start_matches('v').to_string();

    if is_newer_version(&latest, CURRENT_VERSION)? {
        Ok(UpdateStatus::Outdated {
            version: latest,
            url: release.html_url,
        })
    } else {
        Ok(UpdateStatus::UpToDate)
    }
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
}

/// Compares two semantic versions (e.g., "0.2.1" vs "0.2.0")
/// Returns true if `latest` is newer than `current`
fn is_newer_version(latest: &str, current: &str) -> Result<bool> {
    let latest_parts = parse_version(latest)?;
    let current_parts = parse_version(current)?;

    Ok(latest_parts > current_parts)
}

/// Parses a version string like "0.2.1" into (major, minor, patch)
fn parse_version(version: &str) -> Result<(u32, u32, u32)> {
    let parts: Vec<&str> = version.split('.').collect();

    if parts.len() != 3 {
        anyhow::bail!("Invalid version format: {}", version);
    }

    let major = parts[0]
        .parse::<u32>()
        .context("Failed to parse major version")?;
    let minor = parts[1]
        .parse::<u32>()
        .context("Failed to parse minor version")?;
    let patch = parts[2]
        .parse::<u32>()
        .context("Failed to parse patch version")?;

    Ok((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_when_it_is_off() {
        let mut checks = Checks::default();
        assert_eq!(checks.turn(false), None);
        assert_eq!(checks.turn(false), None);
        // Turned on later, it asks once.
        let round = checks.turn(true);
        assert!(round.is_some());
        assert_eq!(checks.turn(true), None);
    }

    #[test]
    fn turned_off_it_forgets_and_drops_a_late_answer() {
        let mut checks = Checks::default();
        let round = checks.turn(true).unwrap();
        checks.found(round, UpdateStatus::UpToDate);
        assert!(checks.status.is_some());
        assert_eq!(checks.turn(false), None);
        assert!(checks.status.is_none());
        checks.found(round, UpdateStatus::UpToDate);
        assert!(checks.status.is_none());
    }

    #[test]
    fn test_parse_version() {
        assert_eq!(parse_version("0.2.1").unwrap(), (0, 2, 1));
        assert_eq!(parse_version("1.0.0").unwrap(), (1, 0, 0));
        assert_eq!(parse_version("10.20.30").unwrap(), (10, 20, 30));
    }

    #[test]
    fn test_is_newer_version() {
        assert!(is_newer_version("0.2.2", "0.2.1").unwrap());
        assert!(is_newer_version("0.3.0", "0.2.9").unwrap());
        assert!(is_newer_version("1.0.0", "0.9.9").unwrap());

        assert!(!is_newer_version("0.2.1", "0.2.1").unwrap());
        assert!(!is_newer_version("0.2.0", "0.2.1").unwrap());
        assert!(!is_newer_version("0.1.9", "0.2.0").unwrap());
    }
}
