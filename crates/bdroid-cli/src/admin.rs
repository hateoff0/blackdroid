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
    let installed = Path::new("/usr/libexec/bdroid/bdroid-rootd");
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.join("bdroid-rootd")));
    let binary = std::env::var("BDROID_ROOTD").unwrap_or_else(|_| {
        if let Some(sibling) = &sibling
            && sibling.is_file()
        {
            return sibling.display().to_string();
        }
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
    let mut command = if root {
        let mut command = ProcessCommand::new(binary);
        command.arg("admin").args(args);
        command
    } else {
        let mut command = ProcessCommand::new("pkexec");
        command.arg(binary).arg("admin").args(args);
        command
    };
    if let Ok(cli) = std::env::current_exe() {
        command.arg("--cli").arg(cli);
    }
    let status = command.status()?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
