// SPDX-License-Identifier: GPL-3.0-or-later
//! Resolve and poll the keymap profile so edits and foreground-app changes apply
//! without restarting the shell.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use bdroid_core::valid_package;

/// mtime polling is enough for a hand-edited profile and avoids a watcher
/// dependency; 500 ms keeps tuning responsive without touching the file often.
const RELOAD_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeymapChange {
    Load(PathBuf),
    Unload,
}

/// Selects the fallback profile or a per-app profile from the foreground package.
///
/// The daemon writes the package name to `foreground`; the shell re-resolves the
/// path on every poll so a new profile file is picked up without a restart. A
/// missing or invalid foreground file, or a package without a profile, selects
/// the instance fallback.
pub(crate) struct KeymapSource {
    fallback: Option<PathBuf>,
    profiles: Option<PathBuf>,
    foreground: Option<PathBuf>,
    ime: Option<PathBuf>,
    ime_active: bool,
    active: Option<PathBuf>,
    stamp: (Option<SystemTime>, u64),
    last_check: Option<Instant>,
}

impl KeymapSource {
    pub(crate) fn new(
        fallback: Option<PathBuf>,
        profiles: Option<PathBuf>,
        foreground: Option<PathBuf>,
    ) -> Self {
        let active = fallback.as_ref().filter(|path| path.is_file()).cloned();
        let stamp = active.as_deref().map(metadata).unwrap_or((None, 0));
        let ime = foreground.as_ref().map(|path| path.with_extension("ime"));
        let ime_active = ime.as_deref().is_some_and(read_ime);
        Self {
            fallback,
            profiles,
            foreground,
            ime,
            ime_active,
            active,
            stamp,
            last_check: None,
        }
    }

    /// Return a profile once when the selected path or its contents changed.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<KeymapChange> {
        if self
            .last_check
            .is_some_and(|last| now.saturating_duration_since(last) < RELOAD_INTERVAL)
        {
            return None;
        }
        self.last_check = Some(now);
        self.ime_active = self.ime.as_deref().is_some_and(read_ime);
        let next = self.resolve();
        if next != self.active {
            self.active = next;
            self.stamp = self.active.as_deref().map(metadata).unwrap_or((None, 0));
            return Some(match &self.active {
                Some(path) => KeymapChange::Load(path.clone()),
                None => KeymapChange::Unload,
            });
        }
        let Some(path) = &self.active else {
            return None;
        };
        let stamp = metadata(path);
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        Some(KeymapChange::Load(path.clone()))
    }

    pub(crate) fn fallback(&self) -> Option<&Path> {
        self.fallback.as_deref()
    }

    pub(crate) fn profiles_dir(&self) -> Option<&Path> {
        self.profiles.as_deref()
    }

    pub(crate) fn active_path(&self) -> Option<&Path> {
        self.active.as_deref()
    }

    pub(crate) fn foreground_package(&self) -> Option<String> {
        self.foreground.as_deref().and_then(read_package)
    }

    /// True when the daemon saw a focused Android editor.
    pub(crate) fn ime_active(&self) -> bool {
        self.ime_active
    }

    fn resolve(&self) -> Option<PathBuf> {
        if let (Some(dir), Some(foreground)) = (&self.profiles, &self.foreground)
            && let Some(package) = read_package(foreground)
        {
            let path = dir.join(format!("{package}.json"));
            if path.is_file() {
                return Some(path);
            }
        }
        self.fallback
            .as_ref()
            .filter(|path| path.is_file())
            .cloned()
    }
}

fn read_package(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let package = text.trim();
    valid_package(package).then(|| package.to_owned())
}

fn read_ime(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.trim() == "1")
}

pub(super) fn metadata(path: &Path) -> (Option<SystemTime>, u64) {
    match fs::metadata(path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime},
    };

    use super::*;

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("bdroid-keymap-source-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn write(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
    }

    fn profile() -> &'static str {
        r#"{"version":"0.0.1","original_size":{"width":1280,"height":720},"mappings":[]}"#
    }

    #[test]
    fn reports_a_changed_file_once_and_throttles_checks() {
        let dir = temp_dir();
        let path = dir.join("gaming.json");
        write(&path, "a");
        let mut source = KeymapSource::new(Some(path.clone()), None, None);
        let start = Instant::now();

        // The first poll resolves the fallback; it is already active.
        assert_eq!(source.poll(start), None);
        assert_eq!(source.poll(start + Duration::from_millis(499)), None);

        write(&path, "ab");
        assert_eq!(
            source.poll(start + Duration::from_millis(500)),
            Some(KeymapChange::Load(path.clone()))
        );
        assert_eq!(source.poll(start + Duration::from_secs(1)), None);

        // Same length, different mtime: still a change.
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .unwrap();
        drop(file);
        assert_eq!(
            source.poll(start + Duration::from_secs(2)),
            Some(KeymapChange::Load(path.clone()))
        );
        assert_eq!(source.poll(start + Duration::from_secs(3)), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_ime_marker_next_to_the_foreground_package() {
        let dir = temp_dir();
        let foreground = dir.join("gaming.foreground");
        write(&foreground, "com.example.game\n");
        let mut source = KeymapSource::new(None, None, Some(foreground));
        let start = Instant::now();
        assert!(!source.ime_active());

        write(&dir.join("gaming.ime"), "1\n");
        assert_eq!(source.poll(start + Duration::from_secs(1)), None);
        assert!(source.ime_active());

        write(&dir.join("gaming.ime"), "");
        assert_eq!(source.poll(start + Duration::from_secs(2)), None);
        assert!(!source.ime_active());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn selects_the_foreground_package_and_falls_back() {
        let dir = temp_dir();
        let fallback = dir.join("gaming.json");
        let profiles = dir.join("gaming");
        fs::create_dir_all(&profiles).unwrap();
        let foreground = dir.join("gaming.foreground");
        write(&fallback, profile());
        let app = profiles.join("com.example.game.json");
        write(&app, profile());

        let mut source = KeymapSource::new(
            Some(fallback.clone()),
            Some(profiles),
            Some(foreground.clone()),
        );
        let start = Instant::now();
        assert_eq!(source.poll(start), None);

        write(&foreground, "com.example.game\n");
        assert_eq!(
            source.poll(start + Duration::from_secs(1)),
            Some(KeymapChange::Load(app))
        );

        // A package without a profile selects the instance fallback.
        write(&foreground, "com.example.other\n");
        assert_eq!(
            source.poll(start + Duration::from_secs(2)),
            Some(KeymapChange::Load(fallback.clone()))
        );

        // An invalid package must not escape the profile directory.
        write(&foreground, "../escape\n");
        assert_eq!(source.poll(start + Duration::from_secs(3)), None);

        // A missing marker also selects the fallback.
        fs::remove_file(&foreground).unwrap();
        assert_eq!(source.poll(start + Duration::from_secs(4)), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_package_profile_is_picked_up_without_a_foreground_change() {
        let dir = temp_dir();
        let fallback = dir.join("gaming.json");
        let profiles = dir.join("gaming");
        fs::create_dir_all(&profiles).unwrap();
        let foreground = dir.join("gaming.foreground");
        write(&fallback, profile());
        write(&foreground, "com.example.game\n");
        let app = profiles.join("com.example.game.json");

        let mut source =
            KeymapSource::new(Some(fallback.clone()), Some(profiles), Some(foreground));
        let start = Instant::now();
        assert_eq!(source.poll(start), None);
        write(&app, profile());
        assert_eq!(
            source.poll(start + Duration::from_secs(1)),
            Some(KeymapChange::Load(app))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_removed_profile_unloads_when_no_fallback_exists() {
        let dir = temp_dir();
        let profiles = dir.join("gaming");
        fs::create_dir_all(&profiles).unwrap();
        let foreground = dir.join("gaming.foreground");
        write(&foreground, "com.example.game\n");
        let app = profiles.join("com.example.game.json");
        write(&app, profile());

        let mut source = KeymapSource::new(None, Some(profiles), Some(foreground));
        let start = Instant::now();
        assert_eq!(source.poll(start), Some(KeymapChange::Load(app.clone())));
        fs::remove_file(&app).unwrap();
        assert_eq!(
            source.poll(start + Duration::from_secs(1)),
            Some(KeymapChange::Unload)
        );
        assert_eq!(source.poll(start + Duration::from_secs(2)), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
