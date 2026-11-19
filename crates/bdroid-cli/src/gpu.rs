// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid gpu`: print the host renderer inventory and the default policy.

use bdroid_core::gpu::report;
use bdroid_proto::GpuReport;
use std::process::ExitCode;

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
