// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance `bdroid-shell`: socket handoff, process supervision and cleanup.
//!
//! The guest session joins `$XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY`, then bind mounts that
//! socket into the container as `wayland-0`. The socket therefore has to exist before the
//! session starts, and it has to live directly in `$XDG_RUNTIME_DIR`, not in the daemon's
//! private `bdroid/` runtime directory.

use bdroid_core::ensure_private_dir;
use bdroid_proto::{ErrorKind, InstanceConfig, RpcError};
use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::Server;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

fn socket_name(name: &str) -> String {
    format!("bdroid-{name}")
}

impl Server {
    fn shell_socket_path(&self, name: &str) -> PathBuf {
        self.shell_runtime.join(socket_name(name))
    }

    fn shell_pid_path(&self, name: &str) -> PathBuf {
        self.shell_runtime
            .join("bdroid-shells")
            .join(format!("{name}.pid"))
    }

    /// Drop handles of shells that exited on their own. Called from the lifecycle paths so a
    /// crashed shell does not leave a zombie or a stale registry entry behind.
    pub(crate) fn reap_shells(&self) {
        let Ok(mut shells) = self.shells.lock() else {
            return;
        };
        let mut dead = Vec::new();
        for (name, child) in shells.iter_mut() {
            match child.try_wait() {
                Ok(Some(status)) => dead.push((name.clone(), status.to_string())),
                Ok(None) => {}
                Err(error) => dead.push((name.clone(), error.to_string())),
            }
        }
        for (name, status) in dead {
            shells.remove(&name);
            let _ = fs::remove_file(self.shell_pid_path(&name));
            self.stop_foreground_monitor(&name);
            eprintln!("bdroidd: shell for {name} is gone ({status})");
        }
    }

    /// Keymaps live next to the configured `config.toml`, not next to the daemon's
    /// private state. The shell, the pointer opt-in and the CLI must agree.
    fn keymaps_dir(&self) -> Option<PathBuf> {
        self.config.parent().map(|dir| dir.join("keymaps"))
    }

    /// The instance fallback profile.
    pub(crate) fn keymap_path(&self, name: &str) -> Option<PathBuf> {
        self.keymaps_dir()
            .map(|dir| dir.join(format!("{name}.json")))
            .filter(|path| path.is_file())
    }

    /// Per-app profiles for one instance: `keymaps/<instance>/<package>.json`. The
    /// directory may not exist yet; the shell watches it so a profile created after
    /// startup is picked up without a restart.
    pub(crate) fn keymap_profiles_dir(&self, name: &str) -> Option<PathBuf> {
        self.keymaps_dir().map(|dir| dir.join(name))
    }

    /// Start the compositor for one instance and wait until its Wayland socket accepts.
    ///
    /// Returns the socket name for `WAYLAND_DISPLAY`. A previous shell for the same name is
    /// stopped first: a stale socket file would make the new compositor fail to bind.
    pub(crate) fn start_shell(&self, name: &str, cfg: &InstanceConfig) -> Result<String, RpcError> {
        let socket = socket_name(name);
        let _guard = self
            .shell_lock
            .lock()
            .map_err(|_| RpcError::new(ErrorKind::Internal, "shell lock poisoned"))?;
        self.stop_shell_locked(name);

        ensure_private_dir(&self.shell_runtime)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let socket_path = self.shell_socket_path(name);
        clear_socket(&socket_path)?;

        let log = self.home.join("logs").join(format!("{name}-shell.log"));
        if let Some(parent) = log.parent() {
            ensure_private_dir(parent)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        crate::instance::rotate_log(&log);
        let out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;

        let width = display_dimension(cfg.waydroid.width, 1280, "width")?;
        let height = display_dimension(cfg.waydroid.height, 720, "height")?;
        let refresh = cfg.waydroid.refresh_hz.unwrap_or(60);
        let scale = match cfg.display.scale {
            bdroid_proto::WindowScale::Stretch => "stretch",
            bdroid_proto::WindowScale::Fit => "fit",
            bdroid_proto::WindowScale::Native => "native",
        };
        let keymap = self.keymap_path(name);
        if let Some(path) = &keymap {
            bdroid_core::keymap::KeymapProfile::load(path).map_err(|error| {
                RpcError::new(
                    ErrorKind::Precondition,
                    format!("keymap {}: {error}", path.display()),
                )
            })?;
        }
        let profiles = self.keymap_profiles_dir(name);
        let foreground = self.foreground_path(name);

        let mut command = Command::new(&self.shell_bin);
        command
            .arg("--socket")
            .arg(&socket)
            .arg("--width")
            .arg(width.to_string())
            .arg("--height")
            .arg(height.to_string())
            .arg("--refresh")
            .arg(refresh.to_string())
            .arg("--scale")
            .arg(scale)
            .arg("--title")
            .arg(format!("blackdroid ({name})"))
            .arg("--pointer-socket")
            .arg(bdroid_core::pointer_socket_path(name));
        if let Some(path) = &keymap {
            command.arg("--keymap").arg(path);
        }
        if let Some(path) = &profiles {
            command.arg("--profiles").arg(path);
        }
        command.arg("--foreground").arg(&foreground);
        let mut child = command
            .env("XDG_RUNTIME_DIR", &self.shell_runtime)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out.try_clone().map_err(|e| {
                RpcError::new(ErrorKind::Internal, e.to_string())
            })?))
            .stderr(Stdio::from(out))
            .spawn()
            .map_err(|e| {
                RpcError::new(
                    ErrorKind::StartFailed,
                    format!("cannot start {}: {e}", self.shell_bin.display()),
                )
                .with_hint("install the package that ships /usr/bin/bdroid-shell")
            })?;

        if let Err(error) = wait_for_socket(&socket_path, &mut child, &log) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&socket_path);
            return Err(error);
        }
        self.write_shell_pid(name, child.id());
        self.shells
            .lock()
            .map_err(|_| RpcError::new(ErrorKind::Internal, "shell registry poisoned"))?
            .insert(name.to_owned(), child);
        self.start_foreground_monitor(name);
        Ok(socket)
    }

    /// Stop the compositor for one instance and remove its socket and pid file.
    pub(crate) fn stop_shell(&self, name: &str) {
        let Ok(_guard) = self.shell_lock.lock() else {
            return;
        };
        self.stop_shell_locked(name);
    }

    fn stop_shell_locked(&self, name: &str) {
        self.stop_foreground_monitor(name);
        let child = self
            .shells
            .lock()
            .ok()
            .and_then(|mut shells| shells.remove(name));
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        } else {
            // A daemon restart loses the `Child`; the pid file survives in the runtime dir.
            self.kill_shell_from_pid(name);
        }
        let _ = fs::remove_file(self.shell_pid_path(name));
        let socket = self.shell_socket_path(name);
        if is_socket(&socket) {
            let _ = fs::remove_file(socket);
        }
    }

    fn write_shell_pid(&self, name: &str, pid: u32) {
        let path = self.shell_pid_path(name);
        let Some(parent) = path.parent() else {
            return;
        };
        if let Err(error) = ensure_private_dir(parent) {
            eprintln!("bdroidd: shell pid dir for {name}: {error}");
            return;
        }
        if let Err(error) = fs::write(&path, format!("{pid}\n")) {
            eprintln!("bdroidd: shell pid file for {name}: {error}");
        }
    }

    fn kill_shell_from_pid(&self, name: &str) {
        let Ok(text) = fs::read_to_string(self.shell_pid_path(name)) else {
            return;
        };
        let Ok(pid) = text.trim().parse::<u32>() else {
            return;
        };
        if !is_shell_process(pid, &socket_name(name)) {
            return;
        }
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status();
        // The socket node is removed by the caller; waiting briefly keeps a restart from
        // racing a compositor that still holds the old socket.
        for _ in 0..20 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                break;
            }
            std::thread::sleep(POLL);
        }
    }
}

fn display_dimension(value: Option<u32>, default: i32, key: &str) -> Result<i32, RpcError> {
    match value {
        None => Ok(default),
        Some(value) => i32::try_from(value).map_err(|_| {
            RpcError::new(
                ErrorKind::Precondition,
                format!("{key} {value} does not fit a host window"),
            )
        }),
    }
}

fn wait_for_socket(path: &Path, child: &mut Child, log: &Path) -> Result<(), RpcError> {
    let deadline = Instant::now() + SOCKET_TIMEOUT;
    loop {
        if is_socket(path) {
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!(
                        "bdroid-shell exited with {status} before binding {}",
                        path.display()
                    ),
                )
                .with_hint(format!("see {}", log.display())));
            }
            Ok(None) => {}
            Err(error) => {
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("cannot check bdroid-shell: {error}"),
                ));
            }
        }
        if Instant::now() >= deadline {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!(
                    "bdroid-shell did not bind {} within {}s",
                    path.display(),
                    SOCKET_TIMEOUT.as_secs()
                ),
            )
            .with_hint(format!("see {}", log.display())));
        }
        std::thread::sleep(POLL);
    }
}

fn clear_socket(path: &Path) -> Result<(), RpcError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => {
            fs::remove_file(path).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
        }
        Ok(_) => Err(RpcError::new(
            ErrorKind::Precondition,
            format!("{} exists and is not a socket", path.display()),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RpcError::new(ErrorKind::Internal, error.to_string())),
    }
}

fn is_socket(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_socket())
        .unwrap_or(false)
}

/// Is `pid` a `bdroid-shell` started for this socket? Guards the pid file against reuse.
fn is_shell_process(pid: u32, socket: &str) -> bool {
    let Ok(cmdline) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let args: Vec<&[u8]> = cmdline.split(|byte| *byte == 0).collect();
    let binary = args
        .first()
        .is_some_and(|arg| arg.ends_with(b"bdroid-shell"));
    let socket_arg = args
        .windows(2)
        .any(|pair| pair[0] == b"--socket" && pair[1] == socket.as_bytes());
    binary && socket_arg
}

#[cfg(test)]
mod tests;
