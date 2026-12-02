// SPDX-License-Identifier: GPL-3.0-or-later
//! Container status and start/stop through the private runtime root.

use bdroid_core::{InstanceName, instance_dir};
use bdroid_proto::{InstanceOpResult, InstanceState, InstanceStatus};
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::RootdServer;
use crate::stale::{StaleMode, kill_stale};

/// Is the supervisor's bus name owned on the system bus?
///
/// `None` means the bus could not be asked. A caller that is about to signal a process must
/// treat that as owned: killing a live owner is worse than leaving a stale process behind.
pub(crate) fn bus_owned(bus: &str) -> Option<bool> {
    let output = Command::new("busctl")
        .args(["--system", "list"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.split_whitespace().next() == Some(bus)),
    )
}

/// Wait for an instance's supervisor to release its bus name after a delete.
///
/// A `SIGTERM` runs the supervisor's stop handler first, so the name can stay owned for a
/// few seconds. Removing the tree underneath it would leave it reading a config that is
/// already gone; the caller waits for the name instead. Returns false when it never leaves.
pub(crate) fn wait_bus_released(name: &str) -> bool {
    wait_released(
        &format!("id.waydro.Container-{name}"),
        Duration::from_secs(10),
        bus_owned,
    )
}

fn wait_released<F>(bus: &str, timeout: Duration, probe: F) -> bool
where
    F: Fn(&str) -> Option<bool>,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if probe(bus) != Some(true) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    probe(bus) != Some(true)
}

/// A host without LXC has no running container. `doctor` reports the missing dependency;
/// a status query still answers instead of turning every instance operation into an I/O
/// error (the unit tests run without lxc installed).
fn lxc_output(
    result: std::io::Result<std::process::Output>,
) -> Result<Option<std::process::Output>, bdroid_core::CoreError> {
    match result {
        Ok(output) => Ok(Some(output)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(bdroid_core::CoreError::Io(error)),
    }
}

impl RootdServer {
    pub(crate) fn status(&self, name: &str) -> Result<InstanceStatus, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_instance(&self.home, name.as_str())?;
        let lxc_dir = bdroid_core::runtime_instance_dir(&self.home, name.as_str()).join("lxc");
        let container = format!("waydroid-{}", name.as_str());
        let info = Command::new("lxc-info")
            .arg("-P")
            .arg(&lxc_dir)
            .arg("-n")
            .arg(&container)
            .arg("-sH")
            .output();
        let Some(info) = lxc_output(info)? else {
            self.log("container.status", "lxc-info not found; assuming stopped");
            return Ok(InstanceStatus {
                id: name.as_str().to_owned(),
                state: InstanceState::Stopped,
                boot_completed: false,
            });
        };
        let state_text = String::from_utf8_lossy(&info.stdout).trim().to_owned();
        if state_text != "RUNNING" {
            let state = match state_text.as_str() {
                "FROZEN" => InstanceState::Frozen,
                "STARTING" => InstanceState::Starting,
                "STOPPING" | "ABORTING" => InstanceState::Stopping,
                _ => InstanceState::Stopped,
            };
            return Ok(InstanceStatus {
                id: name.as_str().to_owned(),
                state,
                boot_completed: false,
            });
        }
        let boot = Command::new("timeout")
            .arg("8")
            .arg("lxc-attach")
            .arg("-P")
            .arg(&lxc_dir)
            .arg("-n")
            .arg(&container)
            .arg("--")
            .arg("/system/bin/getprop")
            .arg("sys.boot_completed")
            .output();
        let boot_completed = boot
            .ok()
            .filter(|output| output.status.success())
            .is_some_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "1");
        Ok(InstanceStatus {
            id: name.as_str().to_owned(),
            // `state` follows the container. Android may still be booting, but the
            // guest is already running; `boot_completed` reports the boot phase.
            state: InstanceState::Running,
            boot_completed,
        })
    }

    pub(crate) fn container(
        &self,
        name: &str,
        start: bool,
        uid: u32,
        pointer: bool,
    ) -> Result<InstanceOpResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let record = bdroid_core::load_instance(&self.home, name.as_str())?;
        if start {
            self.validate_instance_images(&record.config)?;
        }
        let runtime = self.runtime_for_config(&record.config)?;
        let action = if start { "start" } else { "stop" };
        if start {
            kill_stale(self, name.as_str(), StaleMode::Start);
            let cfg =
                bdroid_core::runtime_instance_dir(&self.home, name.as_str()).join("waydroid.cfg");
            if cfg.is_file() {
                self.apply_waydroid_options(&cfg, &record.config.waydroid)?;
            }
            // glibc-shim binds the staged driver files by version. After a driver update
            // the guest would start with an old EGL stack (black screen), so refuse early.
            if bdroid_core::cfg_value(&cfg, "waydroid", "nvidia_driver_mode").as_deref()
                == Some("glibc-shim")
                && let Some(reason) = bdroid_core::gpu::glibc_shim_mismatch(&self.home)
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "{reason}; run `bdroid gpu switch glibc-shim`, then `bdroid prepare {}`",
                    name.as_str()
                )));
            }
            match record.config.waydroid.data_size_mib {
                Some(size) => self.prepare_data_image(name.as_str(), size)?,
                None => {
                    if let Err(error) = self.install_adb_key(name.as_str()) {
                        self.log("adb.key.fail", &error.to_string());
                    }
                }
            }
            self.bridge_rules(name.as_str(), true)?;
        }
        let log = instance_dir(&self.home, name.as_str()).join("container.log");
        self.log("container", &format!("{action} {}", name.as_str()));
        if let Some(parent) = log.parent() {
            fs::create_dir_all(parent)?;
        }
        if start {
            if pointer && let Err(error) = crate::pointer::start(&self.home, name.as_str(), uid) {
                self.log("pointer.fail", &error);
            }
            let bus = format!("id.waydro.Container-{}", name.as_str());
            if bus_owned(&bus) == Some(true) {
                // This instance's supervisor is already alive and owns its name. Spawning a
                // second one only logs "Container service is already running", exits and
                // leaves a zombie; the session can use the live supervisor as it is.
                return Ok(InstanceOpResult {
                    id: name.as_str().to_owned(),
                    state: "running".to_owned(),
                    warning: None,
                });
            }
            let cfg =
                bdroid_core::runtime_instance_dir(&self.home, name.as_str()).join("waydroid.cfg");
            if let Some((key, old, new)) = crate::gpu::pin_render_node(&cfg, runtime.family)? {
                self.log(
                    "gpu.render_node",
                    &format!("{}: {key} {old} -> {new}", name.as_str()),
                );
            }
            let out = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)?;
            let errors = out.try_clone()?;
            let child = Command::new(&runtime.python)
                .arg(&runtime.waydroid)
                .arg("-n")
                .arg(name.as_str())
                .arg("container")
                .arg(action)
                .env("WAYDROID_ROOT", &self.home)
                .stdin(Stdio::null())
                .stdout(Stdio::from(out))
                .stderr(Stdio::from(errors))
                .spawn()
                .map_err(bdroid_core::CoreError::Io)?;
            let pid = child.id();
            // The supervisor is long-lived and can be signalled by the runtime or an operator.
            // A waiter thread reaps it whenever it exits; otherwise every stopped instance
            // leaves a zombie in rootd's process table for the rest of the daemon's life.
            std::thread::spawn(move || {
                let mut child = child;
                let _ = child.wait();
            });
            // The daemon starts the session as soon as this returns, and the session exits
            // immediately when the supervisor does not own its bus name yet. With several
            // instances started back to back that race reported "session is Stopped".
            if !self.bus_wait.is_zero() {
                let deadline = Instant::now() + self.bus_wait;
                while Instant::now() < deadline && bus_owned(&bus) != Some(true) {
                    std::thread::sleep(Duration::from_millis(250));
                }
                if bus_owned(&bus) != Some(true) {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "container service {bus} did not appear; inspect {}",
                        log.display()
                    )));
                }
            }
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: format!("starting pid {pid}"),
                warning: None,
            })
        } else {
            kill_stale(self, name.as_str(), StaleMode::Stop);
            let output = Command::new("timeout")
                .arg("35")
                .arg(&runtime.python)
                .arg(&runtime.waydroid)
                .arg("-n")
                .arg(name.as_str())
                .arg("container")
                .arg(action)
                .env("WAYDROID_ROOT", &self.home)
                .output()
                .map_err(bdroid_core::CoreError::Io)?;
            if !output.status.success() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "waydroid container stop failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
            let _ = self.bridge_rules(name.as_str(), false);
            crate::pointer::stop(&self.home, name.as_str());
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: "stopped".to_owned(),
                warning: None,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootdServer;

    #[test]
    fn a_missing_lxc_binary_means_stopped() {
        let error = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(lxc_output(Err(error)).unwrap().is_none());
        let error = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(lxc_output(Err(error)).is_err());
    }

    #[test]
    fn a_released_bus_finishes_a_delete_wait() {
        assert!(wait_released("bus", Duration::ZERO, |_| Some(false)));
        assert!(wait_released("bus", Duration::ZERO, |_| None));
        assert!(!wait_released("bus", Duration::ZERO, |_| Some(true)));

        let probes = std::cell::Cell::new(0);
        let eventually = |_: &str| {
            probes.set(probes.get() + 1);
            if probes.get() > 2 {
                Some(false)
            } else {
                Some(true)
            }
        };
        assert!(wait_released("bus", Duration::from_secs(2), eventually));
    }
    use crate::config::Runtime;
    use crate::test_support::*;
    use bdroid_proto::Request;
    use std::path::PathBuf;

    #[test]
    fn runtime_init_start_and_stop_use_the_private_root() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("images")).unwrap();
        std::fs::write(home.join("images/system.img"), b"s").unwrap();
        std::fs::write(home.join("images/vendor.img"), b"v").unwrap();
        let log = dir.path().join("runtime.log");
        let script = dir.path().join("waydroid.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n\
                 if [ \"$3\" = init ]; then\n\
                   d=\"$WAYDROID_ROOT/$2/lxc/waydroid-$2\"\n\
                   mkdir -p \"$d\"\n\
                   printf 'lxc.net.0.link = waydroid-%s\\n' \"$2\" > \"$d/config\"\n\
                 fi\n",
                log.display()
            ),
        )
        .unwrap();
        let runtime = Runtime {
            id: None,
            family: None,
            python: PathBuf::from("/bin/sh"),
            waydroid: script,
            images: home.join("images"),
        };
        let server = RootdServer::with_runtime(
            home.clone(),
            dir.path().join("run/rootd.sock"),
            vec![1000],
            Some(runtime),
        )
        .with_bus_wait(std::time::Duration::ZERO)
        .with_firewall(bdroid_core::Plan::direct("true"));
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "gaming", "mode": "shell", "scale": "fit"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let response = server.handle(
            &Request::new(
                3,
                "container.start",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{:?}", response.error);
        let response = server.handle(
            &Request::new(
                4,
                "container.stop",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        std::thread::sleep(std::time::Duration::from_millis(100));
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("-n gaming init"));
        assert!(text.contains("-n gaming container start"));
        assert!(text.contains("-n gaming container stop"));
    }
}
