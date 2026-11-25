// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance `bdroid-shell`: socket handoff, process supervision and cleanup.
//!
//! The guest session joins `$XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY`, then bind mounts that
//! socket into the container as `wayland-0`. The socket therefore has to exist before the
//! session starts, and it has to live directly in `$XDG_RUNTIME_DIR`, not in the daemon's
//! private `bdroid/` runtime directory.

use bdroid_core::ensure_private_dir;
use bdroid_proto::{ErrorKind, InstanceConfig, InstanceState, RpcError, WindowState};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::server::Server;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(5);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);
const EXIT_POLL: Duration = Duration::from_millis(250);

fn socket_name(name: &str) -> String {
    format!("bdroid-{name}")
}

enum ShellState {
    Running,
    Gone,
    Exited(String),
}

impl Server {
    fn shell_socket_path(&self, name: &str) -> PathBuf {
        self.shell_runtime.join(socket_name(name))
    }

    fn shell_pid_path(&self, name: &str) -> PathBuf {
        self.shell_dir().join(format!("{name}.pid"))
    }

    fn shell_dir(&self) -> PathBuf {
        self.shell_runtime.join("bdroid-shells")
    }

    /// The shell's control socket: the daemon asks it to reopen a detached window.
    fn shell_control_path(&self, name: &str) -> PathBuf {
        self.shell_dir().join(format!("{name}.ctl"))
    }

    /// Window state mirrored by the shell, used after a daemon restart.
    fn shell_window_path(&self, name: &str) -> PathBuf {
        self.shell_dir().join(format!("{name}.window"))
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
        ensure_private_dir(&self.shell_dir())
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let socket_path = self.shell_socket_path(name);
        clear_socket(&socket_path)?;
        let control = self.shell_control_path(name);
        let _ = fs::remove_file(&control);
        let _ = fs::remove_file(self.shell_window_path(name));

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
        let headless = cfg.display.mode == bdroid_proto::DisplayMode::Headless;
        let keymap = if headless {
            None
        } else {
            self.keymap_path(name)
        };
        if let Some(path) = &keymap
            && path.is_file()
        {
            bdroid_core::keymap::KeymapProfile::load(path).map_err(|error| {
                RpcError::new(
                    ErrorKind::Precondition,
                    format!("keymap {}: {error}", path.display()),
                )
            })?;
        }
        let profiles = if headless {
            None
        } else {
            self.keymap_profiles_dir(name)
        };
        let user = self.user_config()?;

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
            .arg("--name")
            .arg(name)
            .arg("--daemon-socket")
            .arg(&self.socket);
        command.arg("--control-socket").arg(&control);
        command.arg("--config").arg(&self.config);
        command
            .arg("--key-sidebar")
            .arg(&user.key_sidebar)
            .arg("--key-fullscreen")
            .arg(&user.key_fullscreen)
            .arg("--panel-position")
            .arg(match user.panel_position {
                bdroid_core::PanelPosition::Left => "left",
                bdroid_core::PanelPosition::Right => "right",
            });
        if !headless && !user.sidebar {
            command.arg("--no-sidebar");
        }
        if headless {
            command.arg("--headless");
        } else {
            command
                .arg("--pointer-socket")
                .arg(bdroid_core::pointer_socket_path(name))
                .arg("--foreground")
                .arg(self.foreground_path(name));
        }
        if let Some(path) = &keymap {
            command.arg("--keymap").arg(path);
        }
        if let Some(path) = &profiles {
            command.arg("--profiles").arg(path);
        }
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
        self.start_shell_monitor(name);
        if !headless {
            self.start_foreground_monitor(name);
        }
        self.set_window(
            name,
            if headless {
                WindowState::Headless
            } else {
                WindowState::Open
            },
        );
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
        self.stop_shell_monitor(name);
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
        self.clear_window(name);
        let _ = fs::remove_file(self.shell_control_path(name));
        let _ = fs::remove_file(self.shell_window_path(name));
    }

    /// Ask the live shell to recreate its host window (ADR-0046). The guest is not
    /// restarted; only the compositor's window and EGL surface are new.
    pub(crate) fn open_shell_window(&self, name: &str) -> Result<(), RpcError> {
        let path = self.shell_control_path(name);
        let mut stream = UnixStream::connect(&path).map_err(|error| {
            RpcError::new(
                ErrorKind::State,
                format!("shell control socket {}: {error}", path.display()),
            )
            .with_hint("the shell is not running; start the instance")
        })?;
        let _ = stream.set_read_timeout(Some(CONTROL_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CONTROL_TIMEOUT));
        stream.write_all(b"open\n").map_err(|error| {
            RpcError::new(
                ErrorKind::Internal,
                format!("cannot ask the shell: {error}"),
            )
        })?;
        let mut reply = String::new();
        BufReader::new(stream)
            .read_line(&mut reply)
            .map_err(|error| {
                RpcError::new(
                    ErrorKind::StartFailed,
                    format!("the shell did not answer in time: {error}"),
                )
                .with_hint("the guest keeps running; retry or stop and start the instance")
            })?;
        let reply = reply.trim();
        if reply == "window open" {
            return Ok(());
        }
        let message = reply.strip_prefix("error ").unwrap_or(reply);
        Err(RpcError::new(ErrorKind::StartFailed, message.to_owned())
            .with_hint("the guest keeps running; retry or stop and start the instance"))
    }

    /// Window state mirrored by the shell, so a daemon restart does not lose it.
    pub(crate) fn read_shell_window(&self, name: &str) -> Option<WindowState> {
        let text = fs::read_to_string(self.shell_window_path(name)).ok()?;
        match text.trim() {
            "open" => Some(WindowState::Open),
            "detached" => Some(WindowState::Detached),
            "headless" => Some(WindowState::Headless),
            _ => None,
        }
    }

    fn start_shell_monitor(&self, name: &str) {
        let Ok(mut monitors) = self.shell_monitors.lock() else {
            return;
        };
        if monitors.contains_key(name) {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        monitors.insert(name.to_owned(), Arc::clone(&stop));
        drop(monitors);
        let server = self.clone();
        let owned = name.to_owned();
        let label = owned.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("bdroid-shell-exit".to_owned())
            .spawn(move || server.monitor_shell(&owned, &stop))
        {
            eprintln!("bdroidd: cannot start the shell monitor for {label}: {error}");
            self.stop_shell_monitor(&label);
        }
    }

    fn stop_shell_monitor(&self, name: &str) {
        if let Ok(mut monitors) = self.shell_monitors.lock()
            && let Some(stop) = monitors.remove(name)
        {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Remove the monitor entry only if it still belongs to this thread. A restart replaces
    /// the entry, and an intentional stop removes it before killing the child.
    fn claim_shell_exit(&self, name: &str, stop: &Arc<AtomicBool>) -> bool {
        let Ok(mut monitors) = self.shell_monitors.lock() else {
            return false;
        };
        match monitors.get(name) {
            Some(current) if Arc::ptr_eq(current, stop) => {
                monitors.remove(name);
                true
            }
            _ => false,
        }
    }

    fn monitor_shell(&self, name: &str, stop: &Arc<AtomicBool>) {
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match self.exited_shell(name) {
                ShellState::Gone => return,
                ShellState::Running => {}
                ShellState::Exited(status) => {
                    self.shell_exited(name, &status, stop);
                    return;
                }
            }
            for _ in 0..EXIT_POLL.as_millis() / POLL.as_millis() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(POLL);
            }
        }
    }

    /// Reap the child and drop its registry entry.
    fn exited_shell(&self, name: &str) -> ShellState {
        let Ok(mut shells) = self.shells.lock() else {
            return ShellState::Gone;
        };
        let exited = {
            let Some(child) = shells.get_mut(name) else {
                return ShellState::Gone;
            };
            match child.try_wait() {
                Ok(Some(status)) => ShellState::Exited(status.to_string()),
                Ok(None) => return ShellState::Running,
                Err(error) => ShellState::Exited(format!("cannot check: {error}")),
            }
        };
        shells.remove(name);
        exited
    }

    fn shell_exited(&self, name: &str, status: &str, stop: &Arc<AtomicBool>) {
        if !self.claim_shell_exit(name, stop) {
            return;
        }
        eprintln!("bdroidd: shell for {name} is gone ({status}); stopping the instance");
        self.stop_foreground_monitor(name);
        let _ = fs::remove_file(self.shell_pid_path(name));
        let socket = self.shell_socket_path(name);
        if is_socket(&socket) {
            let _ = fs::remove_file(socket);
        }
        self.clear_window(name);
        self.stop_after_shell_exit(name);
    }

    /// Closing the window exits the shell; the guest has no display after that, so the
    /// instance must not keep running. An intentional stop removes the child from the
    /// registry first, which is how the monitor tells the two cases apart.
    fn stop_after_shell_exit(&self, name: &str) {
        if matches!(
            self.state(name),
            Some(InstanceState::Stopped | InstanceState::Stopping)
        ) {
            return;
        }
        self.set_state(name, InstanceState::Stopping);
        let stopped = self.rootd().and_then(|mut client| {
            client
                .stop_container(name)
                .map_err(|error| RpcError::new(ErrorKind::State, error.to_string()))
        });
        self.stop_adb(name);
        match stopped {
            Ok(_) => self.set_state(name, InstanceState::Stopped),
            Err(error) => {
                eprintln!("bdroidd: cannot stop {name} after its shell exited: {error:?}");
                // Do not cache a state we could not reach; the next list asks rootd.
                self.clear_state(name);
            }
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
