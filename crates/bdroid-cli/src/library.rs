// SPDX-License-Identifier: GPL-3.0-or-later
//! One overview of every artifact kind: runtimes, images and translators.

use bdroid_client::Client;
use bdroid_core::cache_dir;
use bdroid_proto::{ImageInfo, ImageViewParams};
use std::path::Path;
use std::process::ExitCode;

struct Row {
    kind: &'static str,
    id: String,
    bytes: u64,
    state: String,
}

fn image_state(image: &ImageInfo) -> String {
    if let Some(broken) = &image.broken {
        return format!("broken: {broken}");
    }
    let layer = if image.installed {
        "installed"
    } else if image.cached {
        "cached"
    } else {
        "available"
    };
    if image.used_by.is_empty() {
        layer.to_owned()
    } else {
        format!("{layer}, used by {}", image.used_by.len())
    }
}

pub(crate) fn library(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let runtimes = client.list_runtimes()?;
    let images = client.image_view(ImageViewParams {
        local: true,
        ..Default::default()
    })?;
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
    for image in &images.images {
        rows.push(Row {
            kind: "image",
            id: image.id.clone(),
            bytes: image.system_size.saturating_add(image.vendor_size),
            state: image_state(image),
        });
    }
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
