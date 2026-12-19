//! Whether the game has the focus, and giving it back when the scanner's
//! window takes it by opening: the keys the player presses next are meant
//! for their ship.

use crate::window_manager::WindowManager;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// How long a window that opens may take to get the focus.
const TRIES: usize = 20;
const NAP: Duration = Duration::from_millis(50);

/// Through a window manager of its own, made when first asked.
#[derive(Clone, Default)]
pub struct Game(Arc<OnceLock<Option<Arc<dyn WindowManager>>>>);

impl Game {
    fn manager(&self) -> Option<&dyn WindowManager> {
        let manager = self.0.get_or_init(|| crate::create_window_manager().ok());
        manager.as_deref()
    }

    /// The EVE client that has the focus.
    pub fn focused(&self) -> Option<u32> {
        focused(self.manager()?)
    }

    /// The character in `client`. Not for the UI thread.
    pub fn character(&self, client: u32) -> Option<String> {
        let clients = self.manager()?.get_eve_windows().ok()?;
        let client = clients.into_iter().find(|c| c.id == client)?;
        let name = client.title.trim_start_matches("EVE - ").trim();
        (!name.is_empty()).then(|| name.to_string())
    }

    /// Give `client` the focus back if it loses it in the next second.
    /// Not for the UI thread.
    pub fn keep_focus(&self, client: u32) {
        if let Some(manager) = self.manager() {
            keep_focus(manager, client, NAP);
        }
    }
}

fn focused(manager: &dyn WindowManager) -> Option<u32> {
    let active = manager.get_active_window().ok()?;
    let clients = manager.get_eve_windows().ok()?;
    clients.iter().any(|c| c.id == active).then_some(active)
}

fn keep_focus(manager: &dyn WindowManager, client: u32, nap: Duration) {
    for _ in 0..TRIES {
        std::thread::sleep(nap);
        // No window at all, as some say of one that isn't X11's, isn't
        // the client either.
        if manager.get_active_window().ok() != Some(client) {
            if let Err(e) = manager.activate_window(client) {
                eprintln!("Scanner: couldn't give EVE the focus back: {e:#}");
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::window_manager::EveWindow;
    use anyhow::Result;
    use std::sync::Mutex;

    /// Says these windows have the focus, one after the other.
    struct Desktop {
        focus: Mutex<Vec<u32>>,
        activated: Mutex<Vec<u32>>,
    }

    impl WindowManager for Desktop {
        fn get_eve_windows(&self) -> Result<Vec<EveWindow>> {
            Ok(vec![EveWindow {
                id: 7,
                title: "Ana Prime".into(),
            }])
        }
        fn activate_window(&self, id: u32) -> Result<()> {
            self.activated.lock().unwrap().push(id);
            Ok(())
        }
        fn stack_windows(&self, _: &[EveWindow], _: &Config) -> Result<()> {
            Ok(())
        }
        fn get_active_window(&self) -> Result<u32> {
            let mut focus = self.focus.lock().unwrap();
            Ok(if focus.len() > 1 {
                focus.remove(0)
            } else {
                focus[0]
            })
        }
        fn minimize_window(&self, _: u32) -> Result<()> {
            Ok(())
        }
        fn restore_window(&self, _: u32) -> Result<()> {
            Ok(())
        }
    }

    fn desktop(focus: &[u32]) -> Desktop {
        Desktop {
            focus: Mutex::new(focus.to_vec()),
            activated: Mutex::default(),
        }
    }

    #[test]
    fn only_a_client_is_the_game() {
        assert_eq!(focused(&desktop(&[7])), Some(7));
        assert_eq!(focused(&desktop(&[8])), None);
    }

    #[test]
    fn gives_the_focus_back_once() {
        let taken = desktop(&[7, 7, 8]);
        keep_focus(&taken, 7, Duration::ZERO);
        assert_eq!(*taken.activated.lock().unwrap(), [7]);
        let kept = desktop(&[7]);
        keep_focus(&kept, 7, Duration::ZERO);
        assert!(kept.activated.lock().unwrap().is_empty());
    }
}
