// SPDX-License-Identifier: GPL-3.0-or-later
//! Privileged rootd admin passthrough.

use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Command as ProcessCommand, ExitCode, Stdio};

/// How a privileged operation reports its own progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdminOutput {
    /// Stream child output on stdout and stderr; the human default.
    Human,
    /// Send child output to stderr and print one `{command, exit_code}` object.
    Json,
    /// Send child output to stderr and print nothing; the caller owns stdout.
    Silent,
}

impl AdminOutput {
    pub(crate) fn from_json(json: bool) -> Self {
        if json { Self::Json } else { Self::Human }
    }
}

fn result_object(args: &[&str], code: i32) -> serde_json::Value {
    serde_json::json!({ "command": args, "exit_code": code })
}

pub(crate) fn admin_operation(
    command: &str,
    argument: &str,
    output: AdminOutput,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    admin_args(&[command, argument], output)
}

pub(crate) fn admin_args(
    args: &[&str],
    output: AdminOutput,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let installed = Path::new("/usr/bin/bdroid-rootd");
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
    if output != AdminOutput::Human {
        command.stdout(Stdio::from(std::io::stderr().as_fd().try_clone_to_owned()?));
    }
    let status = command.status()?;
    if output == AdminOutput::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result_object(args, status.code().unwrap_or(1)))?
        );
    }
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::result_object;

    #[test]
    fn json_result_names_the_command_and_its_exit_code() {
        let value = result_object(&["runtime.remove", "nvidia"], 3);
        assert_eq!(value["command"][0], "runtime.remove");
        assert_eq!(value["command"][1], "nvidia");
        assert_eq!(value["exit_code"], 3);
    }
}
