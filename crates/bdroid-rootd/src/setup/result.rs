// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run result: unit activation and the exact commands that follow setup.
//!
//! Setup cannot install a runtime, download an image or create an instance. The commands
//! printed here are the product-owned path through those steps; a step whose prerequisite is
//! already present is omitted instead of repeating a command that would fail.

use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

/// Activate the rootd unit and wait for `systemctl is-active` to report it running.
///
/// `systemctl` is a path so tests can substitute a fake binary. Activation is part of the
/// setup result: an active unit that was not enabled at boot, or a failed restart, is an
/// error, not a warning.
pub fn activate_rootd(systemctl: &Path, service: &str, attempts: u32) -> Result<(), String> {
    run(systemctl, &["daemon-reload"])?;
    let _ = Command::new(systemctl)
        .args(["reset-failed", service])
        .output();
    let enabled = run(systemctl, &["enable", "--now", service]);
    let restarted = run(systemctl, &["restart", service]);
    let attempts = attempts.max(1);
    let mut active = false;
    for attempt in 0..attempts {
        let status = Command::new(systemctl)
            .args(["is-active", "--quiet", service])
            .output();
        if status.is_ok_and(|output| output.status.success()) {
            active = true;
            break;
        }
        if attempt + 1 < attempts {
            sleep(Duration::from_millis(250));
        }
    }
    if !active {
        let detail = enabled
            .err()
            .or_else(|| restarted.err())
            .unwrap_or_else(|| "systemctl is-active reports an inactive unit".to_owned());
        return Err(format!("{service} is not active: {detail}"));
    }
    if let Err(error) = enabled {
        return Err(format!(
            "{service} is active but was not enabled at boot: {error}"
        ));
    }
    if let Err(error) = restarted {
        return Err(format!(
            "{service} is active but the restart failed: {error}"
        ));
    }
    Ok(())
}

fn run(systemctl: &Path, args: &[&str]) -> Result<(), String> {
    let output = Command::new(systemctl)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run {}: {error}", systemctl.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    Err(if stderr.is_empty() {
        format!("systemctl {} exited with {}", args.join(" "), output.status)
    } else {
        format!("systemctl {}: {stderr}", args.join(" "))
    })
}

/// The two commands that make the user daemon usable when setup could not enable it.
pub fn user_daemon_steps(user: &str) -> [String; 2] {
    [
        "systemctl --user enable --now bdroidd.service".to_owned(),
        format!("loginctl enable-linger {user}"),
    ]
}

/// The remaining first-run commands for this host.
///
/// An existing instance already implies a runtime and image were chosen, so only the start
/// and session commands are printed for it. Otherwise the runtime, image and instance steps
/// are printed in order, using the installed ids when they exist and a placeholder when the
/// user still has to choose the bundle or image.
pub fn next_steps(home: &Path, runtimes: &Path, images: &Path) -> Vec<String> {
    if let Some(name) = first_instance(home) {
        return vec![
            format!("bdroid start {name}"),
            format!("bdroid session {name}"),
        ];
    }
    let runtime = first_manifest(bdroid_core::list_runtime_manifests(runtimes).unwrap_or_default());
    let image = first_manifest(bdroid_core::list_image_manifests(images).unwrap_or_default());
    let mut steps = Vec::new();
    if runtime.is_none() {
        steps.push("bdroid runtime install ./runtime-bundle".to_owned());
    }
    if image.is_none() {
        steps.push("bdroid image download --android-version 13".to_owned());
    }
    let runtime = runtime.unwrap_or_else(|| "<runtime-id>".to_owned());
    steps.push(format!("bdroid create android --runtime {runtime}"));
    let image = image.unwrap_or_else(|| "<image-id>".to_owned());
    steps.push(format!("bdroid image use android {image}"));
    steps.push("bdroid start android".to_owned());
    steps.push("bdroid session android".to_owned());
    steps
}

fn first_manifest<T>(entries: Vec<(String, Result<T, String>)>) -> Option<String> {
    entries
        .into_iter()
        .find(|(_, manifest)| manifest.is_ok())
        .map(|(id, _)| id)
}

fn first_instance(home: &Path) -> Option<String> {
    bdroid_core::list_instances(home)
        .ok()?
        .instances
        .into_iter()
        .find(|instance| instance.broken.is_none())
        .map(|instance| instance.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_systemctl(dir: &Path, body: &str) -> std::path::PathBuf {
        let path = dir.join("systemctl");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
        // Another test may fork while the script is being written; the child inherits the
        // write fd and exec then fails with ETXTBSY until it execs. Warm the script up with a
        // retry so the activation calls below are deterministic.
        for _ in 0..100 {
            match Command::new(&path).arg("warm-up").output() {
                Ok(_) => return path,
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("cannot execute the fake systemctl: {error}"),
            }
        }
        panic!("the fake systemctl stayed busy: {}", path.display());
    }

    fn write_instance(home: &Path, name: &str) {
        let dir = home.join("instances").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let name = bdroid_core::InstanceName::new(name).unwrap();
        let config = bdroid_core::default_config(&name);
        std::fs::write(dir.join("instance.toml"), toml::to_string(&config).unwrap()).unwrap();
    }

    fn write_image(home: &Path, id: &str) {
        let dir = home.join("images").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("image.toml"),
            format!(
                "schema_version = 1\nid = \"{id}\"\nandroid = \"13\"\nvariant = \"VANILLA\"\n\
                 channel = \"local\"\nsystem_sha256 = \"s\"\nvendor_sha256 = \"v\"\n"
            ),
        )
        .unwrap();
    }

    fn write_runtime(home: &Path) -> String {
        let bundle = crate::test_support::write_bundle(home, "runtime-a", false);
        crate::install::install_runtime(&bundle, &home.join("runtimes")).unwrap();
        "runtime-a".to_owned()
    }

    #[test]
    fn activation_succeeds_only_when_the_unit_is_active() {
        let dir = tempfile::tempdir().unwrap();
        let systemctl = fake_systemctl(dir.path(), "exit 0");
        assert!(activate_rootd(&systemctl, "unit.service", 1).is_ok());

        let inactive = fake_systemctl(
            dir.path(),
            "if [ \"$1\" = is-active ]; then exit 3; fi\nexit 0",
        );
        let error = activate_rootd(&inactive, "unit.service", 1).unwrap_err();
        assert!(error.contains("not active"), "{error}");
    }

    #[test]
    fn activation_reports_a_failed_enable_or_restart() {
        let dir = tempfile::tempdir().unwrap();
        let enable = fake_systemctl(
            dir.path(),
            "if [ \"$1\" = enable ]; then echo nope >&2; exit 1; fi\nexit 0",
        );
        let error = activate_rootd(&enable, "unit.service", 1).unwrap_err();
        assert!(error.contains("not enabled at boot"), "{error}");

        let restart = fake_systemctl(
            dir.path(),
            "if [ \"$1\" = restart ]; then echo nope >&2; exit 1; fi\nexit 0",
        );
        let error = activate_rootd(&restart, "unit.service", 1).unwrap_err();
        assert!(error.contains("restart failed"), "{error}");

        let missing = dir.path().join("missing-systemctl");
        let error = activate_rootd(&missing, "unit.service", 1).unwrap_err();
        assert!(error.contains("cannot run"), "{error}");
    }

    #[test]
    fn user_steps_name_the_unit_and_the_user() {
        assert_eq!(
            user_daemon_steps("alice"),
            [
                "systemctl --user enable --now bdroidd.service".to_owned(),
                "loginctl enable-linger alice".to_owned(),
            ]
        );
    }

    #[test]
    fn empty_host_gets_the_full_first_run_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(
            steps,
            [
                "bdroid runtime install ./runtime-bundle",
                "bdroid image download --android-version 13",
                "bdroid create android --runtime <runtime-id>",
                "bdroid image use android <image-id>",
                "bdroid start android",
                "bdroid session android",
            ]
        );
    }

    #[test]
    fn installed_runtime_and_image_are_not_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let runtime = write_runtime(&home);
        assert_eq!(runtime, "runtime-a");
        write_image(&home, "image-a");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(
            steps,
            [
                "bdroid create android --runtime runtime-a",
                "bdroid image use android image-a",
                "bdroid start android",
                "bdroid session android",
            ]
        );
    }

    #[test]
    fn an_existing_instance_only_needs_start_and_session() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write_instance(&home, "gaming");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(steps, ["bdroid start gaming", "bdroid session gaming"]);
        std::fs::create_dir_all(home.join("instances/broken")).unwrap();
        std::fs::write(
            home.join("instances/broken/instance.toml"),
            "schema_version = 1\n",
        )
        .unwrap();
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(steps, ["bdroid start gaming", "bdroid session gaming"]);
    }
}
