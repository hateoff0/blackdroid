// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance ADB server control and guest device commands.

use crate::emit;
use bdroid_client::Client;
use std::path::{Path, PathBuf};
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
    emit(json, &result, || {
        println!("{} adb port {} {}", result.id, result.port, result.state)
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_connect(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_connect(name)?;
    emit(json, &result, || {
        println!("{} adb port {} {}", result.id, result.port, result.state)
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_package(
    socket: &Path,
    name: &str,
    value: &str,
    install: bool,
    json: bool,
    propagate_exit: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if install {
        client.adb_install(name, value)?
    } else {
        client.adb_uninstall(name, value)?
    };
    let action = if install { "install" } else { "uninstall" };
    emit(json, &result, || {
        if let Some(output) = &result.output {
            print!("{output}");
            if !output.ends_with('\n') {
                println!();
            }
        } else {
            println!("{} adb port {} {}", result.id, result.port, result.state);
        }
        if let Some(stderr) = &result.stderr
            && !stderr.is_empty()
        {
            eprint!("{stderr}");
            if !stderr.ends_with('\n') {
                eprintln!();
            }
        }
        if result.timed_out {
            eprintln!("bdroid: adb {action} timed out");
        } else if result.exit_code != 0 {
            eprintln!("bdroid: adb {action} failed (exit {})", result.exit_code);
        }
    })?;
    if result.timed_out {
        return Ok(ExitCode::FAILURE);
    }
    if propagate_exit && result.exit_code != 0 {
        return Ok(ExitCode::from(result.exit_code.clamp(0, 255) as u8));
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_shell(
    socket: &Path,
    name: &str,
    args: Vec<String>,
    timeout: u64,
    json: bool,
    propagate_exit: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    // Leave the daemon a little room to enforce its own bound first.
    client.set_read_timeout(Some(std::time::Duration::from_secs(
        timeout.clamp(1, 3600) + 30,
    )))?;
    let result = client.adb_shell_with_timeout(name, args, timeout)?;
    emit(json, &result, || {
        print!("{}", result.output);
        if !result.output.ends_with('\n') {
            println!();
        }
        if !result.stderr.is_empty() {
            eprint!("{}", result.stderr);
            if !result.stderr.ends_with('\n') {
                eprintln!();
            }
        }
        if result.timed_out {
            eprintln!("bdroid: adb shell timed out");
        }
    })?;
    // A guest non-zero status is not a CLI failure: the call itself succeeded and the
    // caller can read `exit_code`. `--exit-code` opts into shell-like propagation.
    if propagate_exit && result.exit_code != 0 {
        return Ok(ExitCode::from(result.exit_code.clamp(0, 255) as u8));
    }
    Ok(ExitCode::SUCCESS)
}

/// The daemon's cwd is not the caller's, so every host path crosses the socket absolute.
fn absolute(path: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    Ok(std::path::absolute(path)?)
}

fn path_text(path: &Path) -> Result<&str, Box<dyn std::error::Error>> {
    path.to_str()
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()).into())
}

pub(crate) fn adb_pull(
    socket: &Path,
    name: &str,
    remote: &str,
    local: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let local = absolute(local)?;
    let mut client = Client::connect(socket)?;
    let result = client.adb_pull(name, remote, path_text(&local)?)?;
    emit(json, &result, || {
        println!(
            "{} -> {} ({} bytes, sha256 {})",
            result.remote, result.local, result.bytes, result.sha256
        )
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_push(
    socket: &Path,
    name: &str,
    local: &Path,
    remote: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let local = absolute(local)?;
    let mut client = Client::connect(socket)?;
    let result = client.adb_push(name, path_text(&local)?, remote)?;
    emit(json, &result, || {
        println!(
            "{} -> {} ({} bytes, sha256 {})",
            result.local, result.remote, result.bytes, result.sha256
        )
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_ui_dump(
    socket: &Path,
    name: &str,
    out: Option<&Path>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let out = out
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(format!("ui-{name}.xml")));
    let out = absolute(&out)?;
    let mut client = Client::connect(socket)?;
    let result = client.adb_ui_dump(name, path_text(&out)?)?;
    emit(json, &result, || {
        println!(
            "{} {} ({} bytes, sha256 {})",
            result.id, result.out, result.bytes, result.sha256
        )
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn adb_screenshot(
    socket: &Path,
    name: &str,
    out: Option<&Path>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let out = out
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(format!("screenshot-{name}.png")));
    let out = absolute(&out)?;
    let mut client = Client::connect(socket)?;
    let result = client.adb_screenshot(name, path_text(&out)?)?;
    emit(json, &result, || {
        println!(
            "{} {} ({} bytes, sha256 {})",
            result.id, result.out, result.bytes, result.sha256
        )
    })?;
    Ok(ExitCode::SUCCESS)
}
