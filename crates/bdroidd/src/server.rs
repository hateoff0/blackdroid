// SPDX-License-Identifier: GPL-3.0-or-later
//! `Server` identity, paths, state map and the rootd client factory.

use bdroid_client::Client;
use bdroid_core::{home as default_home, socket_path as default_socket};
use bdroid_proto::{ErrorKind, Event, InstanceState, RpcError, WindowState};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

/// Per-subscriber queue. A slow client loses events instead of stalling the daemon;
/// the next delivered event is preceded by `daemon.lagged`.
pub(crate) const EVENT_QUEUE: usize = 256;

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
    "events.subscribe",
    "gpu.status",
    "image.download",
    "image.download_official",
    "image.install",
    "image.view",
    "image.use",
    "instance.create",
    "instance.delete",
    "instance.list",
    "instance.plan",
    "instance.prepare",
    "instance.repair_network",
    "instance.reset",
    "instance.status",
    "instance.up",
    "logs.subscribe",
    "logs.tail",
    "op.cancel",
    "runtime.catalog",
    "runtime.default.set",
    "runtime.download",
    "runtime.install",
    "runtime.list",
    "runtime.patches",
    "runtime.rollback",
    "runtime.use",
    "session.start",
    "translator.apply",
    "translator.download",
    "translator.list",
    "translator.remove",
    "ui.detached",
    "window.open",
];

pub const DEFAULT_ROOTD_SOCKET: &str = "/run/bdroid/rootd.sock";

pub const DEFAULT_ROOT_HOME: &str = "/var/lib/bdroid";

pub(crate) struct Subscriber {
    id: u64,
    tx: SyncSender<Event>,
    lagged: Arc<AtomicU64>,
}

impl std::fmt::Debug for Subscriber {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Subscriber")
    }
}

#[derive(Debug, Clone)]
pub struct Server {
    pub(crate) home: PathBuf,
    /// Directory with the embedded `pyclip` shim, written at construction.
    pub(crate) python_dir: Option<PathBuf>,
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
    /// Display the daemon inherited from the desktop. The session overrides
    /// `WAYLAND_DISPLAY` with the shell socket, so the clipboard shim needs the
    /// original values under separate names.
    pub(crate) host_wayland: Option<OsString>,
    pub(crate) host_runtime: Option<OsString>,
    pub(crate) config: PathBuf,
    pub(crate) states: Arc<Mutex<HashMap<String, InstanceState>>>,
    /// Host window state per instance; cleared when the shell stops.
    pub(crate) windows: Arc<Mutex<HashMap<String, WindowState>>>,
    /// Live `events.subscribe` connections; publishes are non-blocking.
    pub(crate) subscribers: Arc<Mutex<Vec<Subscriber>>>,
    pub(crate) next_subscriber: Arc<AtomicU64>,
    /// Running operations by id; the value is the cooperative cancel flag.
    pub(crate) ops: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub(crate) next_op: Arc<AtomicU64>,
    pub(crate) adb_lock: Arc<Mutex<()>>,
    pub(crate) shells: Arc<Mutex<HashMap<String, Child>>>,
    pub(crate) shell_lock: Arc<Mutex<()>>,
    /// Stop flags for the per-instance shell-exit monitors.
    pub(crate) shell_monitors: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Stop flags for the per-instance foreground-package monitors.
    pub(crate) foreground_monitors: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// In-flight start reservations for `max_running_instances`.
    pub(crate) slots: Arc<crate::limit::Slots>,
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
        let python_dir = prepare_python(&home);
        let host_wayland = std::env::var_os("WAYLAND_DISPLAY");
        let host_runtime = std::env::var_os("XDG_RUNTIME_DIR");
        Self {
            home,
            python_dir,
            root_home,
            socket,
            rootd_socket,
            lease_dir: PathBuf::from("/var/lib/misc"),
            adb_bin: PathBuf::from("adb"),
            shell_bin: PathBuf::from("bdroid-shell"),
            shell_runtime: host_runtime
                .clone()
                .map(PathBuf::from)
                .unwrap_or_else(bdroid_core::runtime_dir),
            host_wayland,
            host_runtime,
            config: bdroid_core::config_path(),
            states: Arc::new(Mutex::new(HashMap::new())),
            windows: Arc::new(Mutex::new(HashMap::new())),
            subscribers: Arc::new(Mutex::new(Vec::new())),
            next_subscriber: Arc::new(AtomicU64::new(0)),
            ops: Arc::new(Mutex::new(HashMap::new())),
            next_op: Arc::new(AtomicU64::new(0)),
            adb_lock: Arc::new(Mutex::new(())),
            shells: Arc::new(Mutex::new(HashMap::new())),
            shell_lock: Arc::new(Mutex::new(())),
            shell_monitors: Arc::new(Mutex::new(HashMap::new())),
            foreground_monitors: Arc::new(Mutex::new(HashMap::new())),
            slots: Arc::new(crate::limit::Slots::default()),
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

    /// Override the host display the clipboard shim talks to. Tests use it to keep
    /// the assertion independent of the terminal that runs the test.
    #[cfg(test)]
    pub(crate) fn with_host_display(
        mut self,
        wayland: Option<OsString>,
        runtime: Option<OsString>,
    ) -> Self {
        self.host_wayland = wayland;
        self.host_runtime = runtime;
        self
    }

    pub(crate) fn state(&self, name: &str) -> Option<InstanceState> {
        self.states
            .lock()
            .ok()
            .and_then(|states| states.get(name).copied())
    }

    pub(crate) fn set_state(&self, name: &str, state: InstanceState) {
        let changed = self
            .states
            .lock()
            .map(|mut states| states.insert(name.to_owned(), state) != Some(state))
            .unwrap_or(false);
        if changed {
            self.publish(Event::InstanceState {
                id: name.to_owned(),
                state,
            });
        }
    }

    pub(crate) fn window(&self, name: &str) -> Option<WindowState> {
        if let Some(window) = self
            .windows
            .lock()
            .ok()
            .and_then(|windows| windows.get(name).copied())
        {
            return Some(window);
        }
        // The in-memory map is empty after a daemon restart; a running shell
        // mirrors its window state next to its control socket (ADR-0046).
        if matches!(
            self.state(name),
            Some(InstanceState::Running | InstanceState::Starting | InstanceState::Frozen)
        ) {
            return self.read_shell_window(name);
        }
        None
    }

    pub(crate) fn set_window(&self, name: &str, window: WindowState) {
        let changed = self
            .windows
            .lock()
            .map(|mut windows| windows.insert(name.to_owned(), window) != Some(window))
            .unwrap_or(false);
        if changed {
            self.publish(Event::Window {
                id: name.to_owned(),
                window,
            });
        }
    }

    pub(crate) fn clear_window(&self, name: &str) {
        if let Ok(mut windows) = self.windows.lock() {
            windows.remove(name);
        }
    }

    /// Register a bounded event queue for one `events.subscribe` connection.
    pub(crate) fn subscribe(&self) -> (Receiver<Event>, Arc<AtomicU64>, u64) {
        let (tx, rx) = sync_channel(EVENT_QUEUE);
        let lagged = Arc::new(AtomicU64::new(0));
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut subscribers) = self.subscribers.lock() {
            subscribers.push(Subscriber {
                id,
                tx,
                lagged: Arc::clone(&lagged),
            });
        }
        (rx, lagged, id)
    }

    /// Remove a closed subscription before waiting for the next publish to notice.
    pub(crate) fn unsubscribe(&self, id: u64) {
        if let Ok(mut subscribers) = self.subscribers.lock() {
            subscribers.retain(|subscriber| subscriber.id != id);
        }
    }

    /// Fan out one event without blocking. A full queue increments that subscriber's
    /// lag counter; a closed queue removes the subscriber.
    pub(crate) fn publish(&self, event: Event) {
        let Ok(mut subscribers) = self.subscribers.lock() else {
            return;
        };
        subscribers.retain(|subscriber| match subscriber.tx.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                subscriber.lagged.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        });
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

/// Write the embedded `pyclip` shim into the user's data root.
///
/// Waydroid imports `pyclip` when the session starts, so the module must be on
/// `PYTHONPATH` before that process runs. A failed write only disables clipboard
/// sync; the session itself still starts.
fn prepare_python(home: &Path) -> Option<PathBuf> {
    let dir = home.join("python");
    let shim = dir.join("pyclip.py");
    let source = include_str!("../assets/pyclip.py");
    bdroid_core::ensure_private_dir(&dir).ok()?;
    if std::fs::read_to_string(&shim).ok().as_deref() != Some(source) {
        let temporary = dir.join("pyclip.py.tmp");
        std::fs::write(&temporary, source).ok()?;
        std::fs::rename(&temporary, &shim).ok()?;
    }
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::server;

    #[test]
    fn a_state_event_is_published_once_per_change() {
        let (server, _dir) = server();
        let (events, _lagged, _id) = server.subscribe();
        server.set_state("gaming", InstanceState::Running);
        server.set_state("gaming", InstanceState::Running);
        assert_eq!(
            events.try_recv().unwrap(),
            Event::InstanceState {
                id: "gaming".to_owned(),
                state: InstanceState::Running,
            }
        );
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn a_window_event_is_published_once_per_change() {
        let (server, _dir) = server();
        let (events, _lagged, _id) = server.subscribe();
        server.set_window("gaming", WindowState::Open);
        server.set_window("gaming", WindowState::Open);
        assert_eq!(
            events.try_recv().unwrap(),
            Event::Window {
                id: "gaming".to_owned(),
                window: WindowState::Open,
            }
        );
        assert!(events.try_recv().is_err());
        server.clear_window("gaming");
        assert_eq!(server.window("gaming"), None);
    }

    #[test]
    fn a_full_queue_counts_drops_instead_of_blocking() {
        let (server, _dir) = server();
        let (events, lagged, _id) = server.subscribe();
        for n in 0..EVENT_QUEUE + 5 {
            server.publish(Event::InstanceState {
                id: format!("i{n}"),
                state: InstanceState::Running,
            });
        }
        assert_eq!(lagged.load(Ordering::Relaxed), 5);
        assert_eq!(events.try_iter().count(), EVENT_QUEUE);
    }

    #[test]
    fn the_clipboard_shim_uses_the_host_display() {
        use std::os::unix::fs::PermissionsExt;

        let (server, dir) = server();
        assert!(server.home().join("python/pyclip.py").is_file());

        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let clip = dir.path().join("clip");
        let copy_display = dir.path().join("copy.display");
        let paste_display = dir.path().join("paste.display");
        let script = |name: &str, body: &str| {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script(
            "wl-copy",
            "printf '%s' \"$WAYLAND_DISPLAY\" > \"$COPY_DISPLAY\"\ncat > \"$CLIP\"",
        );
        script(
            "wl-paste",
            "printf '%s' \"$WAYLAND_DISPLAY\" > \"$PASTE_DISPLAY\"\ncat \"$CLIP\"",
        );
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let output = std::process::Command::new("python3")
            .env("PYTHONPATH", server.home().join("python"))
            .env("BDROID_HOST_WAYLAND_DISPLAY", "wayland-host")
            .env("BDROID_HOST_XDG_RUNTIME_DIR", "/run/user/1000")
            .env("PATH", path)
            .env("CLIP", &clip)
            .env("COPY_DISPLAY", &copy_display)
            .env("PASTE_DISPLAY", &paste_display)
            .arg("-c")
            .arg("import pyclip; pyclip.copy('hello'); print(pyclip.paste())")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
        assert_eq!(std::fs::read_to_string(&clip).unwrap(), "hello");
        assert_eq!(
            std::fs::read_to_string(&copy_display).unwrap(),
            "wayland-host"
        );
        assert_eq!(
            std::fs::read_to_string(&paste_display).unwrap(),
            "wayland-host"
        );
    }
}
