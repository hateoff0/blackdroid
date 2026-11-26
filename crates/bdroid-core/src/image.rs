// SPDX-License-Identifier: GPL-3.0-or-later
//! Image manifest schema, loading and listing.

use std::fs;
use std::io;
use std::path::Path;

use crate::error::CoreError;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    if !crate::paths::valid_artifact_id(id) {
        return Err(CoreError::Config(format!("invalid image id {id:?}")));
    }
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

#[cfg(test)]
mod tests {
    use super::load_image_manifest;
    use std::path::Path;

    #[test]
    fn refuses_ids_that_escape_the_image_directory() {
        for id in ["", ".", "..", "../escape", "a/b", "a\\b"] {
            let error = load_image_manifest(Path::new("/nonexistent"), id).unwrap_err();
            assert!(
                error.to_string().contains("invalid image id"),
                "{id:?}: {error}"
            );
        }
    }
}
