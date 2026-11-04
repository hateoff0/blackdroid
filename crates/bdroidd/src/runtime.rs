// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime listing, per-instance binding and rollback.

use bdroid_core::{list_runtime_manifests, load_instance};
use bdroid_proto::{
    ErrorKind, RpcError, RuntimeBindingResult, RuntimeDefaultResult, RuntimeFamily, RuntimeInfo,
    RuntimeList,
};
use std::path::Path;

use crate::server::Server;

impl Server {
    pub(crate) fn use_runtime(
        &self,
        name: &str,
        runtime_id: &str,
    ) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .use_runtime(name, runtime_id)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    pub(crate) fn rollback_runtime(&self, name: &str) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .rollback_runtime(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }

    pub(crate) fn runtimes(&self) -> Result<RuntimeList, RpcError> {
        let mut list = installed_runtimes(
            &self.root_home().join("runtimes"),
            &self.root_home().join("instances"),
        )
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let default = self.user_config()?.runtime_default;
        mark_default(&mut list, default.as_deref());
        Ok(list)
    }

    pub(crate) fn set_runtime_default(
        &self,
        runtime_id: &str,
    ) -> Result<RuntimeDefaultResult, RpcError> {
        let list = self.runtimes()?;
        let runtime = list
            .runtimes
            .iter()
            .find(|runtime| runtime.id == runtime_id)
            .ok_or_else(|| {
                RpcError::new(
                    ErrorKind::Precondition,
                    format!("runtime {runtime_id} is not installed"),
                )
            })?;
        if let Some(broken) = &runtime.broken {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("runtime {runtime_id} is broken: {broken}"),
            ));
        }
        let mut config = self.user_config()?;
        config.runtime_default = Some(runtime_id.to_owned());
        bdroid_core::save_user_config(&self.config, &config)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        Ok(RuntimeDefaultResult {
            runtime_id: runtime_id.to_owned(),
        })
    }

    pub(crate) fn user_config(&self) -> Result<bdroid_core::UserConfig, RpcError> {
        bdroid_core::load_user_config(&self.config)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
    }
}

/// Read-only view of the installed bundles and how many instances use each.
fn installed_runtimes(
    runtimes_dir: &Path,
    instances: &Path,
) -> Result<RuntimeList, bdroid_core::CoreError> {
    let manifests = list_runtime_manifests(runtimes_dir)?;
    let mut usage: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(instances) {
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(record) = load_instance(instances.parent().unwrap_or(instances), &id) else {
                continue;
            };
            if let Some(runtime_id) = record.config.runtime_id {
                *usage.entry(runtime_id).or_default() += 1;
            } else if let Some(runtime) = record.config.runtime {
                for (_, result) in &manifests {
                    if let Ok(manifest) = result {
                        let prefix = runtimes_dir.join(&manifest.id);
                        if Path::new(&runtime.waydroid).starts_with(&prefix) {
                            *usage.entry(manifest.id.clone()).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    let mut runtimes = Vec::new();
    for (id, result) in manifests {
        match result {
            Ok(manifest) => runtimes.push(RuntimeInfo {
                instances: usage.get(&manifest.id).copied().unwrap_or(0),
                id: manifest.id,
                family: manifest.family,
                waydroid_version: manifest.waydroid_version,
                patches: manifest.patch_set.patches,
                tree: manifest.patch_set.tree,
                wdn: manifest.wdn.map(|wdn| wdn.version),
                modes: manifest.modes,
                capabilities: manifest.capabilities,
                default: false,
                broken: None,
            }),
            Err(e) => runtimes.push(RuntimeInfo {
                id,
                family: RuntimeFamily::Stock,
                waydroid_version: String::new(),
                patches: 0,
                tree: String::new(),
                wdn: None,
                modes: Vec::new(),
                capabilities: Vec::new(),
                default: false,
                instances: 0,
                broken: Some(e),
            }),
        }
    }
    Ok(RuntimeList { runtimes })
}

fn mark_default(list: &mut RuntimeList, default: Option<&str>) {
    for runtime in &mut list.runtimes {
        runtime.default = default == Some(runtime.id.as_str());
    }
}

#[cfg(test)]
mod tests {
    use super::mark_default;
    use bdroid_proto::{RuntimeFamily, RuntimeInfo, RuntimeList};

    fn runtime(id: &str) -> RuntimeInfo {
        RuntimeInfo {
            id: id.to_owned(),
            family: RuntimeFamily::Nvidia,
            waydroid_version: "1.6.3".to_owned(),
            patches: 27,
            tree: "cec29ae".to_owned(),
            wdn: None,
            modes: vec!["A".to_owned()],
            capabilities: vec![],
            default: false,
            instances: 0,
            broken: None,
        }
    }

    #[test]
    fn lists_installed_runtimes_and_usage_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let server = crate::Server::with_root_home(
            dir.path().join("home"),
            root.clone(),
            dir.path().join("run/bdroidd.sock"),
            dir.path().join("run/rootd.sock"),
        )
        .with_config_path(dir.path().join("config.toml"));
        crate::test_support::write_runtime(&root, "runtime-a");
        let instance = root.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let list = server.runtimes().unwrap();
        assert_eq!(list.runtimes.len(), 1);
        assert_eq!(list.runtimes[0].id, "runtime-a");
        assert_eq!(list.runtimes[0].instances, 1);
        assert!(!list.runtimes[0].default);
    }

    #[test]
    fn only_the_configured_runtime_is_marked_default() {
        let mut list = RuntimeList {
            runtimes: vec![runtime("a"), runtime("b")],
        };
        mark_default(&mut list, Some("b"));
        assert!(!list.runtimes[0].default);
        assert!(list.runtimes[1].default);
        mark_default(&mut list, None);
        assert!(list.runtimes.iter().all(|runtime| !runtime.default));
    }
}
