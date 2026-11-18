// SPDX-License-Identifier: GPL-3.0-or-later
//! ARM translator bundles and their managed properties.

use bdroid_core::InstanceName;
use bdroid_proto::{ArmTranslator, InstanceState, TranslatorInstallParams, TranslatorResult};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::server::RootdServer;
use bdroid_core::{update_cfg_properties, update_prop_file};

const MANAGED_PROPS: &[&str] = &[
    "ro.product.cpu.abilist",
    "ro.product.cpu.abilist32",
    "ro.product.cpu.abilist64",
    "ro.dalvik.vm.native.bridge",
    "ro.enable.native.bridge.exec",
    "ro.vendor.enable.native.bridge.exec",
    "ro.vendor.enable.native.bridge.exec64",
    "ro.ndk_translation.version",
    "ro.dalvik.vm.isa.arm",
    "ro.dalvik.vm.isa.arm64",
];

#[derive(Debug, Serialize, Deserialize)]
struct TranslatorMarker {
    translator: ArmTranslator,
    files: Vec<String>,
    props: Vec<String>,
}

fn copy_tree(
    source: &Path,
    destination: &Path,
    overlay: &Path,
    files: &mut Vec<String>,
) -> Result<(), bdroid_core::CoreError> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        return Err(bdroid_core::CoreError::Config(format!(
            "translator payload contains a symlink: {}",
            source.display()
        )));
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_tree(
                &entry.path(),
                &destination.join(entry.file_name()),
                overlay,
                files,
            )?;
        }
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
        if source
            .components()
            .any(|component| component.as_os_str() == "bin")
        {
            let mut permissions = fs::metadata(destination)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(destination, permissions)?;
        }
        let relative = destination.strip_prefix(overlay).map_err(|_| {
            bdroid_core::CoreError::Config("translator path escaped overlay".to_owned())
        })?;
        files.push(relative.display().to_string());
    }
    Ok(())
}

fn read_translator_props(
    source: &Path,
) -> Result<Vec<(&'static str, String)>, bdroid_core::CoreError> {
    let text = fs::read_to_string(source.join("translator.toml"))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    let table = value
        .get("properties")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            bdroid_core::CoreError::Config("translator.toml has no [properties]".to_owned())
        })?;
    let mut props = Vec::new();
    for (key, value) in table {
        let Some(key) = MANAGED_PROPS.iter().find(|known| **known == key) else {
            return Err(bdroid_core::CoreError::Config(format!(
                "translator property {key:?} is not managed"
            )));
        };
        let value = value.as_str().ok_or_else(|| {
            bdroid_core::CoreError::Config(format!("property {key} is not a string"))
        })?;
        props.push((*key, value.to_owned()));
    }
    Ok(props)
}

impl RootdServer {
    pub(crate) fn apply_translator(
        &self,
        params: &TranslatorInstallParams,
    ) -> Result<TranslatorResult, bdroid_core::CoreError> {
        if params.translator == ArmTranslator::None {
            return self.remove_translator(&params.name);
        }
        let name = InstanceName::new(&params.name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before a translator change",
                name.as_str()
            )));
        }
        let Some(source_text) = params.source.as_deref() else {
            return Err(bdroid_core::CoreError::Config(
                "no translator source bundle; download is not implemented yet".to_owned(),
            ));
        };
        let source_home = fs::canonicalize(&params.source_home)?;
        let source = fs::canonicalize(source_text)?;
        let caches = [
            source_home.join("cache/translators"),
            source_home.join("translators"),
        ];
        if !caches.iter().any(|cache| source.starts_with(cache)) {
            return Err(bdroid_core::CoreError::Config(format!(
                "translator source {} is outside the translator cache ({})",
                source.display(),
                caches[0].display()
            )));
        }
        if !source.is_dir() {
            return Err(bdroid_core::CoreError::Config(
                "translator source is not a directory".to_owned(),
            ));
        }
        let payload = if source.join("system").is_dir() {
            source.join("system")
        } else {
            source.clone()
        };
        let instance = bdroid_core::runtime_instance_dir(&self.home, name.as_str());
        let overlay = instance.join("overlay/system");
        fs::create_dir_all(&overlay)?;
        let mut files = Vec::new();
        for entry in fs::read_dir(&payload)? {
            let entry = entry?;
            let file_name = entry.file_name();
            if file_name == "translator.toml" {
                continue;
            }
            copy_tree(
                &entry.path(),
                &overlay.join(&file_name),
                &overlay,
                &mut files,
            )?;
        }
        let props = read_translator_props(&source)?;
        let cfg_path = instance.join("waydroid.cfg");
        update_cfg_properties(&cfg_path, &props, &[])?;
        update_prop_file(
            &instance.join("waydroid_base.prop"),
            &props
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect::<Vec<_>>(),
            &[],
        )?;
        let marker = TranslatorMarker {
            translator: params.translator,
            files,
            props: props.iter().map(|(k, _)| (*k).to_owned()).collect(),
        };
        fs::write(
            instance.join(".bdroid-translator.toml"),
            toml::to_string(&marker).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        record.config.translator = params.translator;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(TranslatorResult {
            id: name.as_str().to_owned(),
            translator: params.translator,
            state: "installed".to_owned(),
        })
    }

    pub(crate) fn remove_translator(
        &self,
        name: &str,
    ) -> Result<TranslatorResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let marker_path = bdroid_core::runtime_instance_dir(&self.home, name.as_str())
            .join(".bdroid-translator.toml");
        let marker = match fs::read_to_string(&marker_path) {
            Ok(text) => toml::from_str::<TranslatorMarker>(&text)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(TranslatorResult {
                    id: name.as_str().to_owned(),
                    translator: ArmTranslator::None,
                    state: "not installed".to_owned(),
                });
            }
            Err(e) => return Err(e.into()),
        };
        let instance = bdroid_core::runtime_instance_dir(&self.home, name.as_str());
        let overlay = instance.join("overlay/system");
        for relative in &marker.files {
            let path = overlay.join(relative);
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
        let cfg_path = instance.join("waydroid.cfg");
        update_cfg_properties(&cfg_path, &[], &marker.props)?;
        update_prop_file(
            &instance.join("waydroid_base.prop"),
            &[],
            &marker.props.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        )?;
        let _ = fs::remove_file(&marker_path);
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        record.config.translator = ArmTranslator::None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(TranslatorResult {
            id: name.as_str().to_owned(),
            translator: ArmTranslator::None,
            state: "removed".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
    use crate::test_support::*;
    use bdroid_proto::Request;

    #[test]
    fn applies_and_removes_a_local_translator_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let instance = home.join("gaming");
        let meta = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::create_dir_all(&meta).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.adb.port = 5555;
        std::fs::write(meta.join("instance.toml"), toml::to_string(&cfg).unwrap()).unwrap();
        std::fs::write(
            instance.join("waydroid.cfg"),
            "[waydroid]\nmount_overlays = True\n\n[properties]\nold = 1\n",
        )
        .unwrap();
        let source = home.join("translators/ndk");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::create_dir_all(source.join("lib")).unwrap();
        std::fs::write(source.join("bin/ndk_translation"), b"bin").unwrap();
        std::fs::write(source.join("lib/libndk_translation.so"), b"lib").unwrap();
        std::fs::write(
            source.join("translator.toml"),
            "[properties]\n\"ro.product.cpu.abilist\" = \"x86_64,x86,arm64-v8a\"\n\"ro.dalvik.vm.native.bridge\" = \"libndk_translation.so\"\n",
        )
        .unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000]);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "translator.apply",
                Some(serde_json::json!({
                    "name": "gaming",
                    "translator": "libndk",
                    "source": source.display().to_string(),
                    "source_home": home.display().to_string(),
                })),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let result: bdroid_proto::TranslatorResult = response.into_result().unwrap();
        assert_eq!(result.translator, bdroid_proto::ArmTranslator::Libndk);
        assert!(
            instance
                .join("overlay/system/bin/ndk_translation")
                .is_file()
        );
        let cfg_text = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(cfg_text.contains("ro.product.cpu.abilist = x86_64,x86,arm64-v8a"));
        let prop_text = std::fs::read_to_string(instance.join("waydroid_base.prop")).unwrap();
        assert!(prop_text.contains("ro.product.cpu.abilist=x86_64,x86,arm64-v8a"));
        let response = server.handle(
            &Request::new(
                3,
                "translator.remove",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        assert!(
            !home
                .join("gaming/overlay/system/bin/ndk_translation")
                .exists()
        );
        let cfg_text = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(!cfg_text.contains("ro.product.cpu.abilist"));
    }
}
