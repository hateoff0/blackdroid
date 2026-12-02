// SPDX-License-Identifier: GPL-3.0-or-later
//! Host GPU inventory shared by `doctor`, `preflight` and `gpu`.
//!
//! Read-only: render nodes come from `/dev/dri` and their drivers from DRM sysfs. The report
//! names product renderers and the assets each one needs, so a failed `create --gpu-mode` has
//! an obvious next command. Nothing here downloads or changes root state.

use crate::{
    HOST_DRI, HOST_DRM, NATIVE_GL_FRONT, NVIDIA_GLIBC_SHIM, NVIDIA_GUEST, NVIDIA_VENDOR_STATE,
    NVIDIA_VERSION, ROOT_HOME, STOCK_ROOT, VENUS_SOCKET,
};
use bdroid_proto::{GpuMode, GpuModeStatus, GpuRenderer, GpuReport, RuntimeFamily};
use std::fs;
use std::path::{Path, PathBuf};

pub mod verify;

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

/// The render node a runtime family must allocate on: NVIDIA by driver, Mesa by exclusion
/// (upstream `gpu.py` skips `nvidia` when it auto-detects). A current node that still
/// matches wins, so two GPUs of one family do not swap on every start; otherwise the first
/// match in the same order upstream uses. `None` means leave the config alone and let the
/// runtime report the missing GPU.
pub fn render_node(
    family: RuntimeFamily,
    current: Option<&str>,
    nodes: &[GpuRenderer],
) -> Option<String> {
    let matches = |renderer: &GpuRenderer| match family {
        RuntimeFamily::Nvidia => renderer.driver.as_deref() == Some("nvidia"),
        RuntimeFamily::Mesa => renderer.driver.as_deref() != Some("nvidia"),
    };
    let current_node = current.map(|path| path.rsplit('/').next().unwrap_or(path));
    if let Some(current_node) = current_node
        && nodes
            .iter()
            .any(|renderer| renderer.node == current_node && matches(renderer))
    {
        return Some(current_node.to_owned());
    }
    nodes
        .iter()
        .find(|renderer| matches(renderer))
        .map(|renderer| renderer.node.clone())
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
    let version = nvidia_version();
    probe(
        Path::new(HOST_DRI),
        Path::new(HOST_DRM),
        Path::new(ROOT_HOME),
        Path::new(STOCK_ROOT),
        Path::new(VENUS_SOCKET),
        Path::new(NVIDIA_VENDOR_STATE),
        version.as_deref(),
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
    vendor_state: &Path,
    version: Option<&str>,
) -> GpuReport {
    let renderers = renderers(dri, drm);
    let nvidia = renderers
        .iter()
        .any(|renderer| renderer.driver.as_deref() == Some("nvidia"));
    let renderer = renderer_summary(&renderers);
    let shim = first_dir([
        root_home.join(NVIDIA_GLIBC_SHIM),
        stock_root.join(NVIDIA_GLIBC_SHIM),
    ]);
    let guest = root_home.join(NVIDIA_GUEST).join("guest").is_dir()
        || stock_root.join(NVIDIA_GUEST).join("guest").is_dir();
    let vendor = installed_vendor([root_home, stock_root], vendor_state, version);
    let native_front = shim.as_ref().is_some_and(|root| {
        NATIVE_GL_FRONT
            .iter()
            .all(|relative| root.join(relative).is_file())
    });
    let stale = shim
        .as_deref()
        .and_then(|root| shim_mismatch(root, version));
    let venus = is_socket(venus_socket);
    let host_mode = base_mode(root_home, stock_root);
    let host_native_gl = base_native_gl(root_home, stock_root);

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
            state: match (&vendor, nvidia) {
                (_, false) => "missing",
                (VendorImage::Ready, true) => "ready",
                (VendorImage::Stale(_), true) => "stale",
                (VendorImage::Missing, true) => "missing",
            }
            .to_owned(),
            native_gl: if nvidia { "yes" } else { "-" }.to_owned(),
            detail: if !nvidia {
                format!("no NVIDIA render node under {HOST_DRI}")
            } else {
                match &vendor {
                    VendorImage::Missing => format!(
                        "NVIDIA{}; gated vendor image missing: run `bdroid gpu switch nvidia-prolapse`",
                        version_suffix(version)
                    ),
                    VendorImage::Stale(reason) => format!(
                        "NVIDIA{}; {reason}; run `bdroid gpu switch nvidia-prolapse` to re-gate",
                        version_suffix(version)
                    ),
                    VendorImage::Ready => format!(
                        "NVIDIA{}; vendor image; default on NVIDIA",
                        version_suffix(version)
                    ),
                }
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
                    "guest payload missing: {}; run `bdroid gpu switch glibc-shim`",
                    root_home.join(NVIDIA_GUEST).join("guest").display()
                )
            } else if let Some(reason) = &stale {
                format!(
                    "{reason}; run `bdroid gpu switch glibc-shim`, then `bdroid prepare <name>`"
                )
            } else if let Some(root) = &shim {
                if native_front {
                    format!("{}; native GL front present", root.display())
                } else {
                    format!(
                        "{}; native GL front missing: re-run `bdroid gpu switch glibc-shim`",
                        root.display()
                    )
                }
            } else {
                format!(
                    "host root missing: {}; run `bdroid gpu switch glibc-shim`",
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
                "guest payload missing: run `bdroid gpu switch venus`".to_owned()
            } else if !venus {
                format!(
                    "{} missing; run `bdroid gpu switch venus`",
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
        host_mode,
        host_native_gl,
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

/// The base cfg, preferring bdroid's copy over the stock one.
fn base_cfg(root_home: &Path, stock_root: &Path) -> Option<PathBuf> {
    [root_home, stock_root]
        .into_iter()
        .map(|root| root.join("waydroid.cfg"))
        .find(|cfg| cfg.is_file())
}

/// The base cfg's renderer. A cfg without the NVIDIA key is Mesa; no cfg means the
/// host mode is unknown.
fn base_mode(root_home: &Path, stock_root: &Path) -> Option<GpuMode> {
    let cfg = base_cfg(root_home, stock_root)?;
    Some(
        match crate::cfg_value(&cfg, "waydroid", "nvidia_driver_mode").as_deref() {
            Some("nvidia-prolapse") => GpuMode::NvidiaProlapse,
            Some("glibc-shim") => GpuMode::GlibcShim,
            Some("venus") => GpuMode::Venus,
            _ => GpuMode::Mesa,
        },
    )
}

/// The base cfg's native-GL setting; absent means off, matching the switch.
fn base_native_gl(root_home: &Path, stock_root: &Path) -> Option<bool> {
    let cfg = base_cfg(root_home, stock_root)?;
    crate::cfg_value(&cfg, "waydroid", "nvidia_native_gl").map(|value| value == "on")
}

/// Whether the live vendor image is the gated one `vendor_image.py install` recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
enum VendorImage {
    Ready,
    Missing,
    Stale(String),
}

fn installed_vendor(roots: [&Path; 2], state: &Path, running: Option<&str>) -> VendorImage {
    let Some(root) = roots
        .iter()
        .find(|root| fs::symlink_metadata(root.join("images/vendor.img")).is_ok())
    else {
        return VendorImage::Missing;
    };
    let Ok(text) = fs::read_to_string(state.join("install.json")) else {
        return VendorImage::Missing;
    };
    let Ok(record) = serde_json::from_str::<serde_json::Value>(&text) else {
        return VendorImage::Missing;
    };
    let Some(kernel) = record.get("kernel_module").and_then(|value| value.as_str()) else {
        return VendorImage::Missing;
    };
    let Some(image) = record
        .get("vendor_img")
        .and_then(|value| value.get("path"))
        .and_then(|value| value.as_str())
    else {
        return VendorImage::Missing;
    };
    let Some(running) = running else {
        return VendorImage::Stale("the loaded NVIDIA kernel module version is unknown".to_owned());
    };
    if kernel != running {
        return VendorImage::Stale(format!(
            "vendor image gated for kernel module {kernel}, loaded {running}"
        ));
    }
    if !same_file(Path::new(image), &root.join("images/vendor.img")) {
        return VendorImage::Missing;
    }
    VendorImage::Ready
}

fn same_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(left), fs::metadata(right)) {
        (Ok(left), Ok(right)) => left.dev() == right.dev() && left.ino() == right.ino(),
        _ => false,
    }
}

/// Write the renderer keys the patched runtime reads into a Waydroid cfg. Shared by
/// per-instance prepare and the host-wide switch so both leave the same shape.
pub fn write_mode_cfg(cfg: &Path, mode: GpuMode, native_gl: bool) -> Result<(), crate::CoreError> {
    if native_gl && !mode.supports_native_gl() {
        return Err(crate::CoreError::Config(format!(
            "native GL is not available in {} mode",
            mode.as_str()
        )));
    }
    match mode {
        GpuMode::Mesa => {
            // No NVIDIA key at all is the stock runtime's signal for Mesa.
            for key in [
                "nvidia_driver_mode",
                "nvidia_native_gl",
                "nvidia_prolapse_install",
                "nvidia_guest_layout",
            ] {
                crate::remove_cfg_value(cfg, "waydroid", key)?;
            }
        }
        GpuMode::NvidiaProlapse | GpuMode::GlibcShim | GpuMode::Venus => {
            let (driver, install, layout) = match mode {
                GpuMode::NvidiaProlapse => ("nvidia-prolapse", "vendor-image", ""),
                GpuMode::GlibcShim => ("glibc-shim", "", "2"),
                _ => ("venus", "", "2"),
            };
            for (key, value) in [
                ("nvidia_driver_mode", driver),
                ("nvidia_native_gl", if native_gl { "on" } else { "off" }),
                ("nvidia_prolapse_install", install),
                ("nvidia_guest_layout", layout),
            ] {
                crate::set_cfg_value(cfg, "waydroid", key, value)?;
            }
        }
    }
    Ok(())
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

    fn node(name: &str, driver: Option<&str>) -> GpuRenderer {
        GpuRenderer {
            node: name.to_owned(),
            driver: driver.map(str::to_owned),
        }
    }

    #[test]
    fn a_matching_render_node_is_kept() {
        let nodes = [
            node("renderD128", Some("i915")),
            node("renderD129", Some("nvidia")),
        ];
        assert_eq!(
            render_node(RuntimeFamily::Nvidia, Some("/dev/dri/renderD129"), &nodes).as_deref(),
            Some("renderD129")
        );
        assert_eq!(
            render_node(RuntimeFamily::Mesa, Some("/dev/dri/renderD128"), &nodes).as_deref(),
            Some("renderD128")
        );
    }

    #[test]
    fn a_renumbered_or_replaced_node_is_repinned() {
        let nodes = [
            node("renderD128", Some("i915")),
            node("renderD129", Some("nvidia")),
        ];
        assert_eq!(
            render_node(RuntimeFamily::Nvidia, Some("/dev/dri/renderD199"), &nodes).as_deref(),
            Some("renderD129")
        );
        assert_eq!(
            render_node(RuntimeFamily::Mesa, Some("/dev/dri/renderD129"), &nodes).as_deref(),
            Some("renderD128")
        );
    }

    #[test]
    fn mesa_accepts_an_unknown_driver_but_not_nvidia() {
        let nodes = [node("renderD128", None), node("renderD129", Some("nvidia"))];
        assert_eq!(
            render_node(RuntimeFamily::Mesa, Some("/dev/dri/renderD128"), &nodes).as_deref(),
            Some("renderD128")
        );
        assert_eq!(
            render_node(RuntimeFamily::Nvidia, Some("/dev/dri/renderD128"), &nodes).as_deref(),
            Some("renderD129")
        );
    }

    #[test]
    fn no_family_node_leaves_the_config_alone() {
        let nodes = [node("renderD128", Some("i915"))];
        assert_eq!(
            render_node(RuntimeFamily::Nvidia, Some("/dev/dri/renderD128"), &nodes),
            None
        );
        assert_eq!(render_node(RuntimeFamily::Nvidia, None, &[]), None);
    }

    fn fake_vendor(root: &Path, state: &Path, kernel: &str, image: &Path) {
        fs::create_dir_all(root.join("images")).unwrap();
        fs::write(root.join("images/vendor.img"), b"vendor").unwrap();
        fs::create_dir_all(state).unwrap();
        let record = serde_json::json!({
            "kernel_module": kernel,
            "vendor_img": { "path": image },
        });
        fs::write(state.join("install.json"), record.to_string()).unwrap();
    }

    #[test]
    fn a_full_nvidia_host_reports_every_asset() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        let stock = dir.path().join("waydroid");
        let vendor_state = dir.path().join("vendor-state");
        fake_vendor(
            &root,
            &vendor_state,
            "999.99.99",
            &root.join("images/vendor.img"),
        );
        fs::create_dir_all(root.join("nv/guest")).unwrap();
        let shim = root.join("nvidia-glibc-shim");
        for relative in NATIVE_GL_FRONT {
            let path = shim.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let venus = dir.path().join("venus.sock");
        std::os::unix::net::UnixListener::bind(&venus).unwrap();
        let report = probe(
            &dri,
            &drm,
            &root,
            &stock,
            &venus,
            &vendor_state,
            Some("999.99.99"),
        );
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
            &dir.path().join("vendor-state"),
            None,
        );
        assert!(report.renderers.is_empty());
        assert!(report.modes.iter().all(|mode| mode.state != "ready"));
        assert_eq!(report.recommended, None);
        assert!(report.modes[0].detail.contains("no renderD node"));
    }

    #[test]
    fn host_mode_prefers_the_base_cfg_and_falls_back_to_stock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("bdroid");
        let stock = dir.path().join("waydroid");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&stock).unwrap();
        fs::write(
            root.join("waydroid.cfg"),
            "[waydroid]\nnvidia_driver_mode = glibc-shim\nnvidia_native_gl = on\n",
        )
        .unwrap();
        fs::write(
            stock.join("waydroid.cfg"),
            "[waydroid]\nnvidia_driver_mode = venus\nnvidia_native_gl = off\n",
        )
        .unwrap();
        assert_eq!(base_mode(&root, &stock), Some(GpuMode::GlibcShim));
        assert_eq!(base_native_gl(&root, &stock), Some(true));
        fs::write(root.join("waydroid.cfg"), "[waydroid]\n").unwrap();
        assert_eq!(base_mode(&root, &stock), Some(GpuMode::Mesa));
        assert_eq!(base_native_gl(&root, &stock), None);
        fs::remove_file(root.join("waydroid.cfg")).unwrap();
        assert_eq!(base_mode(&root, &stock), Some(GpuMode::Venus));
        assert_eq!(base_native_gl(&root, &stock), Some(false));
        fs::remove_file(stock.join("waydroid.cfg")).unwrap();
        assert_eq!(base_mode(&root, &stock), None);
        assert_eq!(base_native_gl(&root, &stock), None);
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
            &dir.path().join("vendor-state"),
            Some("999.99.99"),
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

    #[test]
    fn an_official_vendor_image_is_not_a_ready_prolapse() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::write(root.join("images/vendor.img"), b"official").unwrap();
        let report = probe(
            &dri,
            &drm,
            &root,
            &dir.path().join("waydroid"),
            &dir.path().join("venus.sock"),
            &dir.path().join("vendor-state"),
            Some("999.99.99"),
        );
        let prolapse = report
            .modes
            .iter()
            .find(|mode| mode.mode == GpuMode::NvidiaProlapse)
            .unwrap();
        assert_eq!(prolapse.state, "missing");
        assert!(prolapse.detail.contains("gpu switch nvidia-prolapse"));
    }

    #[test]
    fn a_vendor_image_gated_for_another_driver_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        let vendor_state = dir.path().join("vendor-state");
        fake_vendor(
            &root,
            &vendor_state,
            "999.99.98",
            &root.join("images/vendor.img"),
        );
        let report = probe(
            &dri,
            &drm,
            &root,
            &dir.path().join("waydroid"),
            &dir.path().join("venus.sock"),
            &vendor_state,
            Some("999.99.99"),
        );
        let prolapse = report
            .modes
            .iter()
            .find(|mode| mode.mode == GpuMode::NvidiaProlapse)
            .unwrap();
        assert_eq!(prolapse.state, "stale");
        assert!(prolapse.detail.contains("999.99.98"), "{}", prolapse.detail);
        assert!(prolapse.detail.contains("999.99.99"), "{}", prolapse.detail);
    }

    #[test]
    fn a_vendor_record_for_another_file_is_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let drm = dir.path().join("drm");
        fake_node(&dri, &drm, "renderD128", "nvidia");
        let root = dir.path().join("bdroid");
        let other = dir.path().join("other-vendor.img");
        fs::write(&other, b"vendor").unwrap();
        let vendor_state = dir.path().join("vendor-state");
        fake_vendor(&root, &vendor_state, "999.99.99", &other);
        let report = probe(
            &dri,
            &drm,
            &root,
            &dir.path().join("waydroid"),
            &dir.path().join("venus.sock"),
            &vendor_state,
            Some("999.99.99"),
        );
        let prolapse = report
            .modes
            .iter()
            .find(|mode| mode.mode == GpuMode::NvidiaProlapse)
            .unwrap();
        assert_eq!(prolapse.state, "missing");
    }

    #[test]
    fn mode_cfg_writes_the_keys_each_mode_needs() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        fs::write(
            &cfg,
            "[waydroid]\nimages_path = /images\n\n[properties]\nkeep = 1\n",
        )
        .unwrap();
        write_mode_cfg(&cfg, GpuMode::NvidiaProlapse, true).unwrap();
        let text = fs::read_to_string(&cfg).unwrap();
        assert!(
            text.contains("nvidia_driver_mode = nvidia-prolapse"),
            "{text}"
        );
        assert!(text.contains("nvidia_native_gl = on"), "{text}");
        assert!(
            text.contains("nvidia_prolapse_install = vendor-image"),
            "{text}"
        );
        write_mode_cfg(&cfg, GpuMode::Venus, false).unwrap();
        assert_eq!(
            crate::cfg_value(&cfg, "waydroid", "nvidia_driver_mode").as_deref(),
            Some("venus")
        );
        assert_eq!(
            crate::cfg_value(&cfg, "waydroid", "nvidia_guest_layout").as_deref(),
            Some("2")
        );
        assert_eq!(
            crate::cfg_value(&cfg, "waydroid", "nvidia_prolapse_install").as_deref(),
            Some("")
        );
        write_mode_cfg(&cfg, GpuMode::Mesa, false).unwrap();
        assert!(crate::cfg_value(&cfg, "waydroid", "nvidia_driver_mode").is_none());
        assert!(fs::read_to_string(&cfg).unwrap().contains("keep = 1"));
    }

    #[test]
    fn native_gl_is_refused_in_venus_mode() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        fs::write(&cfg, "[waydroid]\n").unwrap();
        assert!(write_mode_cfg(&cfg, GpuMode::Venus, true).is_err());
    }
}
