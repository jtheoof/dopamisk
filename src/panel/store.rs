//! The config store every screen of the panel shares: `config.toml` and
//! `eve_accounts.toml`.
//!
//! The daemon hot-reloads `config.toml`, and other writers (a hand edit,
//! the toggle-previews hotkey through the panel, a second panel) can change
//! it at any time. So the store never writes its whole copy back: an edit
//! is a closure that changes one thing, applied at once to the copy the
//! screens read, and again, right before the write, to the file as it is
//! on disk then. Whatever else changed in the file meanwhile survives.
//!
//! Writes wait until edits stop for [`AUTOSAVE_DEBOUNCE`], so a
//! slider drag is one write. They're atomic: a
//! temporary file in the same folder, then a rename, so the daemon never
//! reads half a file. Writing waits for the disk, so it's a [`Save`] run
//! off the UI thread; only [`Store::flush`], for closing and quitting,
//! writes on the spot.
//!
//! No UI toolkit here: the gpui panel holds a `Store` in an entity (see
//! `super::app`) and calls [`Store::save_if_due`] and
//! [`Store::reload_if_changed`] on a timer.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::config::Config;
use crate::eve_settings::accounts::Accounts;

/// How long after the last edit the store writes.
pub const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(300);

type Edit = Box<dyn Fn(&mut Config) + Send>;

/// Pending edits being written, possibly on another thread: run it there,
/// then hand it to [`Store::finish_save`]. The store keeps a clone, to
/// wait for it or take the edits back when it has to write at once.
#[derive(Clone)]
pub struct Save(Arc<Mutex<SaveState>>);

struct SaveState {
    path: PathBuf,
    /// What to write the edits onto if there's no file.
    fallback: Config,
    /// The edits not written: all of them until it ran, and after it
    /// failed.
    edits: Vec<Edit>,
    /// The config as written and the file's modification time, or why it
    /// couldn't be.
    done: Option<Result<(Config, Option<SystemTime>), String>>,
}

impl Save {
    /// Write the edits, unless the store took them back.
    pub fn run(&self) {
        let mut s = self.state();
        if s.done.is_some() || s.edits.is_empty() {
            return;
        }
        let done =
            write_edits(&s.path, &s.fallback, &s.edits).map(|config| (config, modified(&s.path)));
        if done.is_ok() {
            s.edits.clear();
        }
        s.done = Some(done);
    }

    /// Its state, waiting for a write under way to end.
    fn state(&self) -> MutexGuard<'_, SaveState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Store {
    /// The folder holding `config.toml` and `eve_accounts.toml`.
    dir: PathBuf,
    /// What the screens read: the file as last read, plus pending edits.
    config: Config,
    /// Edits not written yet, in order.
    pending: Vec<Edit>,
    /// Earlier edits being written, until [`Store::finish_save`].
    saving: Option<Save>,
    last_edit: Option<Instant>,
    /// `config.toml`'s modification time when last read or written, to
    /// tell a change made by someone else.
    seen: Option<SystemTime>,
    /// Why the last write or read failed, for a screen to show.
    error: Option<String>,
}

impl Store {
    /// The store for Dopamisk's config folder, starting from `config` as
    /// loaded at start-up.
    pub fn open(config: Config) -> Store {
        Store::at(Config::config_dir(), config)
    }

    /// The store for the config files in `dir`.
    pub fn at(dir: PathBuf, config: Config) -> Store {
        let mut store = Store {
            dir,
            config,
            pending: Vec::new(),
            saving: None,
            last_edit: None,
            seen: None,
            error: None,
        };
        store.seen = modified(&store.config_path());
        store
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    pub fn accounts_path(&self) -> PathBuf {
        self.dir.join("eve_accounts.toml")
    }

    /// The config as the screens should show it.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Why the last read or write failed, if it did.
    #[allow(dead_code)] // For screens to show.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Change the config: now in memory, on disk once edits stop for
    /// [`AUTOSAVE_DEBOUNCE`]. `edit` must set only what changed (it runs
    /// again on the file as it is when written), so capture the new value,
    /// not a whole `Config`.
    pub fn edit(&mut self, edit: impl Fn(&mut Config) + Send + 'static) {
        edit(&mut self.config);
        self.pending.push(Box::new(edit));
        self.last_edit = Some(Instant::now());
    }

    /// Whether edits are waiting to be written, or being written.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_dirty(&self) -> bool {
        !self.pending.is_empty() || self.saving.is_some()
    }

    /// The write of the pending edits, if none came for
    /// [`AUTOSAVE_DEBOUNCE`] and the last write is over: run it off the UI
    /// thread, then call [`Store::finish_save`].
    pub fn save_if_due(&mut self, now: Instant) -> Option<Save> {
        let due = self
            .last_edit
            .is_some_and(|t| now.saturating_duration_since(t) >= AUTOSAVE_DEBOUNCE);
        if !due || self.pending.is_empty() || self.saving.is_some() {
            return None;
        }
        let save = self.start_save();
        self.saving = Some(save.clone());
        Some(save)
    }

    fn start_save(&mut self) -> Save {
        self.last_edit = None;
        Save(Arc::new(Mutex::new(SaveState {
            path: self.config_path(),
            fallback: self.config.clone(),
            edits: std::mem::take(&mut self.pending),
            done: None,
        })))
    }

    /// Take in what a save wrote, under the edits made since. Nothing to
    /// do if [`Store::flush`] already did.
    pub fn finish_save(&mut self, save: &Save) -> Result<(), String> {
        if !(self.saving.as_ref()).is_some_and(|s| Arc::ptr_eq(&s.0, &save.0)) {
            return Ok(());
        }
        self.saving = None;
        self.take_in(save)
    }

    fn take_in(&mut self, save: &Save) -> Result<(), String> {
        let mut s = save.state();
        // Not written (it failed, or never ran): pending again, first.
        let mut pending = std::mem::take(&mut s.edits);
        pending.append(&mut self.pending);
        self.pending = pending;
        match s.done.take() {
            Some(Ok((mut config, seen))) => {
                for edit in &self.pending {
                    edit(&mut config);
                }
                self.config = config;
                self.seen = seen;
                self.error = None;
                Ok(())
            }
            Some(Err(e)) => {
                eprintln!("Panel: couldn't save {}: {e}", s.path.display());
                // Try again after the next edit or the next tick.
                self.last_edit = Some(Instant::now());
                self.error = Some(e.clone());
                Err(e)
            }
            None => Ok(()),
        }
    }

    /// Write every edit now, on this thread: before closing or quitting.
    /// Waits for a save under way. If the file can't be read as a config
    /// (a hand edit half done), nothing is written and the edits stay
    /// pending.
    pub fn flush(&mut self) -> Result<(), String> {
        if let Some(save) = self.saving.take() {
            // One that failed is tried again below.
            let _ = self.take_in(&save);
        }
        if self.pending.is_empty() {
            return Ok(());
        }
        let save = self.start_save();
        save.run();
        self.take_in(&save)
    }

    /// Take in a change someone else made to `config.toml`, keeping the
    /// edits still pending. True if the config changed.
    pub fn reload_if_changed(&mut self) -> bool {
        if self.saving.is_some() {
            // The change may be our own: the save takes in anyone else's.
            return false;
        }
        let path = self.config_path();
        let now = modified(&path);
        if now == self.seen {
            return false;
        }
        match read(&path) {
            Ok(Some((mut config, _))) => {
                for edit in &self.pending {
                    edit(&mut config);
                }
                self.config = config;
                self.seen = now;
                self.error = None;
                true
            }
            // Gone, or not readable yet: keep what we have, and look again.
            Ok(None) => false,
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// The accounts as they are on disk now.
    pub fn accounts(&self) -> Result<Accounts, String> {
        Accounts::load_from(&self.accounts_path())
    }

    /// Change the accounts: read the file, apply `edit`, write it back
    /// atomically. Returns the accounts as written.
    pub fn edit_accounts(&mut self, edit: impl FnOnce(&mut Accounts)) -> Result<Accounts, String> {
        let path = self.accounts_path();
        let mut accounts = Accounts::load_from(&path)?;
        edit(&mut accounts);
        accounts.save_to(&path)?;
        Ok(accounts)
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The config in `path` and its text; `None` if there is no such file.
fn read(path: &Path) -> Result<Option<(Config, String)>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Config::parse(&text)
            .map(|c| Some((c, text)))
            .map_err(|e| format!("{e:#}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Read the config in `path`, apply `edits` to it and write it back
/// atomically; onto `fallback` if there is no file.
fn write_edits(path: &Path, fallback: &Config, edits: &[Edit]) -> Result<Config, String> {
    let (mut config, text) = match read(path)? {
        Some((config, text)) => (config, Some(text)),
        None => (fallback.clone(), None),
    };
    for edit in edits {
        edit(&mut config);
    }
    let new_text = toml::to_string_pretty(&config).map_err(|e| e.to_string())?;
    if text.as_deref() != Some(new_text.as_str()) {
        write_atomic(path, &new_text)?;
    }
    Ok(config)
}

/// Write `text` to `path` through a temporary file in the same folder, so
/// a reader sees the old file or the new one, never half of one. A link
/// (to a dotfiles repository, say) stays one: the file it leads to is
/// replaced, and keeps its permissions.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        if let Ok(old) = std::fs::metadata(path) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dopamisk-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn config() -> Config {
        Config::build_default(1920, 1080)
    }

    fn write(dir: &Path, config: &Config) {
        let text = toml::to_string_pretty(config).unwrap();
        std::fs::write(dir.join("config.toml"), text).unwrap();
    }

    fn on_disk(dir: &Path) -> Config {
        Config::parse(&std::fs::read_to_string(dir.join("config.toml")).unwrap()).unwrap()
    }

    /// Make the next write visibly newer, on file systems with coarse
    /// modification times.
    fn tick() {
        std::thread::sleep(Duration::from_millis(20));
    }

    #[test]
    fn an_edit_shows_at_once_and_is_written_on_flush() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.close_to_tray = true);
        assert!(store.config().close_to_tray);
        assert!(!on_disk(&dir).close_to_tray);
        store.flush().unwrap();
        assert!(on_disk(&dir).close_to_tray);
        assert!(!store.is_dirty());
    }

    #[test]
    fn a_write_keeps_what_someone_else_changed_meanwhile() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        // The daemon (or a hand edit) changes another setting.
        let mut theirs = config();
        theirs.show_previews = false;
        theirs.main_character = Some("Someone".into());
        tick();
        write(&dir, &theirs);
        store.flush().unwrap();
        let disk = on_disk(&dir);
        assert_eq!(disk.preview_width, 333);
        assert!(!disk.show_previews);
        assert_eq!(disk.main_character.as_deref(), Some("Someone"));
        assert!(!store.config().show_previews);
    }

    #[test]
    fn only_the_change_is_applied_not_the_whole_copy() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        let mut theirs = config();
        theirs.preview_height = 444;
        tick();
        write(&dir, &theirs);
        store.flush().unwrap();
        // The store's stale height (the default) didn't overwrite theirs.
        assert_eq!(on_disk(&dir).preview_height, 444);
    }

    #[test]
    fn a_change_on_disk_is_picked_up_with_pending_edits_on_top() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        assert!(!store.reload_if_changed());
        store.edit(|c| c.preview_width = 333);
        let mut theirs = config();
        theirs.preview_height = 444;
        tick();
        write(&dir, &theirs);
        assert!(store.reload_if_changed());
        assert_eq!(store.config().preview_height, 444);
        assert_eq!(store.config().preview_width, 333);
        assert!(store.is_dirty());
    }

    #[test]
    fn its_own_write_is_not_a_change_from_someone_else() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        store.flush().unwrap();
        assert!(!store.reload_if_changed());
    }

    #[test]
    fn a_broken_file_is_not_overwritten() {
        let dir = temp_dir();
        std::fs::write(dir.join("config.toml"), "preview_width = ").unwrap();
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        assert!(store.flush().is_err());
        assert!(store.error().is_some());
        assert!(store.is_dirty());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml")).unwrap(),
            "preview_width = "
        );
    }

    #[test]
    fn a_missing_file_is_written_from_the_copy() {
        let dir = temp_dir();
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.start_in_tray = true);
        store.flush().unwrap();
        assert!(on_disk(&dir).start_in_tray);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_config_stays_linked() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (dir, dotfiles) = (temp_dir(), temp_dir());
        write(&dotfiles, &config());
        let real = dotfiles.join("config.toml");
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, dir.join("config.toml")).unwrap();
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 444);
        store.flush().unwrap();
        assert!(dir.join("config.toml").is_symlink());
        assert_eq!(on_disk(&dotfiles).preview_width, 444);
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn writes_leave_no_temporary_file() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        store.flush().unwrap();
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["config.toml".to_string()]);
    }

    /// A store with an edit, and the save of it once it's due.
    fn saving(dir: &Path) -> (Store, Save) {
        write(dir, &config());
        let mut store = Store::at(dir.to_path_buf(), config());
        store.edit(|c| c.preview_width = 333);
        let save = store.save_if_due(Instant::now() + AUTOSAVE_DEBOUNCE);
        (store, save.expect("a save is due"))
    }

    #[test]
    fn a_save_waits_until_edits_stop() {
        let dir = temp_dir();
        write(&dir, &config());
        let mut store = Store::at(dir.clone(), config());
        store.edit(|c| c.preview_width = 333);
        let start = Instant::now();
        assert!(store.save_if_due(start).is_none());
        let due = start + AUTOSAVE_DEBOUNCE;
        let save = store.save_if_due(due).unwrap();
        // One at a time.
        assert!(store.save_if_due(due).is_none());
        std::thread::spawn({
            let save = save.clone();
            move || save.run()
        })
        .join()
        .unwrap();
        store.finish_save(&save).unwrap();
        assert_eq!(on_disk(&dir).preview_width, 333);
        assert!(!store.is_dirty());
        assert!(!store.reload_if_changed());
        assert!(store.save_if_due(due + AUTOSAVE_DEBOUNCE).is_none());
    }

    #[test]
    fn an_edit_made_during_a_save_survives_it() {
        let dir = temp_dir();
        let (mut store, save) = saving(&dir);
        store.edit(|c| c.preview_width = 444);
        save.run();
        store.finish_save(&save).unwrap();
        assert_eq!(store.config().preview_width, 444);
        assert_eq!(on_disk(&dir).preview_width, 333);
        assert!(store.is_dirty());
        store.flush().unwrap();
        assert_eq!(on_disk(&dir).preview_width, 444);
    }

    #[test]
    fn a_flush_writes_the_edits_of_a_save_that_has_not_run() {
        let dir = temp_dir();
        let (mut store, save) = saving(&dir);
        store.edit(|c| c.preview_height = 222);
        store.flush().unwrap();
        assert_eq!(on_disk(&dir).preview_width, 333);
        assert_eq!(on_disk(&dir).preview_height, 222);
        // Running it late writes nothing over a newer change.
        store.edit(|c| c.preview_width = 555);
        store.flush().unwrap();
        save.run();
        store.finish_save(&save).unwrap();
        assert_eq!(on_disk(&dir).preview_width, 555);
        assert_eq!(store.config().preview_width, 555);
    }

    #[test]
    fn a_failed_save_keeps_its_edits_before_newer_ones() {
        let dir = temp_dir();
        let (mut store, save) = saving(&dir);
        std::fs::write(dir.join("config.toml"), "preview_width = ").unwrap();
        store.edit(|c| c.preview_width = 444);
        save.run();
        assert!(store.finish_save(&save).is_err());
        assert!(store.error().is_some());
        write(&dir, &config());
        store.flush().unwrap();
        assert_eq!(on_disk(&dir).preview_width, 444);
        assert!(store.error().is_none());
    }

    #[test]
    fn accounts_are_edited_on_what_is_on_disk() {
        let dir = temp_dir();
        let mut store = Store::at(dir.clone(), config());
        let mut theirs = Accounts::default();
        theirs.add(1);
        theirs.save_to(&store.accounts_path()).unwrap();
        let written = store.edit_accounts(|a| a.add(2)).unwrap();
        assert_eq!(written.list.len(), 2);
        assert_eq!(store.accounts().unwrap().list.len(), 2);
    }
}
