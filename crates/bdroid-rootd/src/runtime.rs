// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime binding, switching and rollback.

use bdroid_core::InstanceName;
use bdroid_proto::{InstanceState, RuntimeBindingResult};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Runtime;
use crate::server::RootdServer;

impl RootdServer {
    pub(crate) fn runtime_for_config(
        &self,
        config: &bdroid_proto::InstanceConfig,
    ) -> Result<Runtime, bdroid_core::CoreError> {
        if let Some(id) = &config.runtime_id {
            let manifest = bdroid_core::load_runtime_manifest(&self.runtimes_dir, id)?;
            return Ok(Runtime {
                id: Some(id.clone()),
                family: Some(manifest.family),
                python: PathBuf::from(manifest.python),
                waydroid: self.runtimes_dir.join(id).join(&manifest.entry),
                // A runtime-bound instance seeds its cfg from the setup-owned image base,
                // not from the optional `[runtime]` bootstrap (which may be absent).
                images: self.images_dir.clone(),
            });
        }
        if let Some(legacy) = &config.runtime {
            return Ok(Runtime {
                id: None,
                family: None,
                python: PathBuf::from(&legacy.python),
                waydroid: PathBuf::from(&legacy.waydroid),
                images: self
                    .runtime
                    .as_ref()
                    .map(|runtime| runtime.images.clone())
                    .unwrap_or_default(),
            });
        }
        self.runtime.clone().ok_or_else(|| {
            bdroid_core::CoreError::Config("instance has no runtime binding".to_owned())
        })
    }

    /// Rebuild the LXC config (and the per-instance props) from the cfg. `init` writes the
    /// config before the product sets per-instance keys, so the cgroup limits only land with
    /// this second pass. The runtime `cgroup-limits` feature hooks `set_lxc_config` into
    /// `upgrade -o`.
    pub(crate) fn upgrade_runtime(
        &self,
        runtime: &Runtime,
        name: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        let output = Command::new(&runtime.python)
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name)
            .args(["upgrade", "-o"])
            .env("WAYDROID_ROOT", &self.home)
            .output()
            .map_err(bdroid_core::CoreError::Io)?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        self.log(
            "waydroid.upgrade",
            &format!("{name} status={:?} stderr={stderr:?}", output.status.code()),
        );
        if !output.status.success() {
            return Err(bdroid_core::CoreError::Config(format!(
                "waydroid upgrade -o failed for {name}: {stderr}"
            )));
        }
        Ok(())
    }

    pub(crate) fn init_runtime(
        &self,
        runtime: &Runtime,
        name: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        for image in ["system.img", "vendor.img"] {
            if !runtime.images.join(image).is_file() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime image {} is missing",
                    runtime.images.join(image).display()
                )));
            }
        }
        let output = Command::new(&runtime.python)
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name)
            .arg("init")
            .env("WAYDROID_ROOT", &self.home)
            .output()
            .map_err(bdroid_core::CoreError::Io)?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let init_log = self.log_tail(name, "waydroid.log", 80);
        let dir = bdroid_core::runtime_instance_dir(&self.home, name);
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("init.log"), &init_log);
        self.log(
            "waydroid.init",
            &format!(
                "status={:?} stderr={stderr:?} stdout={stdout:?}",
                output.status.code()
            ),
        );
        if output.status.success() && runtime.id.is_some() {
            let binderfs = Path::new("/dev").join(format!("binderfs-{name}"));
            if !binderfs.join("binder-control").exists() {
                self.log("binderfs.missing", &format!("{}", binderfs.display()));
                return Err(bdroid_core::CoreError::Config(format!(
                    "binderfs {} is not mounted; see init.log",
                    binderfs.display()
                )));
            }
        }
        if !output.status.success() {
            let tail = self.log_tail(name, "waydroid.log", 20);
            self.log("waydroid.init.fail", &format!("{stderr}{stdout}"));
            return Err(bdroid_core::CoreError::Config(format!(
                "waydroid init failed: {stderr}{stdout}\nlog tail:\n{tail}"
            )));
        }
        Ok(())
    }
    pub(crate) fn use_runtime(
        &self,
        name: &str,
        runtime_id: &str,
    ) -> Result<RuntimeBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_runtime_manifest(&self.runtimes_dir, runtime_id)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before changing runtime",
                name.as_str()
            )));
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        if let (Some(system), Some(vendor)) = (
            record.config.image_system.as_deref(),
            record.config.image_vendor.as_deref(),
        ) {
            self.check_runtime_images(Some(runtime_id), system, vendor)?;
        }
        // An incompatible or broken bundle is not a rollback target.
        let previous = record
            .config
            .runtime_id
            .clone()
            .or_else(|| self.legacy_runtime_id(&record.config))
            .filter(|id| bdroid_core::load_runtime_manifest(&self.runtimes_dir, id).is_ok());
        record.config.schema_version = bdroid_core::SCHEMA_VERSION;
        record.config.previous_runtime_id = previous.clone();
        record.config.runtime_id = Some(runtime_id.to_owned());
        record.config.runtime = None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(RuntimeBindingResult {
            id: name.as_str().to_owned(),
            runtime_id: runtime_id.to_owned(),
            previous_runtime_id: previous,
        })
    }

    fn legacy_runtime_id(&self, config: &bdroid_proto::InstanceConfig) -> Option<String> {
        let runtime = config.runtime.as_ref()?;
        let path = Path::new(&runtime.waydroid);
        for entry in fs::read_dir(&self.runtimes_dir).ok()?.flatten() {
            let id = entry.file_name().to_str()?.to_owned();
            if path.starts_with(self.runtimes_dir.join(&id)) {
                return Some(id);
            }
        }
        None
    }

    pub(crate) fn rollback_runtime(
        &self,
        name: &str,
    ) -> Result<RuntimeBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before rollback",
                name.as_str()
            )));
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        let previous = record.config.previous_runtime_id.clone().ok_or_else(|| {
            bdroid_core::CoreError::Config("instance has no previous runtime".to_owned())
        })?;
        bdroid_core::load_runtime_manifest(&self.runtimes_dir, &previous)?;
        let current = record.config.runtime_id.clone();
        record.config.runtime_id = Some(previous.clone());
        record.config.previous_runtime_id = current;
        record.config.runtime = None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(RuntimeBindingResult {
            id: name.as_str().to_owned(),
            runtime_id: previous,
            previous_runtime_id: record.config.previous_runtime_id.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
    use crate::install::install_runtime;
    use crate::test_support::*;
    use bdroid_proto::Request;

    #[test]
    fn switches_runtime_and_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        for id in ["runtime-a", "runtime-b"] {
            let bundle = write_bundle(dir.path(), id, false);
            install_runtime(&bundle, &runtimes).unwrap();
        }
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_runtimes_dir(runtimes);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "runtime.use",
                Some(serde_json::json!({"name": "gaming", "runtime_id": "runtime-b"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-b"));
        assert_eq!(
            record.config.previous_runtime_id.as_deref(),
            Some("runtime-a")
        );
        let response = server.handle(
            &Request::new(
                3,
                "runtime.rollback",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-a"));
    }

    #[test]
    fn a_broken_previous_runtime_is_not_a_rollback_target() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        for id in ["runtime-a", "runtime-b"] {
            let bundle = write_bundle(dir.path(), id, false);
            install_runtime(&bundle, &runtimes).unwrap();
        }
        std::fs::remove_file(runtimes.join("runtime-a/runtime.toml")).unwrap();
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_runtimes_dir(runtimes);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "runtime.use",
                Some(serde_json::json!({"name": "gaming", "runtime_id": "runtime-b"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-b"));
        assert_eq!(record.config.previous_runtime_id, None);
    }

    #[test]
    fn runtime_bound_instance_uses_the_image_base_without_a_bootstrap_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let images = dir.path().join("images");
        std::fs::create_dir_all(&images).unwrap();
        for name in ["system.img", "vendor.img"] {
            std::fs::write(images.join(name), b"img").unwrap();
        }
        let bundle = write_bundle(dir.path(), "runtime-a", false);
        install_runtime(&bundle, &runtimes).unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes)
        .with_images_dir(images.clone());
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        let runtime = server.runtime_for_config(&cfg).unwrap();
        assert_eq!(runtime.images, images);
    }
}
