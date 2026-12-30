//! On the first run there are no settings to read. Write the defaults
//! while opening the first window. Loading an existing or older file,
//! including any migration it needs, stays synchronous.

use std::io;
use std::path::Path;
use std::thread::{self, JoinHandle};

use apochromatic_store::settings::{LoadError, Settings};

#[derive(Default)]
pub(super) struct FirstSave(Option<JoinHandle<io::Result<()>>>);

impl FirstSave {
    pub(super) fn load(path: &Path, legacy: Option<&Path>) -> Result<(Settings, Self), LoadError> {
        if matches!(path.try_exists(), Ok(false))
            && legacy.is_none_or(|file| matches!(file.try_exists(), Ok(false)))
        {
            let defaults = Settings::default();
            let copy = defaults.clone();
            let target = path.to_owned();
            let started = thread::Builder::new()
                .name("first-settings".into())
                .spawn(move || {
                    copy.save_to(&target)?;
                    apochromatic::startup::mark("defaults written");
                    Ok(())
                });
            if let Ok(handle) = started {
                return Ok((defaults, Self(Some(handle))));
            }
        }
        // The ordinary load also creates the file if the thread could not start.
        Settings::load_or_create(path, legacy).map(|settings| (settings, Self::default()))
    }

    /// Wait before writing a newer setting or showing any error in Settings.
    pub(super) fn finish(&mut self) -> io::Result<()> {
        if let Some(handle) = self.0.take() {
            handle
                .join()
                .map_err(|_| io::Error::other("settings worker stopped"))??;
        }
        Ok(())
    }
}

impl Drop for FirstSave {
    fn drop(&mut self) {
        // Closing the last window immediately must still let the file sync.
        let _ = self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_right_away_leaves_a_complete_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (settings, first) = FirstSave::load(&path, Some(&dir.path().join("old"))).unwrap();
        assert_eq!(settings, Settings::default());
        drop(first);
        assert!(path.is_file());
        assert_eq!(Settings::load_from(&path).unwrap(), settings);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_change_on_first_open_wins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut settings, mut first) = FirstSave::load(&path, None).unwrap();
        settings.language = "he".into();
        first.finish().unwrap();
        settings.save_to(&path).unwrap();
        drop(first);
        let (loaded, next) = FirstSave::load(&path, None).unwrap();
        assert_eq!(loaded, settings);
        assert!(next.0.is_none());
    }

    #[test]
    fn migrations_still_finish_before_the_window_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let legacy = dir.path().join("old");
        std::fs::write(&legacy, "language = 'he'").unwrap();
        let (loaded, first) = FirstSave::load(&path, Some(&legacy)).unwrap();
        assert_eq!(loaded.language, "he");
        assert!(first.0.is_none());
        assert_eq!(Settings::load_from(&path).unwrap(), loaded);
        std::fs::write(&path, "language = 'ar'").unwrap();
        let (loaded, next) = FirstSave::load(&path, Some(&legacy)).unwrap();
        assert_eq!(loaded.language, "ar");
        assert!(next.0.is_none());
        assert!(std::fs::read_to_string(path).unwrap().contains("bookmarks"));
    }

    #[test]
    fn an_invalid_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "broken = ").unwrap();
        assert!(matches!(
            FirstSave::load(&path, None),
            Err(LoadError::Parse(_))
        ));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken = ");
    }
}
