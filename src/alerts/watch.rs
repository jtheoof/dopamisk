//! Follows the game logs and the chat on a thread of its own, while a
//! rule or the hold reminder needs them. Intel has its own follower (`crate::intel::follow`),
//! which waits for the network to tell pilots from other words: what's
//! said here can't wait.

use super::game_log::{GameLogs, Happened};
use super::overviews::Overviews;
use super::rules::{AlertSettings, When};
use crate::eve_settings::layout::Layout;
use crate::intel::chat_log::{ChatLogs, Message};
use crate::intel::positions::now;
use crate::local_scan::systems::SystemTracker;
use crate::mining::log::Mined;
use crate::mining::settings::MiningSettings;
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often to look at the logs: being attacked is told at once.
const POLL: Duration = Duration::from_millis(250);
/// How often to see whether a rule needs them, when none does.
const IDLE: Duration = Duration::from_secs(1);
/// How often to look for EVE's logs where there were none.
const RETRY: Duration = Duration::from_secs(10);

/// What to follow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    pub game: bool,
    pub chat: bool,
    pub eve_settings_dir: Option<PathBuf>,
}

impl Wanted {
    pub fn by(
        settings: &AlertSettings,
        mining: &MiningSettings,
        // The Mining window is open.
        mines: bool,
        eve_settings_dir: Option<PathBuf>,
    ) -> Self {
        let any = |of: fn(&When) -> bool| settings.active().any(|r| of(&r.when));
        Wanted {
            game: any(|w| w.happens().is_some())
                || settings.tackled.on
                || mining.needs_game_logs()
                || mines,
            chat: any(|w| matches!(w, When::Chat(_))),
            eve_settings_dir,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    Happened(Happened),
    Mined(Mined),
    /// What was mined before it was followed: no news, but part of the sum.
    Earlier(Vec<Mined>),
    Said(Message),
}

/// Start following. `wanted` may change at any time; the thread ends once
/// nobody receives.
pub fn start(wanted: Arc<Mutex<Wanted>>) -> UnboundedReceiver<Vec<News>> {
    let (send, receive) = unbounded();
    let spawned = std::thread::Builder::new()
        .name("alerts".into())
        .spawn(move || run(&wanted, &send));
    if let Err(e) = spawned {
        eprintln!("Alerts: couldn't start: {e}");
    }
    receive
}

fn run(wanted: &Mutex<Wanted>, send: &UnboundedSender<Vec<News>>) {
    let overviews = Overviews::load(&crate::paths::log_dir().join("overviews-shown.json"));
    let new = || Follower {
        overviews: overviews.clone(),
        ..Follower::default()
    };
    let mut follower = new();
    let mut dirs: Option<(Option<PathBuf>, PathBuf)> = None;
    while !send.is_closed() {
        let wanted = wanted.lock().map(|w| w.clone()).unwrap_or_default();
        if !wanted.game && !wanted.chat {
            follower = new();
            std::thread::sleep(IDLE);
            continue;
        }
        if dirs
            .as_ref()
            .is_none_or(|(of, _)| *of != wanted.eve_settings_dir)
        {
            follower = new();
            match Layout::discover(wanted.eve_settings_dir.as_deref()) {
                Ok(layout) => dirs = Some((wanted.eve_settings_dir.clone(), layout.logs)),
                Err(_) => {
                    dirs = None;
                    std::thread::sleep(RETRY);
                    continue;
                }
            }
        }
        if let Some((_, logs)) = &dirs {
            let news = follower.poll(&wanted, logs, now());
            if !news.is_empty() && send.unbounded_send(news).is_err() {
                return;
            }
        }
        std::thread::sleep(POLL);
    }
}

/// Logs followed since a rule needs them: what they had before is no
/// news.
#[derive(Default)]
struct Follower {
    game: Option<GameLogs>,
    chat: Option<ChatLogs>,
    overviews: Overviews,
}

impl Follower {
    fn poll(&mut self, wanted: &Wanted, logs: &std::path::Path, now: i64) -> Vec<News> {
        let mut news = Vec::new();
        if wanted.game {
            let new = || GameLogs::new(logs.to_path_buf(), self.overviews.clone());
            let gained = self.game.get_or_insert_with(new).poll();
            if !gained.earlier.is_empty() {
                news.push(News::Earlier(gained.earlier));
            }
            news.extend(gained.happened.into_iter().map(News::Happened));
            news.extend(gained.mined.into_iter().map(News::Mined));
        } else {
            self.game = None;
        }
        if wanted.chat {
            match &mut self.chat {
                Some(chat) => news.extend(chat.poll(now - 600, now).into_iter().map(News::Said)),
                none => {
                    let mut chat = ChatLogs::new(SystemTracker::chatlogs_dir(logs));
                    chat.poll(now, now);
                    *none = Some(chat);
                }
            }
        } else {
            self.chat = None;
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::rules::{BuiltIn, Chat, Game, Happening, Rule};
    use crate::mining::reminder::When as Remind;
    use std::io::Write;

    #[test]
    fn only_what_a_rule_needs() {
        let mut settings = AlertSettings::default();
        let mut mining = MiningSettings::default();
        // Its own is on from the start.
        assert!(Wanted::by(&settings, &mining, false, None).game);
        settings.tackled.on = false;
        assert_eq!(
            Wanted::by(&settings, &mining, false, None),
            Wanted::default()
        );
        let chat = When::Chat(Chat::default());
        settings.rules = vec![
            Rule::new(chat, BuiltIn::Ping),
            Rule::new(
                When::Game(Game {
                    of: vec![Happening::Attacked],
                    ..Default::default()
                }),
                BuiltIn::Ping,
            ),
        ];
        settings.rules[0].enabled = false;
        let wanted = Wanted::by(&settings, &mining, false, None);
        assert!(wanted.game && !wanted.chat);
        // The hold reminder does too, without any rule.
        settings.rules.clear();
        mining.hold_reminder.when = Remind::NearlyFull;
        let wanted = Wanted::by(&settings, &mining, false, None);
        assert!(wanted.game && !wanted.chat);
    }

    #[test]
    fn says_what_comes_after_the_rule() {
        let root = crate::test_dir::TestDir::new();
        let (game, chat) = (root.join("Gamelogs"), root.join("Chatlogs"));
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&chat).unwrap();
        let add = |path: PathBuf, bytes: Vec<u8>| {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path);
            file.unwrap().write_all(&bytes).unwrap();
        };
        let hit = |text: &str| {
            let hit = "[ 2026.12.18 10:00:00 ] (combat) 84 from Guristas Arrogator - Hits\r\n";
            add(
                game.join("20261218_100000_1.txt"),
                format!("{text}{hit}").into_bytes(),
            );
        };
        let say = |text: &str| {
            let said = format!("{text}[ 2026.12.18 10:00:00 ] Ana > hi\r\n");
            let bytes = said.encode_utf16().flat_map(u16::to_le_bytes).collect();
            add(chat.join("Corp_20261218_100000_1.txt"), bytes);
        };
        hit("  Listener: Mia\r\n");
        say("  Channel Name: Corp\r\n  Listener: Mia\r\n");
        let wanted = Wanted {
            game: true,
            chat: true,
            eve_settings_dir: None,
        };
        // 2026-12-18 10:00:10 UTC
        let now = 1_797_588_010;
        let mut follower = Follower::default();
        assert!(follower.poll(&wanted, &game, now).is_empty());
        hit("");
        say("");
        let news = follower.poll(&wanted, &game, now);
        assert!(matches!(&news[0], News::Happened(h) if h.character == "Mia"));
        assert!(matches!(&news[1], News::Said(m) if m.author == "Ana"));
        assert_eq!(news.len(), 2);
        assert!(follower.poll(&wanted, &game, now).is_empty());
    }
}
