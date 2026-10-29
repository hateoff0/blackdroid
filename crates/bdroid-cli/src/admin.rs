// SPDX-License-Identifier: GPL-3.0-or-later
//! Privileged rootd admin passthrough.

use std::path::Path;
use std::process::{Command as ProcessCommand, ExitCode};

pub(crate) fn admin_operation(
    command: &str,
    argument: &str,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    admin_args(&[command, argument])
}

pub(crate) fn admin_args(args: &[&str]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let binary = std::env::var("BDROID_ROOTD").unwrap_or_else(|_| {
        let installed = Path::new("/usr/libexec/bdroid/bdroid-rootd");
        if installed.is_file() {
            installed.display().to_string()
        } else {
            "bdroid-rootd".to_owned()
        }
    });
    let root = ProcessCommand::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|text| text.trim() == "0");
    let status = if root {
        ProcessCommand::new(binary)
            .arg("admin")
            .args(args)
            .status()?
    } else {
        ProcessCommand::new("pkexec")
            .arg(binary)
            .arg("admin")
            .args(args)
            .status()?
    };
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
