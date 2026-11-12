// SPDX-License-Identifier: GPL-3.0-or-later
//! `doctor`, daemon status and the binder preflight check.

use bdroid_client::Client;
use bdroid_proto::DaemonStatus;
use serde::Serialize;
use std::path::{Path, PathBuf};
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
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    checks.push(Check {
        name: "wayland",
        ok: wayland_ready(display.as_deref(), runtime_dir.as_deref()),
        detail: match &display {
            Some(display) => display.clone(),
            None => "WAYLAND_DISPLAY is unset".to_owned(),
        },
        remedy: "run bdroid from a Wayland session".to_owned(),
    });
    let (gpu_ok, gpu_detail) = render_nodes(Path::new("/dev/dri"), Path::new("/sys/class/drm"));
    checks.push(Check {
        name: "gpu",
        ok: gpu_ok,
        detail: gpu_detail,
        remedy: "install the GPU driver so /dev/dri/renderD* appears".to_owned(),
    });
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
    let images = Path::new("/var/lib/bdroid/images");
    let base_cfg = Path::new("/var/lib/bdroid/waydroid.cfg");
    let system = images.join("system.img");
    let vendor = images.join("vendor.img");
    let vendor_target = std::fs::read_link(&vendor).ok();
    // The host deployment is root-only, so a symlink to it does not resolve for this user;
    // rootd re-checks the inode before it starts a guest. The doctor checks the shape.
    let vendor_ok = match &vendor_target {
        Some(target) => {
            target.starts_with("/var/lib/waydroid/")
                || target.starts_with("/var/lib/bdroid/images/")
        }
        None => vendor.is_file(),
    };
    let system_ok = system.is_symlink() || system.is_file();
    checks.push(Check {
        name: "image-base",
        ok: base_cfg.is_file() && system_ok && vendor_ok,
        detail: match (&vendor_target, system_ok) {
            (Some(target), true) => {
                format!("{}; vendor -> {}", base_cfg.display(), target.display())
            }
            (Some(target), false) => {
                format!(
                    "{}; system missing; vendor -> {}",
                    base_cfg.display(),
                    target.display()
                )
            }
            (None, true) => format!("{}; vendor missing", base_cfg.display()),
            (None, false) => format!("{}; system/vendor missing", base_cfg.display()),
        },
        remedy: "sudo bdroid setup".to_owned(),
    });
    let set = Path::new("/var/lib/bdroid/images/local-a13");
    let set_ok =
        match bdroid_core::load_image_manifest(Path::new("/var/lib/bdroid/images"), "local-a13") {
            Ok(manifest) => {
                let vendor = set.join("vendor.img");
                let size = std::fs::metadata(&vendor)
                    .map(|meta| meta.len())
                    .unwrap_or_default();
                let hash = sha256_file(&vendor).unwrap_or_default();
                size == manifest.vendor_size && hash == manifest.vendor_sha256
            }
            Err(_) => false,
        };
    checks.push(Check {
        name: "image-set",
        ok: set_ok,
        detail: format!("{} (vendor size/hash vs image.toml)", set.display()),
        remedy: "sudo bdroid setup".to_owned(),
    });
    let ufw = ProcessCommand::new("systemctl")
        .args(["is-active", "ufw"])
        .output();
    checks.push(Check {
        name: "firewall",
        ok: ufw
            .as_ref()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "active"),
        detail: match ufw {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "enable ufw; rootd adds the per-bridge DHCP/DNS/forward accepts".to_owned(),
    });
    let official = Path::new("/var/lib/bdroid/images/official-a13");
    let official_ok =
        match bdroid_core::load_image_manifest(Path::new("/var/lib/bdroid/images"), "official-a13")
        {
            Ok(manifest) => {
                let system = official.join("system.img");
                let vendor = official.join("vendor.img");
                let system_size = std::fs::metadata(&system)
                    .map(|meta| meta.len())
                    .unwrap_or_default();
                let vendor_size = std::fs::metadata(&vendor)
                    .map(|meta| meta.len())
                    .unwrap_or_default();
                let vendor_hash = sha256_file(&vendor).unwrap_or_default();
                system_size == manifest.system_size
                    && vendor_size == manifest.vendor_size
                    && vendor_hash == manifest.vendor_sha256
            }
            Err(_) => false,
        };
    checks.push(Check {
        name: "image-official",
        ok: official_ok,
        detail: format!(
            "{} (system size, vendor size/hash vs image.toml)",
            official.display()
        ),
        remedy: "sudo bdroid setup".to_owned(),
    });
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

pub(crate) fn wayland_ready(display: Option<&str>, runtime_dir: Option<&Path>) -> bool {
    let Some(display) = display.filter(|value| !value.is_empty()) else {
        return false;
    };
    let socket = Path::new(display);
    if socket.is_absolute() {
        return socket.exists();
    }
    runtime_dir.is_some_and(|dir| dir.join(display).exists())
}

/// `renderD*` nodes under `dri` and their driver from the DRM sysfs uevent.
fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

pub(crate) fn render_nodes(dri: &Path, drm: &Path) -> (bool, String) {
    let mut nodes = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dri) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("renderD") {
                continue;
            }
            let driver = std::fs::read_to_string(drm.join(&name).join("device/uevent"))
                .ok()
                .and_then(|text| {
                    text.lines().find_map(|line| {
                        line.strip_prefix("DRIVER=")
                            .map(str::trim)
                            .map(str::to_owned)
                    })
                })
                .filter(|driver| !driver.is_empty());
            nodes.push(match driver {
                Some(driver) => format!("{name} ({driver})"),
                None => name,
            });
        }
    }
    if nodes.is_empty() {
        (false, "no renderD node under /dev/dri".to_owned())
    } else {
        (true, nodes.join(", "))
    }
}

/// `binderfs` registers as a `nodev` entry, so compare the last field, not the line.
fn binder_registered(filesystems: &str) -> bool {
    filesystems
        .lines()
        .any(|line| line.split_whitespace().last() == Some("binder"))
}

pub(crate) fn binder_ready() -> bool {
    if Path::new("/dev/binderfs").exists() || Path::new("/dev/binder").exists() {
        return true;
    }
    if std::fs::read_to_string("/proc/filesystems").is_ok_and(|text| binder_registered(&text)) {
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

#[cfg(test)]
mod tests {
    use super::{binder_registered, render_nodes, wayland_ready};

    #[test]
    fn binderfs_entries_are_recognised_with_their_nodev_prefix() {
        assert!(binder_registered("nodev\tbinder\n"));
        assert!(binder_registered("none\nnodev\tbinderfs\nnodev\tbinder\n"));
        assert!(!binder_registered("nodev\ttmpfs\n\text4\n"));
    }

    #[test]
    fn wayland_socket_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("wayland-1"), "").unwrap();
        assert!(wayland_ready(Some("wayland-1"), Some(dir.path())));
        assert!(!wayland_ready(Some("wayland-0"), Some(dir.path())));
        assert!(!wayland_ready(Some("wayland-1"), None));
        assert!(!wayland_ready(None, Some(dir.path())));
        let absolute = dir.path().join("wayland-1");
        assert!(wayland_ready(absolute.to_str(), None));
    }

    #[test]
    fn render_nodes_report_the_driver() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        std::fs::create_dir_all(dri.join("by-path")).unwrap();
        std::fs::create_dir_all(drm.join("renderD128/device")).unwrap();
        std::fs::write(dri.join("renderD128"), "").unwrap();
        std::fs::write(drm.join("renderD128/device/uevent"), "DRIVER=nvidia\n").unwrap();
        let (ok, detail) = render_nodes(&dri, &drm);
        assert!(ok);
        assert_eq!(detail, "renderD128 (nvidia)");
        let (ok, detail) = render_nodes(&dir.path().join("empty"), &drm);
        assert!(!ok);
        assert!(detail.contains("no renderD node"));
    }
}
