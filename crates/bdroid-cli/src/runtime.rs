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

pub(crate) fn ensure_not_default(id: &str, config: &bdroid_core::UserConfig) -> Result<(), String> {
    if config.runtime_default.as_deref() == Some(id) {
        return Err(format!(
            "runtime {id} is the user default; choose another with `bdroid runtime default <id>` first"
        ));
    }
    Ok(())
}

pub(crate) fn set_runtime_default(
    socket: &Path,
    runtime: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.set_runtime_default(runtime)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("default runtime {}", result.runtime_id);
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
            "{:<34} {:<7} {:<8} {:<8} {:<9} {:<7} STATUS",
            "ID", "FAMILY", "VERSION", "PATCHES", "INSTANCES", "DEFAULT"
        );
        for runtime in &list.runtimes {
            let family = match runtime.family {
                bdroid_proto::RuntimeFamily::Stock => "stock",
                bdroid_proto::RuntimeFamily::Nvidia => "nvidia",
            };
            let status = runtime.broken.as_deref().unwrap_or("installed");
            let default = if runtime.default { "yes" } else { "-" };
            println!(
                "{:<34} {:<7} {:<8} {:<8} {:<9} {:<7} {}",
                runtime.id,
                family,
                runtime.waydroid_version,
                runtime.patches,
                runtime.instances,
                default,
                status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::ensure_not_default;
    use bdroid_core::{CONFIG_SCHEMA_VERSION, UserConfig};

    fn config(runtime_default: Option<&str>) -> UserConfig {
        UserConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            runtime_default: runtime_default.map(str::to_owned),
        }
    }

    #[test]
    fn the_user_default_runtime_is_not_removed() {
        let error = ensure_not_default("a", &config(Some("a"))).unwrap_err();
        assert!(error.contains("user default"));
        ensure_not_default("b", &config(Some("a"))).unwrap();
        ensure_not_default("a", &config(None)).unwrap();
    }
}
