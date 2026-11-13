// SPDX-License-Identifier: GPL-3.0-or-later
//! Transactional writes for setup.
//!
//! Every fallible change records how to undo itself before the new state is written. A failed
//! setup rolls the journal back in reverse order; a successful one deletes the backups. The
//! same object drives `--dry-run`: comparisons and labels are produced, but nothing is written.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use bdroid_core::CoreError;

pub(crate) struct Transaction {
    dry_run: bool,
    actions: Vec<String>,
    undo: Vec<Undo>,
}

pub(crate) struct Savepoint {
    undo: usize,
    actions: usize,
}

enum Undo {
    Remove(PathBuf),
    Restore { path: PathBuf, backup: PathBuf },
    RemoveDir(PathBuf),
    RestoreMode { path: PathBuf, mode: u32 },
}

impl Transaction {
    pub(crate) fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            actions: Vec::new(),
            undo: Vec::new(),
        }
    }

    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    /// Record a line that is not a change (a check result, firewall backend or a warning).
    pub(crate) fn note(&mut self, action: impl Into<String>) {
        self.actions.push(action.into());
    }

    pub(crate) fn savepoint(&self) -> Savepoint {
        Savepoint {
            undo: self.undo.len(),
            actions: self.actions.len(),
        }
    }

    /// Undo changes made after a savepoint and drop their action lines. Used to make a
    /// best-effort deployment step local: a hardlink on another filesystem is reported once
    /// and setup continues, without leaving partial files or rollback noise in the actions.
    pub(crate) fn rollback_to(&mut self, savepoint: Savepoint) -> Vec<String> {
        let (_, failed) = self.undo_from(savepoint.undo);
        self.actions.truncate(savepoint.actions);
        failed
    }

    pub(crate) fn dir_all(&mut self, path: &Path) -> Result<(), CoreError> {
        if path.is_dir() {
            return Ok(());
        }
        if self.dry_run {
            return Ok(());
        }
        let mut missing = Vec::new();
        let mut current = path;
        loop {
            if current.is_dir() {
                break;
            }
            missing.push(current.to_path_buf());
            match current.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => current = parent,
                _ => break,
            }
        }
        for dir in missing.into_iter().rev() {
            match fs::create_dir(&dir) {
                Ok(()) => self.undo.push(Undo::RemoveDir(dir)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    pub(crate) fn set_mode(
        &mut self,
        path: &Path,
        mode: u32,
        action: impl Into<String>,
    ) -> Result<bool, CoreError> {
        let previous = match fs::metadata(path) {
            Ok(meta) => meta.permissions().mode() & 0o777,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        if previous == mode {
            return Ok(false);
        }
        self.action(action);
        if !self.dry_run {
            set_mode(path, mode)?;
            self.undo.push(Undo::RestoreMode {
                path: path.to_owned(),
                mode: previous,
            });
        }
        Ok(true)
    }

    pub(crate) fn write(
        &mut self,
        path: &Path,
        contents: &str,
        mode: Option<u32>,
        action: impl Into<String>,
    ) -> Result<bool, CoreError> {
        let same_bytes = fs::read(path).is_ok_and(|current| current == contents.as_bytes());
        let same_mode = mode.is_none_or(|mode| {
            fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o777 == mode)
        });
        if same_bytes && same_mode {
            return Ok(false);
        }
        self.replace(path, action, |temporary| {
            fs::write(temporary, contents)?;
            if let Some(mode) = mode {
                set_mode(temporary, mode)?;
            }
            Ok(())
        })
    }

    pub(crate) fn copy(
        &mut self,
        source: &Path,
        path: &Path,
        mode: u32,
        action: impl Into<String>,
    ) -> Result<bool, CoreError> {
        if source == path {
            return self.set_mode(path, mode, action);
        }
        let same = fs::read(source)
            .ok()
            .zip(fs::read(path).ok())
            .is_some_and(|(source, target)| source == target)
            && fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o777 == mode);
        if same {
            return Ok(false);
        }
        self.replace(path, action, |temporary| {
            fs::copy(source, temporary)?;
            set_mode(temporary, mode)
        })
    }

    pub(crate) fn symlink(
        &mut self,
        path: &Path,
        target: &Path,
        action: impl Into<String>,
    ) -> Result<bool, CoreError> {
        if fs::read_link(path).ok().as_deref() == Some(target) {
            return Ok(false);
        }
        self.replace(path, action, |temporary| {
            std::os::unix::fs::symlink(target, temporary)
        })
    }

    pub(crate) fn hard_link(
        &mut self,
        source: &Path,
        path: &Path,
        action: impl Into<String>,
    ) -> Result<bool, CoreError> {
        // A symlink to the source resolves to the same inode, but image validation refuses
        // symlinks; replace it with a real hardlink.
        if !path.is_symlink() && same_file(source, path) {
            return Ok(false);
        }
        self.replace(path, action, |temporary| fs::hard_link(source, temporary))
    }

    /// Apply one replacement: back up the old path, create a sibling temporary and rename it
    /// into place. A failed create removes the temporary and leaves the backup for rollback.
    fn replace(
        &mut self,
        path: &Path,
        action: impl Into<String>,
        create: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> Result<bool, CoreError> {
        self.action(action);
        if self.dry_run {
            return Ok(true);
        }
        self.ensure_parent(path)?;
        self.backup(path)?;
        let temporary = self.temporary(path, "tmp")?;
        let result = create(&temporary).and_then(|()| fs::rename(&temporary, path));
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        Ok(true)
    }

    pub(crate) fn commit(mut self) -> Vec<String> {
        for undo in self.undo.drain(..) {
            if let Undo::Restore { backup, .. } = undo {
                let _ = fs::remove_file(backup);
            }
        }
        self.actions
    }

    /// Returns `(actions, failed)`: the attempts plus the rollback lines, and the undo
    /// failures. Both go into the failure journal.
    pub(crate) fn rollback(mut self) -> (Vec<String>, Vec<String>) {
        let (done, failed) = self.undo_from(0);
        self.actions.extend(done);
        (self.actions, failed)
    }

    fn undo_from(&mut self, from: usize) -> (Vec<String>, Vec<String>) {
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for undo in self.undo.drain(from..).rev() {
            match undo {
                Undo::Remove(path) => match fs::remove_file(&path) {
                    Ok(()) => done.push(format!("removed {}", path.display())),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => failed.push(format!("remove {}: {error}", path.display())),
                },
                Undo::Restore { path, backup } => {
                    let _ = fs::remove_file(&path);
                    match fs::rename(&backup, &path) {
                        Ok(()) => done.push(format!("restored {}", path.display())),
                        Err(error) => failed.push(format!("restore {}: {error}", path.display())),
                    }
                }
                Undo::RemoveDir(path) => match fs::remove_dir(&path) {
                    Ok(()) => done.push(format!("removed directory {}", path.display())),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
                        ) => {}
                    Err(error) => {
                        failed.push(format!("remove directory {}: {error}", path.display()))
                    }
                },
                Undo::RestoreMode { path, mode } => match set_mode(&path, mode) {
                    Ok(()) => done.push(format!("restored mode on {}", path.display())),
                    Err(error) => failed.push(format!("restore mode {}: {error}", path.display())),
                },
            }
        }
        (done, failed)
    }

    fn action(&mut self, action: impl Into<String>) {
        let action = action.into();
        self.actions.push(if self.dry_run {
            format!("dry-run: {action}")
        } else {
            action
        });
    }

    fn ensure_parent(&mut self, path: &Path) -> Result<(), CoreError> {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => self.dir_all(parent),
            _ => Ok(()),
        }
    }

    fn backup(&mut self, path: &Path) -> Result<(), CoreError> {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_dir() {
                    return Err(CoreError::Config(format!(
                        "refusing to replace directory {}",
                        path.display()
                    )));
                }
                let backup = self.temporary(path, "backup")?;
                fs::rename(path, &backup)?;
                self.undo.push(Undo::Restore {
                    path: path.to_owned(),
                    backup,
                });
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.undo.push(Undo::Remove(path.to_owned()));
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    fn temporary(&self, path: &Path, kind: &str) -> Result<PathBuf, CoreError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("bdroid-setup");
        for counter in 0..10_000 {
            let candidate = path.with_file_name(format!(
                ".{name}.bdroid-setup-{}-{kind}-{counter}",
                std::process::id()
            ));
            if fs::symlink_metadata(&candidate).is_err() {
                return Ok(candidate);
            }
        }
        Err(CoreError::Config(format!(
            "cannot find a free setup backup name next to {}",
            path.display()
        )))
    }
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(mode);
    fs::set_permissions(path, permissions)
}

fn same_file(source: &Path, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(source)
        .ok()
        .zip(fs::metadata(path).ok())
        .is_some_and(|(source, path)| source.dev() == path.dev() && source.ino() == path.ino())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dry_run_reports_changes_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("etc/file");
        let mut tx = Transaction::new(true);
        assert!(tx.write(&path, "new", Some(0o644), "wrote file").unwrap());
        assert!(
            tx.symlink(&path, Path::new("/target"), "linked file")
                .unwrap()
        );
        let actions = tx.commit();
        assert_eq!(actions, ["dry-run: wrote file", "dry-run: linked file"]);
        assert!(!path.exists());
        assert!(!dir.path().join("etc").exists());
    }

    #[test]
    fn rollback_restores_replaced_and_created_files() {
        let dir = tempfile::tempdir().unwrap();
        let etc = dir.path().join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        let replaced = etc.join("replaced");
        std::fs::write(&replaced, "old").unwrap();
        let created = etc.join("created");
        let mut tx = Transaction::new(false);
        tx.write(&replaced, "new", None, "wrote replaced").unwrap();
        tx.write(&created, "new", None, "wrote created").unwrap();
        let (actions, failed) = tx.rollback();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(!actions.is_empty());
        assert_eq!(std::fs::read_to_string(&replaced).unwrap(), "old");
        assert!(!created.exists());
    }

    #[test]
    fn a_no_op_write_does_not_add_an_action() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, "same").unwrap();
        let mut tx = Transaction::new(false);
        assert!(!tx.write(&path, "same", None, "wrote file").unwrap());
        assert!(tx.commit().is_empty());
    }
}
