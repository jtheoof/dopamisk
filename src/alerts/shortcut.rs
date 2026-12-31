//! The shortcut that switches all In-Game Threat alerts, as the bell on their
//! header in Your Alerts does.

use super::kind::Kind;
use super::rules::AlertSettings;
use crate::config::Config;
use crate::notify::{self, Urgency};
use crate::panel::store::Store;
use crate::panel_bridge::{self, UiRequest};
use std::sync::{Mutex, PoisonError};

/// What goes quiet, in the shortcut's settings as well.
pub const THREATS: &str =
    "tackled, attacked, decloaked, in combat, a hostile in Local, or anything new on the overview";

/// Switch them off, or on again, and say so in a notification.
pub fn toggle_threats() {
    if panel_bridge::request(UiRequest::ToggleThreats) {
        return;
    }
    // A daemon without a panel: not while whoever pressed it waits, nor two
    // at once.
    std::thread::spawn(|| {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        switch_file();
    });
}

/// Switch them in config.toml.
fn switch_file() {
    let switched = Config::load().map_err(|e| format!("{e:#}")).and_then(|c| {
        let mut store = Store::open(c);
        if let Some(on) = flip(&store.config().alerts) {
            store.edit(move |c| c.alerts.switch_kind(Kind::Threat, on));
        }
        store.flush()?;
        if let Some(scanner) = crate::local_scan::shared() {
            scanner.set_alerts(&store.config().alerts, false);
        }
        Ok(())
    });
    if let Err(e) = switched {
        eprintln!("Couldn't switch the In-Game Threat alerts: {e}");
    }
}

/// Whether they're to be on now, said in a notification. `None` without any.
pub fn flip(alerts: &AlertSettings) -> Option<bool> {
    let to = turned(alerts);
    let (title, body) = says(to);
    println!("Shortcut: {title}");
    notify::send(title, &body, Urgency::Normal);
    to
}

fn turned(alerts: &AlertSettings) -> Option<bool> {
    let some = alerts.tackled.is_there()
        || (alerts.rules.iter()).any(|rule| Kind::of(&rule.when) == Kind::Threat);
    some.then(|| !alerts.is_kind_on(Kind::Threat))
}

fn says(on: Option<bool>) -> (&'static str, String) {
    match on {
        Some(false) => (
            "In-Game Threat alerts are off",
            format!("No alerts for: {THREATS}. Press the shortcut again to turn them on."),
        ),
        Some(true) => (
            "In-Game Threat alerts are on",
            "Those you turned off yourself stay off.".into(),
        ),
        None => (
            "No In-Game Threat alerts",
            "There are none to turn off. Make one in Settings > Alerts.".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{BuiltIn, Chat, Rule, Threat, When};

    #[test]
    fn the_shortcut_switches_threats_if_there_are_any() {
        let mut alerts = AlertSettings::default();
        // Tackled is there from the start.
        assert_eq!(turned(&alerts), Some(false));
        alerts.switch_kind(Kind::Threat, false);
        assert_eq!(turned(&alerts), Some(true));
        alerts.tackled.remove();
        let chat = When::Chat(Chat::default());
        alerts.rules = vec![Rule::new(chat, BuiltIn::Ping)];
        assert_eq!(turned(&alerts), None);
        // One that's off by itself is still one.
        let mut threat = Rule::new(When::Threat(Threat::default()), BuiltIn::Alarm);
        threat.enabled = false;
        alerts.rules.push(threat);
        assert_eq!(turned(&alerts), Some(true));
    }
}
