// SPDX-License-Identifier: GPL-3.0-or-later
//! `RootdServer` identity, paths, tunneled dirs and the event log.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::{
    ALLOWLIST, DEFAULT_HOME, DEFAULT_IMAGES, DEFAULT_RUNTIMES, DEFAULT_SOCKET, Runtime,
    load_allowlist, load_runtime,
};

#[derive(Debug, Clone)]
pub struct RootdServer {
    pub(crate) home: PathBuf,
    pub(crate) socket: PathBuf,
    pub(crate) allow: Vec<u32>,
    pub(crate) runtime: Option<Runtime>,
    pub(crate) runtimes_dir: PathBuf,
    pub(crate) images_dir: PathBuf,
    pub(crate) dbus_dir: Option<PathBuf>,
    pub(crate) version: String,
    /// How long `container.start` waits for the supervisor's bus name; tests set zero.
    pub(crate) bus_wait: Duration,
    /// Serializes read-modify-write of the shared published firewall status.
    pub(crate) firewall_lock: Arc<Mutex<()>>,
    /// Tests replace host firewall detection; production always probes the host.
    #[cfg(test)]
    pub(crate) firewall_override: Option<bdroid_core::Plan>,
}

impl RootdServer {
    pub fn new(home: PathBuf, socket: PathBuf, allow: Vec<u32>) -> Self {
        Self::with_runtime(home, socket, allow, None)
    }

    pub fn with_runtime(
        home: PathBuf,
        socket: PathBuf,
        allow: Vec<u32>,
        runtime: Option<Runtime>,
    ) -> Self {
        Self {
            home,
            socket,
            allow,
            runtime,
            runtimes_dir: PathBuf::from(DEFAULT_RUNTIMES),
            images_dir: PathBuf::from(DEFAULT_IMAGES),
            dbus_dir: None,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            bus_wait: Duration::from_secs(20),
            firewall_lock: Arc::new(Mutex::new(())),
            #[cfg(test)]
            firewall_override: None,
        }
    }

    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::with_runtime(
            PathBuf::from(DEFAULT_HOME),
            PathBuf::from(DEFAULT_SOCKET),
            load_allowlist(Path::new(ALLOWLIST))?,
            load_runtime(Path::new(ALLOWLIST))?,
        ))
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn with_runtimes_dir(mut self, dir: PathBuf) -> Self {
        self.runtimes_dir = dir;
        self
    }

    pub fn with_images_dir(mut self, dir: PathBuf) -> Self {
        self.images_dir = dir;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_bus_wait(mut self, wait: Duration) -> Self {
        self.bus_wait = wait;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_firewall(mut self, plan: bdroid_core::Plan) -> Self {
        self.firewall_override = Some(plan);
        self
    }

    pub fn with_dbus_dir(mut self, dir: PathBuf) -> Self {
        self.dbus_dir = Some(dir);
        self
    }

    pub(crate) fn log(&self, event: &str, message: &str) {
        let dir = self.home.join("logs");
        let _ = fs::create_dir_all(&dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let path = dir.join("rootd.log");
        if fs::metadata(&path).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
            let _ = fs::rename(&path, dir.join("rootd.log.1"));
        }
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{stamp} {event} {message}");
        }
    }

    pub(crate) fn log_tail(&self, name: &str, file: &str, lines: usize) -> String {
        let path = bdroid_core::runtime_instance_dir(&self.home, name).join(file);
        let text = fs::read_to_string(path).unwrap_or_default();
        let mut tail: Vec<&str> = text.lines().rev().take(lines).collect();
        tail.reverse();
        tail.join("\n")
    }
}
