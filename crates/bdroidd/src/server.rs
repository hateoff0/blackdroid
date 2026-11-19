// SPDX-License-Identifier: GPL-3.0-or-later
//! `Server` identity, paths, state map and the rootd client factory.

use bdroid_client::Client;
use bdroid_core::{home as default_home, socket_path as default_socket};
use bdroid_proto::{ErrorKind, InstanceState, RpcError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub const FEATURES: &[&str] = &[
    "adb.connect",
    "adb.install",
    "adb.pull",
    "adb.push",
    "adb.screenshot",
    "adb.shell",
    "adb.start",
    "adb.stop",
    "adb.ui_dump",
    "adb.uninstall",
    "cache.clean",
    "cache.list",
    "container.start",
    "container.stop",
    "daemon.status",
    "image.cached.list",
    "image.catalog",
    "image.download",
    "image.download_official",
    "image.list",
    "image.use",
    "instance.create",
    "instance.delete",
    "instance.list",
    "instance.plan",
    "instance.prepare",
    "instance.reset",
    "instance.status",
    "instance.up",
    "runtime.catalog",
    "runtime.default.set",
    "runtime.download",
    "runtime.list",
    "runtime.rollback",
    "runtime.use",
    "session.start",
    "translator.apply",
    "translator.download",
    "translator.list",
    "translator.remove",
];

pub const DEFAULT_ROOTD_SOCKET: &str = "/run/bdroid/rootd.sock";

pub const DEFAULT_ROOT_HOME: &str = "/var/lib/bdroid";

#[derive(Debug, Clone)]
pub struct Server {
    pub(crate) home: PathBuf,
    pub(crate) root_home: PathBuf,
    pub(crate) socket: PathBuf,
    pub(crate) rootd_socket: PathBuf,
    pub(crate) lease_dir: PathBuf,
    pub(crate) adb_bin: PathBuf,
    pub(crate) shell_bin: PathBuf,
    /// `$XDG_RUNTIME_DIR`: the directory Waydroid joins with `WAYLAND_DISPLAY` and bind
    /// mounts into the guest, so the shell socket must live here rather than in
    /// `bdroid_core::runtime_dir()`.
    pub(crate) shell_runtime: PathBuf,
    pub(crate) config: PathBuf,
    pub(crate) states: Arc<Mutex<HashMap<String, InstanceState>>>,
    pub(crate) adb_lock: Arc<Mutex<()>>,
    pub(crate) shells: Arc<Mutex<HashMap<String, Child>>>,
    pub(crate) shell_lock: Arc<Mutex<()>>,
    /// Stop flags for the per-instance shell-exit monitors.
    pub(crate) shell_monitors: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Stop flags for the per-instance foreground-package monitors.
    pub(crate) foreground_monitors: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub(crate) version: String,
}

impl Server {
    pub fn new(home: PathBuf, socket: PathBuf, rootd_socket: PathBuf) -> Self {
        Self::with_root_home(home, PathBuf::from(DEFAULT_ROOT_HOME), socket, rootd_socket)
    }

    pub fn with_root_home(
        home: PathBuf,
        root_home: PathBuf,
        socket: PathBuf,
        rootd_socket: PathBuf,
    ) -> Self {
        Self {
            home,
            root_home,
            socket,
            rootd_socket,
            lease_dir: PathBuf::from("/var/lib/misc"),
            adb_bin: PathBuf::from("adb"),
            shell_bin: PathBuf::from("bdroid-shell"),
            shell_runtime: std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(bdroid_core::runtime_dir),
            config: bdroid_core::config_path(),
            states: Arc::new(Mutex::new(HashMap::new())),
            adb_lock: Arc::new(Mutex::new(())),
            shells: Arc::new(Mutex::new(HashMap::new())),
            shell_lock: Arc::new(Mutex::new(())),
            shell_monitors: Arc::new(Mutex::new(HashMap::new())),
            foreground_monitors: Arc::new(Mutex::new(HashMap::new())),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    pub fn from_env() -> Self {
        Self::with_root_home(
            default_home(),
            PathBuf::from(DEFAULT_ROOT_HOME),
            default_socket(),
            PathBuf::from(DEFAULT_ROOTD_SOCKET),
        )
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn rootd_socket(&self) -> &Path {
        &self.rootd_socket
    }

    pub fn root_home(&self) -> &Path {
        &self.root_home
    }

    pub fn with_lease_dir(mut self, dir: PathBuf) -> Self {
        self.lease_dir = dir;
        self
    }

    pub fn with_adb_bin(mut self, bin: PathBuf) -> Self {
        self.adb_bin = bin;
        self
    }

    pub fn with_shell_bin(mut self, bin: PathBuf) -> Self {
        self.shell_bin = bin;
        self
    }

    /// Override `$XDG_RUNTIME_DIR` for the shell socket and the Waydroid session handoff.
    pub fn with_shell_runtime(mut self, dir: PathBuf) -> Self {
        self.shell_runtime = dir;
        self
    }

    pub fn with_config_path(mut self, path: PathBuf) -> Self {
        self.config = path;
        self
    }

    pub(crate) fn state(&self, name: &str) -> Option<InstanceState> {
        self.states
            .lock()
            .ok()
            .and_then(|states| states.get(name).copied())
    }

    pub(crate) fn set_state(&self, name: &str, state: InstanceState) {
        if let Ok(mut states) = self.states.lock() {
            states.insert(name.to_owned(), state);
        }
    }

    /// Forget the cached state so the next `instance.list` asks rootd again.
    pub(crate) fn clear_state(&self, name: &str) {
        if let Ok(mut states) = self.states.lock() {
            states.remove(name);
        }
    }

    pub(crate) fn rootd(&self) -> Result<Client, RpcError> {
        let mut last = None;
        for _ in 0..100 {
            match Client::connect(&self.rootd_socket) {
                Ok(client) => return Ok(client),
                Err(e) => {
                    let retry = matches!(
                        &e,
                        bdroid_client::ClientError::Io(io)
                            if io.kind() == std::io::ErrorKind::ConnectionRefused
                    );
                    last = Some(e.to_string());
                    if !retry {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        Err(RpcError::new(
            ErrorKind::RootdUnavailable,
            last.unwrap_or_else(|| "rootd is not reachable".to_owned()),
        )
        .with_hint("check bdroid-rootd and this uid in /etc/bdroid/rootd.toml"))
    }
}
