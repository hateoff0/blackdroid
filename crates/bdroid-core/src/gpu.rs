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
use bdroid_proto::{GpuMode, GpuModeStatus, GpuRenderer, GpuReport};
use std::fs;
use std::path::{Path, PathBuf};

pub fn renderers(dri: &Path, drm: &Path) -> Vec<GpuRenderer> {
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
            GpuRenderer { node, driver }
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

/// The `--gpu-mode auto` policy: NVIDIA gets the vendor renderer, every other render node
/// Mesa. A broken NVIDIA setup still resolves to `nvidia-prolapse`, so rootd reports the
/// missing asset instead of silently switching renderers.
pub fn default_mode() -> Result<GpuMode, String> {
    resolve_default(&renderers(Path::new(HOST_DRI), Path::new(HOST_DRM)))
}

/// The inventory for this host.
pub fn report() -> GpuReport {
    probe(
        Path::new(HOST_DRI),
        Path::new(HOST_DRM),
        Path::new(ROOT_HOME),
        Path::new(STOCK_ROOT),
        Path::new(VENUS_SOCKET),
    )
}

fn resolve_default(renderers: &[GpuRenderer]) -> Result<GpuMode, String> {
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
) -> GpuReport {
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
    let stale = shim
        .as_deref()
        .and_then(|root| shim_mismatch(root, version.as_deref()));
    let venus = is_socket(venus_socket);

    let modes = vec![
        GpuModeStatus {
            mode: GpuMode::Mesa,
            state: if renderers.is_empty() {
                "missing".to_owned()
            } else {
                "ready".to_owned()
            },
            native_gl: "-".to_owned(),
            detail: if renderers.is_empty() {
                format!("{renderer}; no mesa renderer")
            } else if nvidia {
                format!("{renderer}; mesa runtime only; NVIDIA default is nvidia-prolapse")
            } else {
                format!("{renderer}; mesa runtime; default on AMD/Intel")
            },
        },
        GpuModeStatus {
            mode: GpuMode::NvidiaProlapse,
            state: if nvidia && vendor { "ready" } else { "missing" }.to_owned(),
            native_gl: if nvidia { "yes" } else { "-" }.to_owned(),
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
        GpuModeStatus {
            mode: GpuMode::GlibcShim,
            state: if !nvidia {
                "unavailable".to_owned()
            } else if !guest || shim.is_none() {
                "missing".to_owned()
            } else if stale.is_some() {
                "stale".to_owned()
            } else {
                "ready".to_owned()
            },
            native_gl: if !nvidia || shim.is_none() {
                "-".to_owned()
            } else if native_front {
                "yes".to_owned()
            } else {
                "missing".to_owned()
            },
            detail: if !nvidia {
                "needs an NVIDIA GPU".to_owned()
            } else if !guest {
                format!(
                    "guest payload missing: {}; run `sudo waydroid-nvidia-setup --mode glibc-shim`, then `bdroid setup`",
                    root_home.join(NVIDIA_GUEST).join("guest").display()
                )
            } else if let Some(reason) = &stale {
                format!(
                    "{reason}; run `sudo waydroid-nvidia-setup --mode glibc-shim`, then `bdroid prepare <name>`"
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
        GpuModeStatus {
            mode: GpuMode::Venus,
            state: if !nvidia {
                "unavailable".to_owned()
            } else if !guest || !venus {
                "missing".to_owned()
            } else {
                "ready".to_owned()
            },
            native_gl: "-".to_owned(),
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
            Some(GpuMode::NvidiaProlapse),
            "NVIDIA renderer detected".to_owned(),
        )
    } else if !renderers.is_empty() {
        (
            Some(GpuMode::Mesa),
            "AMD/Intel renderer detected".to_owned(),
        )
    } else {
        (None, "no GPU renderer found".to_owned())
    };
    GpuReport {
        renderers,
        modes,
        recommended,
        recommended_reason,
    }
}

fn renderer_summary(renderers: &[GpuRenderer]) -> String {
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

/// The driver version `waydroid-nvidia-setup` recorded in `<root>/staged-build-info`.
fn staged_driver(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join("staged-build-info")).ok()?;
    let mut tokens = text.split_whitespace();
    while let Some(token) = tokens.next() {
        if token == "driver" {
            return tokens.next().map(str::to_owned);
        }
    }
    None
}

/// A reason when the staged shim root was built for another driver than `running`.
fn shim_mismatch(root: &Path, running: Option<&str>) -> Option<String> {
    let staged = staged_driver(root)?;
    let running = running?;
    (staged != running).then(|| {
        format!(
            "glibc-shim is staged for driver {staged}, but the loaded kernel module is {running}"
        )
    })
}

/// The glibc-shim root of this product was staged for another driver than the loaded one.
pub fn glibc_shim_mismatch(root_home: &Path) -> Option<String> {
    shim_mismatch(
        &root_home.join(NVIDIA_GLIBC_SHIM),
        nvidia_version().as_deref(),
    )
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
                .all(|mode| mode.state == "ready" || mode.mode == GpuMode::Mesa),
            "{:?}",
            report.modes
        );
        assert_eq!(report.recommended, Some(GpuMode::NvidiaProlapse));
        let glibc = report
            .modes
            .iter()
            .find(|mode| mode.mode == GpuMode::GlibcShim)
            .unwrap();
        assert_eq!(glibc.native_gl, "yes");
        let mesa = report
            .modes
            .iter()
            .find(|mode| mode.mode == GpuMode::Mesa)
            .unwrap();
        assert_eq!(mesa.state, "ready");
    }

    #[test]
    fn auto_follows_the_renderer_vendor() {
        let nvidia = GpuRenderer {
            node: "renderD128".to_owned(),
            driver: Some("nvidia".to_owned()),
        };
        let amd = GpuRenderer {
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
                "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  999.99.99  Mon Jan 5\n"
            ),
            Some("999.99.99".to_owned())
        );
        assert_eq!(nvidia_version_from("nothing here\n"), None);
    }

    #[test]
    fn a_shim_staged_for_another_driver_is_a_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("staged-build-info"),
            "package v0.2.0 glibc-shim driver 620.73.04 glibc 2.44\n",
        )
        .unwrap();
        assert!(shim_mismatch(dir.path(), Some("620.73.04")).is_none());
        assert!(shim_mismatch(dir.path(), None).is_none());
        let stale = shim_mismatch(dir.path(), Some("630.00.00")).unwrap();
        assert!(stale.contains("620.73.04"), "{stale}");
        assert!(stale.contains("630.00.00"), "{stale}");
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
            .find(|mode| mode.mode == GpuMode::GlibcShim)
            .unwrap();
        assert_eq!(glibc.state, "ready");
        assert_eq!(glibc.native_gl, "missing");
        assert!(glibc.detail.contains("native GL front missing"));
    }
}
