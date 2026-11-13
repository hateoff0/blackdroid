// SPDX-License-Identifier: GPL-3.0-or-later
//! Image downloads, the official catalog and per-instance image views.

use bdroid_core::ensure_private_dir;
use bdroid_proto::{
    ErrorKind, ImageBindingResult, ImageCatalog, ImageCatalogEntry, ImageCatalogParams,
    ImageDownloadOfficialParams, ImageDownloadParams, ImageDownloadResult, ImageInfo, ImageList,
    ImageUseParams, RpcError,
};
use std::path::Path;
use std::process::Command;

use crate::download::{curl_text, download_base, download_to, hash_file};
use crate::server::Server;

#[derive(serde::Deserialize)]
struct OtaEntry {
    datetime: i64,
    filename: String,
    id: String,
    size: u64,
    url: String,
    version: String,
    romtype: String,
}

#[derive(serde::Deserialize)]
struct OtaResponse {
    response: Vec<OtaEntry>,
}

fn official_id(
    arch: &str,
    system_type: &str,
    vendor_type: &str,
    system: &OtaEntry,
    vendor: &OtaEntry,
) -> String {
    let short = |hash: &str| hash.chars().take(12).collect::<String>();
    format!(
        "official-{arch}-{system_type}-{vendor_type}-{}-{}",
        short(&system.id),
        short(&vendor.id)
    )
}

fn android_major(lineage: &str) -> Option<&'static str> {
    match lineage.split('.').next()? {
        "20" => Some("13"),
        "19" => Some("12"),
        "18" => Some("11"),
        _ => None,
    }
}

fn latest_ota(url: &str, android_version: Option<&str>) -> Result<OtaEntry, RpcError> {
    let text = curl_text(url)?;
    let response: OtaResponse = serde_json::from_str(&text)
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("invalid OTA JSON: {e}")))?;
    let entry = response
        .response
        .into_iter()
        .filter(|entry| {
            android_version.is_none_or(|wanted| android_major(&entry.version) == Some(wanted))
        })
        .max_by_key(|entry| entry.datetime)
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::NotFound,
                format!(
                    "no Android {} image at {url}",
                    android_version.unwrap_or("matching")
                ),
            )
        })?;
    if entry.filename.is_empty() || entry.url.is_empty() || entry.id.is_empty() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            "incomplete OTA entry",
        ));
    }
    Ok(entry)
}

/// Move a verified partial image set into the cache. The old set is removed only after the
/// download and its hashes passed, so a failed run never destroys a good cached image.
fn promote(partial: &Path, target: &Path) -> Result<(), RpcError> {
    if target.exists() {
        std::fs::remove_dir_all(target)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    }
    std::fs::rename(partial, target).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
}

impl Server {
    pub(crate) fn download_image(
        &self,
        params: ImageDownloadParams,
    ) -> Result<ImageDownloadResult, RpcError> {
        let base = params.url.trim_end_matches('/');
        if !(base.starts_with("https://") || base.starts_with("file://")) {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "image URL must be https:// or file://",
            ));
        }
        let cache = self.home.join("cache/images");
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let text = curl_text(&format!("{base}/image.toml"))?;
        let manifest: bdroid_core::ImageManifest = toml::from_str(&text)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        if manifest.schema_version != bdroid_core::IMAGE_SCHEMA_VERSION {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "unsupported image schema",
            ));
        }
        if manifest.id.is_empty()
            || manifest.id == "."
            || manifest.id == ".."
            || manifest.id.starts_with('.')
            || manifest.id.contains('/')
            || manifest.id.contains('\\')
        {
            return Err(RpcError::new(ErrorKind::Precondition, "invalid image id"));
        }
        bdroid_core::ensure_disk_space(
            &cache,
            manifest.system_size.saturating_add(manifest.vendor_size),
            &format!("image {}", manifest.id),
        )
        .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        // A stable partial directory survives an interrupted transfer; a re-run resumes it.
        let partial = cache.join(".partial").join(&manifest.id);
        std::fs::create_dir_all(&partial)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        std::fs::write(partial.join("image.toml"), &text)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        for (name, _, size) in [
            ("system.img", &manifest.system_sha256, manifest.system_size),
            ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
        ] {
            download_to(&format!("{base}/{name}"), &partial.join(name), size)?;
        }
        for (name, expected) in [
            ("system.img", &manifest.system_sha256),
            ("vendor.img", &manifest.vendor_sha256),
        ] {
            let path = partial.join(name);
            let actual = hash_file(&path)?;
            if actual != *expected {
                let _ = std::fs::remove_dir_all(&partial);
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!("hash mismatch for {name}: expected {expected}, got {actual}"),
                )
                .with_hint("the source may have changed; re-run the download"));
            }
        }
        promote(&partial, &cache.join(&manifest.id))?;
        Ok(ImageDownloadResult {
            id: manifest.id.clone(),
            bundle: cache.join(&manifest.id).display().to_string(),
        })
    }

    pub(crate) fn official_catalog(
        &self,
        params: ImageCatalogParams,
    ) -> Result<ImageCatalog, RpcError> {
        let arch = params.arch.unwrap_or_else(|| match std::env::consts::ARCH {
            "x86_64" => "x86_64".to_owned(),
            "aarch64" => "arm64".to_owned(),
            "arm" => "arm".to_owned(),
            other => other.to_owned(),
        });
        let base = download_base(params.base)?;
        let vendor_entry = latest_ota(
            &format!("{base}/vendor/waydroid_{arch}/MAINLINE.json"),
            None,
        )?;
        let mut images = Vec::new();
        for system_type in ["VANILLA", "GAPPS"] {
            let system_entry = latest_ota(
                &format!("{base}/system/lineage/waydroid_{arch}/{system_type}.json"),
                params.android_version.as_deref(),
            )?;
            let id = official_id(&arch, system_type, "MAINLINE", &system_entry, &vendor_entry);
            images.push(ImageCatalogEntry {
                id: id.clone(),
                android: android_major(&system_entry.version)
                    .unwrap_or(&system_entry.version)
                    .to_owned(),
                variant: system_entry.romtype.clone(),
                channel: "official".to_owned(),
                size: system_entry.size + vendor_entry.size,
                cached: self.home.join("cache/images").join(id).is_dir(),
            });
        }
        Ok(ImageCatalog {
            source: format!("{base} ({arch})"),
            images,
        })
    }

    pub(crate) fn download_official_image(
        &self,
        params: ImageDownloadOfficialParams,
    ) -> Result<ImageDownloadResult, RpcError> {
        let arch = params.arch.unwrap_or_else(|| match std::env::consts::ARCH {
            "x86_64" => "x86_64".to_owned(),
            "aarch64" => "arm64".to_owned(),
            "arm" => "arm".to_owned(),
            other => other.to_owned(),
        });
        let system_type = params.system_type.unwrap_or_else(|| "VANILLA".to_owned());
        let vendor_type = params.vendor_type.unwrap_or_else(|| "MAINLINE".to_owned());
        let base = download_base(params.base)?;
        let system_entry = latest_ota(
            &format!("{base}/system/lineage/waydroid_{arch}/{system_type}.json"),
            params.android_version.as_deref(),
        )?;
        let vendor_entry = latest_ota(
            &format!("{base}/vendor/waydroid_{arch}/{vendor_type}.json"),
            None,
        )?;
        let id = official_id(
            &arch,
            &system_type,
            &vendor_type,
            &system_entry,
            &vendor_entry,
        );
        let cache = self.home.join("cache/images");
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        bdroid_core::ensure_disk_space(
            &cache,
            system_entry.size.saturating_add(vendor_entry.size),
            "official image download",
        )
        .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        // A stable partial directory survives an interrupted transfer; completed images are
        // kept so a re-run only fetches what is still missing.
        let partial = cache.join(".partial").join(&id);
        std::fs::create_dir_all(&partial)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        for (entry, name) in [(&system_entry, "system"), (&vendor_entry, "vendor")] {
            let image = partial.join(format!("{name}.img"));
            if image.is_file() {
                continue;
            }
            let archive = partial.join(format!("{name}.zip"));
            download_to(&entry.url, &archive, entry.size)?;
            let actual = hash_file(&archive)?;
            if actual != entry.id {
                let _ = std::fs::remove_dir_all(&partial);
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!(
                        "{name} archive hash mismatch: expected {}, got {actual}",
                        entry.id
                    ),
                )
                .with_hint("the source may have changed; re-run the download"));
            }
            let extract = partial.join(format!("{name}-extract"));
            let _ = std::fs::remove_dir_all(&extract);
            std::fs::create_dir_all(&extract)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            let file = format!("{name}.img");
            let output = Command::new("unzip")
                .args(["-q", "-o", "-j"])
                .arg(&archive)
                .arg(&file)
                .args(["-d"])
                .arg(&extract)
                .output()
                .map_err(|e| {
                    RpcError::new(ErrorKind::Precondition, format!("cannot run unzip: {e}"))
                        .with_hint("install unzip or make it available in PATH")
                })?;
            if !output.status.success() {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!(
                        "cannot extract {file}: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                ));
            }
            let extracted = extract.join(&file);
            if !extracted.is_file() {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!("{file} is missing from the official archive"),
                ));
            }
            std::fs::rename(&extracted, &image)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            let _ = std::fs::remove_file(&archive);
            let _ = std::fs::remove_dir_all(&extract);
        }
        let system_sha = hash_file(&partial.join("system.img"))?;
        let vendor_sha = hash_file(&partial.join("vendor.img"))?;
        let manifest = bdroid_core::ImageManifest {
            schema_version: bdroid_core::IMAGE_SCHEMA_VERSION,
            id: id.clone(),
            android: system_entry.version.clone(),
            variant: system_entry.romtype.clone(),
            channel: "official".to_owned(),
            system_sha256: system_sha,
            vendor_sha256: vendor_sha,
            system_size: std::fs::metadata(partial.join("system.img"))
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                .len(),
            vendor_size: std::fs::metadata(partial.join("vendor.img"))
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                .len(),
        };
        std::fs::write(
            partial.join("image.toml"),
            toml::to_string(&manifest)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?,
        )
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        promote(&partial, &cache.join(&manifest.id))?;
        Ok(ImageDownloadResult {
            id: manifest.id.clone(),
            bundle: cache.join(&manifest.id).display().to_string(),
        })
    }

    pub(crate) fn use_image(&self, params: ImageUseParams) -> Result<ImageBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .use_image(params)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    pub(crate) fn images(&self) -> Result<ImageList, RpcError> {
        let manifests = bdroid_core::list_image_manifests(&self.root_home().join("images"))
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let images = manifests
            .into_iter()
            .map(|(id, result)| match result {
                Ok(manifest) => ImageInfo {
                    id: manifest.id,
                    android: manifest.android,
                    variant: manifest.variant,
                    channel: manifest.channel,
                    system_sha256: manifest.system_sha256,
                    vendor_sha256: manifest.vendor_sha256,
                    system_size: manifest.system_size,
                    vendor_size: manifest.vendor_size,
                    broken: None,
                },
                Err(e) => ImageInfo {
                    id,
                    android: String::new(),
                    variant: String::new(),
                    channel: String::new(),
                    system_sha256: String::new(),
                    vendor_sha256: String::new(),
                    system_size: 0,
                    vendor_size: 0,
                    broken: Some(e),
                },
            })
            .collect();
        Ok(ImageList { images })
    }
}

#[cfg(test)]
mod tests;
