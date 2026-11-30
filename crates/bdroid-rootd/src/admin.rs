// SPDX-License-Identifier: GPL-3.0-or-later
//! Removal of installed runtimes and images.

use std::fs;
use std::path::{Path, PathBuf};

pub fn remove_image(id: &str, images: &Path, home: &Path) -> Result<(), bdroid_core::CoreError> {
    if !bdroid_core::valid_artifact_id(id) {
        return Err(bdroid_core::CoreError::Config(format!(
            "invalid image id {id:?}"
        )));
    }
    let target = images.join(id);
    if !target.is_dir() {
        return Err(bdroid_core::CoreError::NotFound(format!(
            "image {id} is not installed"
        )));
    }
    let instances = home.join("instances");
    if let Ok(entries) = fs::read_dir(&instances) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(record) = bdroid_core::load_instance(home, &name) else {
                continue;
            };
            if record.config.image_system.as_deref() == Some(id)
                || record.config.image_vendor.as_deref() == Some(id)
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "image {id} is in use by {name}"
                )));
            }
        }
    }
    fs::remove_dir_all(target)?;
    Ok(())
}

pub fn remove_runtime(
    id: &str,
    runtimes: &Path,
    home: &Path,
) -> Result<(), bdroid_core::CoreError> {
    if !bdroid_core::valid_artifact_id(id) {
        return Err(bdroid_core::CoreError::Config(format!(
            "invalid runtime id {id:?}"
        )));
    }
    let target = runtimes.join(id);
    if !target.is_dir() {
        return Err(bdroid_core::CoreError::NotFound(format!(
            "runtime {id} is not installed"
        )));
    }
    let target = fs::canonicalize(&target)?;
    let instances = home.join("instances");
    let mut rollback_refs = Vec::new();
    if let Ok(entries) = fs::read_dir(&instances) {
        for entry in entries.flatten() {
            let Some(instance_id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(record) = bdroid_core::load_instance(home, &instance_id) else {
                continue;
            };
            if record.config.runtime_id.as_deref() == Some(id) {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime {id} is in use by {instance_id}"
                )));
            }
            if let Some(runtime) = &record.config.runtime {
                let path = fs::canonicalize(&runtime.waydroid)
                    .unwrap_or_else(|_| PathBuf::from(&runtime.waydroid));
                if path.starts_with(&target) {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "runtime {id} is in use by {instance_id}"
                    )));
                }
            }
            // A rollback target is not an active binding; deleting it just drops rollback.
            if record.config.previous_runtime_id.as_deref() == Some(id) {
                rollback_refs.push((instance_id, record.config));
            }
        }
    }
    bdroid_core::ensure_not_last_runtime(runtimes, id)?;
    for (instance_id, mut config) in rollback_refs {
        config.previous_runtime_id = None;
        fs::write(
            bdroid_core::instance_file(home, &instance_id),
            toml::to_string(&config).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
    }
    fs::remove_dir_all(&target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::install::install_runtime;
    use crate::test_support::*;
    use crate::{remove_image, remove_runtime};

    #[test]
    fn refuses_to_remove_the_last_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        install_runtime(&write_bundle(dir.path(), "only", false), &runtimes).unwrap();
        let error = remove_runtime("only", &runtimes, &home).unwrap_err();
        assert!(error.to_string().contains("last runtime"));
        install_runtime(&write_bundle(dir.path(), "second", false), &runtimes).unwrap();
        remove_runtime("only", &runtimes, &home).unwrap();
        assert!(!runtimes.join("only").exists());
    }

    #[test]
    fn refuses_to_remove_a_referenced_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("instances/gaming")).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime = Some(bdroid_proto::RuntimeSection {
            python: "/usr/bin/python3".to_owned(),
            waydroid: runtimes
                .join("test-runtime/waydroid/waydroid.py")
                .display()
                .to_string(),
        });
        std::fs::write(
            home.join("instances/gaming/instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let error = remove_runtime("test-runtime", &runtimes, &home).unwrap_err();
        assert!(error.to_string().contains("in use"));
        assert!(runtimes.join("test-runtime").exists());
    }

    #[test]
    fn removal_drops_a_stale_rollback_reference() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("instances/gaming")).unwrap();
        install_runtime(&write_bundle(dir.path(), "old", false), &runtimes).unwrap();
        install_runtime(&write_bundle(dir.path(), "new", false), &runtimes).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("new".to_owned());
        cfg.previous_runtime_id = Some("old".to_owned());
        std::fs::write(
            home.join("instances/gaming/instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();

        let error = remove_runtime("new", &runtimes, &home).unwrap_err();
        assert!(error.to_string().contains("in use"));

        remove_runtime("old", &runtimes, &home).unwrap();
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("new"));
        assert!(record.config.previous_runtime_id.is_none());
        assert!(!runtimes.join("old").exists());
    }

    #[test]
    fn refuses_to_remove_an_image_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let images = dir.path().join("images");
        std::fs::create_dir_all(images.join("official-a13")).unwrap();
        std::fs::write(images.join("official-a13/system.img"), b"s").unwrap();
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut config =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        config.image_system = Some("official-a13".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();
        let error = remove_image("official-a13", &images, &home).unwrap_err();
        assert!(error.to_string().contains("in use"));
    }
}
