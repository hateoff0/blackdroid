// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only host preflight for `setup --check` and `doctor --preflight`.
//!
//! Every check is a read or a `<tool> --version` probe. Nothing here creates a
//! directory, writes a file or asks for root.

use serde::Serialize;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The image sets are about 2.3 GiB; leave room for a runtime bundle and userdata.
const MIN_FREE_BYTES: u64 = 3 * 1024 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub(crate) struct Check {
    name: &'static str,
    required: bool,
    ok: bool,
    detail: String,
    remedy: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    ok: bool,
    checks: Vec<Check>,
}

impl Report {
    fn new(checks: Vec<Check>) -> Self {
        let ok = checks.iter().all(|check| !check.required || check.ok);
        Self { ok, checks }
    }
}

pub(crate) fn run(
    json: bool,
    family: Option<crate::setup::Family>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let report = Report::new(checks(family));
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for check in &report.checks {
            let status = if check.ok {
                if check.required { "PASS" } else { "INFO" }
            } else if check.required {
                "FAIL"
            } else {
                "WARN"
            };
            println!("{status:<5} {:<16} {}", check.name, check.detail);
            if !check.ok && !check.remedy.is_empty() {
                println!("      → {}", check.remedy);
            }
        }
        let warnings = report
            .checks
            .iter()
            .filter(|check| !check.required && !check.ok)
            .count();
        let suffix = match warnings {
            0 => String::new(),
            1 => " (1 warning)".to_owned(),
            n => format!(" ({n} warnings)"),
        };
        println!(
            "RESULT: {}{suffix}",
            if report.ok { "ok" } else { "failed" }
        );
    }
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Packages setup can install for failed required checks. Kernel, session, GPU, disk and
/// optional image assets are named by the preflight but are not package-manager work.
pub(crate) fn missing_dependency_keys() -> Vec<&'static str> {
    let mut keys = Vec::new();
    for check in checks(None) {
        if !check.required || check.ok {
            continue;
        }
        if let Some(key) = dependency_key(check.name)
            && !keys.contains(&key)
        {
            keys.push(key);
        }
    }
    keys
}

/// True when every required host check already passes for the family.
pub(crate) fn ok(family: Option<crate::setup::Family>) -> bool {
    Report::new(checks(family)).ok
}

fn dependency_key(check: &str) -> Option<&'static str> {
    Some(match check {
        "lxc-info" | "lxc-start" | "lxc-attach" => "lxc",
        "python3" => "python3",
        "curl" => "curl",
        "unzip" => "unzip",
        "tar" => "tar",
        "adb" => "adb",
        "busctl" => "systemd",
        "firewall" => "iptables",
        "root-helper" => "polkit",
        "wl-clipboard" => "wl-clipboard",
        _ => return None,
    })
}

fn checks(family: Option<crate::setup::Family>) -> Vec<Check> {
    let mut checks = vec![Check {
        name: "binder",
        required: true,
        ok: crate::doctor::binder_ready(),
        detail: "binder module or binderfs mount".to_owned(),
        remedy: "enable CONFIG_ANDROID_BINDER_IPC and mount binderfs".to_owned(),
    }];
    for (name, program, flag) in [
        ("lxc-info", "lxc-info", "--version"),
        ("lxc-start", "lxc-start", "--version"),
        ("lxc-attach", "lxc-attach", "--version"),
        ("python3", "python3", "--version"),
        ("curl", "curl", "--version"),
        ("unzip", "unzip", "-v"),
        ("tar", "tar", "--version"),
        ("adb", "adb", "version"),
        ("busctl", "busctl", "--version"),
    ] {
        checks.push(tool_check(name, program, flag));
    }
    checks.push(clipboard_check());
    checks.push(wayland_check());
    checks.push(gpu_check());
    checks.push(runtime_check(family));
    checks.push(runtime_dir_check());
    checks.push(systemd_user_check());
    checks.push(root_helper_check());
    checks.push(disk_check(
        &existing_ancestor(Path::new("/var/lib/bdroid")),
        MIN_FREE_BYTES,
    ));
    checks.push(firewall_check());
    checks.push(stock_waydroid_check());
    checks.push(wdn_check());
    checks.push(existing_install_check());
    checks
}

fn tool_check(name: &'static str, program: &str, flag: &str) -> Check {
    let output = Command::new(program).arg(flag).output();
    Check {
        name,
        required: true,
        ok: output.as_ref().is_ok_and(|output| output.status.success()),
        detail: match output {
            Ok(output) => {
                let text = if output.stdout.is_empty() {
                    &output.stderr
                } else {
                    &output.stdout
                };
                String::from_utf8_lossy(text)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            }
            Err(e) => e.to_string(),
        },
        remedy: format!("install {program}"),
    }
}

fn clipboard_check() -> Check {
    let ok = ["wl-copy", "wl-paste"].iter().all(|tool| {
        Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    });
    Check {
        name: "wl-clipboard",
        required: true,
        ok,
        detail: if ok {
            "wl-copy and wl-paste".to_owned()
        } else {
            "wl-copy or wl-paste is missing".to_owned()
        },
        remedy: "install wl-clipboard".to_owned(),
    }
}

fn wayland_check() -> Check {
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    Check {
        name: "wayland",
        required: true,
        ok: crate::doctor::wayland_ready(display.as_deref(), runtime_dir.as_deref()),
        detail: match &display {
            Some(display) => display.clone(),
            None => "WAYLAND_DISPLAY is unset".to_owned(),
        },
        remedy: "run bdroid from a Wayland session".to_owned(),
    }
}

fn gpu_check() -> Check {
    let (ok, detail) = bdroid_core::gpu::render_nodes(
        Path::new(bdroid_core::HOST_DRI),
        Path::new(bdroid_core::HOST_DRM),
    );
    Check {
        name: "gpu",
        required: true,
        ok,
        detail,
        remedy: "install the GPU driver so /dev/dri/renderD* appears".to_owned(),
    }
}

fn runtime_check(family: Option<crate::setup::Family>) -> Check {
    let requested = family.is_some();
    let Some(family) = family
        .map(crate::setup::Family::runtime)
        .or_else(crate::setup::detected_family)
    else {
        return Check {
            name: "runtime",
            required: false,
            ok: false,
            detail: "no GPU renderer detected".to_owned(),
            remedy: "bdroid doctor".to_owned(),
        };
    };
    let installed = crate::setup::installed_family(family);
    let default = bdroid_core::load_user_config(&bdroid_core::config_path())
        .ok()
        .and_then(|config| config.runtime_default);
    let default_installed = default
        .as_ref()
        .is_some_and(|id| installed.iter().any(|(installed, _)| installed == id));
    let detail = format!(
        "{} {}; installed {}, default {}",
        crate::setup::family_name(family),
        if requested { "requested" } else { "detected" },
        if installed.is_empty() {
            "none".to_owned()
        } else {
            installed
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        },
        default.as_deref().unwrap_or("none")
    );
    Check {
        name: "runtime",
        required: false,
        ok: default_installed,
        detail,
        remedy: if default_installed {
            String::new()
        } else {
            format!(
                "bdroid setup --runtime-family {}",
                crate::setup::family_name(family)
            )
        },
    }
}

fn runtime_dir_check() -> Check {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let ok = dir.as_deref().is_some_and(Path::is_dir);
    Check {
        name: "runtime-dir",
        required: true,
        ok,
        detail: dir
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_else(|| "XDG_RUNTIME_DIR is unset".to_owned()),
        remedy: "log in to a Wayland session with a user systemd manager".to_owned(),
    }
}

fn systemd_user_check() -> Check {
    let output = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output();
    Check {
        name: "systemd-user",
        required: true,
        ok: output.as_ref().is_ok_and(|output| output.status.success()),
        detail: match output {
            Ok(output) if output.status.success() => "user manager reachable".to_owned(),
            Ok(output) => String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "enable a systemd user manager for the session".to_owned(),
    }
}

fn root_helper_check() -> Check {
    let root = Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|text| text.trim() == "0");
    let pkexec = Path::new("/usr/bin/pkexec").is_file()
        || std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join("pkexec").is_file())
        });
    Check {
        name: "root-helper",
        required: true,
        ok: root || pkexec,
        detail: if root {
            "running as root".to_owned()
        } else if pkexec {
            "pkexec".to_owned()
        } else {
            "neither root nor pkexec".to_owned()
        },
        remedy: "install polkit (pkexec) or run setup from a root shell".to_owned(),
    }
}

fn disk_check(path: &Path, needed: u64) -> Check {
    let available = bdroid_core::free_space(path);
    Check {
        name: "disk",
        required: true,
        ok: available
            .as_ref()
            .is_ok_and(|available| *available >= needed),
        detail: match available {
            Ok(available) => format!(
                "{} free at {} (need {})",
                gib(available),
                path.display(),
                gib(needed)
            ),
            Err(e) => e.to_string(),
        },
        remedy: "free disk space under /var/lib/bdroid".to_owned(),
    }
}

fn firewall_check() -> Check {
    let ufw = Command::new("systemctl")
        .args(["is-active", "ufw"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unavailable".to_owned());
    let available: Vec<&str> = ["iptables", "iptables-nft", "iptables-legacy"]
        .into_iter()
        .filter(|program| command_exists(program))
        .collect();
    let chain = if ufw == "active" {
        "UFW before chains, otherwise direct INPUT/FORWARD"
    } else {
        "direct INPUT/FORWARD"
    };
    Check {
        name: "firewall",
        required: true,
        ok: !available.is_empty(),
        detail: format!(
            "ufw {ufw}; {}; rootd selects {chain}",
            if available.is_empty() {
                "no iptables frontend".to_owned()
            } else {
                format!("{} present", available.join(", "))
            }
        ),
        remedy: "install iptables (or iptables-legacy) so rootd can add the per-bridge rules"
            .to_owned(),
    }
}

fn stock_waydroid_check() -> Check {
    let images = Path::new("/var/lib/waydroid/images");
    let system = images.join("system.img").is_file();
    let vendor = images.join("vendor.img").is_file();
    Check {
        name: "waydroid",
        required: false,
        ok: system && vendor,
        detail: format!(
            "{}: system {}, vendor {}",
            images.display(),
            if system { "present" } else { "missing" },
            if vendor { "present" } else { "missing" }
        ),
        remedy: "install Waydroid or an image set explicitly; setup proceeds without it".to_owned(),
    }
}

/// True when a waydroid-nvidia staged root exists (the `wdn` check condition).
pub(crate) fn wdn_staged() -> bool {
    [
        Path::new("/var/lib/waydroid/nvidia-prolapse"),
        Path::new("/var/lib/waydroid/nvidia-glibc-shim"),
    ]
    .iter()
    .any(|path| path.exists())
}

fn wdn_check() -> Check {
    let roots = [
        Path::new("/var/lib/waydroid/nvidia-prolapse"),
        Path::new("/var/lib/waydroid/nvidia-glibc-shim"),
    ];
    let present: Vec<&str> = roots
        .iter()
        .filter(|path| path.exists())
        .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
        .collect();
    let venus = std::fs::metadata("/run/waydroid-venus/venus.sock")
        .map(|meta| meta.file_type().is_socket())
        .unwrap_or(false);
    Check {
        name: "wdn",
        required: false,
        ok: !present.is_empty(),
        detail: if present.is_empty() {
            format!("no staged NVIDIA root; venus socket {}", yes_no(venus))
        } else {
            format!(
                "staged roots: {}; venus socket {}",
                present.join(", "),
                yes_no(venus)
            )
        },
        remedy: "run the waydroid-nvidia installer; not needed for Mesa".to_owned(),
    }
}

fn existing_install_check() -> Check {
    let config = Path::new("/etc/bdroid/rootd.toml").is_file();
    let rootd = Path::new("/usr/bin/bdroid-rootd").is_file();
    let daemon = Path::new("/usr/bin/bdroidd").is_file();
    Check {
        name: "existing-install",
        required: false,
        ok: true,
        detail: if config || rootd || daemon {
            format!(
                "installed: config {}, rootd {}, daemon {}; repeat setup is safe",
                yes_no(config),
                yes_no(rootd),
                yes_no(daemon)
            )
        } else {
            "not installed".to_owned()
        },
        remedy: String::new(),
    }
}

pub(crate) fn command_exists(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

fn existing_ancestor(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    while !path.exists() {
        if !path.pop() {
            return PathBuf::from("/");
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::{Check, Report, dependency_key, disk_check, existing_ancestor, gib};

    fn check(required: bool, ok: bool) -> Check {
        Check {
            name: "test",
            required,
            ok,
            detail: String::new(),
            remedy: String::new(),
        }
    }

    #[test]
    fn optional_misses_do_not_fail_the_report() {
        assert!(Report::new(vec![check(true, true), check(false, false)]).ok);
    }

    #[test]
    fn required_misses_fail_the_report() {
        let report = Report::new(vec![check(true, false), check(false, false)]);
        assert!(!report.ok);
    }

    #[test]
    fn disk_check_uses_the_nearest_existing_parent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does/not/exist");
        let ancestor = existing_ancestor(&missing);
        assert!(ancestor.is_dir());
        assert!(disk_check(&ancestor, 1).ok);
        let check = disk_check(&ancestor, u64::MAX);
        assert!(!check.ok);
        assert!(check.detail.contains("free at"));
    }

    #[test]
    fn gib_is_one_decimal() {
        assert_eq!(gib(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn only_package_checks_map_to_dependencies() {
        assert_eq!(dependency_key("lxc-info"), Some("lxc"));
        assert_eq!(dependency_key("lxc-attach"), Some("lxc"));
        assert_eq!(dependency_key("busctl"), Some("systemd"));
        assert_eq!(dependency_key("firewall"), Some("iptables"));
        assert_eq!(dependency_key("wl-clipboard"), Some("wl-clipboard"));
        assert_eq!(dependency_key("wayland"), None);
        assert_eq!(dependency_key("binder"), None);
        assert_eq!(dependency_key("waydroid"), None);
    }
}
