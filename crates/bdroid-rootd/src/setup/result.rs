// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run result: unit activation and the exact commands that follow setup.
//!
//! Setup provisions the host and, when the CLI asks for it, a runtime. Images and instances
//! stay explicit steps; [`bdroid_core::next_steps`] names them.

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
}
