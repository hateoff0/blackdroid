// SPDX-License-Identifier: GPL-3.0-or-later
//! Host setup, systemd units, the setup journal and uninstall.

use std::fs;
use std::path::{Path, PathBuf};

use bdroid_core::CoreError;

use crate::config::DEFAULT_HOME;

mod deploy;
mod desktop;
mod result;
mod transaction;

pub use bdroid_core::next_steps;
pub use result::{activate_rootd, user_daemon_steps};

use transaction::Transaction;

const UDEV_RULE: &str = "70-bdroid-udmabuf.rules";
const JOURNAL_FILE: &str = "setup-journal.json";
const JOURNAL_SCHEMA_VERSION: u32 = 1;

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
    /// Package-owned assets: manifest and license, written by `install.sh`.
    pub lib_dir: PathBuf,
    /// Package documentation, written by `install.sh`.
    pub docs_dir: PathBuf,
    /// Desktop entries and icons, written by `install.sh`.
    pub share_dir: PathBuf,
    pub udev_rules: PathBuf,
    pub user_enable: PathBuf,
    /// Stock Waydroid deployment the private root is seeded from; may not exist.
    pub stock: PathBuf,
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
            install_dir: PathBuf::from("/usr/bin"),
            lib_dir: PathBuf::from("/usr/lib/bdroid"),
            docs_dir: PathBuf::from("/usr/share/doc/bdroid"),
            share_dir: PathBuf::from("/usr/share"),
            udev_rules: PathBuf::from("/etc/udev/rules.d"),
            user_enable: PathBuf::from("/etc/systemd/user/default.target.wants/bdroidd.service"),
            stock: PathBuf::from(bdroid_core::STOCK_ROOT),
            cli_source: None,
            cli_target: PathBuf::from("/usr/bin/bdroid"),
        }
    }
}

/// Resolve the uid that invoked setup. `pkexec` exports `PKEXEC_UID`, `sudo` exports
/// `SUDO_UID`; this only decides whose uid is merged into the allowlist. An unparseable
/// value falls through to the other source rather than aborting setup.
pub fn invoking_uid(pkexec: Option<&str>, sudo: Option<&str>) -> Option<u32> {
    pkexec
        .and_then(|value| value.parse().ok())
        .or_else(|| sudo.and_then(|value| value.parse().ok()))
}

/// Apply setup. Every change is recorded in a transaction; a fatal error rolls the run back
/// in reverse order. The journal in the data directory keeps the result either way.
pub fn setup(uid: u32, paths: &SetupPaths) -> Result<Vec<String>, CoreError> {
    run(uid, paths, false)
}

/// Report the same changes as [`setup`] without writing anything, including the journal.
pub fn setup_dry_run(uid: u32, paths: &SetupPaths) -> Result<Vec<String>, CoreError> {
    run(uid, paths, true)
}

fn run(uid: u32, paths: &SetupPaths, dry_run: bool) -> Result<Vec<String>, CoreError> {
    let mut tx = Transaction::new(dry_run);
    match apply(uid, paths, &mut tx) {
        Ok(()) => {
            let mut actions = tx.commit();
            if !dry_run {
                actions.extend(desktop::refresh(&paths.share_dir));
                if let Err(error) = write_journal(&paths.data, "ok", &actions, None) {
                    actions.push(format!("journal: {error}"));
                }
            }
            Ok(actions)
        }
        Err(error) => {
            let (mut actions, failed) = tx.rollback();
            actions.extend(failed.iter().cloned());
            if !dry_run {
                let _ = write_journal(&paths.data, "failed", &actions, Some(&error.to_string()));
            }
            if failed.is_empty() {
                Err(error)
            } else {
                Err(CoreError::Config(format!(
                    "{error}; rollback failed: {}",
                    failed.join(", ")
                )))
            }
        }
    }
}

fn apply(uid: u32, paths: &SetupPaths, tx: &mut Transaction) -> Result<(), CoreError> {
    for dir in [&paths.etc, &paths.data, &paths.run] {
        tx.dir_all(dir)?;
    }
    // bdroidd reads manifests and instance files to list and resolve runtimes; the
    // directories stay root-owned but must be traversable and readable by the user daemon.
    for dir in [
        paths.data.clone(),
        paths.data.join("runtimes"),
        paths.data.join("images"),
        paths.data.join("instances"),
    ] {
        tx.dir_all(&dir)?;
        tx.set_mode(&dir, 0o755, format!("chmod 755 {}", dir.display()))?;
    }
    let stock = &paths.stock;
    for (name, step) in [
        (
            "stock",
            deploy::seed_base_deployment
                as fn(&mut Transaction, &Path, &Path) -> Result<(), CoreError>,
        ),
        ("official", deploy::ensure_official_image_set),
        ("local", deploy::repair_local_image_set),
    ] {
        // The stock deployment is optional: a hardlink on another filesystem or a missing
        // vendor must not abort setup. Keep each step local and report what failed.
        let savepoint = tx.savepoint();
        if let Err(error) = step(tx, &paths.data, stock) {
            let failed = tx.rollback_to(savepoint);
            tx.note(format!("deployment {name}: {error}"));
            if !failed.is_empty() {
                tx.note(format!("deployment {name} rollback: {}", failed.join(", ")));
            }
        }
    }
    write_allowlist(tx, &paths.etc, uid)?;

    tx.dir_all(&paths.install_dir)?;
    let rootd_binary = paths.install_dir.join("bdroid-rootd");
    let daemon_binary = paths.install_dir.join("bdroidd");
    deploy::install_binary(tx, &paths.rootd_binary, &rootd_binary)?;
    deploy::install_binary(tx, &paths.daemon_binary, &daemon_binary)?;
    if let Some(source) = &paths.cli_source {
        deploy::install_binary(tx, source, &paths.cli_target)?;
    }
    desktop::check(tx, &paths.install_dir, &paths.share_dir);
    let rootd_unit = include_str!("../../../packaging/systemd/bdroid-rootd.service")
        .replace("/usr/bin/bdroid-rootd", &rootd_binary.display().to_string());
    let user_unit = include_str!("../../../packaging/systemd/bdroidd.service")
        .replace("/usr/bin/bdroidd", &daemon_binary.display().to_string());
    tx.write(
        &paths.system_unit,
        &rootd_unit,
        None,
        format!("unit: {}", paths.system_unit.display()),
    )?;
    tx.write(
        &paths.user_unit,
        &user_unit,
        None,
        format!("unit: {}", paths.user_unit.display()),
    )?;
    tx.symlink(
        &paths.user_enable,
        &paths.user_unit,
        format!("user unit enabled: {}", paths.user_enable.display()),
    )?;
    let rule = paths.udev_rules.join(UDEV_RULE);
    let changed = tx.write(
        &rule,
        include_str!("../../../packaging/udev/70-bdroid-udmabuf.rules"),
        None,
        format!("udev: {}", rule.display()),
    )?;
    if changed && !tx.dry_run() {
        deploy::reload_udev();
    }
    match crate::firewall::detect() {
        Ok(plan) => tx.note(format!(
            "firewall: {} backend via {} ({} / {}); per-bridge rules are installed at container start",
            plan.backend.as_str(),
            plan.program,
            plan.input_chain,
            plan.forward_chain
        )),
        Err(error) => tx.note(format!("firewall: {error}")),
    }
    Ok(())
}

/// Merge the invoking uid into `[access].uids`; preserve every existing entry.
fn write_allowlist(tx: &mut Transaction, etc: &Path, uid: u32) -> Result<(), CoreError> {
    let config = etc.join("rootd.toml");
    let mut value: toml::Value = if config.is_file() {
        toml::from_str(&fs::read_to_string(&config)?).map_err(|e| CoreError::Toml(e.to_string()))?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let table = value
        .as_table_mut()
        .ok_or_else(|| CoreError::Config("rootd.toml is not a table".to_owned()))?;
    let access = table
        .entry("access".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let access = access
        .as_table_mut()
        .ok_or_else(|| CoreError::Config("[access] is not a table".to_owned()))?;
    let uids = access
        .entry("uids".to_owned())
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    let uids = uids
        .as_array_mut()
        .ok_or_else(|| CoreError::Config("[access].uids is not an array".to_owned()))?;
    if !uids
        .iter()
        .any(|value| value.as_integer() == Some(i64::from(uid)))
    {
        uids.push(toml::Value::Integer(i64::from(uid)));
    }
    let text = toml::to_string_pretty(&value).map_err(|e| CoreError::Toml(e.to_string()))?;
    tx.write(
        &config,
        &text,
        None,
        format!("allowlist: {}", config.display()),
    )?;
    Ok(())
}

/// Best effort: the journal is a diagnostic and must not turn a committed setup into a
/// failure. A failure journal is written after the rollback so it survives it.
fn write_journal(
    data: &Path,
    status: &str,
    actions: &[String],
    error: Option<&str>,
) -> Result<(), String> {
    let mut value = serde_json::json!({
        "schema_version": JOURNAL_SCHEMA_VERSION,
        "status": status,
        "actions": actions,
    });
    if let Some(error) = error {
        value["error"] = serde_json::Value::String(error.to_owned());
    }
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let path = data.join(JOURNAL_FILE);
    let temporary = data.join(format!(".{JOURNAL_FILE}.tmp"));
    fs::write(&temporary, text).map_err(|e| e.to_string())?;
    fs::rename(&temporary, &path).map_err(|e| e.to_string())
}

pub fn uninstall(paths: &SetupPaths, purge: bool) -> Result<Vec<String>, CoreError> {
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
    for name in [
        "bdroid-rootd",
        "bdroidd",
        "bdroid-shell",
        "bdroid-pointer",
        "bdroid-desktop",
    ] {
        let binary = paths.install_dir.join(name);
        if binary.exists() {
            fs::remove_file(&binary)?;
            actions.push(format!("removed {}", binary.display()));
        }
    }
    actions.extend(desktop::remove(&paths.share_dir)?);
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
        deploy::reload_udev();
    }
    for dir in [&paths.lib_dir, &paths.docs_dir] {
        if dir.is_dir() {
            fs::remove_dir_all(dir)?;
            actions.push(format!("removed {}", dir.display()));
        }
    }
    let _ = fs::remove_dir(&paths.install_dir);
    if purge && paths.data.exists() {
        fs::remove_dir_all(&paths.data)?;
        actions.push(format!("purged {}", paths.data.display()));
    }
    actions.extend(desktop::refresh(&paths.share_dir));
    Ok(actions)
}

/// Remove only the launcher files; the daemon, CLI and data stay installed.
pub fn uninstall_launcher(paths: &SetupPaths) -> Result<Vec<String>, CoreError> {
    let mut actions = Vec::new();
    let binary = paths.install_dir.join("bdroid-desktop");
    if binary.exists() {
        fs::remove_file(&binary)?;
        actions.push(format!("removed {}", binary.display()));
    }
    actions.extend(desktop::remove_launcher(&paths.share_dir)?);
    actions.extend(desktop::refresh(&paths.share_dir));
    Ok(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn test_paths(dir: &Path) -> SetupPaths {
        SetupPaths {
            etc: dir.join("etc/bdroid"),
            data: dir.join("var/lib/bdroid"),
            run: dir.join("run/bdroid"),
            system_unit: dir.join("etc/systemd/system/bdroid-rootd.service"),
            user_unit: dir.join("etc/systemd/user/bdroidd.service"),
            rootd_binary: dir.join("source/bdroid-rootd"),
            daemon_binary: dir.join("source/bdroidd"),
            install_dir: dir.join("usr/bin"),
            lib_dir: dir.join("usr/lib/bdroid"),
            docs_dir: dir.join("usr/share/doc/bdroid"),
            share_dir: dir.join("usr/share"),
            udev_rules: dir.join("etc/udev/rules.d"),
            user_enable: dir.join("etc/systemd/user/default.target.wants/bdroidd.service"),
            stock: dir.join("stock"),
            cli_source: Some(dir.join("source/bdroid")),
            cli_target: dir.join("usr/bin/bdroid"),
        }
    }

    fn write_sources(paths: &SetupPaths) {
        fs::create_dir_all(paths.rootd_binary.parent().unwrap()).unwrap();
        fs::write(&paths.rootd_binary, b"rootd").unwrap();
        fs::write(&paths.daemon_binary, b"daemon").unwrap();
        fs::write(paths.cli_source.as_ref().unwrap(), b"cli").unwrap();
        for path in desktop::assets(&paths.share_dir) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"asset").unwrap();
        }
        fs::create_dir_all(&paths.install_dir).unwrap();
        fs::write(paths.install_dir.join("bdroid-desktop"), b"desktop").unwrap();
        fs::write(paths.install_dir.join("bdroid-pointer"), b"pointer").unwrap();
    }

    fn read_journal(paths: &SetupPaths) -> serde_json::Value {
        let text = fs::read_to_string(paths.data.join(JOURNAL_FILE)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn setup_uid_comes_from_pkexec_or_sudo() {
        assert_eq!(invoking_uid(Some("1000"), None), Some(1000));
        assert_eq!(invoking_uid(None, Some("1001")), Some(1001));
        assert_eq!(invoking_uid(Some("1000"), Some("1001")), Some(1000));
        assert_eq!(invoking_uid(Some("not-a-uid"), Some("1001")), Some(1001));
        assert_eq!(invoking_uid(None, None), None);
    }

    #[test]
    fn setup_is_idempotent_and_uninstall_preserves_data_unless_purged() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_sources(&paths);
        let first = setup(1000, &paths).unwrap();
        assert!(!first.is_empty());
        for prefix in [
            "allowlist:",
            "installed ",
            "unit:",
            "user unit enabled:",
            "udev:",
        ] {
            assert!(
                first.iter().any(|action| action.contains(prefix)),
                "{prefix}: {first:?}"
            );
        }
        let repeated = setup(1000, &paths).unwrap();
        assert!(
            repeated
                .iter()
                .all(|action| action.starts_with("firewall:")),
            "{repeated:?}"
        );
        setup(1001, &paths).unwrap();
        let config = fs::read_to_string(paths.etc.join("rootd.toml")).unwrap();
        assert_eq!(config.matches("1000").count(), 1);
        assert!(config.contains("1001"));
        assert!(paths.data.join("images").is_dir());
        let unit = fs::read_to_string(&paths.system_unit).unwrap();
        assert!(unit.contains("RuntimeDirectoryPreserve=yes"), "{unit}");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&paths.data.join("instances")), 0o755);
        assert_eq!(fs::read_link(&paths.user_enable).unwrap(), paths.user_unit);
        assert_eq!(fs::read(&paths.cli_target).unwrap(), b"cli");
        assert_eq!(mode(&paths.cli_target), 0o755);
        let rule = paths.udev_rules.join(UDEV_RULE);
        let text = fs::read_to_string(&rule).unwrap();
        assert!(text.contains("KERNEL==\"udmabuf\""));
        assert!(text.contains("TAG+=\"uaccess\""));
        let journal = read_journal(&paths);
        assert_eq!(journal["schema_version"], JOURNAL_SCHEMA_VERSION);
        assert_eq!(journal["status"], "ok");
        assert!(journal["actions"].as_array().is_some_and(|a| !a.is_empty()));

        fs::create_dir_all(&paths.lib_dir).unwrap();
        fs::write(paths.lib_dir.join("manifest.toml"), "schema_version = 1\n").unwrap();
        fs::create_dir_all(&paths.docs_dir).unwrap();
        fs::write(paths.docs_dir.join("install.md"), "docs").unwrap();
        fs::write(paths.data.join("images/keep"), b"x").unwrap();
        uninstall(&paths, false).unwrap();
        assert!(!paths.system_unit.exists());
        assert!(!rule.exists());
        assert!(!paths.user_enable.exists());
        assert!(!paths.cli_target.exists());
        assert!(!paths.etc.join("rootd.toml").exists());
        assert!(!paths.lib_dir.exists());
        assert!(!paths.docs_dir.exists());
        assert!(
            !paths
                .share_dir
                .join("applications/dev.bdroid.desktop.desktop")
                .exists()
        );
        assert!(!paths.install_dir.join("bdroid-desktop").exists());
        assert!(!paths.install_dir.join("bdroid-pointer").exists());
        assert!(paths.data.join("images/keep").is_file());
        uninstall(&paths, true).unwrap();
        assert!(!paths.data.exists());
    }

    #[test]
    fn setup_notes_a_missing_launcher_without_failing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_sources(&paths);
        fs::remove_file(paths.install_dir.join("bdroid-desktop")).unwrap();
        let actions = setup(1000, &paths).unwrap();
        assert!(
            actions.iter().any(|action| action.starts_with("desktop:")),
            "{actions:?}"
        );
    }

    #[test]
    fn launcher_uninstall_keeps_the_daemon_and_cli() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_sources(&paths);
        fs::write(paths.install_dir.join("bdroidd"), b"daemon").unwrap();
        let actions = uninstall_launcher(&paths).unwrap();
        assert!(!paths.install_dir.join("bdroid-desktop").exists());
        assert!(
            !paths
                .share_dir
                .join("applications/dev.bdroid.desktop.desktop")
                .exists()
        );
        assert!(paths.install_dir.join("bdroidd").is_file());
        assert!(paths.install_dir.join("bdroid-pointer").is_file());
        assert!(
            paths
                .share_dir
                .join("applications/bdroid-shell.desktop")
                .is_file()
        );
        assert!(
            actions
                .iter()
                .any(|action| action.contains("bdroid-desktop"))
        );
    }

    #[test]
    fn a_dry_run_reports_changes_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_sources(&paths);
        fs::create_dir_all(paths.stock.join("images")).unwrap();
        fs::write(paths.stock.join("images/system.img"), b"stock-system").unwrap();
        fs::write(paths.stock.join("images/vendor.img"), b"stock-vendor").unwrap();
        let actions = setup_dry_run(1000, &paths).unwrap();
        assert!(
            actions.iter().any(|action| action.starts_with("dry-run:")),
            "{actions:?}"
        );
        assert!(!paths.etc.exists());
        assert!(!paths.data.exists());
        assert!(!paths.run.exists());
        assert!(!paths.install_dir.join("bdroid-rootd").exists());
        assert!(!paths.system_unit.exists());
        assert!(!paths.cli_target.exists());
    }

    #[test]
    fn a_failed_setup_restores_the_previous_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        write_sources(&paths);
        fs::remove_file(&paths.daemon_binary).unwrap();
        fs::create_dir_all(&paths.etc).unwrap();
        let original = "[access]\nuids = [1000]\n";
        fs::write(paths.etc.join("rootd.toml"), original).unwrap();
        fs::create_dir_all(&paths.install_dir).unwrap();
        fs::write(paths.install_dir.join("bdroid-rootd"), b"old-rootd").unwrap();

        let error = setup(2000, &paths).unwrap_err();
        assert!(error.to_string().contains("bdroidd"), "{error}");
        assert_eq!(
            fs::read_to_string(paths.etc.join("rootd.toml")).unwrap(),
            original
        );
        assert_eq!(
            fs::read(paths.install_dir.join("bdroid-rootd")).unwrap(),
            b"old-rootd"
        );
        assert!(!paths.system_unit.exists());
        assert!(!paths.udev_rules.join(UDEV_RULE).exists());
        let journal = read_journal(&paths);
        assert_eq!(journal["status"], "failed");
        assert!(journal["error"].as_str().is_some_and(|e| !e.is_empty()));
    }
}
