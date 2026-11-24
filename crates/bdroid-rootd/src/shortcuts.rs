// SPDX-License-Identifier: GPL-3.0-or-later
//! Remove a deleted instance's application shortcuts.

use crate::server::RootdServer;
use nix::unistd::{Uid, User};
use std::fs;
use std::path::Path;

/// Delete this instance's desktop entries from a user's applications directory.
///
/// Runtime patch 0029 writes one `<prefix>.<package>.desktop` per package into the shared
/// applications dir, so deleting an instance used to leave menu entries that started a guest
/// that no longer exists. The prefix already isolates the instance; the entry body is checked
/// too, and symlinks are skipped so a crafted link cannot make rootd read or remove a target
/// outside the directory.
fn remove_in(apps: &Path, name: &str) -> Vec<String> {
    let prefix = format!("waydroid-{name}.");
    let exec = format!("-n {name} ");
    let Ok(entries) = fs::read_dir(apps) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(file) = file.to_str() else {
            continue;
        };
        if !file.starts_with(&prefix) || !file.ends_with(".desktop") {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let Ok(body) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if !body.contains(&exec) {
            continue;
        }
        if fs::remove_file(entry.path()).is_ok() {
            removed.push(file.to_owned());
        }
    }
    removed
}

/// Remove the shortcuts of an instance owned by `uid`.
pub(crate) fn remove(server: &RootdServer, name: &str, uid: u32) {
    let Ok(Some(user)) = User::from_uid(Uid::from_raw(uid)) else {
        return;
    };
    let apps = user.dir.join(".local/share/applications");
    for file in remove_in(&apps, name) {
        server.log("shortcut.rm", &format!("{}", apps.join(file).display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_this_instances_entries() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, body: &str| {
            std::fs::write(dir.path().join(name), body).unwrap();
        };
        write(
            "waydroid-gaming.com.a.desktop",
            "[Desktop Entry]\nExec=waydroid -n gaming app launch com.a\nName=A (gaming)\n",
        );
        write(
            "waydroid-gaming.com.b.desktop",
            "[Desktop Entry]\nExec=waydroid -n work app launch com.b\n",
        );
        write(
            "waydroid-work.com.a.desktop",
            "[Desktop Entry]\nExec=waydroid -n work app launch com.a\n",
        );
        write(
            "waydroid.com.a.desktop",
            "[Desktop Entry]\nExec=waydroid app launch com.a\n",
        );
        write("waydroid-gaming.conf", "not an entry\n");

        let removed = remove_in(dir.path(), "gaming");

        assert_eq!(removed, vec!["waydroid-gaming.com.a.desktop"]);
        assert!(!dir.path().join("waydroid-gaming.com.a.desktop").exists());
        for kept in [
            "waydroid-gaming.com.b.desktop",
            "waydroid-work.com.a.desktop",
            "waydroid.com.a.desktop",
            "waydroid-gaming.conf",
        ] {
            assert!(dir.path().join(kept).exists(), "{kept} was removed");
        }
    }

    #[test]
    fn a_missing_applications_dir_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let removed = remove_in(&dir.path().join("missing"), "gaming");
        assert!(removed.is_empty());
    }
}
