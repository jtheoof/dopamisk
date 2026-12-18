//! Desktop notifications.
//!
//! Linux sends them with `notify-send` (libnotify), which talks to
//! whatever notification daemon the session runs (mako, dunst, swaync,
//! KDE, GNOME...). They carry the icon the package installs (hicolor
//! `dopamisk`) and the desktop entry, so daemons show them as
//! Dopamisk's. Sending is best effort and never blocks the caller.
//!
//! Windows has no notifications yet: `send` does nothing there.

/// How urgent a notification is: `notify-send --urgency`. Daemons
/// usually keep critical ones on screen until they are dismissed, close
/// the others after a few seconds, and let only critical ones through Do
/// Not Disturb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    Normal,
    #[default]
    Critical,
}

impl Urgency {
    pub const ALL: [Urgency; 3] = [Urgency::Low, Urgency::Normal, Urgency::Critical];
}

impl std::fmt::Display for Urgency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Urgency::Low => "Low",
            Urgency::Normal => "Normal",
            Urgency::Critical => "Critical",
        })
    }
}

/// Show a notification titled `summary` with `body` under it.
#[cfg(unix)]
pub fn send(summary: &str, body: &str, urgency: Urgency) {
    // Not from a unit test: it would pop up on the developer's desktop.
    if cfg!(test) {
        return;
    }
    let urgency = match urgency {
        Urgency::Low => "--urgency=low",
        Urgency::Normal => "--urgency=normal",
        Urgency::Critical => "--urgency=critical",
    };
    let mut cmd = std::process::Command::new("notify-send");
    cmd.args([
        "--app-name=Dopamisk",
        "--icon=dopamisk",
        "--hint=string:desktop-entry:dopamisk",
        urgency,
        summary,
        body,
    ]);
    std::thread::spawn(move || {
        if let Err(e) = cmd.status() {
            eprintln!("Could not run notify-send: {e}");
        }
    });
}

#[cfg(not(unix))]
pub fn send(summary: &str, body: &str, urgency: Urgency) {
    let _ = (summary, body, urgency);
}
