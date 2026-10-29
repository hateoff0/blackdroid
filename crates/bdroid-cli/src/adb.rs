// SPDX-License-Identifier: GPL-3.0-or-later
//! ADB connect/install/uninstall/shell commands.

use bdroid_client::Client;
use std::path::Path;
use std::process::ExitCode;

pub(crate) fn adb_op(
    socket: &Path,
    name: &str,
    start: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if start {
        client.adb_start(name)?
    } else {
        client.adb_stop(name)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_connect(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_connect(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_package(
    socket: &Path,
    name: &str,
    value: &str,
    install: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if install {
        client.adb_install(name, value)?
    } else {
        client.adb_uninstall(name, value)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_shell(
    socket: &Path,
    name: &str,
    args: Vec<String>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_shell(name, args)?;
    print!("{}", result.output);
    if !result.output.ends_with('\n') {
        println!();
    }
    Ok(ExitCode::SUCCESS)
}
