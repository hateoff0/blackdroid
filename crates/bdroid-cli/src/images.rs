// SPDX-License-Identifier: GPL-3.0-or-later
//! Image catalog, cache-only downloads, install and per-instance binding.
//!
//! `download` and `install` are separate on purpose: a download is unprivileged and can be
//! checked, copied or served from a local mirror; an install is the single root operation.

use bdroid_client::Client;
use bdroid_core::image_cache_dir;
use bdroid_proto::{
    ImageDownloadOfficialParams, ImageDownloadParams, ImageDownloadResult, ImageInfo,
    ImageViewParams,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::admin::{AdminOutput, admin_operation};
use crate::emit;
use crate::progress::Progress;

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
pub(crate) fn cache_image<F>(
    socket: &Path,
    options: ImageDownloadOptions,
    on_progress: F,
) -> Result<ImageDownloadResult, Box<dyn std::error::Error>>
where
    F: FnMut(&str, u64, u64),
{
    options.validate()?;
    let mut client = Client::connect(socket)?;
    if let Some(url) = options.url {
        return Ok(client.download_image_with_progress(ImageDownloadParams { url }, on_progress)?);
    }
    let (system_type, vendor_type) = if options.id.is_some() {
        (None, None)
    } else {
        (Some(system_type(&options.variant)?), Some(options.vendor))
    };
    Ok(client.download_official_image_with_progress(
        ImageDownloadOfficialParams {
            id: options.id,
            android_version: options.android_version,
            arch: options.arch,
            system_type,
            vendor_type,
            base: options.base_url,
        },
        on_progress,
    )?)
}

pub(crate) fn download_image(
    socket: &Path,
    options: ImageDownloadOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut progress = Progress::new(!json);
    let result = cache_image(socket, options, |phase, done, total| {
        progress.update(phase, done, total);
    })?;
    progress.finish();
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
        let mut progress = Progress::new(!json);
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
            |phase, done, total| {
                progress.update(phase, done, total);
            },
        )?;
        progress.finish();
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

fn image_state(image: &ImageInfo) -> String {
    if let Some(broken) = &image.broken {
        return format!("broken: {broken}");
    }
    let mut state = if image.installed {
        "installed"
    } else if image.cached {
        "cached"
    } else {
        "available"
    }
    .to_owned();
    if !image.used_by.is_empty() {
        state.push_str(&format!(", used by {}", image.used_by.len()));
    }
    state
}

/// One daemon call merges installed, cached and catalog rows; only `--refresh` hits the OTA.
pub(crate) fn list_images(
    socket: &Path,
    options: ImageListOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let view = client.image_view(ImageViewParams {
        local: options.installed,
        refresh: options.refresh,
        android_version: options.android_version.clone(),
        arch: options.arch,
        base: options.base_url,
    })?;
    let wanted_variant = options.variant.map(|value| value.to_ascii_uppercase());
    let mut images = view.images;
    if options.installed {
        images.retain(|image| image.installed);
    }
    images.retain(|image| {
        options
            .android_version
            .as_deref()
            .is_none_or(|wanted| image.android == wanted)
            && wanted_variant
                .as_deref()
                .is_none_or(|wanted| image.variant == wanted)
    });

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "source": view.source,
                "from_cache": view.from_cache,
                "catalog_error": view.catalog_error,
                "images": images,
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }
    match (&view.source, &view.catalog_error) {
        (Some(source), _) => println!(
            "source: {source} ({})",
            if view.from_cache {
                "cached catalog"
            } else {
                "refreshed"
            }
        ),
        (None, Some(error)) => {
            println!("source: catalog unavailable ({error}); showing local images")
        }
        (None, None) => println!("source: local images"),
    }
    println!(
        "{:<58} {:<8} {:<8} {:>10} STATE",
        "ID", "ANDROID", "VARIANT", "SIZE"
    );
    let mut downloadable = false;
    for image in &images {
        downloadable |= image.cached && !image.installed;
        println!(
            "{:<58} {:<8} {:<8} {:>10} {}",
            image.id,
            image.android,
            image.variant,
            human_size(image.system_size.saturating_add(image.vendor_size)),
            image_state(image)
        );
    }
    println!("cache: {}", image_cache_dir(&bdroid_core::home()).display());
    if downloadable {
        println!("next: bdroid image install <id> (installs a cached image)");
    }
    Ok(ExitCode::SUCCESS)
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
