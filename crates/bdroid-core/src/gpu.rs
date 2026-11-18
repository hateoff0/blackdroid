// SPDX-License-Identifier: GPL-3.0-or-later
//! Host GPU inventory shared by `doctor`, `preflight` and `gpu`.
//!
//! Read-only: render nodes come from `/dev/dri` and their drivers from DRM sysfs. The report
//! names product renderers and the assets each one needs, so a failed `create --gpu-mode` has
//! an obvious next command. Nothing here downloads or changes root state.

use crate::{
    HOST_DRI, HOST_DRM, NATIVE_GL_FRONT, NVIDIA_GLIBC_SHIM, NVIDIA_GUEST, NVIDIA_VERSION,
    ROOT_HOME, STOCK_ROOT, VENUS_SOCKET, vendor_image,
};
use bdroid_proto::GpuMode;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct Renderer {
    pub node: String,
    pub driver: Option<String>,
}

pub fn renderers(dri: &Path, drm: &Path) -> Vec<Renderer> {
    let Ok(entries) = std::fs::read_dir(dri) else {
        return Vec::new();
    };
    let mut nodes: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with("renderD"))
        .collect();
    nodes.sort();
    nodes
        .into_iter()
        .map(|node| {
            let driver = std::fs::read_to_string(drm.join(&node).join("device/uevent"))
                .ok()
                .and_then(|text| {
                    text.lines().find_map(|line| {
                        line.strip_prefix("DRIVER=")
                            .map(str::trim)
                            .map(str::to_owned)
                    })
                })
                .filter(|driver| !driver.is_empty());
            Renderer { node, driver }
        })
        .collect()
}

pub fn render_nodes(dri: &Path, drm: &Path) -> (bool, String) {
    let nodes = renderers(dri, drm);
    if nodes.is_empty() {
        return (false, format!("no renderD node under {}", dri.display()));
    }
    let detail = nodes
        .iter()
        .map(|renderer| match &renderer.driver {
            Some(driver) => format!("{} ({driver})", renderer.node),
            None => renderer.node.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    (true, detail)
}

#[derive(Debug, Serialize)]
pub struct ModeStatus {
    pub mode: &'static str,
    pub state: &'static str,
    pub native_gl: &'static str,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub renderers: Vec<Renderer>,
    pub modes: Vec<ModeStatus>,
    pub recommended: Option<&'static str>,
    pub recommended_reason: String,
}

/// The `--gpu-mode auto` policy: NVIDIA gets the vendor renderer, every other render node
/// Mesa. A broken NVIDIA setup still resolves to `nvidia-prolapse`, so rootd reports the
/// missing asset instead of silently switching renderers.
pub fn default_mode() -> Result<GpuMode, String> {
    resolve_default(&renderers(Path::new(HOST_DRI), Path::new(HOST_DRM)))
}

/// The inventory for this host.
pub fn report() -> Report {
    probe(
        Path::new(HOST_DRI),
        Path::new(HOST_DRM),
        Path::new(ROOT_HOME),
        Path::new(STOCK_ROOT),
        Path::new(VENUS_SOCKET),
    )
}

fn resolve_default(renderers: &[Renderer]) -> Result<GpuMode, String> {
    if renderers.is_empty() {
        return Err(format!(
            "no renderD node under {HOST_DRI}; install the GPU driver or pass --gpu-mode"
        ));
    }
    if renderers
        .iter()
        .any(|renderer| renderer.driver.as_deref() == Some("nvidia"))
    {
        Ok(GpuMode::NvidiaProlapse)
    } else {
        Ok(GpuMode::Mesa)
    }
}

fn probe(
    dri: &Path,
    drm: &Path,
    root_home: &Path,
    stock_root: &Path,
    venus_socket: &Path,
) -> Report {
    let renderers = renderers(dri, drm);
    let nvidia = renderers
        .iter()
        .any(|renderer| renderer.driver.as_deref() == Some("nvidia"));
    let renderer = renderer_summary(&renderers);
    let version = nvidia_version();
    let shim = first_dir([
        root_home.join(NVIDIA_GLIBC_SHIM),
        stock_root.join(NVIDIA_GLIBC_SHIM),
    ]);
    let guest = root_home.join(NVIDIA_GUEST).join("guest").is_dir()
        || stock_root.join(NVIDIA_GUEST).join("guest").is_dir();
    let vendor = vendor_image_present(root_home) || vendor_image_present(stock_root);
    let native_front = shim.as_ref().is_some_and(|root| {
        NATIVE_GL_FRONT
            .iter()
            .all(|relative| root.join(relative).is_file())
    });
    let venus = is_socket(venus_socket);

    let modes = vec![
        ModeStatus {
            mode: "mesa",
            state: if renderers.is_empty() {
                "missing"
            } else {
                "ready"
            },
            native_gl: "-",
            detail: if renderers.is_empty() {
                format!("{renderer}; no stock renderer")
            } else if nvidia {
                format!("{renderer}; stock runtime only; NVIDIA default is nvidia-prolapse")
            } else {
                format!("{renderer}; stock Waydroid; default on AMD/Intel")
            },
        },
        ModeStatus {
            mode: "nvidia-prolapse",
            state: if nvidia && vendor { "ready" } else { "missing" },
            native_gl: if nvidia { "yes" } else { "-" },
            detail: if !nvidia {
                format!("no NVIDIA render node under {HOST_DRI}")
            } else if !vendor {
                format!(
                    "NVIDIA{}; gated vendor image missing: run `sudo waydroid-nvidia-setup`, then `bdroid setup`",
                    version_suffix(version.as_deref())
                )
            } else {
                format!(
                    "NVIDIA{}; vendor image; default on NVIDIA",
                    version_suffix(version.as_deref())
                )
            },
        },
        ModeStatus {
            mode: "glibc-shim",
            state: if !nvidia {
                "unavailable"
            } else if !guest || shim.is_none() {
                "missing"
            } else {
                "ready"
            },
            native_gl: if !nvidia || shim.is_none() {
                "-"
            } else if native_front {
                "yes"
            } else {
                "missing"
            },
            detail: if !nvidia {
                "needs an NVIDIA GPU".to_owned()
            } else if !guest {
                format!(
                    "guest payload missing: {}; run `sudo waydroid-nvidia-setup --mode glibc-shim`, then `bdroid setup`",
                    root_home.join(NVIDIA_GUEST).join("guest").display()
                )
            } else if let Some(root) = &shim {
                if native_front {
                    format!("{}; native GL front present", root.display())
                } else {
                    format!(
                        "{}; native GL front missing: re-run `sudo waydroid-nvidia-setup --mode glibc-shim`",
                        root.display()
                    )
                }
            } else {
                format!(
                    "host root missing: {}; run `sudo waydroid-nvidia-setup --mode glibc-shim`, then `bdroid setup`",
                    root_home.join(NVIDIA_GLIBC_SHIM).display()
                )
            },
        },
        ModeStatus {
            mode: "venus",
            state: if !nvidia {
                "unavailable"
            } else if !guest || !venus {
                "missing"
            } else {
                "ready"
            },
            native_gl: "-",
            detail: if !nvidia {
                "needs an NVIDIA GPU".to_owned()
            } else if !guest {
                "guest payload missing: run `sudo waydroid-nvidia-setup --mode venus`, then `bdroid setup`"
                    .to_owned()
            } else if !venus {
                format!(
                    "{} missing; run `sudo waydroid-nvidia-setup --mode venus`",
                    venus_socket.display()
                )
            } else {
                format!("{} present", venus_socket.display())
            },
        },
    ];

    let (recommended, recommended_reason) = if nvidia {
        (
            Some("nvidia-prolapse"),
            "NVIDIA renderer detected".to_owned(),
        )
    } else if !renderers.is_empty() {
        (Some("mesa"), "AMD/Intel renderer detected".to_owned())
    } else {
        (None, "no GPU renderer found".to_owned())
    };
    Report {
        renderers,
        modes,
        recommended,
        recommended_reason,
    }
}

fn renderer_summary(renderers: &[Renderer]) -> String {
    if renderers.is_empty() {
        return format!("no renderD node under {HOST_DRI}");
    }
    renderers
        .iter()
        .map(|renderer| match &renderer.driver {
            Some(driver) => format!("{} ({driver})", renderer.node),
            None => renderer.node.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn first_dir(candidates: [PathBuf; 2]) -> Option<PathBuf> {
    candidates.into_iter().find(|path| path.is_dir())
}

fn vendor_image_present(home: &Path) -> bool {
    fs::symlink_metadata(vendor_image(home))
        .map(|meta| meta.file_type().is_symlink() || meta.is_file())
        .unwrap_or(false)
}

fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    fs::metadata(path)
        .map(|meta| meta.file_type().is_socket())
        .unwrap_or(false)
}

fn nvidia_version() -> Option<String> {
    let text = fs::read_to_string(NVIDIA_VERSION).ok()?;
    nvidia_version_from(&text)
}

fn nvidia_version_from(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|token| {
            token.contains('.')
                && token
                    .chars()
                    .next()
                    .is_some_and(|first| first.is_ascii_digit())
        })
        .map(str::to_owned)
}

fn version_suffix(version: Option<&str>) -> String {
    version.map_or_else(String::new, |version| format!(" {version}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_node(dri: &Path, drm: &Path, node: &str, driver: &str) {
        fs::create_dir_all(dri).unwrap();
        fs::create_dir_all(drm.join(node).join("device")).unwrap();
        fs::write(dri.join(node), "").unwrap();
        fs::write(
            drm.join(node).join("device/uevent"),
            format!("DRIVER={driver}\n"),
        )
        .unwrap();
    }

    #[test]
    fn a_full_nvidia_host_reports_every_asset() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        let stock = dir.path().join("waydroid");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::write(root.join("images/vendor.img"), "").unwrap();
        fs::create_dir_all(root.join("nv/guest")).unwrap();
        let shim = root.join("nvidia-glibc-shim");
        for relative in NATIVE_GL_FRONT {
            let path = shim.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let venus = dir.path().join("venus.sock");
        std::os::unix::net::UnixListener::bind(&venus).unwrap();
        let report = probe(&dri, &drm, &root, &stock, &venus);
        assert!(
            report
                .modes
                .iter()
                .all(|mode| mode.state == "ready" || mode.mode == "mesa"),
            "{:?}",
            report.modes
        );
        assert_eq!(report.recommended, Some("nvidia-prolapse"));
        let glibc = report
            .modes
            .iter()
            .find(|mode| mode.mode == "glibc-shim")
            .unwrap();
        assert_eq!(glibc.native_gl, "yes");
        let mesa = report
            .modes
            .iter()
            .find(|mode| mode.mode == "mesa")
            .unwrap();
        assert_eq!(mesa.state, "ready");
    }

    #[test]
    fn auto_follows_the_renderer_vendor() {
        let nvidia = Renderer {
            node: "renderD128".to_owned(),
            driver: Some("nvidia".to_owned()),
        };
        let amd = Renderer {
            node: "renderD128".to_owned(),
            driver: Some("amdgpu".to_owned()),
        };
        assert_eq!(resolve_default(&[nvidia]), Ok(GpuMode::NvidiaProlapse));
        assert_eq!(resolve_default(&[amd]), Ok(GpuMode::Mesa));
        assert!(
            resolve_default(&[])
                .unwrap_err()
                .contains("no renderD node")
        );
    }

    #[test]
    fn an_empty_host_has_no_recommendation() {
        let dir = tempfile::tempdir().unwrap();
        let report = probe(
            &dir.path().join("dri"),
            &dir.path().join("drm"),
            &dir.path().join("bdroid"),
            &dir.path().join("waydroid"),
            &dir.path().join("venus.sock"),
        );
        assert!(report.renderers.is_empty());
        assert!(report.modes.iter().all(|mode| mode.state != "ready"));
        assert_eq!(report.recommended, None);
        assert!(report.modes[0].detail.contains("no renderD node"));
    }

    #[test]
    fn nvidia_versions_are_read_from_the_kernel_module_line() {
        assert_eq!(
            nvidia_version_from(
                "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  615.71.09  Mon Jan 5\n"
            ),
            Some("615.71.09".to_owned())
        );
        assert_eq!(nvidia_version_from("nothing here\n"), None);
    }

    #[test]
    fn a_missing_native_front_is_reported_without_hiding_the_base_mode() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::write(root.join("images/vendor.img"), "").unwrap();
        fs::create_dir_all(root.join("nv/guest")).unwrap();
        fs::create_dir_all(root.join("nvidia-glibc-shim")).unwrap();
        let report = probe(
            &dri,
            &drm,
            &root,
            &dir.path().join("waydroid"),
            &dir.path().join("venus.sock"),
        );
        let glibc = report
            .modes
            .iter()
            .find(|mode| mode.mode == "glibc-shim")
            .unwrap();
        assert_eq!(glibc.state, "ready");
        assert_eq!(glibc.native_gl, "missing");
        assert!(glibc.detail.contains("native GL front missing"));
    }
}
