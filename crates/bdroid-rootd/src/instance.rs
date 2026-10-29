// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance preparation: validated `instance.toml`, adb port, dbus policy.

use bdroid_core::{InstanceName, default_config, instance_dir};
use bdroid_proto::{PrepareInstanceParams, PrepareInstanceResult};
use nix::unistd::{Uid, User};
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::server::RootdServer;

fn write_dbus_policy(dir: &Path, name: &str) -> Result<(), bdroid_core::CoreError> {
    fs::create_dir_all(dir)?;
    let policy = format!(
        r#"<!DOCTYPE busconfig PUBLIC
 "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
    <policy user="root">
        <allow own="id.waydro.Container-{name}"/>
    </policy>
    <policy context="default">
        <allow send_destination="id.waydro.Container-{name}"/>
        <allow receive_sender="id.waydro.Container-{name}"/>
    </policy>
</busconfig>
"#
    );
    fs::write(dir.join(format!("bdroid-{name}.conf")), policy)?;
    Ok(())
}

impl RootdServer {
    pub(crate) fn prepare(
        &self,
        params: &PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        self.log("instance.prepare.start", name.as_str());
        let dir = instance_dir(&self.home, name.as_str());
        if let Ok(meta) = fs::symlink_metadata(&dir)
            && meta.file_type().is_symlink()
        {
            return Err(bdroid_core::CoreError::Config(format!(
                "{} is a symlink; refusing",
                dir.display()
            )));
        }
        fs::create_dir_all(&dir)?;
        let _port_guard = self
            .port_lock
            .lock()
            .map_err(|_| bdroid_core::CoreError::Config("adb port lock poisoned".to_owned()))?;
        let mut config = default_config(&name);
        config.display.mode = params.mode;
        config.display.scale = params.scale;
        config.adb.port = self.allocate_adb_port(name.as_str())?;
        config.runtime_id = self.runtime.as_ref().and_then(|runtime| runtime.id.clone());
        config.runtime = if config.runtime_id.is_none() {
            self.runtime
                .as_ref()
                .map(|runtime| bdroid_proto::RuntimeSection {
                    python: runtime.python.display().to_string(),
                    waydroid: runtime.waydroid.display().to_string(),
                })
        } else {
            None
        };
        if let Some(dbus_dir) = &self.dbus_dir {
            write_dbus_policy(dbus_dir, name.as_str())?;
            let _ = Command::new("systemctl").args(["reload", "dbus"]).status();
        }
        let text =
            toml::to_string(&config).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let temporary = dir.join(".instance.toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, dir.join(bdroid_core::INSTANCE_FILE))?;
        match self.runtime_for_config(&config) {
            Ok(runtime) => {
                self.log("instance.prepare.init", name.as_str());
                self.init_runtime(&runtime, name.as_str())?;
            }
            Err(e) if config.runtime_id.is_none() && self.runtime.is_none() => {
                let _ = e;
            }
            Err(e) => return Err(e),
        }
        self.log("instance.prepare.ok", name.as_str());
        Ok(PrepareInstanceResult {
            id: name.as_str().to_owned(),
            name: name.as_str().to_owned(),
        })
    }

    pub(crate) fn allocate_adb_port(&self, name: &str) -> Result<u16, bdroid_core::CoreError> {
        let mut used = Vec::new();
        let instances = self.home.join("instances");
        if let Ok(entries) = fs::read_dir(&instances) {
            for entry in entries.flatten() {
                let id = entry.file_name();
                let Some(id) = id.to_str() else { continue };
                if id == name {
                    continue;
                }
                if let Ok(record) = bdroid_core::load_instance(&self.home, id) {
                    used.push(record.config.adb.port);
                }
            }
        }
        for port in 5555..=5599 {
            if used.contains(&port) {
                continue;
            }
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                return Ok(port);
            }
        }
        Err(bdroid_core::CoreError::Config(
            "no free adb port in 5555..=5599".to_owned(),
        ))
    }

    pub(crate) fn validate_instance_images(
        &self,
        config: &bdroid_proto::InstanceConfig,
    ) -> Result<(), bdroid_core::CoreError> {
        let (Some(system), Some(vendor)) = (
            config.image_system.as_deref(),
            config.image_vendor.as_deref(),
        ) else {
            return Ok(());
        };
        for id in [system, vendor] {
            bdroid_core::load_image_manifest(&self.images_dir, id)?;
            for file in ["system.img", "vendor.img"] {
                let path = self.images_dir.join(id).join(file);
                let meta = fs::symlink_metadata(&path)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "image {id} has no regular {file}"
                    )));
                }
            }
        }
        for file in ["system.img", "vendor.img"] {
            let view = self
                .home
                .join("instances")
                .join(&config.instance.name)
                .join(".bdroid-images")
                .join(file);
            if !view.is_file() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "image view for {} is missing {file}; run bdroid image use again",
                    config.instance.name
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn install_adb_key(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let Some(uid) = self.allow.iter().copied().find(|uid| *uid != 0) else {
            return Ok(());
        };
        let Some(user) = User::from_uid(Uid::from_raw(uid)).ok().flatten() else {
            return Ok(());
        };
        let key = fs::read_to_string(user.dir.join(".android/adbkey.pub"))?;
        let data = user
            .dir
            .join(".local/share")
            .join(format!("waydroid-{name}"))
            .join("data/misc/adb");
        fs::create_dir_all(&data)?;
        let path = data.join("adb_keys");
        fs::write(&path, key)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
        let _ = Command::new("chown")
            .arg(format!("{uid}:2000"))
            .arg(&path)
            .status();
        self.log("adb.key", &format!("{}", path.display()));
        Ok(())
    }

    pub(crate) fn kill_stale(&self, name: &str, include_session: bool) {
        let Ok(entries) = fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == std::process::id() {
                continue;
            }
            let Ok(raw) = fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let args: Vec<String> = raw
                .split(|b| *b == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect();
            if !args.iter().any(|arg| arg.contains("waydroid")) {
                continue;
            }
            let named = args
                .windows(2)
                .any(|pair| (pair[0] == "-n" || pair[0] == "--name") && pair[1] == name);
            if !named {
                continue;
            }
            let container = args.iter().any(|arg| arg == "container");
            let session = args.iter().any(|arg| arg == "session");
            if container || (include_session && session) {
                self.log("process.stale", &format!("pid={pid} args={args:?}"));
                let _ = Command::new("kill")
                    .arg("-TERM")
                    .arg(pid.to_string())
                    .status();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use bdroid_proto::{DisplayMode, WindowScale};
    use bdroid_proto::{ErrorKind, PrepareInstanceResult, Request};

    #[test]
    fn prepare_writes_a_validated_instance_file() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "fit"
                })),
            ),
            1000,
            &mut seen,
        );
        let prepared: PrepareInstanceResult = response.into_result().unwrap();
        assert_eq!(prepared.id, "gaming");
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(record.config.display.mode, DisplayMode::Shell);
        assert_eq!(record.config.display.scale, WindowScale::Fit);
        let list = bdroid_core::list_instances(server.home()).unwrap();
        assert_eq!(list.instances.len(), 1);
    }

    #[test]
    fn writes_a_dbus_policy_for_each_instance() {
        let dir = tempfile::tempdir().unwrap();
        write_dbus_policy(dir.path(), "live").unwrap();
        let policy = std::fs::read_to_string(dir.path().join("bdroid-live.conf")).unwrap();
        assert!(policy.contains("id.waydro.Container-live"));
        assert!(policy.contains("user=\"root\""));
    }

    #[test]
    fn prepares_distinct_adb_ports() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let mut ports = Vec::new();
        for (id, name) in [(2, "gaming"), (3, "work")] {
            let response = server.handle(
                &Request::new(
                    id,
                    "instance.prepare",
                    Some(serde_json::json!({"name": name, "mode": "shell", "scale": "stretch"})),
                ),
                1000,
                &mut seen,
            );
            assert!(response.error.is_none());
            let record = bdroid_core::load_instance(server.home(), name).unwrap();
            ports.push(record.config.adb.port);
        }
        assert!(ports.iter().all(|p| (5555..=5599).contains(p)));
        assert_ne!(ports[0], ports[1]);
    }

    #[test]
    fn prepare_rejects_path_like_names() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "../escape", "mode": "shell", "scale": "stretch"})),
            ),
            1000,
            &mut seen,
        );
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::Precondition);
        assert!(!server.home().join("escape").exists());
    }
}
