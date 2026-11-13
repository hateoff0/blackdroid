// SPDX-License-Identifier: GPL-3.0-or-later
//! Host setup, systemd units and uninstall.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::DEFAULT_HOME;

mod result;

pub use result::{activate_rootd, next_steps, user_daemon_steps};

const UDEV_RULE: &str = "70-bdroid-udmabuf.rules";

#[derive(Debug, Clone)]
pub struct SetupPaths {
    pub etc: PathBuf,
    pub data: PathBuf,
    pub run: PathBuf,
    pub system_unit: PathBuf,
    pub user_unit: PathBuf,
    pub rootd_binary: PathBuf,
    pub daemon_binary: PathBuf,
    pub install_dir: PathBuf,
    pub udev_rules: PathBuf,
    pub user_enable: PathBuf,
    pub cli_source: Option<PathBuf>,
    pub cli_target: PathBuf,
}

impl Default for SetupPaths {
    fn default() -> Self {
        Self {
            etc: PathBuf::from("/etc/bdroid"),
            data: PathBuf::from(DEFAULT_HOME),
            run: PathBuf::from("/run/bdroid"),
            system_unit: PathBuf::from("/etc/systemd/system/bdroid-rootd.service"),
            user_unit: PathBuf::from("/etc/systemd/user/bdroidd.service"),
            rootd_binary: PathBuf::from("/usr/bin/bdroid-rootd"),
            daemon_binary: PathBuf::from("/usr/bin/bdroidd"),
            install_dir: PathBuf::from("/usr/libexec/bdroid"),
            udev_rules: PathBuf::from("/etc/udev/rules.d"),
            user_enable: PathBuf::from("/etc/systemd/user/default.target.wants/bdroidd.service"),
            cli_source: None,
            cli_target: PathBuf::from("/usr/local/bin/bdroid"),
        }
    }
}

pub fn setup(uid: u32, paths: &SetupPaths) -> Result<Vec<String>, bdroid_core::CoreError> {
    let mut actions = Vec::new();
    for dir in [&paths.etc, &paths.data, &paths.run] {
        fs::create_dir_all(dir)?;
    }
    // bdroidd reads manifests and instance files to list and resolve runtimes; the
    // directories stay root-owned but must be traversable and readable by the user daemon.
    for dir in [
        &paths.data,
        &paths.data.join("runtimes"),
        &paths.data.join("images"),
        &paths.data.join("instances"),
    ] {
        fs::create_dir_all(dir)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755))?;
    }
    // The host image seeds are optional: a host without the stock deployment, or a
    // /var/lib/bdroid on another filesystem (no hardlink to the gated vendor), must still
    // complete setup; the doctor reports the missing image state.
    let stock = Path::new(bdroid_core::STOCK_ROOT);
    for result in [
        bdroid_core::ensure_base_deployment(&paths.data),
        repair_local_image_set(&paths.data, stock),
        ensure_official_image_set(&paths.data, stock),
    ] {
        match result {
            Ok(ensured) => actions.extend(ensured),
            Err(e) => actions.push(format!("deployment: {e}")),
        }
    }
    let config = paths.etc.join("rootd.toml");
    let mut value: toml::Value = if config.is_file() {
        toml::from_str(&fs::read_to_string(&config)?)
            .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let table = value
        .as_table_mut()
        .ok_or_else(|| bdroid_core::CoreError::Config("rootd.toml is not a table".to_owned()))?;
    let access = table
        .entry("access".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let access = access
        .as_table_mut()
        .ok_or_else(|| bdroid_core::CoreError::Config("[access] is not a table".to_owned()))?;
    let uids = access
        .entry("uids".to_owned())
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    let uids = uids.as_array_mut().ok_or_else(|| {
        bdroid_core::CoreError::Config("[access].uids is not an array".to_owned())
    })?;
    if !uids
        .iter()
        .any(|value| value.as_integer() == Some(i64::from(uid)))
    {
        uids.push(toml::Value::Integer(i64::from(uid)));
    }
    fs::write(
        &config,
        toml::to_string_pretty(&value).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
    )?;
    actions.push(format!("allowlist: {}", config.display()));

    fs::create_dir_all(&paths.install_dir)?;
    for (source, target) in [
        (&paths.rootd_binary, paths.install_dir.join("bdroid-rootd")),
        (&paths.daemon_binary, paths.install_dir.join("bdroidd")),
    ] {
        install_binary(source, &target)?;
    }
    actions.push(format!("binaries: {}", paths.install_dir.display()));
    let rootd_binary = paths.install_dir.join("bdroid-rootd");
    let daemon_binary = paths.install_dir.join("bdroidd");
    if let Some(source) = &paths.cli_source {
        install_binary(source, &paths.cli_target)?;
        actions.push(format!("cli: {}", paths.cli_target.display()));
    }
    let rootd_unit = include_str!("../../../packaging/systemd/bdroid-rootd.service")
        .replace("/usr/bin/bdroid-rootd", &rootd_binary.display().to_string());
    let user_unit = include_str!("../../../packaging/systemd/bdroidd.service")
        .replace("/usr/bin/bdroidd", &daemon_binary.display().to_string());
    if let Some(parent) = paths.system_unit.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(parent) = paths.user_unit.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&paths.system_unit, rootd_unit)?;
    fs::write(&paths.user_unit, user_unit)?;
    actions.push(format!("unit: {}", paths.system_unit.display()));
    actions.push(format!("unit: {}", paths.user_unit.display()));
    fs::create_dir_all(paths.user_enable.parent().unwrap_or_else(|| Path::new("/")))?;
    if fs::symlink_metadata(&paths.user_enable).is_ok() {
        fs::remove_file(&paths.user_enable)?;
    }
    std::os::unix::fs::symlink(&paths.user_unit, &paths.user_enable)?;
    actions.push(format!(
        "user unit enabled: {}",
        paths.user_enable.display()
    ));
    fs::create_dir_all(&paths.udev_rules)?;
    let rule = paths.udev_rules.join(UDEV_RULE);
    let contents = include_str!("../../../packaging/udev/70-bdroid-udmabuf.rules");
    fs::write(&rule, contents)?;
    actions.push(format!("udev: {}", rule.display()));
    reload_udev();
    match crate::firewall::detect() {
        Ok(plan) => actions.push(format!(
            "firewall: {} backend via {} ({} / {}); per-bridge rules are installed at container start",
            plan.backend.as_str(),
            plan.program,
            plan.input_chain,
            plan.forward_chain
        )),
        Err(error) => actions.push(format!("firewall: {error}")),
    }
    Ok(actions)
}

/// Best effort: the rule grants the seated user access to `/dev/udmabuf`.
fn reload_udev() {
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

pub fn uninstall(paths: &SetupPaths, purge: bool) -> Result<Vec<String>, bdroid_core::CoreError> {
    let mut actions = Vec::new();
    for unit in [&paths.system_unit, &paths.user_unit] {
        if unit.exists() {
            fs::remove_file(unit)?;
            actions.push(format!("removed {}", unit.display()));
        }
    }
    let config = paths.etc.join("rootd.toml");
    if config.exists() {
        fs::remove_file(&config)?;
        actions.push(format!("removed {}", config.display()));
    }
    let _ = fs::remove_file(paths.run.join("rootd.sock"));
    for name in ["bdroid-rootd", "bdroidd"] {
        let binary = paths.install_dir.join(name);
        if binary.exists() {
            fs::remove_file(&binary)?;
            actions.push(format!("removed {}", binary.display()));
        }
    }
    if paths.cli_target.exists() {
        fs::remove_file(&paths.cli_target)?;
        actions.push(format!("removed {}", paths.cli_target.display()));
    }
    if fs::symlink_metadata(&paths.user_enable).is_ok() {
        fs::remove_file(&paths.user_enable)?;
        actions.push(format!("removed {}", paths.user_enable.display()));
    }
    let rule = paths.udev_rules.join(UDEV_RULE);
    if rule.exists() {
        fs::remove_file(&rule)?;
        actions.push(format!("removed {}", rule.display()));
        reload_udev();
    }
    let _ = fs::remove_dir(&paths.install_dir);
    if purge && paths.data.exists() {
        fs::remove_dir_all(&paths.data)?;
        actions.push(format!("purged {}", paths.data.display()));
    }
    Ok(actions)
}

/// The runtime declares `official-a13` for the system image; install it from the host's
/// official system (a hardlink, no 1.8 GiB copy) with the same host-gated vendor, and write
/// the manifest. Without this set `image use` is refused even though the base links work.
fn ensure_official_image_set(
    home: &Path,
    stock: &Path,
) -> Result<Vec<String>, bdroid_core::CoreError> {
    use std::os::unix::fs::MetadataExt;
    let mut actions = Vec::new();
    let images = home.join("images");
    let set = images.join("official-a13");
    let sources = [
        ("system.img", stock.join("images/system.img")),
        ("vendor.img", stock.join("images/vendor.img")),
    ];
    if sources.iter().any(|(_, source)| !source.is_file()) {
        return Ok(actions);
    }
    fs::create_dir_all(&set)?;
    for (name, source) in &sources {
        let link = set.join(name);
        let same = fs::metadata(&link)
            .ok()
            .zip(fs::metadata(source).ok())
            .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino());
        if !same {
            let temporary = set.join(format!(".{name}.tmp"));
            let _ = fs::remove_file(&temporary);
            fs::hard_link(source, &temporary)?;
            fs::rename(&temporary, &link)?;
            actions.push(format!("linked {} -> {}", link.display(), source.display()));
        }
    }
    let system = set.join("system.img");
    let vendor = set.join("vendor.img");
    let system_meta = fs::metadata(&system)?;
    let vendor_meta = fs::metadata(&vendor)?;
    let system_sha = crate::install::sha256_file(&system)?;
    let vendor_sha = crate::install::sha256_file(&vendor)?;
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
        let text =
            toml::to_string(&manifest).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        fs::write(set.join("image.toml"), text)?;
        actions.push(format!("wrote {}/image.toml", set.display()));
    }
    Ok(actions)
}

/// The product's local image set has to carry the host-gated vendor image as the same inode
/// the runtime's `check_vendor_image` compares; a copy (or an older OTA file) is refused when
/// an instance binds the set. Relink the vendor to the stock (hardlink, because `use_image`
/// wants a regular file) and rewrite the manifest to the file that is actually there.
fn repair_local_image_set(
    home: &Path,
    stock: &Path,
) -> Result<Vec<String>, bdroid_core::CoreError> {
    use std::os::unix::fs::MetadataExt;
    let mut actions = Vec::new();
    let images = home.join("images");
    let set = images.join("local-a13");
    let vendor = set.join("vendor.img");
    let stock_vendor = stock.join("images/vendor.img");
    if !set.is_dir() || !stock_vendor.is_file() {
        return Ok(actions);
    }
    if vendor.is_symlink() || vendor.exists() {
        let meta = fs::metadata(&vendor)?;
        let stock_meta = fs::metadata(&stock_vendor)?;
        if vendor.is_symlink() || meta.dev() != stock_meta.dev() || meta.ino() != stock_meta.ino() {
            let temporary = set.join(".vendor.img.tmp");
            let _ = fs::remove_file(&temporary);
            fs::hard_link(&stock_vendor, &temporary)?;
            fs::rename(&temporary, &vendor)?;
            actions.push(format!(
                "relinked {} to the host-gated vendor",
                vendor.display()
            ));
        }
    } else {
        return Ok(actions);
    }
    let meta = fs::metadata(&vendor)?;
    let hash = crate::install::sha256_file(&vendor)?;
    let mut manifest = bdroid_core::load_image_manifest(&images, "local-a13")?;
    if manifest.vendor_size != meta.len() || manifest.vendor_sha256 != hash {
        manifest.vendor_size = meta.len();
        manifest.vendor_sha256 = hash;
        let text =
            toml::to_string(&manifest).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        fs::write(set.join("image.toml"), text)?;
        actions.push(format!("updated {}/image.toml", set.display()));
    }
    Ok(actions)
}

fn install_binary(source: &Path, target: &Path) -> Result<(), bdroid_core::CoreError> {
    use std::os::unix::fs::PermissionsExt;
    if source == target {
        let mut permissions = fs::metadata(target)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(target, permissions)?;
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = target.with_extension("new");
    let _ = fs::remove_file(&temporary);
    fs::copy(source, &temporary)?;
    let mut permissions = fs::metadata(&temporary)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&temporary, permissions)?;
    fs::rename(&temporary, target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{SetupPaths, setup, uninstall};

    #[test]
    fn installs_the_official_system_set_from_the_stock() {
        use std::fs;
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        fs::create_dir_all(stock.join("images")).unwrap();
        fs::create_dir_all(home.join("images")).unwrap();
        fs::write(stock.join("images/system.img"), b"official-system").unwrap();
        fs::write(stock.join("images/vendor.img"), b"host-vendor").unwrap();
        let actions = super::ensure_official_image_set(&home, &stock).unwrap();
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
        assert!(
            super::ensure_official_image_set(&home, &stock)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn repairs_the_local_image_set_vendor_and_manifest() {
        use std::fs;
        use std::os::unix::fs::MetadataExt;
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
        let actions = super::repair_local_image_set(&home, &stock).unwrap();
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
        assert!(
            super::repair_local_image_set(&home, &stock)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn setup_is_idempotent_and_uninstall_preserves_data_unless_purged() {
        let dir = tempfile::tempdir().unwrap();
        let paths = SetupPaths {
            etc: dir.path().join("etc/bdroid"),
            data: dir.path().join("var/lib/bdroid"),
            run: dir.path().join("run/bdroid"),
            system_unit: dir.path().join("etc/systemd/system/bdroid-rootd.service"),
            user_unit: dir.path().join("etc/systemd/user/bdroidd.service"),
            rootd_binary: dir.path().join("source/bdroid-rootd"),
            daemon_binary: dir.path().join("source/bdroidd"),
            install_dir: dir.path().join("usr/libexec/bdroid"),
            udev_rules: dir.path().join("etc/udev/rules.d"),
            user_enable: dir
                .path()
                .join("etc/systemd/user/default.target.wants/bdroidd.service"),
            cli_source: Some(dir.path().join("source/bdroid")),
            cli_target: dir.path().join("usr/local/bin/bdroid"),
        };
        std::fs::create_dir_all(dir.path().join("source")).unwrap();
        std::fs::write(&paths.rootd_binary, b"rootd").unwrap();
        std::fs::write(&paths.daemon_binary, b"daemon").unwrap();
        std::fs::write(paths.cli_source.as_ref().unwrap(), b"cli").unwrap();
        setup(1000, &paths).unwrap();
        setup(1001, &paths).unwrap();
        let config = std::fs::read_to_string(paths.etc.join("rootd.toml")).unwrap();
        assert_eq!(config.matches("1000").count(), 1);
        assert!(config.contains("1001"));
        assert!(paths.data.join("images").is_dir());
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&paths.data.join("instances")), 0o755);
        assert_eq!(
            std::fs::read_link(&paths.user_enable).unwrap(),
            paths.user_unit
        );
        assert_eq!(std::fs::read(&paths.cli_target).unwrap(), b"cli");
        assert_eq!(mode(&paths.cli_target), 0o755);
        let rule = paths.udev_rules.join("70-bdroid-udmabuf.rules");
        let text = std::fs::read_to_string(&rule).unwrap();
        assert!(text.contains("KERNEL==\"udmabuf\""));
        assert!(text.contains("TAG+=\"uaccess\""));
        std::fs::write(paths.data.join("images/keep"), b"x").unwrap();
        uninstall(&paths, false).unwrap();
        assert!(!paths.system_unit.exists());
        assert!(!rule.exists());
        assert!(!paths.user_enable.exists());
        assert!(!paths.cli_target.exists());
        assert!(!paths.etc.join("rootd.toml").exists());
        assert!(paths.data.join("images/keep").is_file());
        uninstall(&paths, true).unwrap();
        assert!(!paths.data.exists());
    }
}
