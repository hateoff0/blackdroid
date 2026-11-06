// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance listing, session start and container operations.

use bdroid_client::Client;
use bdroid_proto::{DisplayMode, InstanceList, InstanceState, WaydroidOptions, WindowScale};
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn container_op(
    socket: &Path,
    name: &str,
    start: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if start {
        client.start_container(name)?
    } else {
        client.stop_container(name)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn session(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.start_session(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn create_instance(
    socket: &Path,
    name: &str,
    mode: DisplayMode,
    scale: WindowScale,
    runtime: Option<&str>,
    waydroid: &WaydroidOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.create_instance(name, mode, scale, runtime, waydroid)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("created {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn prepare_instance(
    socket: &Path,
    name: &str,
    mode: DisplayMode,
    scale: WindowScale,
    runtime: Option<&str>,
    waydroid: &WaydroidOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.prepare_instance(name, mode, scale, runtime, waydroid)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("prepared {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn delete_instance(
    socket: &Path,
    name: &str,
    force: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.delete_instance(name, force)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("deleted {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn list_instances(
    socket: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list: InstanceList = client.list_instances()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        for instance in &list.instances {
            let state = match instance.state {
                InstanceState::Stopped => "stopped",
                InstanceState::Starting => "starting",
                InstanceState::Running => "running",
                InstanceState::Stopping => "stopping",
                InstanceState::Frozen => "frozen",
                InstanceState::Broken => "broken",
            };
            let broken = instance.broken.as_deref().unwrap_or("");
            println!(
                "{:<32} {:<9} {:<8} {}",
                instance.id,
                state,
                format!("{:?}", instance.display_mode).to_lowercase(),
                format!("{} {}", instance.adb_port, broken).trim_end()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
