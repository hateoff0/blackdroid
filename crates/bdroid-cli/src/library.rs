// SPDX-License-Identifier: GPL-3.0-or-later
//! One overview of every artifact kind: runtimes, images and translators.

use bdroid_client::Client;
use bdroid_core::cache_dir;
use bdroid_proto::{ImageInfo, ImageList};
use std::path::Path;
use std::process::ExitCode;

struct Row {
    kind: &'static str,
    id: String,
    bytes: u64,
    state: String,
}

fn image_rows(installed: &ImageList, cached: &ImageList, rows: &mut Vec<Row>) {
    for image in &installed.images {
        rows.push(Row {
            kind: "image",
            id: image.id.clone(),
            bytes: image.system_size.saturating_add(image.vendor_size),
            state: image_state(image, "installed"),
        });
    }
    for image in &cached.images {
        if installed.images.iter().any(|local| local.id == image.id) {
            continue;
        }
        rows.push(Row {
            kind: "image",
            id: image.id.clone(),
            bytes: image.system_size.saturating_add(image.vendor_size),
            state: image_state(image, "cached"),
        });
    }
}

fn image_state(image: &ImageInfo, layer: &str) -> String {
    if let Some(broken) = &image.broken {
        return format!("broken: {broken}");
    }
    if image.instances > 0 {
        format!("{layer}, used by {}", image.instances)
    } else {
        layer.to_owned()
    }
}

pub(crate) fn library(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let runtimes = client.list_runtimes()?;
    let images = client.list_images()?;
    let cached = client.list_cached_images()?;
    let translators = client.list_translators()?;

    let mut rows = Vec::new();
    for runtime in &runtimes.runtimes {
        let mut state = if runtime.installed {
            "installed".to_owned()
        } else if runtime.cached {
            "cached".to_owned()
        } else {
            "available".to_owned()
        };
        if let Some(broken) = &runtime.broken {
            state = format!("broken: {broken}");
        } else {
            if runtime.default {
                state.push_str(", default");
            }
            if runtime.instances > 0 {
                state.push_str(&format!(", used by {}", runtime.instances));
            }
        }
        rows.push(Row {
            kind: "runtime",
            id: runtime.id.clone(),
            bytes: runtime.size,
            state,
        });
    }
    image_rows(&images, &cached, &mut rows);
    for translator in &translators.translators {
        let mut state = if translator.cached {
            "cached".to_owned()
        } else {
            "available".to_owned()
        };
        if !translator.instances.is_empty() {
            state.push_str(&format!(", used by {}", translator.instances.len()));
        }
        rows.push(Row {
            kind: "translator",
            id: translator.name.clone(),
            bytes: if translator.cached_bytes > 0 {
                translator.cached_bytes
            } else {
                translator.bytes
            },
            state,
        });
    }
    rows.sort_by(|left, right| {
        left.kind
            .cmp(right.kind)
            .then_with(|| left.id.cmp(&right.id))
    });

    if json {
        let rows: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "kind": row.kind,
                    "id": row.id,
                    "bytes": row.bytes,
                    "state": row.state,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!("{:<11} {:<40} {:>10} STATE", "KIND", "ID", "SIZE");
    for row in &rows {
        println!(
            "{:<11} {:<40} {:>10} {}",
            row.kind,
            row.id,
            crate::cache::human_size(row.bytes),
            row.state
        );
    }
    println!();
    println!("cache: {}", cache_dir(&bdroid_core::home()).display());
    println!(
        "auto translator: {} ({})",
        translators.auto.as_str(),
        translators.auto_reason
    );
    Ok(ExitCode::SUCCESS)
}
