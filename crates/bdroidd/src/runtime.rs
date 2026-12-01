// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime listing, per-instance binding and rollback.

use bdroid_core::{
    instances_dir, list_runtime_manifests, load_instance, runtime_cache_dir, runtimes_dir,
};
use bdroid_proto::{
    ErrorKind, RpcError, RuntimeBindingResult, RuntimeDefaultResult, RuntimeFamily, RuntimeInfo,
    RuntimeList, RuntimePatches,
};
use std::collections::BTreeMap;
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
            &runtimes_dir(self.root_home()),
            &instances_dir(self.root_home()),
        )
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        cached_runtimes(&runtime_cache_dir(&self.home), &mut list);
        let default = self.user_config()?.runtime_default;
        mark_default(&mut list, default.as_deref());
        Ok(list)
    }

    /// Recorded provenance of one installed or cached runtime.
    pub(crate) fn runtime_patches(&self, id: &str) -> Result<RuntimePatches, RpcError> {
        let installed_dir = runtimes_dir(self.root_home());
        let cache_dir = runtime_cache_dir(&self.home);
        for (dir, installed) in [(&installed_dir, true), (&cache_dir, false)] {
            if !dir.join(id).join("runtime.toml").is_file() {
                continue;
            }
            let manifest = bdroid_core::load_runtime_manifest(dir, id)
                .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
            return Ok(RuntimePatches {
                id: manifest.id,
                family: manifest.family,
                base: manifest.base,
                set: manifest.patch_set.name,
                tree: manifest.patch_set.tree,
                waydroid_version: manifest.waydroid_version,
                wdn: manifest.wdn.map(|wdn| wdn.version),
                features: manifest.patch_set.features,
                installed,
            });
        }
        Err(RpcError::new(
            ErrorKind::NotFound,
            format!("runtime {id} is not installed or downloaded"),
        )
        .with_hint("run `bdroid runtime list` to see installed and downloaded runtimes"))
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
        if !runtime.installed {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "runtime {runtime_id} is only downloaded; run `bdroid runtime install {runtime_id}` first"
                ),
            ));
        }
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

/// Product names for the runtime manifest's mode ids. Installed bundles still carry the
/// harness letters; C/D (source NVK) is harness-only and is not shown by the product.
pub(crate) fn mode_names(modes: &[String]) -> Vec<String> {
    modes
        .iter()
        .filter_map(|value| match value.as_str() {
            "A" => Some("nvidia-prolapse".to_owned()),
            "B" => Some("nvidia-prolapse+native-gl".to_owned()),
            "C" | "D" => None,
            "E" => Some("glibc-shim".to_owned()),
            "F" => Some("glibc-shim+native-gl".to_owned()),
            "G" => Some("venus".to_owned()),
            "M" => Some("mesa".to_owned()),
            other => Some(other.to_owned()),
        })
        .collect()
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
            Ok(manifest) => {
                let bytes = crate::cache::size_of(&runtimes_dir.join(&manifest.id));
                runtimes.push(RuntimeInfo {
                    instances: usage.get(&manifest.id).copied().unwrap_or(0),
                    id: manifest.id,
                    family: manifest.family,
                    waydroid_version: manifest.waydroid_version,
                    features: manifest.patch_set.features,
                    tree: manifest.patch_set.tree,
                    wdn: manifest.wdn.map(|wdn| wdn.version),
                    modes: mode_names(&manifest.modes),
                    capabilities: manifest.capabilities,
                    default: false,
                    installed: true,
                    cached: false,
                    size: bytes,
                    broken: None,
                })
            }
            Err(e) => runtimes.push(RuntimeInfo {
                id,
                family: RuntimeFamily::Mesa,
                waydroid_version: String::new(),
                features: BTreeMap::new(),
                tree: String::new(),
                wdn: None,
                modes: Vec::new(),
                capabilities: Vec::new(),
                default: false,
                instances: 0,
                installed: true,
                cached: false,
                size: 0,
                broken: Some(e),
            }),
        }
    }
    Ok(RuntimeList { runtimes })
}

/// Bundles downloaded into the user cache but not installed by rootd. They are local rows:
/// no network, and `runtime install <id>` promotes them.
fn cached_runtimes(cache: &Path, list: &mut RuntimeList) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if id.starts_with('.') || list.runtimes.iter().any(|runtime| runtime.id == id) {
            continue;
        }
        if !entry.path().join("runtime.toml").is_file() {
            continue;
        }
        match bdroid_core::load_runtime_manifest(cache, &id) {
            Ok(manifest) => list.runtimes.push(RuntimeInfo {
                instances: 0,
                id: manifest.id,
                family: manifest.family,
                waydroid_version: manifest.waydroid_version,
                features: manifest.patch_set.features,
                tree: manifest.patch_set.tree,
                wdn: manifest.wdn.map(|wdn| wdn.version),
                modes: mode_names(&manifest.modes),
                capabilities: manifest.capabilities,
                default: false,
                installed: false,
                cached: true,
                size: crate::cache::size_of(&entry.path()),
                broken: None,
            }),
            Err(broken) => list.runtimes.push(RuntimeInfo {
                id,
                family: RuntimeFamily::Mesa,
                waydroid_version: String::new(),
                features: BTreeMap::new(),
                tree: String::new(),
                wdn: None,
                modes: Vec::new(),
                capabilities: Vec::new(),
                default: false,
                instances: 0,
                installed: false,
                cached: true,
                size: 0,
                broken: Some(broken.to_string()),
            }),
        }
    }
}

fn mark_default(list: &mut RuntimeList, default: Option<&str>) {
    for runtime in &mut list.runtimes {
        runtime.default = default == Some(runtime.id.as_str());
    }
}

#[cfg(test)]
mod tests {
    use super::{mark_default, mode_names};
    use bdroid_proto::{ErrorKind, RuntimeFamily, RuntimeInfo, RuntimeList};
    use std::collections::BTreeMap;

    fn runtime(id: &str) -> RuntimeInfo {
        RuntimeInfo {
            id: id.to_owned(),
            family: RuntimeFamily::Nvidia,
            waydroid_version: "1.6.3".to_owned(),
            features: BTreeMap::from([("instance-images".to_owned(), 1)]),
            tree: "cec29ae".to_owned(),
            wdn: None,
            modes: vec!["A".to_owned()],
            capabilities: vec![],
            default: false,
            instances: 0,
            installed: true,
            cached: false,
            size: 0,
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
    fn patches_report_the_installed_manifest() {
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

        let patches = server.runtime_patches("runtime-a").unwrap();
        assert_eq!(patches.id, "runtime-a");
        assert_eq!(patches.base, "a33a5c0");
        assert_eq!(patches.set, "test");
        assert_eq!(patches.tree, "cec29ae");
        assert_eq!(patches.features["instance-images"], 1);
        assert!(patches.installed);
    }

    #[test]
    fn patches_read_a_cached_manifest_and_reject_unknown_ids() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let server = crate::Server::with_root_home(
            home.clone(),
            dir.path().join("root"),
            dir.path().join("run/bdroidd.sock"),
            dir.path().join("run/rootd.sock"),
        )
        .with_config_path(dir.path().join("config.toml"));
        let cache = bdroid_core::runtime_cache_dir(&home);
        crate::test_support::write_runtime(cache.parent().unwrap(), "runtime-b");

        let patches = server.runtime_patches("runtime-b").unwrap();
        assert!(!patches.installed);
        assert_eq!(patches.set, "test");

        let error = server.runtime_patches("missing").unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
    }

    #[test]
    fn runtime_modes_are_listed_with_product_names() {
        assert_eq!(
            mode_names(&["A".to_owned(), "F".to_owned(), "C".to_owned()]),
            vec!["nvidia-prolapse", "glibc-shim+native-gl"]
        );
        assert_eq!(
            mode_names(&["mesa".to_owned(), "venus".to_owned()]),
            vec!["mesa", "venus"]
        );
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
