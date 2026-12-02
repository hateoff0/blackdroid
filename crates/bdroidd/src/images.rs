// SPDX-License-Identifier: GPL-3.0-or-later
//! Image downloads, the official catalog and per-instance image views.

use bdroid_core::{ensure_private_dir, image_cache_dir, images_dir, instances_dir, partial_dir};
use bdroid_proto::{
    ErrorKind, ImageBindingResult, ImageCatalog, ImageCatalogEntry, ImageCatalogParams,
    ImageDownloadOfficialParams, ImageDownloadParams, ImageDownloadResult, ImageInfo, ImageList,
    ImageUseParams, ImageView, ImageViewParams, RpcError,
};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::download::{curl_text, download_base, download_to, hash_file};
use crate::ops::OperationContext;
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

pub(crate) fn host_arch() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64".to_owned(),
        "aarch64" => "arm64".to_owned(),
        "arm" => "arm".to_owned(),
        other => other.to_owned(),
    }
}

fn valid_token(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `official-<arch>-<system>-<vendor>-<hash>-<hash>` → arch and the two type names.
fn official_parts(id: &str) -> Option<(&str, &str, &str)> {
    let rest = id.strip_prefix("official-")?;
    let mut parts = rest.splitn(4, '-');
    let arch = parts.next()?;
    let system = parts.next()?;
    let vendor = parts.next()?;
    let hashes = parts.next()?;
    if !valid_token(arch) || !valid_token(system) || !valid_token(vendor) || !hashes.contains('-') {
        return None;
    }
    Some((arch, system, vendor))
}

/// Catalog rows from the last fetch, without touching the network. The instance plan uses
/// them to name a concrete downloadable id when a runtime requirement is a set role such as
/// `official-a13` and nothing is installed or cached yet.
pub(crate) fn cached_catalog_images(home: &Path) -> bdroid_proto::ImageList {
    let cache = image_cache_dir(home);
    let empty = || bdroid_proto::ImageList { images: Vec::new() };
    let Ok(text) = std::fs::read_to_string(catalog_index_path(&cache)) else {
        return empty();
    };
    let Ok(index) = serde_json::from_str::<CatalogIndex>(&text) else {
        return empty();
    };
    if index.schema_version != CATALOG_INDEX_VERSION || index.arch != host_arch() {
        return empty();
    }
    bdroid_proto::ImageList {
        images: index
            .images
            .into_iter()
            .filter(|entry| bdroid_core::valid_artifact_id(&entry.id))
            .map(|entry| ImageInfo {
                id: entry.id,
                android: entry.android,
                variant: entry.variant,
                channel: "official".to_owned(),
                system_size: entry.size,
                available: true,
                cached: entry.cached,
                ..Default::default()
            })
            .collect(),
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
            android_version
                .is_none_or(|wanted| bdroid_core::android_major(&entry.version) == wanted)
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

const CATALOG_INDEX_VERSION: u32 = 1;

/// OTA metadata cached from the last catalog fetch. The local `cached` bit is recomputed on
/// read, so a download after the fetch still shows up.
#[derive(serde::Serialize, serde::Deserialize)]
struct CatalogIndex {
    schema_version: u32,
    base: String,
    arch: String,
    android_version: Option<String>,
    source: String,
    images: Vec<ImageCatalogEntry>,
}

fn catalog_index_path(cache: &Path) -> PathBuf {
    cache.join(".catalog.json")
}

fn read_catalog_index(
    cache: &Path,
    base: &str,
    arch: &str,
    android_version: Option<&str>,
) -> Option<ImageCatalog> {
    let text = std::fs::read_to_string(catalog_index_path(cache)).ok()?;
    let mut index: CatalogIndex = serde_json::from_str(&text).ok()?;
    if index.schema_version != CATALOG_INDEX_VERSION
        || index.base != base
        || index.arch != arch
        || index.android_version.as_deref() != android_version
    {
        return None;
    }
    index
        .images
        .retain(|entry| bdroid_core::valid_artifact_id(&entry.id));
    for entry in &mut index.images {
        entry.cached = cache.join(&entry.id).is_dir();
    }
    Some(ImageCatalog {
        source: index.source,
        from_cache: true,
        images: index.images,
    })
}

fn write_catalog_index(cache: &Path, index: &CatalogIndex) -> Result<(), RpcError> {
    let text =
        serde_json::to_vec(index).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    let path = catalog_index_path(cache);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    std::fs::rename(&tmp, &path).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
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
        context: &OperationContext,
    ) -> Result<ImageDownloadResult, RpcError> {
        let base = params.url.trim_end_matches('/');
        if !(base.starts_with("https://") || base.starts_with("file://")) {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "image URL must be https:// or file://",
            ));
        }
        let cache = image_cache_dir(&self.home);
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
        if !bdroid_core::valid_artifact_id(&manifest.id) {
            return Err(RpcError::new(ErrorKind::Precondition, "invalid image id"));
        }
        bdroid_core::ensure_disk_space(
            &cache,
            manifest.system_size.saturating_add(manifest.vendor_size),
            &format!("image {}", manifest.id),
        )
        .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        // A stable partial directory survives an interrupted transfer; a re-run resumes it.
        let partial = partial_dir(&cache).join(&manifest.id);
        std::fs::create_dir_all(&partial)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        std::fs::write(partial.join("image.toml"), &text)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        for (name, _, size) in [
            ("system.img", &manifest.system_sha256, manifest.system_size),
            ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
        ] {
            download_to(
                &format!("{base}/{name}"),
                &partial.join(name),
                size,
                context.cancel_flag(),
                &mut |done, total| context.progress(name, done, total),
            )?;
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
        let arch = params.arch.unwrap_or_else(host_arch);
        let android = params.android_version.clone();
        let base = download_base(params.base)?;
        let cache = image_cache_dir(&self.home);
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if !params.refresh
            && let Some(catalog) = read_catalog_index(&cache, &base, &arch, android.as_deref())
        {
            return Ok(catalog);
        }
        let vendor_entry = latest_ota(
            &format!("{base}/vendor/waydroid_{arch}/MAINLINE.json"),
            None,
        )?;
        let mut images = Vec::new();
        for system_type in ["VANILLA", "GAPPS"] {
            let system_entry = latest_ota(
                &format!("{base}/system/lineage/waydroid_{arch}/{system_type}.json"),
                android.as_deref(),
            )?;
            let id = official_id(&arch, system_type, "MAINLINE", &system_entry, &vendor_entry);
            images.push(ImageCatalogEntry {
                id: id.clone(),
                android: bdroid_core::android_major(&system_entry.version).to_owned(),
                variant: system_entry.romtype.clone(),
                channel: "official".to_owned(),
                size: system_entry.size + vendor_entry.size,
                cached: cache.join(&id).is_dir(),
            });
        }
        let source = format!("{base} ({arch})");
        let index = CatalogIndex {
            schema_version: CATALOG_INDEX_VERSION,
            base,
            arch,
            android_version: android,
            source: source.clone(),
            images: images.clone(),
        };
        // The index is an optimization: a read-only home still gets a catalog answer.
        let _ = write_catalog_index(&cache, &index);
        Ok(ImageCatalog {
            source,
            from_cache: false,
            images,
        })
    }

    pub(crate) fn download_official_image(
        &self,
        params: ImageDownloadOfficialParams,
        context: &OperationContext,
    ) -> Result<ImageDownloadResult, RpcError> {
        let (arch, system_type, vendor_type) = match params.id.as_deref() {
            Some(id) => {
                let (arch, system, vendor) = official_parts(id).ok_or_else(|| {
                    RpcError::new(
                        ErrorKind::InvalidParams,
                        format!("image id {id} is not an official image id"),
                    )
                    .with_hint("run `bdroid image list --refresh` and copy an id from it")
                })?;
                if params.arch.as_deref().is_some_and(|wanted| wanted != arch) {
                    return Err(RpcError::new(
                        ErrorKind::InvalidParams,
                        format!(
                            "image {id} is for {arch}, not {}",
                            params.arch.unwrap_or_default()
                        ),
                    ));
                }
                (arch.to_owned(), system.to_owned(), vendor.to_owned())
            }
            None => (
                params.arch.unwrap_or_else(host_arch),
                params.system_type.unwrap_or_else(|| "VANILLA".to_owned()),
                params.vendor_type.unwrap_or_else(|| "MAINLINE".to_owned()),
            ),
        };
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
        if let Some(requested) = params.id.as_deref()
            && requested != id
        {
            return Err(RpcError::new(
                ErrorKind::NotFound,
                format!("image {requested} is no longer in the current catalog"),
            )
            .with_hint("run `bdroid image list --refresh`; the upstream build changed"));
        }
        let cache = image_cache_dir(&self.home);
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
        let partial = partial_dir(&cache).join(&id);
        std::fs::create_dir_all(&partial)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        for (entry, name) in [(&system_entry, "system"), (&vendor_entry, "vendor")] {
            let image = partial.join(format!("{name}.img"));
            if image.is_file() {
                continue;
            }
            let archive = partial.join(format!("{name}.zip"));
            download_to(
                &entry.url,
                &archive,
                entry.size,
                context.cancel_flag(),
                &mut |done, total| context.progress(name, done, total),
            )?;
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
            android: bdroid_core::android_major(&system_entry.version).to_owned(),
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
        let usage = image_usage(&instances_dir(self.root_home()));
        image_list(&images_dir(self.root_home()), &usage, true)
    }

    pub(crate) fn cached_images(&self) -> Result<ImageList, RpcError> {
        let usage = image_usage(&instances_dir(self.root_home()));
        image_list(&image_cache_dir(&self.home), &usage, false)
    }

    /// Installed, cached and catalog rows merged by id; a catalog failure keeps local rows.
    pub(crate) fn image_view(&self, params: ImageViewParams) -> Result<ImageView, RpcError> {
        let mut rows = std::collections::BTreeMap::new();
        for list in [self.images()?, self.cached_images()?] {
            for image in list.images {
                let row = rows
                    .entry(image.id.clone())
                    .or_insert_with(|| image.clone());
                row.installed |= image.installed;
                row.cached |= image.cached;
                row.broken = row.broken.take().or(image.broken);
            }
        }
        let mut source = None;
        let mut from_cache = false;
        let mut catalog_error = None;
        if !params.local {
            match self.official_catalog(ImageCatalogParams {
                android_version: params.android_version,
                arch: params.arch,
                base: params.base,
                refresh: params.refresh,
            }) {
                Ok(catalog) => {
                    source = Some(catalog.source);
                    from_cache = catalog.from_cache;
                    for entry in catalog.images {
                        let row = rows.entry(entry.id.clone()).or_insert_with(|| ImageInfo {
                            id: entry.id.clone(),
                            android: entry.android.clone(),
                            variant: entry.variant.clone(),
                            channel: "official".to_owned(),
                            system_size: entry.size,
                            cached: entry.cached,
                            available: true,
                            ..Default::default()
                        });
                        row.available = true;
                        row.cached |= entry.cached;
                    }
                }
                Err(e) => catalog_error = Some(e.message),
            }
        }
        Ok(ImageView {
            images: rows.into_values().collect(),
            source,
            from_cache,
            catalog_error,
        })
    }
}

/// Image id → sorted instance ids bound to it (system and vendor counted once each).
fn image_usage(instances: &Path) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut usage = std::collections::BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(instances) else {
        return usage;
    };
    let home = instances.parent().unwrap_or(instances);
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(record) = bdroid_core::load_instance(home, &id) else {
            continue;
        };
        let mut bound: Vec<String> = [record.config.image_system, record.config.image_vendor]
            .into_iter()
            .flatten()
            .collect();
        bound.sort();
        bound.dedup();
        for image in bound {
            usage
                .entry(image)
                .or_insert_with(Vec::new)
                .push(record.id.clone());
        }
    }
    for names in usage.values_mut() {
        names.sort();
    }
    usage
}

fn image_list(
    dir: &Path,
    usage: &std::collections::BTreeMap<String, Vec<String>>,
    installed: bool,
) -> Result<ImageList, RpcError> {
    let manifests = bdroid_core::list_image_manifests(dir)
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    let images = manifests
        .into_iter()
        .map(|(id, result)| match result {
            Ok(manifest) => ImageInfo {
                used_by: usage.get(&manifest.id).cloned().unwrap_or_default(),
                id: manifest.id,
                // Old downloads stored the Lineage version (`20.0`); show the Android major
                // everywhere so filtering and the runtime requirement compare one value.
                android: bdroid_core::android_major(&manifest.android).to_owned(),
                variant: manifest.variant,
                channel: manifest.channel,
                system_sha256: manifest.system_sha256,
                vendor_sha256: manifest.vendor_sha256,
                system_size: manifest.system_size,
                vendor_size: manifest.vendor_size,
                installed,
                cached: !installed,
                available: false,
                broken: None,
            },
            Err(e) => ImageInfo {
                id,
                installed,
                cached: !installed,
                broken: Some(e),
                ..Default::default()
            },
        })
        .collect();
    Ok(ImageList { images })
}

#[cfg(test)]
mod tests;
