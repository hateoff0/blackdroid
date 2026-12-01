// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid gpu`: print the host renderer inventory and the default policy.

use bdroid_client::Client;
use bdroid_core::gpu::report;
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
