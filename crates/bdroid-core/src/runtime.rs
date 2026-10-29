// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime manifest schema, loading, validation and listing.

use std::fs;
use std::io;
use std::path::Path;

use crate::error::CoreError;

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
