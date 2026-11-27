// SPDX-License-Identifier: GPL-3.0-or-later
//! Uninstall cleanup owned by the user session.
//!
//! Rootd removes the units and binaries. The user daemon must be stopped before its binary
//! disappears, and `--purge` also removes the user cache and config that rootd cannot see.

use std::path::Path;
use std::process::Command;

/// Stop the user daemon so it does not keep running from a deleted binary.
pub(crate) fn stop_daemon() {
    let _ = Command::new("systemctl")
        .args(["--user", "stop", "bdroidd.service"])
        .status();
}

/// Reload the removed user unit, drop the launcher's autostart entry, and with
/// `--purge` remove the user cache and config that rootd cannot see.
pub(crate) fn finish(purge: bool, json: bool) {
    let _ = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status();
    remove_autostart();
    if !purge {
        return;
    }
    let mut removed = Vec::new();
    let home = bdroid_core::home();
    remove(&bdroid_core::cache_dir(&home), &mut removed);
    remove(&home.join("logs"), &mut removed);
    if let Some(config) = bdroid_core::keymap_dir().parent() {
        remove(config, &mut removed);
    }
    for path in removed {
        say(json, &format!("purged {path}"));
    }
}

/// The entry points at a binary this uninstall removes, so it cannot survive even
/// a plain uninstall.
fn remove_autostart() {
    let Some(app_config) = bdroid_core::keymap_dir().parent().map(Path::to_path_buf) else {
        return;
    };
    let Some(config_base) = app_config.parent() else {
        return;
    };
    let _ = std::fs::remove_file(
        config_base
            .join("autostart")
            .join("dev.bdroid.desktop.desktop"),
    );
}

fn remove(path: &Path, removed: &mut Vec<String>) {
    if path.is_dir() && std::fs::remove_dir_all(path).is_ok() {
        removed.push(path.display().to_string());
    }
}

fn say(json: bool, message: &str) {
    if json {
        eprintln!("{message}");
    } else {
        println!("{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::remove;

    #[test]
    fn remove_reports_only_directories_it_deleted() {
        let root = std::env::temp_dir().join(format!("bdroid-uninstall-{}", std::process::id()));
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut removed = Vec::new();
        remove(&cache, &mut removed);
        assert_eq!(removed, vec![cache.display().to_string()]);
        remove(&cache, &mut removed);
        assert_eq!(removed.len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
