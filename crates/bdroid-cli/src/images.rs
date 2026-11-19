// SPDX-License-Identifier: GPL-3.0-or-later
//! Image catalog, cache-only downloads, install and per-instance binding.
//!
//! `download` and `install` are separate on purpose: a download is unprivileged and can be
//! checked, copied or served from a local mirror; an install is the single root operation.

use bdroid_client::Client;
use bdroid_core::image_cache_dir;
use bdroid_proto::{
    ImageCatalog, ImageCatalogParams, ImageDownloadOfficialParams, ImageDownloadParams,
    ImageDownloadResult, ImageInfo, ImageList,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::admin::{AdminOutput, admin_operation};
use crate::emit;

pub(crate) struct ImageDownloadOptions {
    pub(crate) id: Option<String>,
    pub(crate) url: Option<String>,
    pub(crate) official: bool,
    pub(crate) android_version: Option<String>,
    pub(crate) variant: String,
    pub(crate) vendor: String,
    pub(crate) arch: Option<String>,
    pub(crate) base_url: Option<String>,
}

fn system_type(variant: &str) -> Result<String, Box<dyn std::error::Error>> {
    match variant.to_ascii_lowercase().as_str() {
        "vanilla" => Ok("VANILLA".to_owned()),
        "gapps" => Ok("GAPPS".to_owned()),
        other => Err(crate::invalid(format!(
            "variant must be vanilla or gapps, not {other}"
        ))),
    }
}

impl ImageDownloadOptions {
    fn validate(&self) -> Result<(), Box<dyn std::error::Error>> {
        let sources = usize::from(self.id.is_some())
            + usize::from(self.url.is_some())
            + usize::from(self.official);
        if sources != 1 {
            return Err(crate::invalid(
                "pass an id, --url or --official, exactly once",
            ));
        }
        Ok(())
    }
}

/// Fetch into the cache. No root, no instance change.
pub(crate) fn cache_image(
    socket: &Path,
    options: ImageDownloadOptions,
) -> Result<ImageDownloadResult, Box<dyn std::error::Error>> {
    options.validate()?;
    let mut client = Client::connect(socket)?;
    if let Some(url) = options.url {
        return Ok(client.download_image(ImageDownloadParams { url })?);
    }
    let (system_type, vendor_type) = if options.id.is_some() {
        (None, None)
    } else {
        (Some(system_type(&options.variant)?), Some(options.vendor))
    };
    Ok(client.download_official_image(ImageDownloadOfficialParams {
        id: options.id,
        android_version: options.android_version,
        arch: options.arch,
        system_type,
        vendor_type,
        base: options.base_url,
    })?)
}

pub(crate) fn download_image(
    socket: &Path,
    options: ImageDownloadOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let result = cache_image(socket, options)?;
    emit(json, &result, || {
        println!("downloaded {} to {}", result.id, result.bundle);
        println!("next: bdroid image install {}", result.id);
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) struct ImageInstallOptions {
    pub(crate) target: Option<String>,
    pub(crate) url: Option<String>,
    pub(crate) official: bool,
    pub(crate) android_version: Option<String>,
    pub(crate) variant: String,
    pub(crate) vendor: String,
    pub(crate) arch: Option<String>,
    pub(crate) base_url: Option<String>,
}

/// A cached id resolves against the local cache; a path is passed to rootd as is. A missing
/// cache entry is a stable error with the download command in the hint.
fn resolve_target(target: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let path = PathBuf::from(target);
    if path.exists() {
        return Ok(path);
    }
    if target.contains('/') || target.starts_with('.') {
        return Err(crate::refused(format!("bundle {target} does not exist")));
    }
    let cache = image_cache_dir(&bdroid_core::home());
    let dir = cache.join(target);
    if !dir.is_dir() {
        return Err(crate::refused(format!(
            "image {target} is not downloaded (hint: bdroid image download {target})"
        )));
    }
    bdroid_core::load_image_manifest(&cache, target)
        .map_err(|e| format!("cached image {target} is broken: {e}"))?;
    Ok(dir)
}

pub(crate) fn install_image(
    socket: &Path,
    options: ImageInstallOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let sources = usize::from(options.target.is_some())
        + usize::from(options.url.is_some())
        + usize::from(options.official);
    if sources != 1 {
        return Err(crate::invalid(
            "pass a cached id, a bundle path, --url or --official, exactly once",
        ));
    }
    let bundle = if let Some(target) = options.target.as_deref() {
        resolve_target(target)?
    } else {
        let result = cache_image(
            socket,
            ImageDownloadOptions {
                id: None,
                url: options.url,
                official: options.official,
                android_version: options.android_version,
                variant: options.variant,
                vendor: options.vendor,
                arch: options.arch,
                base_url: options.base_url,
            },
        )?;
        if !json {
            println!("downloaded {} to {}", result.id, result.bundle);
        }
        PathBuf::from(result.bundle)
    };
    admin_operation(
        "image.install",
        &bundle.display().to_string(),
        AdminOutput::from_json(json),
    )
}

pub(crate) struct ImageListOptions {
    pub(crate) installed: bool,
    pub(crate) refresh: bool,
    pub(crate) android_version: Option<String>,
    pub(crate) variant: Option<String>,
    pub(crate) arch: Option<String>,
    pub(crate) base_url: Option<String>,
}

#[derive(Default)]
struct ImageRow {
    android: String,
    variant: String,
    size: u64,
    installed: bool,
    cached: bool,
    available: bool,
    instances: usize,
    broken: Option<String>,
}

impl ImageRow {
    fn absorb(&mut self, image: &ImageInfo) {
        if self.android.is_empty() {
            self.android = image.android.clone();
        }
        if self.variant.is_empty() {
            self.variant = image.variant.clone();
        }
        if self.size == 0 {
            self.size = image.system_size.saturating_add(image.vendor_size);
        }
        self.instances = self.instances.max(image.instances);
        if let Some(broken) = &image.broken {
            self.broken = Some(broken.clone());
        }
    }

    fn state(&self) -> String {
        if let Some(broken) = &self.broken {
            return format!("broken: {broken}");
        }
        let mut state = if self.installed {
            "installed".to_owned()
        } else if self.cached {
            "cached".to_owned()
        } else {
            "available".to_owned()
        };
        if self.instances > 0 {
            state.push_str(&format!(", used by {}", self.instances));
        }
        state
    }
}

/// Local-first: installed and cached images are always listed. The OTA catalog is merged in
/// when its cached index exists; only `--refresh` goes back to the network.
pub(crate) fn list_images(
    socket: &Path,
    options: ImageListOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let installed = client.list_images()?;
    if options.installed {
        return print_installed_images(&installed, json);
    }
    let cached = client.list_cached_images()?;
    let catalog = client.list_official_images(ImageCatalogParams {
        android_version: options.android_version.clone(),
        arch: options.arch,
        base: options.base_url,
        refresh: options.refresh,
    });
    let (catalog, catalog_error) = match catalog {
        Ok(catalog) => (Some(catalog), None),
        Err(error) => (None, Some(error.to_string())),
    };

    let mut rows: BTreeMap<String, ImageRow> = BTreeMap::new();
    if let Some(catalog) = &catalog {
        for entry in &catalog.images {
            let row = rows.entry(entry.id.clone()).or_default();
            row.android = entry.android.clone();
            row.variant = entry.variant.clone();
            row.size = entry.size;
            row.available = true;
            row.cached |= entry.cached;
        }
    }
    for image in &cached.images {
        let row = rows.entry(image.id.clone()).or_default();
        row.absorb(image);
        row.cached = true;
    }
    for image in &installed.images {
        let row = rows.entry(image.id.clone()).or_default();
        row.absorb(image);
        row.installed = true;
    }
    let wanted_variant = options.variant.map(|value| value.to_ascii_uppercase());
    rows.retain(|_, row| {
        options
            .android_version
            .as_deref()
            .is_none_or(|wanted| row.android == wanted)
            && wanted_variant
                .as_deref()
                .is_none_or(|wanted| row.variant == wanted)
    });

    if json {
        print_list_json(&rows, catalog.as_ref(), catalog_error.as_deref())?;
        return Ok(ExitCode::SUCCESS);
    }
    match &catalog {
        Some(catalog) => println!(
            "source: {} ({})",
            catalog.source,
            if catalog.from_cache {
                "cached catalog"
            } else {
                "refreshed"
            }
        ),
        None => println!(
            "source: catalog unavailable ({}); showing local images",
            catalog_error.as_deref().unwrap_or("unknown error")
        ),
    }
    println!(
        "{:<58} {:<8} {:<8} {:>10} STATE",
        "ID", "ANDROID", "VARIANT", "SIZE"
    );
    let mut downloadable = false;
    for (id, row) in &rows {
        downloadable |= row.cached && !row.installed;
        println!(
            "{:<58} {:<8} {:<8} {:>10} {}",
            id,
            row.android,
            row.variant,
            human_size(row.size),
            row.state()
        );
    }
    println!("cache: {}", image_cache_dir(&bdroid_core::home()).display());
    if downloadable {
        println!("next: bdroid image install <id> (installs a cached image)");
    }
    Ok(ExitCode::SUCCESS)
}

fn print_list_json(
    rows: &BTreeMap<String, ImageRow>,
    catalog: Option<&ImageCatalog>,
    catalog_error: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let images: Vec<serde_json::Value> = rows
        .iter()
        .map(|(id, row)| {
            serde_json::json!({
                "id": id,
                "android": row.android,
                "variant": row.variant,
                "size": row.size,
                "state": row.state(),
                "installed": row.installed,
                "cached": row.cached,
                "available": row.available,
                "instances": row.instances,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "source": catalog.map(|catalog| catalog.source.as_str()),
            "from_cache": catalog.map(|catalog| catalog.from_cache),
            "catalog_error": catalog_error,
            "images": images,
        }))?
    );
    Ok(())
}

pub(crate) fn use_image(
    socket: &Path,
    name: &str,
    system: &str,
    vendor: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.use_image(bdroid_proto::ImageUseParams {
        name: name.to_owned(),
        system: system.to_owned(),
        vendor,
    })?;
    emit(json, &result, || {
        println!(
            "{} images {} / {}",
            result.name, result.image_system, result.image_vendor
        )
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn human_size(bytes: u64) -> String {
    let gib = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    format!("{gib:.1} GiB")
}

pub(crate) fn print_installed_images(
    list: &ImageList,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if json {
        println!("{}", serde_json::to_string_pretty(list)?);
    } else {
        println!(
            "{:<58} {:<8} {:<8} {:>10} STATUS",
            "ID", "ANDROID", "VARIANT", "SIZE"
        );
        for image in &list.images {
            let usage = if image.instances > 0 {
                format!(", used by {}", image.instances)
            } else {
                String::new()
            };
            let status = match &image.broken {
                Some(broken) => format!("broken: {broken}"),
                None => format!("installed{usage}"),
            };
            println!(
                "{:<58} {:<8} {:<8} {:>10} {}",
                image.id,
                image.android,
                image.variant,
                human_size(image.system_size.saturating_add(image.vendor_size)),
                status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
