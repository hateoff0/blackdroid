// SPDX-License-Identifier: GPL-3.0-or-later
//! Host setup, systemd units and uninstall.

use std::fs;
use std::path::PathBuf;

use crate::config::DEFAULT_HOME;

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
        }
    }
}

pub fn setup(uid: u32, paths: &SetupPaths) -> Result<Vec<String>, bdroid_core::CoreError> {
    let mut actions = Vec::new();
    for dir in [&paths.etc, &paths.data, &paths.run] {
        fs::create_dir_all(dir)?;
    }
    for name in ["runtimes", "images", "instances"] {
        fs::create_dir_all(paths.data.join(name))?;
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
    Ok(actions)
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
        std::fs::write(paths.data.join("images/keep"), b"x").unwrap();
        uninstall(&paths, false).unwrap();
        assert!(!paths.system_unit.exists());
        assert!(!paths.etc.join("rootd.toml").exists());
        assert!(paths.data.join("images/keep").is_file());
        uninstall(&paths, true).unwrap();
        assert!(!paths.data.exists());
    }
}
