// SPDX-License-Identifier: GPL-3.0-or-later
//! Official catalog, image download/install/use and printing.

use bdroid_client::Client;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::admin::admin_operation;

pub(crate) fn download_official_image(
    socket: &Path,
    android_version: &str,
    variant: &str,
    vendor: &str,
    arch: Option<String>,
    base_url: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let system_type = match variant.to_ascii_lowercase().as_str() {
        "vanilla" => "VANILLA",
        "gapps" => "GAPPS",
        other => return Err(format!("variant must be vanilla or gapps, not {other}").into()),
    };
    let mut client = Client::connect(socket)?;
    let result = client.download_official_image(bdroid_proto::ImageDownloadOfficialParams {
        android_version: Some(android_version.to_owned()),
        arch,
        system_type: Some(system_type.to_owned()),
        vendor_type: Some(vendor.to_owned()),
        base: base_url,
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("downloaded {} to {}", result.id, result.bundle);
    }
    admin_operation("image.install", &result.bundle)
}

pub(crate) struct ImageInstallOptions {
    pub(crate) bundle: Option<PathBuf>,
    pub(crate) url: Option<String>,
    pub(crate) official: bool,
    pub(crate) system_type: String,
    pub(crate) vendor_type: String,
    pub(crate) arch: Option<String>,
    pub(crate) base_url: Option<String>,
}

pub(crate) fn install_image(
    socket: &Path,
    options: ImageInstallOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let ImageInstallOptions {
        bundle,
        url,
        official,
        system_type,
        vendor_type,
        arch,
        base_url,
    } = options;
    if official && (bundle.is_some() || url.is_some()) {
        return Err("pass --official, a bundle path, or --url, not several".into());
    }
    if base_url.is_some() && !official {
        return Err("--base-url needs --official; a local bundle already works offline".into());
    }
    let result = if let Some(url) = url {
        let mut client = Client::connect(socket)?;
        client.download_image(bdroid_proto::ImageDownloadParams { url })?
    } else if official {
        let mut client = Client::connect(socket)?;
        client.download_official_image(bdroid_proto::ImageDownloadOfficialParams {
            android_version: None,
            arch,
            system_type: Some(system_type),
            vendor_type: Some(vendor_type),
            base: base_url,
        })?
    } else if let Some(bundle) = bundle {
        let path = bundle.display().to_string();
        return admin_operation("image.install", &path);
    } else {
        return Err("pass --official, a bundle path, or --url".into());
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("downloaded {} to {}", result.id, result.bundle);
    }
    admin_operation("image.install", &result.bundle)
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
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!(
            "{} images {} / {}",
            result.name, result.image_system, result.image_vendor
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn list_image_catalog(
    socket: &Path,
    installed: bool,
    android_version: Option<String>,
    variant: Option<String>,
    arch: Option<String>,
    base_url: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    if installed {
        return print_installed_images(&client.list_images()?, json);
    }
    let installed_ids: Vec<String> = client
        .list_images()
        .map(|list| list.images.into_iter().map(|image| image.id).collect())
        .unwrap_or_default();
    let catalog = client.list_official_images(bdroid_proto::ImageCatalogParams {
        android_version,
        arch,
        base: base_url,
    })?;
    let wanted = variant.map(|value| value.to_ascii_uppercase());
    let mut rows = Vec::new();
    for entry in &catalog.images {
        if wanted
            .as_deref()
            .is_some_and(|wanted| wanted != entry.variant)
        {
            continue;
        }
        let status = if installed_ids.iter().any(|id| id == &entry.id) {
            "installed"
        } else if entry.cached {
            "downloaded"
        } else {
            "available"
        };
        rows.push(serde_json::json!({
            "id": entry.id,
            "android": entry.android,
            "variant": entry.variant,
            "channel": entry.channel,
            "size": entry.size,
            "status": status,
        }));
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "source": catalog.source,
                "images": rows,
            }))?
        );
    } else {
        println!("source: {}", catalog.source);
        println!(
            "{:<58} {:<8} {:<8} {:>10} STATUS",
            "ID", "ANDROID", "VARIANT", "SIZE"
        );
        for row in &rows {
            println!(
                "{:<58} {:<8} {:<8} {:>10} {}",
                row["id"].as_str().unwrap_or_default(),
                row["android"].as_str().unwrap_or_default(),
                row["variant"].as_str().unwrap_or_default(),
                human_size(row["size"].as_u64().unwrap_or_default()),
                row["status"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn human_size(bytes: u64) -> String {
    let gib = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    format!("{gib:.1} GiB")
}

pub(crate) fn print_installed_images(
    list: &bdroid_proto::ImageList,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if json {
        println!("{}", serde_json::to_string_pretty(list)?);
    } else {
        println!("{:<58} {:<8} {:<8} STATUS", "ID", "ANDROID", "VARIANT");
        for image in &list.images {
            let status = image.broken.as_deref().unwrap_or("installed");
            println!(
                "{:<58} {:<8} {:<8} {}",
                image.id, image.android, image.variant, status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
