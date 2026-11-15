// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance input socket, pid file and the guest pointer FIFO path.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::unistd::{Uid, chown};

pub struct Paths {
    pub instance: String,
    pub lxc_config: PathBuf,
    pub socket: PathBuf,
    pid: PathBuf,
}

impl Paths {
    pub fn new(instance: String, lxc_config: PathBuf, socket: PathBuf) -> Self {
        let pid = socket.with_extension("pid");
        Self {
            instance,
            lxc_config,
            socket,
            pid,
        }
    }

    fn lxc_dir(&self) -> Option<&Path> {
        self.lxc_config.parent()?.parent()
    }

    fn work_dir(&self) -> Option<&Path> {
        self.lxc_config.parent()?.parent()?.parent()
    }

    fn container(&self) -> String {
        format!("waydroid-{}", self.instance)
    }
}

pub fn bind(paths: &Paths, uid: u32) -> Result<UnixDatagram> {
    if let Some(parent) = paths.socket.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let _ = fs::remove_file(&paths.socket);
    let socket = UnixDatagram::bind(&paths.socket)
        .with_context(|| format!("cannot bind {}", paths.socket.display()))?;
    fs::set_permissions(&paths.socket, fs::Permissions::from_mode(0o600))?;
    chown(&paths.socket, Some(Uid::from_raw(uid)), None)
        .with_context(|| format!("cannot chown {}", paths.socket.display()))?;

    fs::write(&paths.pid, format!("{}\n", std::process::id()))?;
    fs::set_permissions(&paths.pid, fs::Permissions::from_mode(0o600))?;
    Ok(socket)
}

pub fn remove(paths: &Paths) {
    let _ = fs::remove_file(&paths.socket);
    let _ = fs::remove_file(&paths.pid);
}

/// The container's Wayland pointer FIFO. Reach it through the init process's
/// root so the host does not need a bind mount for the guest tmpfs.
pub fn pointer_fifo(paths: &Paths) -> Result<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = String::from("container is not running");
    while Instant::now() < deadline {
        if let Some(pid) = init_pid(paths) {
            let path = PathBuf::from(format!("/proc/{pid}/root/dev/input/wl_pointer_events"));
            if path.exists() {
                return Ok(path);
            }
            last = format!("{} is missing", path.display());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!("cannot find the guest pointer FIFO: {last}")
}

fn init_pid(paths: &Paths) -> Option<u32> {
    let lxc = paths.lxc_dir()?;
    let output = Command::new("lxc-info")
        .args(["-P"])
        .arg(lxc)
        .arg("-n")
        .arg(paths.container())
        .arg("-pH")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u32>()
        .ok()
}

/// Guest display size from the instance properties; used to park the pointer
/// in the middle so clicks land in the app instead of the status bar.
pub fn display_size(paths: &Paths) -> (u32, u32) {
    let text = paths
        .work_dir()
        .and_then(|dir| fs::read_to_string(dir.join("waydroid.prop")).ok())
        .unwrap_or_default();
    parse_size(&text).unwrap_or((1280, 720))
}

fn parse_size(text: &str) -> Option<(u32, u32)> {
    let mut width = None;
    let mut height = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("persist.waydroid.width=") {
            width = value.trim().parse().ok();
        }
        if let Some(value) = line.strip_prefix("persist.waydroid.height=") {
            height = value.trim().parse().ok();
        }
    }
    Some((width?, height?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_size_comes_from_the_instance_properties() {
        let text = "persist.waydroid.width=1600\npersist.waydroid.height=900\n";
        assert_eq!(parse_size(text), Some((1600, 900)));
        assert_eq!(parse_size("other=1\n"), None);
    }
}
