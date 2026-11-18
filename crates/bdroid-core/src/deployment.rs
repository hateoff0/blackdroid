// SPDX-License-Identifier: GPL-3.0-or-later
//! Seed a private root from the host's stock Waydroid deployment.
//!
//! `bdroid setup` used to leave the base cfg and the vendor image to the operator: the
//! runtime needs `images/vendor.img` to be the host-gated NVIDIA image (the patched
//! `check_vendor_image` compares it by inode), and a private root has none. The seed copies
//! the stock base cfg with paths rewritten and links the stock images into the private root;
//! the stock vendor wins over an image-set copy.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::CoreError;

pub const STOCK_ROOT: &str = "/var/lib/waydroid";

/// The host-gated NVIDIA vendor image inside a root.
pub fn vendor_image(root: &Path) -> PathBuf {
    root.join("images/vendor.img")
}

/// A write that setup still has to make. Planning is read-only so `setup --dry-run` can list
/// the same changes without touching the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeploymentChange {
    Write { path: PathBuf, contents: String },
    Symlink { path: PathBuf, target: PathBuf },
}

pub fn ensure_base_deployment(home: &Path) -> Result<Vec<String>, CoreError> {
    ensure_base_deployment_from(home, Path::new(STOCK_ROOT))
}

pub fn ensure_base_deployment_from(home: &Path, stock: &Path) -> Result<Vec<String>, CoreError> {
    if home == stock {
        return Ok(Vec::new());
    }
    let changes = plan_base_deployment_from(home, stock)?;
    fs::create_dir_all(home.join("images"))?;
    let mut actions = Vec::new();
    for change in changes {
        match change {
            DeploymentChange::Write { path, contents } => {
                fs::write(&path, contents)?;
                actions.push(format!("seeded {}", path.display()));
            }
            DeploymentChange::Symlink { path, target } => {
                if fs::symlink_metadata(&path).is_ok() {
                    fs::remove_file(&path)?;
                }
                std::os::unix::fs::symlink(&target, &path)?;
                actions.push(format!("linked {} -> {}", path.display(), target.display()));
            }
        }
    }
    Ok(actions)
}

pub fn plan_base_deployment_from(
    home: &Path,
    stock: &Path,
) -> Result<Vec<DeploymentChange>, CoreError> {
    let mut changes = Vec::new();
    if home == stock {
        return Ok(changes);
    }
    let base = home.join("waydroid.cfg");
    if !base.exists()
        && let Ok(text) = fs::read_to_string(stock.join("waydroid.cfg"))
    {
        let seeded = text.replace(STOCK_ROOT, home.to_string_lossy().as_ref());
        changes.push(DeploymentChange::Write {
            path: base,
            contents: seeded,
        });
    }
    let images = home.join("images");
    let stock_images = stock.join("images");
    let candidates: [(&str, [PathBuf; 2]); 2] = [
        (
            "system.img",
            [
                images.join("local-a13/system.img"),
                stock_images.join("system.img"),
            ],
        ),
        (
            "vendor.img",
            [
                stock_images.join("vendor.img"),
                images.join("local-a13/vendor.img"),
            ],
        ),
    ];
    for (name, sources) in candidates {
        let link = images.join(name);
        if link.exists() && !link.is_symlink() {
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&link)
            && (!meta.file_type().is_symlink() || link.exists())
        {
            continue;
        }
        if let Some(source) = sources.iter().find(|source| source.is_file()) {
            changes.push(DeploymentChange::Symlink {
                path: link,
                target: source.clone(),
            });
        }
    }
    for name in [crate::paths::NVIDIA_GLIBC_SHIM, crate::paths::NVIDIA_GUEST] {
        if let Some(change) = plan_host_asset(home, stock, name)? {
            changes.push(change);
        }
    }
    Ok(changes)
}

/// Expose a host-staged GPU asset under the private root. The runtime resolves fixed
/// conventions below `WAYDROID_ROOT`; a private root needs the same names.
fn plan_host_asset(
    home: &Path,
    stock: &Path,
    name: &str,
) -> Result<Option<DeploymentChange>, CoreError> {
    let source = stock.join(name);
    if !source.exists() {
        return Ok(None);
    }
    let link = home.join(name);
    match fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if link.exists() {
                return Ok(None);
            }
        }
        Ok(_) => return Ok(None),
        Err(_) => {}
    }
    Ok(Some(DeploymentChange::Symlink {
        path: link,
        target: source,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_the_cfg_and_links_the_stock_images() {
        let dir = tempfile::tempdir().unwrap();
        let stock = dir.path().join("stock");
        let home = dir.path().join("home");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(home.join("images")).unwrap();
        fs::write(
            stock.join("waydroid.cfg"),
            "[waydroid]\nimages_path = /var/lib/waydroid/images\nnvidia_driver_mode = nvidia-prolapse\n",
        )
        .unwrap();
        fs::write(stock.join("images/system.img"), b"s").unwrap();
        fs::write(stock.join("images/vendor.img"), b"v").unwrap();

        let actions = ensure_base_deployment_from(&home, &stock).unwrap();
        let cfg = fs::read_to_string(home.join("waydroid.cfg")).unwrap();
        assert!(cfg.contains(&format!("images_path = {}/images", home.display())));
        assert!(cfg.contains("nvidia_driver_mode = nvidia-prolapse"));
        assert_eq!(
            fs::read_link(home.join("images/system.img")).unwrap(),
            stock.join("images/system.img")
        );
        assert_eq!(
            fs::read_link(home.join("images/vendor.img")).unwrap(),
            stock.join("images/vendor.img")
        );
        assert_eq!(actions.len(), 3);
        assert!(
            ensure_base_deployment_from(&home, &stock)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn links_the_host_gpu_assets() {
        let dir = tempfile::tempdir().unwrap();
        let stock = dir.path().join("stock");
        let home = dir.path().join("home");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(stock.join("nv/guest")).unwrap();
        fs::create_dir_all(stock.join("nvidia-glibc-shim")).unwrap();

        let actions = ensure_base_deployment_from(&home, &stock).unwrap();
        assert_eq!(fs::read_link(home.join("nv")).unwrap(), stock.join("nv"));
        assert_eq!(
            fs::read_link(home.join("nvidia-glibc-shim")).unwrap(),
            stock.join("nvidia-glibc-shim")
        );
        assert_eq!(actions.len(), 2);
        assert!(
            ensure_base_deployment_from(&home, &stock)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn skips_missing_host_gpu_assets() {
        let dir = tempfile::tempdir().unwrap();
        let stock = dir.path().join("stock");
        let home = dir.path().join("home");
        fs::create_dir_all(stock.join("images")).unwrap();

        ensure_base_deployment_from(&home, &stock).unwrap();
        assert!(!home.join("nv").exists());
        assert!(!home.join("nvidia-glibc-shim").exists());
    }

    #[test]
    fn planning_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let stock = dir.path().join("stock");
        let home = dir.path().join("home");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::write(stock.join("waydroid.cfg"), "[waydroid]\n").unwrap();
        fs::write(stock.join("images/system.img"), b"s").unwrap();
        fs::write(stock.join("images/vendor.img"), b"v").unwrap();

        let changes = plan_base_deployment_from(&home, &stock).unwrap();
        assert_eq!(changes.len(), 3);
        assert!(!home.exists());
    }
}
