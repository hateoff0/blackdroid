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

pub fn ensure_base_deployment(home: &Path) -> Result<Vec<String>, CoreError> {
    ensure_base_deployment_from(home, Path::new(STOCK_ROOT))
}

pub fn ensure_base_deployment_from(home: &Path, stock: &Path) -> Result<Vec<String>, CoreError> {
    let mut actions = Vec::new();
    if home == stock {
        return Ok(actions);
    }
    let base = home.join("waydroid.cfg");
    if !base.exists()
        && let Ok(text) = fs::read_to_string(stock.join("waydroid.cfg"))
    {
        let seeded = text.replace(STOCK_ROOT, home.to_string_lossy().as_ref());
        fs::write(&base, seeded)?;
        actions.push(format!("seeded {}", base.display()));
    }
    let images = home.join("images");
    fs::create_dir_all(&images)?;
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
        if let Ok(meta) = fs::symlink_metadata(&link) {
            if meta.file_type().is_symlink() && !link.exists() {
                // A link left over from another host deployment; replace it with the
                // current stock instead of leaving a dangling vendor.
                fs::remove_file(&link)?;
            } else {
                continue;
            }
        }
        if let Some(source) = sources.iter().find(|source| source.is_file()) {
            std::os::unix::fs::symlink(source, &link)?;
            actions.push(format!("linked {} -> {}", link.display(), source.display()));
        }
    }
    for name in [crate::paths::NVIDIA_GLIBC_SHIM, crate::paths::NVIDIA_GUEST] {
        link_host_asset(home, stock, name, &mut actions)?;
    }
    Ok(actions)
}

/// Expose a host-staged GPU asset under the private root. The runtime resolves fixed
/// conventions below `WAYDROID_ROOT`; a private root needs the same names.
fn link_host_asset(
    home: &Path,
    stock: &Path,
    name: &str,
    actions: &mut Vec<String>,
) -> Result<(), CoreError> {
    let source = stock.join(name);
    if !source.exists() {
        return Ok(());
    }
    let link = home.join(name);
    match fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if link.exists() {
                return Ok(());
            }
            fs::remove_file(&link)?;
        }
        Ok(_) => return Ok(()),
        Err(_) => {}
    }
    std::os::unix::fs::symlink(&source, &link)?;
    actions.push(format!("linked {} -> {}", link.display(), source.display()));
    Ok(())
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
}
