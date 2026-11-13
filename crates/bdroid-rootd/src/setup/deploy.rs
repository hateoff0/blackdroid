// SPDX-License-Identifier: GPL-3.0-or-later
//! Deployment steps for setup: stock seeds, image sets and installed binaries.
//!
//! Every step writes through the setup [`Transaction`], so a failed step can be rolled back
//! to its savepoint and a dry run can report the same changes without touching the host.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use bdroid_core::CoreError;

use super::transaction::Transaction;

/// Seed the private root from the host's stock Waydroid deployment. The source is optional:
/// a host without stock still completes setup and `doctor` reports the missing image base.
pub(crate) fn seed_base_deployment(
    tx: &mut Transaction,
    home: &Path,
    stock: &Path,
) -> Result<(), CoreError> {
    for change in bdroid_core::plan_base_deployment_from(home, stock)? {
        match change {
            bdroid_core::DeploymentChange::Write { path, contents } => {
                let action = format!("seeded {}", path.display());
                tx.write(&path, &contents, None, action)?;
            }
            bdroid_core::DeploymentChange::Symlink { path, target } => {
                let action = format!("linked {} -> {}", path.display(), target.display());
                tx.symlink(&path, &target, action)?;
            }
        }
    }
    Ok(())
}

/// The runtime declares `official-a13` for the system image; install it from the host's
/// official system (a hardlink, no 1.8 GiB copy) with the same host-gated vendor, and write
/// the manifest. Without this set `image use` is refused even though the base links work.
pub(crate) fn ensure_official_image_set(
    tx: &mut Transaction,
    home: &Path,
    stock: &Path,
) -> Result<(), CoreError> {
    let images = home.join("images");
    let set = images.join("official-a13");
    let sources = [
        ("system.img", stock.join("images/system.img")),
        ("vendor.img", stock.join("images/vendor.img")),
    ];
    if sources.iter().any(|(_, source)| !source.is_file()) {
        return Ok(());
    }
    for (name, source) in &sources {
        let link = set.join(name);
        let action = format!("linked {} -> {}", link.display(), source.display());
        tx.hard_link(source, &link, action)?;
    }
    let system = &sources[0].1;
    let vendor = &sources[1].1;
    let system_meta = fs::metadata(system)?;
    let vendor_meta = fs::metadata(vendor)?;
    let system_sha = crate::install::sha256_file(system)?;
    let vendor_sha = crate::install::sha256_file(vendor)?;
    let current = if set.join("image.toml").is_file() {
        Some(bdroid_core::load_image_manifest(&images, "official-a13")?)
    } else {
        None
    };
    let needs = current.is_none_or(|manifest| {
        manifest.system_size != system_meta.len()
            || manifest.system_sha256 != system_sha
            || manifest.vendor_size != vendor_meta.len()
            || manifest.vendor_sha256 != vendor_sha
    });
    if needs {
        let manifest = bdroid_core::ImageManifest {
            schema_version: bdroid_core::IMAGE_SCHEMA_VERSION,
            id: "official-a13".to_owned(),
            android: "13".to_owned(),
            variant: "GAPPS".to_owned(),
            channel: "official".to_owned(),
            system_sha256: system_sha,
            vendor_sha256: vendor_sha,
            system_size: system_meta.len(),
            vendor_size: vendor_meta.len(),
        };
        let text = toml::to_string(&manifest).map_err(|e| CoreError::Toml(e.to_string()))?;
        let action = format!("wrote {}/image.toml", set.display());
        tx.write(&set.join("image.toml"), &text, None, action)?;
    }
    Ok(())
}

/// The product's local image set has to carry the host-gated vendor image as the same inode
/// the runtime's `check_vendor_image` compares; a copy (or an older OTA file) is refused when
/// an instance binds the set. Relink the vendor to the stock (hardlink, because `use_image`
/// wants a regular file) and rewrite the manifest to the file that is actually there.
pub(crate) fn repair_local_image_set(
    tx: &mut Transaction,
    home: &Path,
    stock: &Path,
) -> Result<(), CoreError> {
    let images = home.join("images");
    let set = images.join("local-a13");
    let vendor = set.join("vendor.img");
    let stock_vendor = stock.join("images/vendor.img");
    if !set.is_dir() || !stock_vendor.is_file() {
        return Ok(());
    }
    if !vendor.is_symlink() && !vendor.exists() {
        return Ok(());
    }
    let meta = fs::metadata(&vendor)?;
    let stock_meta = fs::metadata(&stock_vendor)?;
    let relinked =
        (vendor.is_symlink() || meta.dev() != stock_meta.dev() || meta.ino() != stock_meta.ino())
            && tx.hard_link(
                &stock_vendor,
                &vendor,
                format!("relinked {} to the host-gated vendor", vendor.display()),
            )?;
    let (size, hash) = if relinked {
        (
            stock_meta.len(),
            crate::install::sha256_file(&stock_vendor)?,
        )
    } else {
        (meta.len(), crate::install::sha256_file(&vendor)?)
    };
    let mut manifest = bdroid_core::load_image_manifest(&images, "local-a13")?;
    if manifest.vendor_size != size || manifest.vendor_sha256 != hash {
        manifest.vendor_size = size;
        manifest.vendor_sha256 = hash;
        let text = toml::to_string(&manifest).map_err(|e| CoreError::Toml(e.to_string()))?;
        let action = format!("updated {}/image.toml", set.display());
        tx.write(&set.join("image.toml"), &text, None, action)?;
    }
    Ok(())
}

/// Stage an executable, atomically when it is a copy. A dry run only reports the change.
pub(crate) fn install_binary(
    tx: &mut Transaction,
    source: &Path,
    target: &Path,
) -> Result<(), CoreError> {
    if source == target {
        tx.set_mode(target, 0o755, format!("chmod 755 {}", target.display()))?;
        return Ok(());
    }
    tx.copy(
        source,
        target,
        0o755,
        format!("installed {}", target.display()),
    )
    .map_err(|error| {
        CoreError::Config(format!(
            "install {} from {}: {error}",
            target.display(),
            source.display()
        ))
    })?;
    Ok(())
}

/// Best effort: the rule grants the seated user access to `/dev/udmabuf`.
pub(crate) fn reload_udev() {
    if !nix::unistd::geteuid().is_root() {
        return;
    }
    let _ = Command::new("udevadm")
        .args(["control", "--reload-rules"])
        .status();
    if Path::new("/dev/udmabuf").exists() {
        let _ = Command::new("udevadm")
            .args(["trigger", "/dev/udmabuf"])
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn installs_the_official_system_set_from_the_stock() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(home.join("images")).unwrap();
        fs::write(stock.join("images/system.img"), b"official-system").unwrap();
        fs::write(stock.join("images/vendor.img"), b"host-vendor").unwrap();
        let mut tx = Transaction::new(false);
        ensure_official_image_set(&mut tx, &home, &stock).unwrap();
        let actions = tx.commit();
        assert!(actions.iter().any(|action| action.contains("system.img")));
        let set = home.join("images/official-a13");
        let system = fs::metadata(set.join("system.img")).unwrap();
        let stock_system = fs::metadata(stock.join("images/system.img")).unwrap();
        assert_eq!(system.ino(), stock_system.ino());
        let manifest =
            bdroid_core::load_image_manifest(&home.join("images"), "official-a13").unwrap();
        assert_eq!(manifest.id, "official-a13");
        assert_eq!(manifest.system_size, stock_system.len());
        assert_eq!(
            manifest.system_sha256,
            crate::install::sha256_file(&stock.join("images/system.img")).unwrap()
        );
        let mut tx = Transaction::new(false);
        ensure_official_image_set(&mut tx, &home, &stock).unwrap();
        assert!(tx.commit().is_empty());
    }

    #[test]
    fn repairs_the_local_image_set_vendor_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        let set = home.join("images/local-a13");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(&set).unwrap();
        fs::write(stock.join("images/vendor.img"), b"host-vendor").unwrap();
        fs::write(set.join("vendor.img"), b"stale-copy").unwrap();
        fs::write(
            set.join("image.toml"),
            "schema_version = 1\nid = \"local-a13\"\nandroid = \"13\"\nvariant = \"VANILLA\"\nchannel = \"local\"\nsystem_sha256 = \"s\"\nvendor_sha256 = \"old\"\nsystem_size = 1\nvendor_size = 11\n",
        )
        .unwrap();
        let mut tx = Transaction::new(false);
        repair_local_image_set(&mut tx, &home, &stock).unwrap();
        let actions = tx.commit();
        assert!(!actions.is_empty(), "{actions:?}");
        let vendor = fs::metadata(set.join("vendor.img")).unwrap();
        let stock_vendor = fs::metadata(stock.join("images/vendor.img")).unwrap();
        assert_eq!(vendor.ino(), stock_vendor.ino());
        assert_eq!(vendor.dev(), stock_vendor.dev());
        let manifest = bdroid_core::load_image_manifest(&home.join("images"), "local-a13").unwrap();
        assert_eq!(manifest.vendor_size, stock_vendor.len());
        assert_eq!(
            manifest.vendor_sha256,
            crate::install::sha256_file(&stock.join("images/vendor.img")).unwrap()
        );
        let mut tx = Transaction::new(false);
        repair_local_image_set(&mut tx, &home, &stock).unwrap();
        assert!(tx.commit().is_empty());
    }

    #[test]
    fn replaces_a_symlinked_local_vendor_with_a_hardlink() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        let set = home.join("images/local-a13");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(&set).unwrap();
        fs::write(stock.join("images/vendor.img"), b"host-vendor").unwrap();
        std::os::unix::fs::symlink(stock.join("images/vendor.img"), set.join("vendor.img"))
            .unwrap();
        fs::write(
            set.join("image.toml"),
            "schema_version = 1\nid = \"local-a13\"\nandroid = \"13\"\nvariant = \"VANILLA\"\nchannel = \"local\"\nsystem_sha256 = \"s\"\nvendor_sha256 = \"old\"\nsystem_size = 1\nvendor_size = 11\n",
        )
        .unwrap();
        let mut tx = Transaction::new(false);
        repair_local_image_set(&mut tx, &home, &stock).unwrap();
        let actions = tx.commit();
        assert!(!actions.is_empty(), "{actions:?}");
        let vendor = fs::symlink_metadata(set.join("vendor.img")).unwrap();
        assert!(!vendor.file_type().is_symlink());
        let stock_vendor = fs::metadata(stock.join("images/vendor.img")).unwrap();
        assert_eq!(vendor.ino(), stock_vendor.ino());
        assert_eq!(vendor.dev(), stock_vendor.dev());
    }

    #[test]
    fn a_dry_run_plans_the_image_set_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(stock.join("images/system.img"), b"official-system").unwrap();
        fs::write(stock.join("images/vendor.img"), b"host-vendor").unwrap();
        let mut tx = Transaction::new(true);
        ensure_official_image_set(&mut tx, &home, &stock).unwrap();
        let actions = tx.commit();
        assert!(actions.iter().all(|action| action.starts_with("dry-run:")));
        assert!(!home.join("images/official-a13").exists());
    }
}
