// SPDX-License-Identifier: GPL-3.0-or-later
//! Container status and start/stop through the private runtime root.

use bdroid_core::{InstanceName, instance_dir};
use bdroid_proto::{InstanceOpResult, InstanceState, InstanceStatus};
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::RootdServer;

/// Is the supervisor's bus name owned on the system bus?
fn bus_owned(bus: &str) -> bool {
    Command::new("busctl")
        .args(["--system", "list"])
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.split_whitespace().next() == Some(bus))
        })
        .unwrap_or(false)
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
            .output()
            .map_err(bdroid_core::CoreError::Io)?;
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
            state: if boot_completed {
                InstanceState::Running
            } else {
                InstanceState::Starting
            },
            boot_completed,
        })
    }

    pub(crate) fn container(
        &self,
        name: &str,
        start: bool,
    ) -> Result<InstanceOpResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let record = bdroid_core::load_instance(&self.home, name.as_str())?;
        if start {
            self.validate_instance_images(&record.config)?;
        }
        let runtime = self.runtime_for_config(&record.config)?;
        let action = if start { "start" } else { "stop" };
        if start {
            self.kill_stale(name.as_str(), false);
            match record.config.waydroid.data_size_mib {
                Some(size) => self.prepare_data_image(name.as_str(), size)?,
                None => {
                    let _ = self.install_adb_key(name.as_str());
                }
            }
            self.bridge_rules(name.as_str(), true);
        }
        let log = instance_dir(&self.home, name.as_str()).join("container.log");
        self.log("container", &format!("{action} {}", name.as_str()));
        if let Some(parent) = log.parent() {
            fs::create_dir_all(parent)?;
        }
        if start {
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
            // The daemon starts the session as soon as this returns, and the session exits
            // immediately when the supervisor does not own its bus name yet. With several
            // instances started back to back that race reported "session is Stopped".
            let bus = format!("id.waydro.Container-{}", name.as_str());
            if !self.bus_wait.is_zero() {
                let deadline = Instant::now() + self.bus_wait;
                while Instant::now() < deadline && !bus_owned(&bus) {
                    std::thread::sleep(Duration::from_millis(250));
                }
                if !bus_owned(&bus) {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "container service {bus} did not appear; inspect {}",
                        log.display()
                    )));
                }
            }
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: format!("starting pid {}", child.id()),
            })
        } else {
            self.kill_stale(name.as_str(), true);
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
            self.bridge_rules(name.as_str(), false);
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: "stopped".to_owned(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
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
            format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n", log.display()),
        )
        .unwrap();
        let runtime = Runtime {
            id: None,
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
        .with_bus_wait(std::time::Duration::ZERO);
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
        assert!(response.error.is_none());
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
