// SPDX-License-Identifier: GPL-3.0-or-later
//! Default home/runtime/socket paths and private-directory creation.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::instance::INSTANCE_FILE;

pub fn home() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_HOME") {
        return PathBuf::from(value);
    }
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(".local/share/bdroid")
}

pub fn runtime_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_RUNTIME_DIR") {
        return PathBuf::from(value);
    }
    if let Some(value) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(value).join("bdroid");
    }
    home().join("run")
}

pub fn socket_path() -> PathBuf {
    std::env::var_os("BDROID_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime_dir().join("bdroidd.sock"))
}

pub fn instances_dir(home: &Path) -> PathBuf {
    home.join("instances")
}

pub fn instance_dir(home: &Path, id: &str) -> PathBuf {
    instances_dir(home).join(id)
}

pub fn instance_file(home: &Path, id: &str) -> PathBuf {
    instance_dir(home, id).join(INSTANCE_FILE)
}

/// Create `dir` with mode 0700. The caller is responsible for the parent layout.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
