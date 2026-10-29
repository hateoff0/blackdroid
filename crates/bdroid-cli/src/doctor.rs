// SPDX-License-Identifier: GPL-3.0-or-later
//! `doctor`, daemon status and the binder preflight check.

use bdroid_client::Client;
use bdroid_proto::DaemonStatus;
use serde::Serialize;
use std::path::Path;
use std::process::{Command as ProcessCommand, ExitCode};

#[derive(Debug, Serialize)]
pub(crate) struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
    remedy: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Doctor {
    ok: bool,
    socket: String,
    checks: Vec<Check>,
}

pub(crate) fn doctor(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut checks = Vec::new();
    checks.push(Check {
        name: "binder",
        ok: binder_ready(),
        detail: "binder module or binderfs mount".to_owned(),
        remedy: "enable CONFIG_ANDROID_BINDER_IPC and mount binderfs".to_owned(),
    });
    for (name, program, flag) in [
        ("lxc-info", "lxc-info", "--version"),
        ("lxc-start", "lxc-start", "--version"),
        ("python3", "python3", "--version"),
        ("curl", "curl", "--version"),
        ("unzip", "unzip", "-v"),
    ] {
        let output = ProcessCommand::new(program).arg(flag).output();
        checks.push(Check {
            name,
            ok: output.as_ref().is_ok_and(|o| o.status.success()),
            detail: match output {
                Ok(output) => String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                Err(e) => e.to_string(),
            },
            remedy: format!("install {program}"),
        });
    }
    let mut daemon_error = None;
    let mut daemon_ok = false;
    for _ in 0..10 {
        match Client::connect(socket) {
            Ok(_) => {
                daemon_ok = true;
                break;
            }
            Err(e) => {
                daemon_error = Some(e.to_string());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    checks.push(Check {
        name: "daemon",
        ok: daemon_ok,
        detail: match daemon_ok {
            true => socket.display().to_string(),
            false => daemon_error.unwrap_or_else(|| "not reachable".to_owned()),
        },
        remedy: "systemctl --user enable --now bdroidd".to_owned(),
    });
    let rootd_socket = std::env::var("BDROID_ROOTD_SOCKET")
        .unwrap_or_else(|_| "/run/bdroid/rootd.sock".to_owned());
    checks.push(Check {
        name: "rootd-socket",
        ok: Path::new(&rootd_socket).exists(),
        detail: rootd_socket.clone(),
        remedy: "sudo systemctl enable --now bdroid-rootd".to_owned(),
    });
    let allowlist = std::fs::read_to_string("/etc/bdroid/rootd.toml");
    let uid = ProcessCommand::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or_default();
    checks.push(Check {
        name: "allowlist",
        ok: allowlist
            .as_ref()
            .is_ok_and(|text| text.contains(&uid.to_string())),
        detail: match allowlist {
            Ok(_) => format!("/etc/bdroid/rootd.toml includes uid {uid}"),
            Err(e) => e.to_string(),
        },
        remedy: "sudo bdroid setup".to_owned(),
    });
    let rootd_unit = ProcessCommand::new("systemctl")
        .args(["is-active", "bdroid-rootd.service"])
        .output();
    checks.push(Check {
        name: "rootd-unit",
        ok: rootd_unit
            .as_ref()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "active"),
        detail: match rootd_unit {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "sudo systemctl enable --now bdroid-rootd".to_owned(),
    });
    let daemon_unit = ProcessCommand::new("systemctl")
        .args(["--user", "is-active", "bdroidd.service"])
        .output();
    checks.push(Check {
        name: "daemon-unit",
        ok: daemon_unit
            .as_ref()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "active"),
        detail: match daemon_unit {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "systemctl --user enable --now bdroidd".to_owned(),
    });
    for name in ["runtimes", "images", "instances"] {
        let dir = Path::new("/var/lib/bdroid").join(name);
        checks.push(Check {
            name: match name {
                "runtimes" => "runtime-dir",
                "images" => "image-dir",
                _ => "instance-dir",
            },
            ok: dir.is_dir(),
            detail: dir.display().to_string(),
            remedy: "sudo bdroid setup".to_owned(),
        });
    }
    let report = Doctor {
        ok: checks.iter().all(|c| c.ok),
        socket: socket.display().to_string(),
        checks,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for check in &report.checks {
            println!(
                "{}  {:<12} {}",
                if check.ok { "PASS" } else { "FAIL" },
                check.name,
                check.detail
            );
            if !check.ok && !check.remedy.is_empty() {
                println!("      → {}", check.remedy);
            }
        }
        println!("RESULT: {}", if report.ok { "ok" } else { "failed" });
    }
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub(crate) fn daemon_status(
    socket: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let status: DaemonStatus = client.status()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        println!("pid:       {}", status.pid);
        println!("version:   {}", status.version);
        println!("protocol:  {}", status.protocol);
        println!("instances: {}", status.instances);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn binder_ready() -> bool {
    if Path::new("/dev/binderfs").exists() || Path::new("/dev/binder").exists() {
        return true;
    }
    if std::fs::read_to_string("/proc/filesystems")
        .is_ok_and(|text| text.lines().any(|line| line.trim() == "binder"))
    {
        return true;
    }
    std::fs::read_dir("/dev").is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("binderfs"))
        })
    })
}
