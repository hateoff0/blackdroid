// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime manifest schema, loading, validation and listing.

use std::collections::BTreeMap;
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
    /// Required image ids by role (`system`, `vendor`); `any` accepts any installed image.
    #[serde(default)]
    pub images: std::collections::BTreeMap<String, String>,
    pub bundle_sha256: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RuntimePatchSet {
    pub name: String,
    /// Git tree of the applied series; the content identity of the set.
    pub tree: String,
    /// Feature IDs with the minimum version the runtime advertises.
    pub features: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RuntimeWdn {
    pub version: String,
    pub precondition_sha256: String,
}

impl RuntimeManifest {
    /// Whether a concrete image satisfies the requirement for `kind`.
    /// `any` and `a|b` are wildcards; a missing role accepts anything. `image` carries the
    /// manifest's `(android, channel)` so a requirement token such as `official-a13` also
    /// accepts an official catalog build with a content-hashed id. Without it only an exact
    /// id matches.
    pub fn accepts_image(&self, kind: &str, id: &str, image: Option<(&str, &str)>) -> bool {
        if id == "any" {
            return false;
        }
        match self.images.get(kind) {
            None => true,
            Some(wanted) => {
                wanted.trim() == "any"
                    || wanted
                        .split('|')
                        .map(str::trim)
                        .any(|candidate| match image {
                            Some((android, channel)) => {
                                crate::image_satisfies(candidate, id, android, channel)
                            }
                            None => candidate == id,
                        })
            }
        }
    }

    /// The error for a concrete image that does not satisfy `kind`, if any.
    pub fn reject_image(
        &self,
        kind: &str,
        id: &str,
        image: Option<(&str, &str)>,
    ) -> Option<String> {
        (!self.accepts_image(kind, id, image)).then(|| {
            format!(
                "runtime {} requires {kind} image {}, not {id}",
                self.id,
                self.images.get(kind).map_or("any", String::as_str)
            )
        })
    }
}

pub const RUNTIME_SCHEMA_VERSION: u32 = 2;

pub fn load_runtime_manifest(dir: &Path, id: &str) -> Result<RuntimeManifest, CoreError> {
    if !crate::paths::valid_artifact_id(id) {
        return Err(CoreError::Config(format!("invalid runtime id {id:?}")));
    }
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
    if !crate::paths::valid_artifact_id(&manifest.id) {
        return Err(CoreError::Config(format!(
            "invalid runtime id {:?}",
            manifest.id
        )));
    }
    if manifest.id != dir_id {
        return Err(CoreError::Config(format!(
            "runtime id {:?} does not match directory {dir_id:?}",
            manifest.id
        )));
    }
    if manifest.patch_set.tree.is_empty() || manifest.patch_set.features.is_empty() {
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
        bdroid_proto::RuntimeFamily::Mesa => {
            if manifest.wdn.is_some() {
                return Err(CoreError::Config(
                    "mesa runtime must not carry WDN".to_owned(),
                ));
            }
            if !manifest
                .modes
                .iter()
                .all(|mode| matches!(mode.as_str(), "M" | "mesa"))
            {
                return Err(CoreError::Config(
                    "mesa runtime only supports Mesa".to_owned(),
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

/// Features the daemon depends on, with the minimum version that provides them.
const REQUIRED_FEATURES: [(&str, u32); 3] = [
    ("instance-images", 1),
    ("private-root", 1),
    ("data-image", 2),
];

/// The runtime's own copy of its patch-set identity, written by `bdh patch install`.
const PATCHES_JSON_SCHEMA: u32 = 1;

#[derive(serde::Deserialize)]
struct PatchesJson {
    schema_version: u32,
    set: String,
    base: String,
    tree: String,
    waydroid_version: String,
    features: BTreeMap<String, u32>,
}

/// Host checks: the tree must report the version and patch-set identity the manifest
/// claims and carry the feature versions the daemon depends on.
pub fn preflight_runtime(source: &Path, manifest: &RuntimeManifest) -> Result<(), CoreError> {
    let tree = source.join(
        Path::new(&manifest.entry)
            .parent()
            .unwrap_or_else(|| Path::new("")),
    );
    let patches_text = fs::read_to_string(tree.join("patches.json"))
        .map_err(|e| CoreError::Config(format!("runtime patches.json: {e}")))?;
    let patches: PatchesJson = serde_json::from_str(&patches_text)
        .map_err(|e| CoreError::Config(format!("runtime patches.json: {e}")))?;
    if patches.schema_version != PATCHES_JSON_SCHEMA {
        return Err(CoreError::Config(format!(
            "runtime patches.json schema_version {} is not {PATCHES_JSON_SCHEMA}",
            patches.schema_version
        )));
    }
    if patches.base != manifest.base {
        return Err(CoreError::Config(format!(
            "runtime patches.json base {:?} does not match manifest {:?}",
            patches.base, manifest.base
        )));
    }
    if patches.set != manifest.patch_set.name {
        return Err(CoreError::Config(format!(
            "runtime patches.json set {:?} does not match manifest {:?}",
            patches.set, manifest.patch_set.name
        )));
    }
    if patches.tree != manifest.patch_set.tree {
        return Err(CoreError::Config(format!(
            "runtime patches.json tree {:?} does not match manifest {:?}",
            patches.tree, manifest.patch_set.tree
        )));
    }
    if patches.features != manifest.patch_set.features {
        return Err(CoreError::Config(
            "runtime patches.json features do not match the manifest".to_owned(),
        ));
    }
    if patches.waydroid_version != manifest.waydroid_version {
        return Err(CoreError::Config(format!(
            "runtime patches.json waydroid version {:?} does not match manifest {}",
            patches.waydroid_version, manifest.waydroid_version
        )));
    }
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
    for (feature, minimum) in REQUIRED_FEATURES {
        match patches.features.get(feature) {
            Some(version) if *version >= minimum => {}
            Some(version) => {
                return Err(CoreError::Config(format!(
                    "runtime has {feature} v{version}, but the daemon needs v{minimum}"
                )));
            }
            None => {
                return Err(CoreError::Config(format!(
                    "runtime patch set does not declare the {feature} feature"
                )));
            }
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
