// SPDX-License-Identifier: GPL-3.0-or-later
//! Poll the keymap profile so edits apply without restarting the shell.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// mtime polling is enough for a hand-edited profile and avoids a watcher
/// dependency; 500 ms keeps tuning responsive without touching the file often.
const RELOAD_INTERVAL: Duration = Duration::from_millis(500);

pub(crate) struct KeymapWatcher {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    last_check: Instant,
}

impl KeymapWatcher {
    pub(crate) fn new(path: PathBuf) -> Self {
        let (modified, len) = metadata(&path);
        Self {
            path,
            modified,
            len,
            last_check: Instant::now(),
        }
    }

    /// Return the path once when the file's mtime or size changed.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<PathBuf> {
        if now.saturating_duration_since(self.last_check) < RELOAD_INTERVAL {
            return None;
        }
        self.last_check = now;
        let (modified, len) = metadata(&self.path);
        if modified == self.modified && len == self.len {
            return None;
        }
        self.modified = modified;
        self.len = len;
        Some(self.path.clone())
    }
}

fn metadata(path: &Path) -> (Option<SystemTime>, u64) {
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

    fn temp_path() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "bdroid-keymap-reload-{}-{id}.json",
            std::process::id()
        ))
    }

    #[test]
    fn reports_a_changed_file_once_and_throttles_checks() {
        let path = temp_path();
        fs::write(&path, b"a").unwrap();
        let mut watcher = KeymapWatcher::new(path.clone());
        let start = Instant::now();

        assert_eq!(watcher.poll(start), None);
        assert_eq!(watcher.poll(start + Duration::from_millis(499)), None);

        fs::write(&path, b"ab").unwrap();
        assert_eq!(
            watcher.poll(start + Duration::from_millis(500)),
            Some(path.clone())
        );
        assert_eq!(watcher.poll(start + Duration::from_secs(1)), None);

        // Same length, different mtime: still a change.
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .unwrap();
        drop(file);
        assert_eq!(
            watcher.poll(start + Duration::from_secs(2)),
            Some(path.clone())
        );
        assert_eq!(watcher.poll(start + Duration::from_secs(3)), None);

        let _ = fs::remove_file(&path);
    }
}
