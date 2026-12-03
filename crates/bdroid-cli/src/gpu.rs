// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid gpu`: print the host renderer inventory and the default policy.

use bdroid_client::Client;
use bdroid_core::gpu::report;
use bdroid_core::gpu::verify::{AccelStatus, DisplayStatus, GpuVerdict};
use bdroid_proto::{GpuMode, GpuReport, InstanceState};
use std::path::Path;
use std::process::ExitCode;

use crate::admin::{AdminOutput, admin_args};

/// The `--gpu-mode auto` policy lives in core so `doctor` and the daemon agree with the CLI.
pub(crate) fn default_mode() -> Result<bdroid_proto::GpuMode, String> {
    bdroid_core::gpu::default_mode()
}

pub(crate) fn run(json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let report = report();
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_report(&report);
    }
    Ok(ExitCode::SUCCESS)
}

/// Ask the guest what it renders on, and whether its frames reach the host.
///
/// Requires a running instance with an active ADB server. Exit 1 when the verdict is not
/// "hardware and display ok": a software fallback or a refused buffer is a failed check,
/// even though the query itself succeeded.
pub(crate) fn verify(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let surface = client.adb_shell(
        name,
        vec!["dumpsys".to_owned(), "SurfaceFlinger".to_owned()],
    )?;
    let log = client.adb_shell(
        name,
        vec![
            "logcat".to_owned(),
            "-d".to_owned(),
            "-v".to_owned(),
            "time".to_owned(),
            "-s".to_owned(),
            "wayland-hwc:E".to_owned(),
            "hwcomposer:E".to_owned(),
            "DEBUG:F".to_owned(),
        ],
    )?;
    if surface.timed_out || surface.exit_code != 0 {
        eprintln!(
            "warning: `dumpsys SurfaceFlinger` failed (exit {}); renderer will be unknown",
            surface.exit_code
        );
    }
    if log.timed_out || log.exit_code != 0 {
        eprintln!(
            "warning: `logcat` failed (exit {}); display path will be unknown",
            log.exit_code
        );
    }
    let surface_text = usable(&surface);
    let log_text = (!log.timed_out && log.exit_code == 0).then_some(log.output.as_str());
    let verdict = bdroid_core::gpu::verify::classify_graphics(surface_text, log_text);
    if json {
        println!("{}", serde_json::to_string_pretty(&verdict)?);
    } else {
        print_verdict(name, &verdict);
    }
    Ok(if verdict.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn usable(output: &bdroid_proto::AdbOutput) -> &str {
    if output.timed_out || output.exit_code != 0 {
        ""
    } else {
        &output.output
    }
}

fn print_verdict(name: &str, verdict: &GpuVerdict) {
    let status = match verdict.status {
        AccelStatus::Hardware => "hardware",
        AccelStatus::Software => "software",
        AccelStatus::Unknown => "unknown",
    };
    let mut facts = Vec::new();
    if let Some(vendor) = &verdict.vendor {
        facts.push(vendor.as_str());
    }
    if let Some(path) = &verdict.path {
        facts.push(path.as_str());
    }
    let facts = if facts.is_empty() {
        String::new()
    } else {
        format!(" ({})", facts.join(", "))
    };
    println!("instance: {name}");
    println!("rendering: {status}{facts} — {}", verdict.detail);
    if let Some(line) = &verdict.gles_line {
        println!("  {line}");
    }
    let display = match verdict.display.status {
        DisplayStatus::Ok => "ok",
        DisplayStatus::Failed => "failed",
        DisplayStatus::Unknown => "unknown",
    };
    println!("display: {display} — {}", verdict.display.detail);
    for line in &verdict.display.evidence {
        println!("  {line}");
    }
    if !verdict.is_healthy() {
        println!("result: not verified as accelerated");
    }
}

/// Stop every guest, then let rootd run the packaged switch and update the instances.
pub(crate) fn switch(
    socket: &Path,
    mode: GpuMode,
    native_gl: Option<bool>,
    yes: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    validate_switch(mode, native_gl)?;
    crate::instance::confirm_destructive(
        json,
        yes,
        "stop every running guest and switch the host-wide GPU mode (they stay stopped)",
    )?;
    let mut client = Client::connect(socket)?;
    let mut stopped = Vec::new();
    for instance in client.list_instances()?.instances {
        if instance.state != InstanceState::Stopped {
            let result = client.stop_container(&instance.id)?;
            if let Some(warning) = result.warning {
                eprintln!("warning: {warning}");
            }
            stopped.push(instance.id);
        }
    }
    drop(client);
    if !json {
        for name in &stopped {
            println!("stopped {name}");
        }
    }
    let mut args = vec!["gpu.switch", mode.as_str()];
    if let Some(on) = native_gl {
        args.push("--native-gl");
        args.push(if on { "on" } else { "off" });
    }
    let status = admin_args(&args, AdminOutput::from_json(json))?;
    if !json {
        if mode == GpuMode::Venus {
            println!("next: systemctl --user enable --now wd-venus.service");
        }
        println!("next: bdroid start NAME  # the guests are stopped");
    }
    Ok(status)
}

fn validate_switch(mode: GpuMode, native_gl: Option<bool>) -> Result<(), String> {
    if mode == GpuMode::Venus && native_gl == Some(true) {
        return Err(
            "venus has no GL driver of its own (GLES is ANGLE on Venus); use --native-gl off"
                .to_owned(),
        );
    }
    Ok(())
}

fn print_report(report: &GpuReport) {
    println!("{:<18} {:<12} {:<10} DETAIL", "MODE", "STATE", "NATIVE GL");
    for mode in &report.modes {
        println!(
            "{:<18} {:<12} {:<10} {}",
            mode.mode.as_str(),
            mode.state,
            mode.native_gl,
            mode.detail
        );
    }
    println!();
    match report.host_mode {
        Some(mode) => println!("host mode: {}", mode.as_str()),
        None => println!("host mode: not configured"),
    }
    match report.recommended {
        Some(mode) => println!(
            "default: {} — {}; `bdroid create NAME --gpu-mode {}`",
            mode.as_str(),
            report.recommended_reason,
            mode.as_str()
        ),
        None => println!(
            "default: none — {}; install the GPU driver so /dev/dri/renderD* appears",
            report.recommended_reason
        ),
    }
    println!(
        "native GL: add `--native-gl` to nvidia-prolapse or glibc-shim; venus and mesa have none"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn venus_refuses_native_gl_before_stopping_guests() {
        assert!(validate_switch(GpuMode::Venus, Some(true)).is_err());
        assert!(validate_switch(GpuMode::Venus, None).is_ok());
        assert!(validate_switch(GpuMode::GlibcShim, Some(true)).is_ok());
    }
}
