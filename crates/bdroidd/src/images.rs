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

fn download_to(url: &str, path: &Path, size: u64) -> Result<(), RpcError> {
    let mut args = vec![
        "-fL".to_owned(),
        "--silent".to_owned(),
        "--show-error".to_owned(),
        "--max-time".to_owned(),
        "3600".to_owned(),
        "--retry".to_owned(),
        "2".to_owned(),
        "--retry-delay".to_owned(),
        "2".to_owned(),
    ];
    if url.starts_with("https://") {
        args.push("-C".to_owned());
        args.push("-".to_owned());
    }
    if size != 0 {
        args.push("--max-filesize".to_owned());
        args.push(size.to_string());
    }
    args.push("-o".to_owned());
    args.push(path.display().to_string());
    args.push(url.to_owned());
    let output = Command::new("curl")
        .args(&args)
        .output()
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
    if !output.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "image download failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let actual = std::fs::metadata(path)
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
        .len();
    if size != 0 && actual != size {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!("downloaded size {actual}, expected {size}"),
        ));
    }
    Ok(())
}

fn curl_text(url: &str) -> Result<String, RpcError> {
    let output = Command::new("curl")
        .args([
            "-fL",
            "--silent",
            "--show-error",
            "--max-time",
            "60",
            "--max-filesize",
            "1048576",
        ])
        .arg(url)
        .output()
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
    if !output.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "image manifest download failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| {
        RpcError::new(
            ErrorKind::Precondition,
            format!("image manifest is not UTF-8: {e}"),
        )
    })
}

fn hash_file(path: &Path) -> Result<String, RpcError> {
    use sha2::Digest;
    let mut file =
        std::fs::File::open(path).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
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
        let staging =
            cache
                .join(".staging")
                .join(format!("{}-{}", manifest.id, std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let result = (|| -> Result<(), RpcError> {
            std::fs::write(staging.join("image.toml"), &text)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            for (name, expected, size) in [
                ("system.img", &manifest.system_sha256, manifest.system_size),
                ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
            ] {
                let path = staging.join(name);
                download_to(&format!("{base}/{name}"), &path, size)?;
                let actual = hash_file(&path)?;
                if actual != *expected {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!("hash mismatch for {name}: expected {expected}, got {actual}"),
                    ));
                }
            }
            let target = cache.join(&manifest.id);
            if target.exists() {
                std::fs::remove_dir_all(&target)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            }
            std::fs::rename(&staging, &target)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result?;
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
        let base =
            std::env::var("BDROID_OTA_BASE").unwrap_or_else(|_| "https://ota.waydro.id".to_owned());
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
        let base =
            std::env::var("BDROID_OTA_BASE").unwrap_or_else(|_| "https://ota.waydro.id".to_owned());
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
        let staging = cache
            .join(".staging")
            .join(format!("{id}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let result = (|| -> Result<bdroid_core::ImageManifest, RpcError> {
            for (entry, name) in [(&system_entry, "system"), (&vendor_entry, "vendor")] {
                let archive = staging.join(format!("{name}.zip"));
                download_to(&entry.url, &archive, entry.size)?;
                let actual = hash_file(&archive)?;
                if actual != entry.id {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!(
                            "{name} archive hash mismatch: expected {}, got {actual}",
                            entry.id
                        ),
                    ));
                }
                let extract = staging.join(format!("{name}-extract"));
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
                std::fs::rename(&extracted, staging.join(&file))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
                let _ = std::fs::remove_file(&archive);
                let _ = std::fs::remove_dir_all(&extract);
            }
            let system_sha = hash_file(&staging.join("system.img"))?;
            let vendor_sha = hash_file(&staging.join("vendor.img"))?;
            let manifest = bdroid_core::ImageManifest {
                schema_version: bdroid_core::IMAGE_SCHEMA_VERSION,
                id: id.clone(),
                android: system_entry.version.clone(),
                variant: system_entry.romtype.clone(),
                channel: "official".to_owned(),
                system_sha256: system_sha,
                vendor_sha256: vendor_sha,
                system_size: std::fs::metadata(staging.join("system.img"))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                    .len(),
                vendor_size: std::fs::metadata(staging.join("vendor.img"))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                    .len(),
            };
            std::fs::write(
                staging.join("image.toml"),
                toml::to_string(&manifest)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?,
            )
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            let target = cache.join(&manifest.id);
            if target.exists() {
                std::fs::remove_dir_all(&target)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            }
            std::fs::rename(&staging, &target)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            Ok(manifest)
        })();
        let manifest = match result {
            Ok(manifest) => manifest,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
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
mod tests {
    use crate::test_support::*;
    use bdroid_proto::ImageDownloadParams;

    #[test]
    fn lists_installed_images_from_disk() {
        let (server, dir) = server();
        crate::test_support::write_image(server.root_home(), "official-a13");
        let list = server.images().unwrap();
        assert_eq!(list.images.len(), 1);
        assert_eq!(list.images[0].id, "official-a13");
        assert!(list.images[0].broken.is_none());
        assert!(dir.path().exists());
    }

    #[test]
    fn downloads_an_image_bundle_and_verifies_hashes() {
        use sha2::Digest;
        let (server, dir) = server();
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("system.img"), b"system").unwrap();
        std::fs::write(source.join("vendor.img"), b"vendor").unwrap();
        let system = format!("{:x}", sha2::Sha256::digest(b"system"));
        let vendor = format!("{:x}", sha2::Sha256::digest(b"vendor"));
        std::fs::write(
            source.join("image.toml"),
            format!(
                r#"schema_version = 1
id = "official-a13"
android = "13"
variant = "VANILLA"
channel = "official"
system_sha256 = "{system}"
vendor_sha256 = "{vendor}"
system_size = 6
vendor_size = 6
"#
            ),
        )
        .unwrap();
        let result = server
            .download_image(ImageDownloadParams {
                url: format!("file://{}", source.display()),
            })
            .unwrap();
        assert_eq!(result.id, "official-a13");
        assert!(
            std::path::Path::new(&result.bundle)
                .join("system.img")
                .is_file()
        );
    }
}
