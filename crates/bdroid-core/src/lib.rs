// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure blackdroid core: paths, instance names and the on-disk instance registry.
//! No network, no process spawning and no privileged operations.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::dbg_macro
    )
)]

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bdroid_proto::{
    DisplayMode, DisplaySection, InstanceConfig, InstanceList, InstanceSection, InstanceState,
    InstanceSummary, WindowScale,
};

pub const INSTANCE_FILE: &str = "instance.toml";
pub const SCHEMA_VERSION: u32 = 2;
pub const MAX_NAME_LEN: usize = 32;

#[derive(Debug)]
pub enum CoreError {
    Io(io::Error),
    Toml(String),
    Config(String),
    NotFound(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Toml(e) => write!(f, "invalid instance.toml: {e}"),
            Self::Config(e) => write!(f, "invalid instance: {e}"),
            Self::NotFound(e) => write!(f, "not found: {e}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<io::Error> for CoreError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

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

pub fn home() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_HOME") {
        return PathBuf::from(value);
    }
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(".local/share/bdroid")
}

pub fn runtime_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_RUNTIME_DIR") {
        return PathBuf::from(value);
    }
    if let Some(value) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(value).join("bdroid");
    }
    home().join("run")
}

pub fn socket_path() -> PathBuf {
    std::env::var_os("BDROID_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime_dir().join("bdroidd.sock"))
}

pub fn instances_dir(home: &Path) -> PathBuf {
    home.join("instances")
}

pub fn instance_dir(home: &Path, id: &str) -> PathBuf {
    instances_dir(home).join(id)
}

pub fn instance_file(home: &Path, id: &str) -> PathBuf {
    instance_dir(home, id).join(INSTANCE_FILE)
}

/// Create `dir` with mode 0700. The caller is responsible for the parent layout.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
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
    let config: InstanceConfig =
        toml::from_str(&text).map_err(|e| CoreError::Toml(e.to_string()))?;
    validate(&config, id)?;
    Ok(InstanceRecord {
        id: id.to_owned(),
        config,
    })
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
                adb_port: record.config.adb.port,
                runtime_id: record.config.runtime_id,
                broken: None,
            }),
            Err(e) => instances.push(InstanceSummary {
                id: id.clone(),
                name: id,
                state: InstanceState::Broken,
                display_mode: DisplayMode::Shell,
                adb_port: 0,
                runtime_id: None,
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

    fn write_instance(home: &Path, id: &str, text: &str) {
        let dir = instance_dir(home, id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(INSTANCE_FILE), text).unwrap();
    }

    fn valid_toml(id: &str) -> String {
        toml::to_string(&default_config(&InstanceName::new(id).unwrap())).unwrap()
    }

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
    }
}

/// A runtime bundle manifest. The bundle itself is installed and owned by rootd; this module
/// only parses and validates the on-disk description.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RuntimeManifest {
    pub schema_version: u32,
    pub id: String,
    pub family: bdroid_proto::RuntimeFamily,
    pub waydroid_version: String,
    pub base: String,
    pub entry: String,
    pub python: String,
    pub patch_set: RuntimePatchSet,
    #[serde(default)]
    pub wdn: Option<RuntimeWdn>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub images: std::collections::BTreeMap<String, String>,
    pub bundle_sha256: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RuntimePatchSet {
    pub name: String,
    pub patches: u32,
    pub tree: String,
    pub sha256: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RuntimeWdn {
    pub version: String,
    pub precondition_sha256: String,
}

pub const RUNTIME_SCHEMA_VERSION: u32 = 1;

pub fn load_runtime_manifest(dir: &Path, id: &str) -> Result<RuntimeManifest, CoreError> {
    let text = fs::read_to_string(dir.join(id).join("runtime.toml"))?;
    let manifest: RuntimeManifest =
        toml::from_str(&text).map_err(|e| CoreError::Toml(e.to_string()))?;
    validate_runtime_manifest(&manifest, id)?;
    Ok(manifest)
}

pub fn validate_runtime_manifest(
    manifest: &RuntimeManifest,
    dir_id: &str,
) -> Result<(), CoreError> {
    if manifest.schema_version != RUNTIME_SCHEMA_VERSION {
        return Err(CoreError::Config(format!(
            "runtime schema_version {} is not {RUNTIME_SCHEMA_VERSION}",
            manifest.schema_version
        )));
    }
    if manifest.id != dir_id {
        return Err(CoreError::Config(format!(
            "runtime id {:?} does not match directory {dir_id:?}",
            manifest.id
        )));
    }
    if manifest.patch_set.patches == 0 || manifest.patch_set.tree.is_empty() {
        return Err(CoreError::Config(
            "runtime has no patch-set provenance".to_owned(),
        ));
    }
    if manifest.bundle_sha256.is_empty() {
        return Err(CoreError::Config("runtime has no bundle hash".to_owned()));
    }
    if Path::new(&manifest.entry).is_absolute()
        || manifest.entry.split('/').any(|part| part == "..")
    {
        return Err(CoreError::Config(format!(
            "runtime entry {:?} must be relative and stay inside the bundle",
            manifest.entry
        )));
    }
    match manifest.family {
        bdroid_proto::RuntimeFamily::Stock => {
            if manifest.wdn.is_some() {
                return Err(CoreError::Config(
                    "stock runtime must not carry WDN".to_owned(),
                ));
            }
            if !manifest.modes.iter().all(|mode| mode == "M") {
                return Err(CoreError::Config(
                    "stock runtime only supports Mesa mode M".to_owned(),
                ));
            }
        }
        bdroid_proto::RuntimeFamily::Nvidia => {
            if manifest.wdn.is_none() {
                return Err(CoreError::Config(
                    "nvidia runtime must carry WDN".to_owned(),
                ));
            }
            if manifest.modes.is_empty() {
                return Err(CoreError::Config(
                    "nvidia runtime has no GPU modes".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

pub type RuntimeManifestResult = (String, Result<RuntimeManifest, String>);

pub fn list_runtime_manifests(dir: &Path) -> Result<Vec<RuntimeManifestResult>, CoreError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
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
        out.push((
            id.clone(),
            load_runtime_manifest(dir, &id).map_err(|e| e.to_string()),
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ImageManifest {
    pub schema_version: u32,
    pub id: String,
    pub android: String,
    pub variant: String,
    pub channel: String,
    pub system_sha256: String,
    pub vendor_sha256: String,
    #[serde(default)]
    pub system_size: u64,
    #[serde(default)]
    pub vendor_size: u64,
}

pub const IMAGE_SCHEMA_VERSION: u32 = 1;

pub fn load_image_manifest(dir: &Path, id: &str) -> Result<ImageManifest, CoreError> {
    let text = fs::read_to_string(dir.join(id).join("image.toml"))?;
    let manifest: ImageManifest =
        toml::from_str(&text).map_err(|e| CoreError::Toml(e.to_string()))?;
    if manifest.schema_version != IMAGE_SCHEMA_VERSION {
        return Err(CoreError::Config(format!(
            "image schema_version {} is not {IMAGE_SCHEMA_VERSION}",
            manifest.schema_version
        )));
    }
    if manifest.id != id {
        return Err(CoreError::Config(format!(
            "image id {:?} does not match directory {id:?}",
            manifest.id
        )));
    }
    if manifest.system_sha256.is_empty() || manifest.vendor_sha256.is_empty() {
        return Err(CoreError::Config(
            "image has no system/vendor hash".to_owned(),
        ));
    }
    Ok(manifest)
}

pub type ImageManifestResult = (String, Result<ImageManifest, String>);

pub fn list_image_manifests(dir: &Path) -> Result<Vec<ImageManifestResult>, CoreError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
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
        out.push((
            id.clone(),
            load_image_manifest(dir, &id).map_err(|e| e.to_string()),
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}
