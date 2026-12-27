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
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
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

/// Show a notification titled `summary` with `body` under it, both as
/// they are: what's in them may come from strangers (chat messages).
#[cfg(unix)]
pub fn send(summary: &str, body: &str, urgency: Urgency) {
    with_icon("dopamisk", summary, body, urgency);
}

/// The same for good news, with a green check for its icon: at a glance, it
/// isn't another threat.
#[cfg(unix)]
pub fn send_good(summary: &str, body: &str, urgency: Urgency) {
    let icon = clear_icon().and_then(|path| path.into_os_string().into_string().ok());
    let icon = icon.as_deref().unwrap_or("dopamisk");
    with_icon(icon, summary, body, urgency);
}

/// The check as a file, which is how a daemon takes a picture of ours that
/// no package installs. From `assets/icon-clear.svg`, as `build.rs` says of
/// the logo, at 96 px.
#[cfg(unix)]
fn clear_icon() -> Option<std::path::PathBuf> {
    const CHECK: &[u8] = include_bytes!("../assets/icon-clear.png");
    if cfg!(test) {
        return None;
    }
    let dir = dirs::cache_dir()?.join("dopamisk");
    let path = dir.join("icon-clear.png");
    if std::fs::read(&path).is_ok_and(|there| there == CHECK) {
        return Some(path);
    }
    let write = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, CHECK));
    write.ok().map(|()| path)
}

#[cfg(unix)]
fn with_icon(icon: &str, summary: &str, body: &str, urgency: Urgency) {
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
        &format!("--icon={icon}"),
        "--hint=string:desktop-entry:dopamisk",
        urgency,
        // What follows is never an option, even with a dash first.
        "--",
        &summary.replace('\0', ""),
        &plain(body),
    ]);
    let run = move || {
        if let Err(e) = cmd.status() {
            eprintln!("Could not run notify-send: {e}");
        }
    };
    if let Err(e) = std::thread::Builder::new().spawn(run) {
        eprintln!("Could not run notify-send: {e}");
    }
}

/// `body` for notify-send to show as it is: daemons read markup in it,
/// and notify-send itself escapes such as `\n`.
#[cfg_attr(not(unix), allow(dead_code))]
fn plain(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for c in body.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\\' => out.push_str("\\\\"),
            // An argument can't hold one: nothing would be sent.
            '\0' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(not(unix))]
pub fn send(summary: &str, body: &str, urgency: Urgency) {
    let _ = (summary, body, urgency);
}

#[cfg(not(unix))]
pub fn send_good(summary: &str, body: &str, urgency: Urgency) {
    send(summary, body, urgency);
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn a_body_is_shown_as_it_is() {
        assert_eq!(plain("3 threats in HED-GP"), "3 threats in HED-GP");
        assert_eq!(
            plain("<a href=\"x\">R&D</a>"),
            "&lt;a href=\"x\"&gt;R&amp;D&lt;/a&gt;"
        );
        assert_eq!(plain(r"a\nb"), r"a\\nb");
        assert_eq!(plain("a\0b"), "ab");
    }
}
