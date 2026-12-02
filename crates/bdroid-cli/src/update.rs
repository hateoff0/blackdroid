// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid update check`: compare installed artifacts with the release catalog.

use bdroid_client::Client;
use bdroid_proto::{
    ImageInfo, ImageViewParams, RuntimeCatalogEntry, RuntimeCatalogParams, RuntimeInfo,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::runtime::family_name;
use crate::setup::version_key;

#[derive(Debug)]
struct RuntimeUpdate {
    installed: String,
    available: String,
    instances: usize,
    default: bool,
}

#[derive(Debug)]
struct ImageUpdate {
    installed: String,
    available: String,
    android: String,
    variant: String,
    used_by: Vec<String>,
}

pub(crate) fn check(
    socket: &Path,
    refresh: bool,
    base_url: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let mut errors = Vec::new();

    let local = client.list_runtimes()?;
    let catalog = match client.list_runtime_catalog(RuntimeCatalogParams {
        base: base_url.clone(),
        refresh,
    }) {
        Ok(catalog) => catalog.runtimes,
        Err(error) => {
            errors.push(format!("runtime catalog: {error}"));
            Vec::new()
        }
    };
    let runtimes = runtime_updates(&local.runtimes, &catalog);

    let images = match client.image_view(ImageViewParams {
        local: false,
        refresh,
        android_version: None,
        arch: None,
        base: base_url,
    }) {
        Ok(view) => {
            if let Some(error) = view.catalog_error {
                errors.push(format!("image catalog: {error}"));
            }
            image_updates(&view.images)
        }
        Err(error) => {
            errors.push(format!("image catalog: {error}"));
            Vec::new()
        }
    };

    let up_to_date = runtimes.is_empty() && images.is_empty() && errors.is_empty();
    let code = if errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    };

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "up_to_date": up_to_date,
                "runtimes": runtimes
                    .iter()
                    .map(|update| serde_json::json!({
                        "installed": update.installed,
                        "available": update.available,
                        "default": update.default,
                        "instances": update.instances,
                        "commands": [
                            format!("bdroid runtime download {}", update.available),
                            format!("bdroid runtime install {}", update.available),
                        ],
                    }))
                    .collect::<Vec<_>>(),
                "images": images
                    .iter()
                    .map(|update| serde_json::json!({
                        "installed": update.installed,
                        "available": update.available,
                        "android": update.android,
                        "variant": update.variant,
                        "used_by": update.used_by,
                        "commands": [format!(
                            "bdroid image install --official --android-version {} --variant {}",
                            update.android,
                            update.variant.to_ascii_lowercase()
                        )],
                    }))
                    .collect::<Vec<_>>(),
                "errors": errors,
            }))?
        );
        return Ok(code);
    }

    for update in &runtimes {
        let mut flags = Vec::new();
        if update.default {
            flags.push("default".to_owned());
        }
        if update.instances > 0 {
            flags.push(format!("used by {}", update.instances));
        }
        let suffix = if flags.is_empty() {
            String::new()
        } else {
            format!(" ({})", flags.join(", "))
        };
        println!(
            "runtime {} -> {}{suffix}",
            update.installed, update.available
        );
        println!("  next: bdroid runtime download {}", update.available);
        println!("  next: bdroid runtime install {}", update.available);
    }
    for update in &images {
        let suffix = if update.used_by.is_empty() {
            String::new()
        } else {
            format!(" (used by {})", update.used_by.join(", "))
        };
        println!("image {} -> {}{suffix}", update.installed, update.available);
        println!(
            "  next: bdroid image install --official --android-version {} --variant {}",
            update.android,
            update.variant.to_ascii_lowercase()
        );
    }
    for error in &errors {
        println!("warning: {error}");
    }
    if up_to_date {
        println!("up to date");
    }
    Ok(code)
}

fn runtime_updates(local: &[RuntimeInfo], catalog: &[RuntimeCatalogEntry]) -> Vec<RuntimeUpdate> {
    let mut installed: BTreeMap<&'static str, &RuntimeInfo> = BTreeMap::new();
    for runtime in local.iter().filter(|runtime| runtime.installed) {
        let family = family_name(Some(runtime.family));
        match installed.get(family) {
            Some(current) if version_key(&current.id) >= version_key(&runtime.id) => {}
            _ => {
                installed.insert(family, runtime);
            }
        }
    }

    let mut available: BTreeMap<&'static str, &RuntimeCatalogEntry> = BTreeMap::new();
    for entry in catalog {
        let family = family_name(Some(entry.family));
        match available.get(family) {
            Some(current) if version_key(&current.id) >= version_key(&entry.id) => {}
            _ => {
                available.insert(family, entry);
            }
        }
    }

    let mut updates = Vec::new();
    for (family, current) in installed {
        if let Some(newer) = available.get(family)
            && version_key(&newer.id) > version_key(&current.id)
        {
            updates.push(RuntimeUpdate {
                installed: current.id.clone(),
                available: newer.id.clone(),
                instances: current.instances,
                default: current.default,
            });
        }
    }
    updates
}

fn image_updates(images: &[ImageInfo]) -> Vec<ImageUpdate> {
    let mut groups: BTreeMap<(&str, &str), Vec<&ImageInfo>> = BTreeMap::new();
    for image in images
        .iter()
        .filter(|image| image.installed && image.channel == "official" && !image.used_by.is_empty())
    {
        groups
            .entry((image.android.as_str(), image.variant.as_str()))
            .or_default()
            .push(image);
    }

    let mut updates = Vec::new();
    for ((android, variant), installed) in groups {
        let Some(catalog) = images.iter().find(|image| {
            image.available
                && image.channel == "official"
                && image.android == android
                && image.variant == variant
        }) else {
            continue;
        };
        if installed.iter().any(|image| image.id == catalog.id) {
            continue;
        }
        let Some(current) = installed.iter().max_by_key(|image| image.used_by.len()) else {
            continue;
        };
        updates.push(ImageUpdate {
            installed: current.id.clone(),
            available: catalog.id.clone(),
            android: android.to_owned(),
            variant: variant.to_owned(),
            used_by: current.used_by.clone(),
        });
    }
    updates
}

#[cfg(test)]
mod tests {
    use super::*;
    use bdroid_proto::RuntimeFamily;

    fn runtime(
        id: &str,
        family: RuntimeFamily,
        installed: bool,
        instances: usize,
        default: bool,
    ) -> RuntimeInfo {
        RuntimeInfo {
            id: id.to_owned(),
            family,
            waydroid_version: "1.6.3".to_owned(),
            features: BTreeMap::new(),
            tree: "tree".to_owned(),
            wdn: None,
            modes: Vec::new(),
            capabilities: Vec::new(),
            default,
            instances,
            installed,
            cached: !installed,
            size: 0,
            broken: None,
        }
    }

    fn catalog(id: &str, family: RuntimeFamily) -> RuntimeCatalogEntry {
        RuntimeCatalogEntry {
            id: id.to_owned(),
            family,
            waydroid_version: "1.6.3".to_owned(),
            features: BTreeMap::new(),
            tree: "tree".to_owned(),
            modes: Vec::new(),
            size: 0,
            bundle_sha256: "0".repeat(64),
            url: "file:///catalog".to_owned(),
            archive: None,
            archive_sha256: None,
            cached: false,
        }
    }

    fn image(id: &str, installed: bool, available: bool, used_by: &[&str]) -> ImageInfo {
        ImageInfo {
            id: id.to_owned(),
            android: "13".to_owned(),
            variant: "VANILLA".to_owned(),
            channel: "official".to_owned(),
            system_sha256: String::new(),
            vendor_sha256: String::new(),
            system_size: 0,
            vendor_size: 0,
            used_by: used_by.iter().map(|name| (*name).to_owned()).collect(),
            installed,
            cached: false,
            available,
            broken: None,
        }
    }

    #[test]
    fn runtime_updates_compare_numeric_versions_within_a_family() {
        let local = [
            runtime(
                "blackdroid-nvidia-0.9.0",
                RuntimeFamily::Nvidia,
                true,
                1,
                false,
            ),
            runtime(
                "blackdroid-nvidia-0.10.0",
                RuntimeFamily::Nvidia,
                false,
                0,
                false,
            ),
        ];
        let catalog = [
            catalog("blackdroid-nvidia-0.10.0", RuntimeFamily::Nvidia),
            catalog("blackdroid-mesa-0.20.0", RuntimeFamily::Mesa),
        ];
        let updates = runtime_updates(&local, &catalog);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].installed, "blackdroid-nvidia-0.9.0");
        assert_eq!(updates[0].available, "blackdroid-nvidia-0.10.0");
        assert_eq!(updates[0].instances, 1);
    }

    #[test]
    fn runtime_updates_ignore_an_older_catalog_and_other_families() {
        let local = [
            runtime(
                "blackdroid-nvidia-0.10.0",
                RuntimeFamily::Nvidia,
                true,
                0,
                true,
            ),
            runtime("blackdroid-mesa-0.1.0", RuntimeFamily::Mesa, true, 1, false),
        ];
        let catalog = [
            catalog("blackdroid-nvidia-0.9.0", RuntimeFamily::Nvidia),
            catalog("blackdroid-mesa-0.20.0", RuntimeFamily::Mesa),
        ];
        let updates = runtime_updates(&local, &catalog);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].installed, "blackdroid-mesa-0.1.0");
        assert_eq!(updates[0].available, "blackdroid-mesa-0.20.0");
        assert!(!updates[0].default);
    }

    #[test]
    fn image_updates_report_a_different_catalog_build() {
        let images = [
            image("official-old", true, false, &["shell1"]),
            image("official-new", false, true, &[]),
        ];
        let updates = image_updates(&images);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].installed, "official-old");
        assert_eq!(updates[0].available, "official-new");
        assert_eq!(updates[0].used_by, vec!["shell1"]);
    }

    #[test]
    fn image_updates_accept_the_catalog_build_when_it_is_installed() {
        let images = [
            image("official-old", true, false, &["shell1"]),
            image("official-new", true, true, &["shell1"]),
        ];
        assert!(image_updates(&images).is_empty());
    }

    #[test]
    fn image_updates_ignore_unused_and_custom_images() {
        let mut custom = image("custom-old", true, false, &["shell1"]);
        custom.channel = "custom".to_owned();
        let images = [
            image("official-unused", true, false, &[]),
            custom,
            image("official-new", false, true, &[]),
        ];
        assert!(image_updates(&images).is_empty());
    }
}
