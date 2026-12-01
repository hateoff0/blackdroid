// SPDX-License-Identifier: GPL-3.0-or-later
//! Package-owned desktop entries and icons, plus the host caches setup refreshes.
//!
//! `install.sh` writes the files; setup only reports a missing install and refreshes the
//! system caches. Keeping the assets in the artifact avoids a second copy in rootd.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use bdroid_core::CoreError;

use super::transaction::Transaction;

const LAUNCHER_ASSETS: [&str; 7] = [
    "applications/dev.bdroid.desktop.desktop",
    "icons/hicolor/32x32/apps/dev.bdroid.desktop.png",
    "icons/hicolor/64x64/apps/dev.bdroid.desktop.png",
    "icons/hicolor/128x128/apps/dev.bdroid.desktop.png",
    "icons/hicolor/256x256/apps/dev.bdroid.desktop.png",
    "icons/hicolor/512x512/apps/dev.bdroid.desktop.png",
    "icons/hicolor/scalable/apps/dev.bdroid.desktop.svg",
];
const SHELL_ASSETS: [&str; 6] = [
    "applications/bdroid-shell.desktop",
    "icons/hicolor/32x32/apps/bdroid-shell.png",
    "icons/hicolor/64x64/apps/bdroid-shell.png",
    "icons/hicolor/128x128/apps/bdroid-shell.png",
    "icons/hicolor/256x256/apps/bdroid-shell.png",
    "icons/hicolor/scalable/apps/bdroid-shell.svg",
];

pub(super) fn assets(share_dir: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    LAUNCHER_ASSETS
        .iter()
        .chain(SHELL_ASSETS.iter())
        .map(move |path| share_dir.join(path))
}

/// Report a missing launcher install without failing setup: the CLI and shell work without it.
pub(super) fn check(tx: &mut Transaction, install_dir: &Path, share_dir: &Path) {
    let binary = install_dir.join("bdroid-desktop");
    let missing = assets(share_dir).filter(|path| !path.is_file()).count();
    if !binary.is_file() {
        tx.note("desktop: bdroid-desktop is not installed; the launcher entry is unavailable");
    } else if missing > 0 {
        tx.note(format!(
            "desktop: {missing} package assets are missing; reinstall the package"
        ));
    }
}

/// Remove package-owned desktop files. The hicolor directories stay for other packages.
pub(super) fn remove(share_dir: &Path) -> Result<Vec<String>, CoreError> {
    remove_paths(assets(share_dir))
}

/// Remove only the launcher entry; `bdroid-shell` stays and keeps its menu entry.
pub(super) fn remove_launcher(share_dir: &Path) -> Result<Vec<String>, CoreError> {
    remove_paths(LAUNCHER_ASSETS.iter().map(|path| share_dir.join(path)))
}

fn remove_paths(paths: impl Iterator<Item = PathBuf>) -> Result<Vec<String>, CoreError> {
    let mut actions = Vec::new();
    for path in paths {
        if path.exists() {
            fs::remove_file(&path)?;
            actions.push(format!("removed {}", path.display()));
        }
    }
    Ok(actions)
}

/// Best effort: refresh the system desktop and icon caches after setup or uninstall.
/// Missing tools are not an error; a failing tool is reported in the setup journal.
pub(super) fn refresh(share_dir: &Path) -> Vec<String> {
    if !nix::unistd::geteuid().is_root() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let applications = share_dir.join("applications");
    if applications.is_dir()
        && let Err(error) = run("update-desktop-database", &["-q"], &applications)
    {
        notes.push(format!("desktop cache: {error}"));
    }
    let hicolor = share_dir.join("icons/hicolor");
    if hicolor.join("index.theme").is_file()
        && let Err(error) = run("gtk-update-icon-cache", &["-f", "-q"], &hicolor)
    {
        notes.push(format!("desktop cache: {error}"));
    }
    notes
}

fn run(program: &str, args: &[&str], path: &Path) -> Result<(), String> {
    match Command::new(program).args(args).arg(path).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} exited {status}")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot run {program}: {error}")),
    }
}
