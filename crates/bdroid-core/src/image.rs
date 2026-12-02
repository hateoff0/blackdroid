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

/// The Android major for a manifest version. Official catalog downloads carry the
/// LineageOS version (`20.0` is Android 13); setup and local sets carry the Android version
/// itself. Both forms resolve to the same major.
pub fn android_major(version: &str) -> &str {
    match version.split('.').next().unwrap_or(version) {
        "18" => "11",
        "19" => "12",
        "20" => "13",
        "21" => "14",
        "22" => "15",
        "23" => "16",
        other => other,
    }
}

/// Whether a concrete image satisfies one requirement token from a runtime manifest.
/// A token of the form `<channel>-a<major>` (`official-a13`, `nvidia-a13`) names an image-set
/// role, so an official catalog build matches `official-a13` even though its id also carries
/// the arch, variant and build hashes.
pub fn image_satisfies(required: &str, id: &str, android: &str, channel: &str) -> bool {
    if required == id {
        return true;
    }
    let Some((role, major)) = required.rsplit_once("-a") else {
        return false;
    };
    !role.is_empty()
        && major.chars().all(|c| c.is_ascii_digit())
        && role == channel
        && android_major(android) == major
}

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
    use super::{android_major, image_satisfies, load_image_manifest};
    use std::path::Path;

    #[test]
    fn lineup_versions_and_android_versions_share_a_major() {
        assert_eq!(android_major("20.0"), "13");
        assert_eq!(android_major("19.0"), "12");
        assert_eq!(android_major("13"), "13");
        assert_eq!(android_major("14.1"), "14");
    }

    #[test]
    fn a_requirement_role_matches_a_catalog_build() {
        let catalog = "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013";
        assert!(image_satisfies("official-a13", catalog, "13", "official"));
        assert!(image_satisfies("official-a13", catalog, "20.0", "official"));
        assert!(image_satisfies(
            "official-a13",
            "official-a13",
            "13",
            "official"
        ));
        assert!(!image_satisfies("official-a13", catalog, "12", "official"));
        assert!(!image_satisfies("nvidia-a13", catalog, "13", "official"));
        assert!(!image_satisfies("local-a13", catalog, "13", "official"));
        assert!(!image_satisfies("official-a13", catalog, "13", "local"));
    }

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
