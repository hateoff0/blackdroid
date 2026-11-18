// SPDX-License-Identifier: GPL-3.0-or-later
//! The unprivileged artifact cache: what is downloaded, and safe removal.

use bdroid_client::Client;
use bdroid_proto::{CacheCleanParams, CacheList};
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn list_cache(
    socket: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list: CacheList = client.list_cache()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        println!("{:<11} {:<40} {:>10} STATE", "KIND", "ID", "SIZE");
        for entry in &list.entries {
            println!(
                "{:<11} {:<40} {:>10} {}",
                entry.kind,
                entry.id,
                human_size(entry.bytes),
                if entry.partial { "partial" } else { "cached" }
            );
        }
        println!("total: {}", human_size(list.total_bytes));
        if list.entries.iter().any(|entry| entry.partial) {
            println!("next: bdroid cache clean (removes interrupted transfers)");
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn clean_cache(
    socket: &Path,
    kind: Option<&str>,
    id: Option<String>,
    all: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.clean_cache(CacheCleanParams {
        kind: kind.map(str::to_owned),
        id,
        all,
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!(
            "removed {} entries ({})",
            result.removed,
            human_size(result.bytes)
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn human_size(bytes: u64) -> String {
    let mib = bytes as f64 / 1024.0 / 1024.0;
    if mib >= 1024.0 {
        format!("{:.1} GiB", mib / 1024.0)
    } else {
        format!("{mib:.1} MiB")
    }
}
