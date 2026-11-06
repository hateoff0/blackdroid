// SPDX-License-Identifier: GPL-3.0-or-later
//! Container status and start/stop through the private runtime root.

use bdroid_core::{InstanceName, instance_dir};
use bdroid_proto::{InstanceOpResult, InstanceState, InstanceStatus};
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::RootdServer;
use nix::unistd::{Uid, User};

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
    /// Create the fixed-size data image and put the ADB key inside it before the runtime
    /// starts: the runtime mounts the image over the data dir, so a key written to the dir
    /// first would be hidden. A pre-existing non-empty data dir is not hidden silently
    /// (only this product's own ADB key staging is replaced).
    pub(crate) fn prepare_data_image(
        &self,
        name: &str,
        size_mb: u32,
    ) -> Result<(), bdroid_core::CoreError> {
        let Some(uid) = self.allow.iter().copied().find(|uid| *uid != 0) else {
            return Ok(());
        };
        let Some(user) = User::from_uid(Uid::from_raw(uid)).ok().flatten() else {
            return Ok(());
        };
        let data = user
            .dir
            .join(".local/share")
            .join(format!("waydroid-{name}"))
            .join("data");
        let image = bdroid_core::runtime_instance_dir(&self.home, name).join("data.img");
        if !image.is_file() {
            if data.is_dir() && !data_dir_only_has_adb_staging(&data) {
                return Err(bdroid_core::CoreError::Config(format!(
                    "refusing to mount a fresh data image over non-empty {}; \
                     move the data or unset data_size",
                    data.display()
                )));
            }
            let _ = fs::remove_dir_all(&data);
            fs::create_dir_all(&data)?;
            let file = fs::File::create(&image)?;
            file.set_len(u64::from(size_mb) * 1024 * 1024)?;
            let status = Command::new("mkfs.ext4")
                .args(["-q", "-F"])
                .arg(&image)
                .status()
                .map_err(bdroid_core::CoreError::Io)?;
            if !status.success() {
                let _ = fs::remove_file(&image);
                return Err(bdroid_core::CoreError::Config(format!(
                    "mkfs.ext4 failed for {}",
                    image.display()
                )));
            }
        }
        fs::create_dir_all(&data)?;
        let status = Command::new("mount")
            .arg("-o")
            .arg("loop")
            .arg(&image)
            .arg(&data)
            .status()
            .map_err(bdroid_core::CoreError::Io)?;
        if !status.success() {
            return Err(bdroid_core::CoreError::Config(format!(
                "cannot mount {} at {}",
                image.display(),
                data.display()
            )));
        }
        let installed = self.install_adb_key(name);
        let _ = Command::new("umount").arg(&data).status();
        installed
    }
}

/// True for an empty dir or one holding only the key file this product stages at
/// `<data>/misc/adb/adb_keys`; anything else is user data that must not be hidden.
fn data_dir_only_has_adb_staging(data: &std::path::Path) -> bool {
    fn names(path: &std::path::Path) -> Option<Vec<String>> {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        Some(names)
    }
    let Some(top) = names(data) else {
        return false;
    };
    if top.is_empty() {
        return true;
    }
    if top != ["misc"] || !data.join("misc").is_dir() {
        return false;
    }
    let Some(misc) = names(&data.join("misc")) else {
        return false;
    };
    if misc != ["adb"] || !data.join("misc/adb").is_dir() {
        return false;
    }
    names(&data.join("misc/adb")).is_some_and(|names| names == ["adb_keys"])
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
    use crate::config::Runtime;
    use crate::test_support::*;
    use bdroid_proto::Request;
    use std::path::PathBuf;

    #[test]
    fn only_the_product_adb_staging_may_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        assert!(super::data_dir_only_has_adb_staging(&data));
        std::fs::create_dir_all(data.join("misc/adb")).unwrap();
        std::fs::write(data.join("misc/adb/adb_keys"), b"k").unwrap();
        assert!(super::data_dir_only_has_adb_staging(&data));
        std::fs::write(data.join("misc/userdata"), b"x").unwrap();
        assert!(!super::data_dir_only_has_adb_staging(&data));
    }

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
