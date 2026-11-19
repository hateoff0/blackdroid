// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime manifest schema, loading, validation and listing.

use std::fs;
use std::io;
use std::path::Path;

use crate::error::CoreError;

/// A runtime bundle manifest. The bundle itself is installed and owned by rootd; this module
/// only parses and validates the on-disk description.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RuntimePatchSet {
    pub name: String,
    pub patches: u32,
    pub tree: String,
    pub sha256: String,
    /// Stable feature IDs declared by the set. Older bundles have no list and are checked by
    /// the legacy markers below.
    #[serde(default)]
    pub features: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
            if !manifest
                .modes
                .iter()
                .all(|mode| matches!(mode.as_str(), "M" | "mesa"))
            {
                return Err(CoreError::Config(
                    "stock runtime only supports Mesa".to_owned(),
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

/// Features the daemon depends on, each with the tree marker that proves it was applied.
const REQUIRED_FEATURES: [(&str, &str, &str); 2] = [
    (
        "instance-images",
        "tools/helpers/images.py",
        "def shared_with_base",
    ),
    ("private-root", "tools/config/__init__.py", "WAYDROID_ROOT"),
];

/// Host checks: the tree must report the version the manifest claims and carry the
/// features the daemon depends on. A bundle that declares `[patch_set] features` must name
/// each required feature; a legacy bundle without the list is checked by markers alone.
pub fn preflight_runtime(source: &Path, manifest: &RuntimeManifest) -> Result<(), CoreError> {
    let tree = source.join(
        Path::new(&manifest.entry)
            .parent()
            .unwrap_or_else(|| Path::new("")),
    );
    let config_path = tree.join("tools/config/__init__.py");
    let config = fs::read_to_string(&config_path)?;
    let version = config
        .lines()
        .find_map(|line| line.trim().strip_prefix("version = \""))
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_default();
    if version != manifest.waydroid_version {
        return Err(CoreError::Config(format!(
            "runtime waydroid version {version:?} does not match manifest {}",
            manifest.waydroid_version
        )));
    }
    if !manifest.patch_set.features.is_empty() {
        for (feature, _, _) in REQUIRED_FEATURES {
            if !manifest.patch_set.features.iter().any(|f| f == feature) {
                return Err(CoreError::Config(format!(
                    "runtime patch set does not declare the {feature} feature"
                )));
            }
        }
    }
    for (feature, relative, needle) in REQUIRED_FEATURES {
        let text = fs::read_to_string(tree.join(relative))?;
        if !text.contains(needle) {
            return Err(CoreError::Config(format!(
                "runtime is missing the {feature} patch marker in {relative}"
            )));
        }
    }
    Ok(())
}

/// Map a legacy absolute `[runtime]` section to an installed bundle id.
pub fn legacy_runtime_id(runtimes: &Path, config: &bdroid_proto::InstanceConfig) -> Option<String> {
    let runtime = config.runtime.as_ref()?;
    let path = Path::new(&runtime.waydroid);
    for entry in fs::read_dir(runtimes).ok()?.flatten() {
        let id = entry.file_name().to_str()?.to_owned();
        if path.starts_with(runtimes.join(&id)) {
            return Some(id);
        }
    }
    None
}

/// Refuse removing the only installed runtime; there would be nothing to start from.
pub fn ensure_not_last_runtime(runtimes: &Path, id: &str) -> Result<(), CoreError> {
    let remaining = list_runtime_manifests(runtimes)?
        .into_iter()
        .filter(|(other, _)| other != id)
        .count();
    if remaining == 0 {
        return Err(CoreError::Config(format!(
            "refusing to remove the last runtime {id}; install another first"
        )));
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
