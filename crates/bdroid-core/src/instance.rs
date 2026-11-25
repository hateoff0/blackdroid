// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance names, the on-disk `instance.toml` registry and its validation.

use bdroid_proto::{
    DisplayMode, DisplaySection, InstanceConfig, InstanceList, InstanceSection, InstanceState,
    InstanceSummary, WindowScale,
};
use std::fs;
use std::io;
use std::path::Path;

use crate::error::CoreError;
use crate::paths::{instance_file, instances_dir};

pub const INSTANCE_FILE: &str = "instance.toml";

pub const SCHEMA_VERSION: u32 = bdroid_proto::INSTANCE_SCHEMA_VERSION;

pub const MAX_NAME_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceName(String);

impl InstanceName {
    pub fn new(value: &str) -> Result<Self, CoreError> {
        let invalid = value.is_empty()
            || value.len() > MAX_NAME_LEN
            || value.starts_with('-')
            || value.ends_with('-')
            || !value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if invalid {
            return Err(CoreError::Config(format!(
                "name {value:?} must be 1..={MAX_NAME_LEN} lowercase [a-z0-9-], without a leading or trailing '-'"
            )));
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone)]
pub struct InstanceRecord {
    pub id: String,
    pub config: InstanceConfig,
}

fn validate(config: &InstanceConfig, id: &str) -> Result<(), CoreError> {
    if !(1..=SCHEMA_VERSION).contains(&config.schema_version) {
        return Err(CoreError::Config(format!(
            "schema_version {} is not supported (1..={SCHEMA_VERSION})",
            config.schema_version
        )));
    }
    let name = InstanceName::new(&config.instance.name)?;
    if name.as_str() != id {
        return Err(CoreError::Config(format!(
            "directory {id:?} does not match instance.name {:?}",
            name.as_str()
        )));
    }
    Ok(())
}

pub fn load_instance(home: &Path, id: &str) -> Result<InstanceRecord, CoreError> {
    let text = fs::read_to_string(instance_file(home, id))?;
    let mut config: InstanceConfig =
        toml::from_str(&text).map_err(|e| CoreError::Toml(e.to_string()))?;
    migrate_legacy_gpu(&text, &mut config);
    validate(&config, id)?;
    Ok(InstanceRecord {
        id: id.to_owned(),
        config,
    })
}

/// Schema 2 stored the renderer and its GL choice in one enum value. The current schema
/// splits them, so `native` and `glibc_shim_native` must also turn `native_gl` on. The
/// enum aliases already map the variant; this reads the raw value for the second bit.
fn migrate_legacy_gpu(text: &str, config: &mut InstanceConfig) {
    let Ok(value) = text.parse::<toml::Value>() else {
        return;
    };
    let legacy = value
        .get("waydroid")
        .and_then(|waydroid| waydroid.get("gpu_mode"))
        .and_then(toml::Value::as_str);
    if matches!(legacy, Some("native" | "glibc_shim_native")) && config.waydroid.native_gl.is_none()
    {
        config.waydroid.native_gl = Some(true);
    }
}

/// The LXC bridge an instance is configured to use.
pub fn instance_bridge(home: &Path, name: &str) -> Option<String> {
    let config = crate::paths::runtime_instance_dir(home, name)
        .join("lxc")
        .join(format!("waydroid-{name}"))
        .join("config");
    let text = fs::read_to_string(config).ok()?;
    text.lines()
        .find_map(|line| line.trim().strip_prefix("lxc.net.0.link = "))
        .map(|bridge| bridge.trim().to_owned())
        .filter(|bridge| !bridge.is_empty())
}

pub fn list_instances(home: &Path) -> Result<InstanceList, CoreError> {
    let root = instances_dir(home);
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(InstanceList {
                instances: Vec::new(),
            });
        }
        Err(e) => return Err(e.into()),
    };
    let mut instances = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if id.starts_with('.') {
            continue;
        }
        match load_instance(home, &id) {
            Ok(record) => instances.push(InstanceSummary {
                id: record.id,
                name: record.config.instance.name,
                state: InstanceState::Stopped,
                display_mode: record.config.display.mode,
                display_scale: record.config.display.scale,
                adb_port: record.config.adb.port,
                window: None,
                runtime_id: record.config.runtime_id,
                image_system: record.config.image_system,
                image_vendor: record.config.image_vendor,
                translator: record.config.translator,
                gpu_mode: record.config.waydroid.gpu_mode,
                native_gl: record.config.waydroid.native_gl,
                broken: None,
            }),
            Err(e) => instances.push(InstanceSummary {
                id: id.clone(),
                name: id,
                state: InstanceState::Broken,
                display_mode: DisplayMode::Shell,
                display_scale: WindowScale::Stretch,
                adb_port: 0,
                window: None,
                runtime_id: None,
                image_system: None,
                image_vendor: None,
                translator: bdroid_proto::ArmTranslator::None,
                gpu_mode: None,
                native_gl: None,
                broken: Some(e.to_string()),
            }),
        }
    }
    instances.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(InstanceList { instances })
}

/// A new instance file uses the product defaults: shell window, free stretch.
pub fn default_config(name: &InstanceName) -> InstanceConfig {
    InstanceConfig {
        schema_version: SCHEMA_VERSION,
        instance: InstanceSection {
            name: name.as_str().to_owned(),
        },
        display: DisplaySection {
            mode: DisplayMode::Shell,
            scale: WindowScale::Stretch,
        },
        waydroid: Default::default(),
        adb: bdroid_proto::AdbSection::default(),
        translator: bdroid_proto::ArmTranslator::None,
        runtime_id: None,
        previous_runtime_id: None,
        image_system: None,
        image_vendor: None,
        runtime: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use bdroid_proto::{DisplayMode, InstanceState, WindowScale};

    #[test]
    fn names_are_interface_safe() {
        assert!(InstanceName::new("gaming").is_ok());
        assert!(InstanceName::new("a-b2").is_ok());
        assert!(InstanceName::new("").is_err());
        assert!(InstanceName::new("Gaming").is_err());
        assert!(InstanceName::new("-a").is_err());
        assert!(InstanceName::new("a-").is_err());
        assert!(InstanceName::new("a_b").is_err());
        assert!(InstanceName::new(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn missing_registry_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list_instances(tmp.path()).unwrap().instances.is_empty());
    }

    #[test]
    fn lists_valid_and_broken_instances() {
        let tmp = tempfile::tempdir().unwrap();
        write_instance(tmp.path(), "gaming", &valid_toml("gaming"));
        write_instance(tmp.path(), "broken", "schema_version = 1\n");
        let list = list_instances(tmp.path()).unwrap();
        assert_eq!(list.instances.len(), 2);
        assert_eq!(list.instances[0].id, "broken");
        assert_eq!(list.instances[0].state, InstanceState::Broken);
        assert!(list.instances[0].broken.is_some());
        assert_eq!(list.instances[1].id, "gaming");
        assert_eq!(list.instances[1].state, InstanceState::Stopped);
        assert_eq!(list.instances[1].display_mode, DisplayMode::Shell);
        assert_eq!(list.instances[1].display_scale, WindowScale::Stretch);
    }

    #[test]
    fn rejects_directory_name_mismatch() {
        let tmp = tempfile::tempdir().unwrap();
        write_instance(tmp.path(), "gaming", &valid_toml("other"));
        let list = list_instances(tmp.path()).unwrap();
        assert_eq!(list.instances[0].state, InstanceState::Broken);
        assert!(
            list.instances[0]
                .broken
                .as_deref()
                .unwrap()
                .contains("does not match")
        );
    }

    #[test]
    fn default_config_is_stretch_shell() {
        let cfg = default_config(&InstanceName::new("gaming").unwrap());
        assert_eq!(cfg.display.scale, WindowScale::Stretch);
        assert_eq!(cfg.display.mode, DisplayMode::Shell);
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
        assert_eq!(cfg.waydroid.gpu_mode, None);
        assert_eq!(cfg.waydroid.native_gl, None);
    }

    fn legacy_gpu_toml(gpu_mode: &str) -> String {
        format!(
            "schema_version = 2\n\
             [instance]\nname = \"gaming\"\n\
             [display]\nmode = \"shell\"\nscale = \"stretch\"\n\
             [waydroid]\ngpu_mode = \"{gpu_mode}\"\n"
        )
    }

    #[test]
    fn legacy_gpu_names_migrate_on_load() {
        let tmp = tempfile::tempdir().unwrap();
        for (legacy, mode, native_gl) in [
            ("angle", bdroid_proto::GpuMode::NvidiaProlapse, None),
            ("native", bdroid_proto::GpuMode::NvidiaProlapse, Some(true)),
            ("glibc_shim", bdroid_proto::GpuMode::GlibcShim, None),
            (
                "glibc_shim_native",
                bdroid_proto::GpuMode::GlibcShim,
                Some(true),
            ),
            ("venus", bdroid_proto::GpuMode::Venus, None),
        ] {
            write_instance(tmp.path(), "gaming", &legacy_gpu_toml(legacy));
            let config = load_instance(tmp.path(), "gaming").unwrap().config;
            assert_eq!(config.waydroid.gpu_mode, Some(mode), "{legacy}");
            assert_eq!(config.waydroid.native_gl, native_gl, "{legacy}");
        }
    }

    #[test]
    fn current_gpu_names_load_without_the_legacy_bit() {
        let tmp = tempfile::tempdir().unwrap();
        write_instance(tmp.path(), "gaming", &legacy_gpu_toml("nvidia-prolapse"));
        let config = load_instance(tmp.path(), "gaming").unwrap().config;
        assert_eq!(
            config.waydroid.gpu_mode,
            Some(bdroid_proto::GpuMode::NvidiaProlapse)
        );
        assert_eq!(config.waydroid.native_gl, None);
    }
}
