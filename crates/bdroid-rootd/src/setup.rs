// SPDX-License-Identifier: GPL-3.0-or-later
//! Host setup, systemd units and uninstall.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::DEFAULT_HOME;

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
    let rootd_binary = paths.install_dir.join("bdroid-rootd");
    let daemon_binary = paths.install_dir.join("bdroidd");
    for (source, target) in [
        (&paths.rootd_binary, &rootd_binary),
        (&paths.daemon_binary, &daemon_binary),
    ] {
        if source != target {
            let temporary = target.with_extension("new");
            let _ = fs::remove_file(&temporary);
            fs::copy(source, &temporary)?;
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&temporary)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&temporary, permissions)?;
            fs::rename(&temporary, target)?;
        } else {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(target)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(target, permissions)?;
        }
    }
    actions.push(format!("binaries: {}", paths.install_dir.display()));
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

#[cfg(test)]
mod tests {
    use crate::{SetupPaths, setup, uninstall};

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
        };
        std::fs::create_dir_all(dir.path().join("source")).unwrap();
        std::fs::write(&paths.rootd_binary, b"rootd").unwrap();
        std::fs::write(&paths.daemon_binary, b"daemon").unwrap();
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
        let rule = paths.udev_rules.join("70-bdroid-udmabuf.rules");
        let text = std::fs::read_to_string(&rule).unwrap();
        assert!(text.contains("KERNEL==\"udmabuf\""));
        assert!(text.contains("TAG+=\"uaccess\""));
        std::fs::write(paths.data.join("images/keep"), b"x").unwrap();
        uninstall(&paths, false).unwrap();
        assert!(!paths.system_unit.exists());
        assert!(!rule.exists());
        assert!(!paths.user_enable.exists());
        assert!(!paths.etc.join("rootd.toml").exists());
        assert!(paths.data.join("images/keep").is_file());
        uninstall(&paths, true).unwrap();
        assert!(!paths.data.exists());
    }
}
