// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime list, use and rollback commands.

use bdroid_client::Client;
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn print_binding(result: bdroid_proto::RuntimeBindingResult) {
    match result.previous_runtime_id {
        Some(previous) => println!(
            "{} runtime {} (previous {previous})",
            result.id, result.runtime_id
        ),
        None => println!("{} runtime {}", result.id, result.runtime_id),
    }
}

pub(crate) fn use_runtime(
    socket: &Path,
    name: &str,
    runtime: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.use_runtime(name, runtime)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_binding(result);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn rollback_runtime(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.rollback_runtime(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_binding(result);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn list_runtimes(
    socket: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list = client.list_runtimes()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        println!(
            "{:<34} {:<7} {:<8} {:<8} STATUS",
            "ID", "FAMILY", "VERSION", "PATCHES"
        );
        for runtime in &list.runtimes {
            let family = match runtime.family {
                bdroid_proto::RuntimeFamily::Stock => "stock",
                bdroid_proto::RuntimeFamily::Nvidia => "nvidia",
            };
            let status = runtime.broken.as_deref().unwrap_or("installed");
            println!(
                "{:<34} {:<7} {:<8} {:<8} {}",
                runtime.id, family, runtime.waydroid_version, runtime.patches, status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
