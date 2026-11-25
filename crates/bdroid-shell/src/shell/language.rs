// SPDX-License-Identifier: GPL-3.0-or-later
//! The shared UI language lives in `config.toml`; the launcher and the CLI
//! write it, every shell window follows the file.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use bdroid_core::Language;

use super::reload::metadata;

/// Same cadence as the keymap reload: responsive, but the file is only read
/// when its mtime or length changed.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub(crate) struct LanguageWatch {
    path: PathBuf,
    language: Language,
    stamp: (Option<SystemTime>, u64),
    last_check: Option<Instant>,
}

impl LanguageWatch {
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        let path = path.unwrap_or_else(bdroid_core::config_path);
        let language = read(&path).resolved();
        let stamp = metadata(&path);
        Self {
            path,
            language,
            stamp,
            last_check: None,
        }
    }

    pub(crate) fn language(&self) -> Language {
        self.language
    }

    /// Return the resolved language once after the file changed.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<Language> {
        if self
            .last_check
            .is_some_and(|last| now.saturating_duration_since(last) < POLL_INTERVAL)
        {
            return None;
        }
        self.last_check = Some(now);
        let stamp = metadata(&self.path);
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        let language = read(&self.path).resolved();
        if language == self.language {
            return None;
        }
        self.language = language;
        Some(language)
    }
}

fn read(path: &Path) -> Language {
    match bdroid_core::load_user_config(path) {
        Ok(config) => config.language,
        Err(error) => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "cannot read the shared UI language"
            );
            Language::System
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "bdroid-language-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write(path: &Path, language: &str) {
        std::fs::write(
            path,
            format!("schema_version = 1\nlanguage = \"{language}\"\n"),
        )
        .unwrap();
    }

    #[test]
    fn reports_an_explicit_language_once_after_the_file_changes() {
        let dir = temp_dir();
        let path = dir.join("config.toml");
        write(&path, "en");
        let mut watch = LanguageWatch::new(Some(path.clone()));
        assert_eq!(watch.language(), Language::En);
        let start = Instant::now();
        assert_eq!(watch.poll(start), None);

        write(&path, "ru");
        assert_eq!(
            watch.poll(start + Duration::from_millis(500)),
            Some(Language::Ru)
        );
        assert_eq!(watch.poll(start + Duration::from_secs(1)), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_resolves_the_system_language() {
        let watch = LanguageWatch::new(Some(PathBuf::from("/nonexistent/config.toml")));
        assert_eq!(watch.language(), Language::System.resolved());
    }
}
