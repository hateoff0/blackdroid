// SPDX-License-Identifier: GPL-3.0-or-later
//! Lifecycle of the per-instance relative-pointer helper.
//!
//! The helper owns the shell-facing input socket and, on the first report, the
//! guest's native `wl_pointer_events` FIFO. Rootd starts it before the container
//! so the socket exists when the shell starts; the FIFO is opened after boot.
//! The helper survives a rootd restart, like the container and shell processes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bdroid_core::{pointer_socket_path, runtime_instance_dir};

const POINTER_BIN: &str = "/usr/bin/bdroid-pointer";

struct Paths {
    socket: PathBuf,
    lxc_config: PathBuf,
}
impl Paths {
    fn for_instance(home: &Path, name: &str) -> Self {
        let runtime = runtime_instance_dir(home, name);
        Self {
            socket: pointer_socket_path(name),
            lxc_config: runtime
                .join("lxc")
                .join(format!("waydroid-{name}"))
                .join("config"),
        }
    }
}

/// The live helper for this instance, if the pid file still names the right process.
/// A recycled pid must never turn into a kill of an unrelated root process.
fn helper_pid(paths: &Paths, name: &str) -> Option<u32> {
    let text = fs::read_to_string(paths.socket.with_extension("pid")).ok()?;
    let pid = text.trim().parse::<u32>().ok()?;
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = raw
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    is_pointer_process(&args, name).then_some(pid)
}

fn is_pointer_process(args: &[String], name: &str) -> bool {
    let binary = args.first().is_some_and(|arg| {
        Path::new(arg)
            .file_name()
            .is_some_and(|file| file == "bdroid-pointer")
    });
    let instance = args
        .windows(2)
        .any(|pair| pair[0] == "--instance" && pair[1] == name);
    binary && instance
}

pub(crate) fn start(home: &Path, name: &str, uid: u32) -> Result<(), String> {
    if !nix::unistd::Uid::effective().is_root() || !Path::new(POINTER_BIN).is_file() {
        return Ok(());
    }
    let paths = Paths::for_instance(home, name);
    if !paths.lxc_config.is_file() {
        return Ok(());
    }
    if helper_pid(&paths, name).is_some() && paths.socket.exists() {
        return Ok(());
    }
    stop(home, name);

    let log = home.join("logs").join(format!("{name}-pointer.log"));
    if let Some(parent) = log.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|error| format!("cannot open {}: {error}", log.display()))?;
    let mut child = Command::new("setsid")
        .arg(POINTER_BIN)
        .arg("--instance")
        .arg(name)
        .arg("--uid")
        .arg(uid.to_string())
        .arg("--socket")
        .arg(&paths.socket)
        .arg("--lxc-config")
        .arg(&paths.lxc_config)
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            out.try_clone().map_err(|error| error.to_string())?,
        ))
        .stderr(Stdio::from(out))
        .spawn()
        .map_err(|error| format!("cannot start {POINTER_BIN}: {error}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if paths.socket.exists() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "bdroid-pointer for {name} did not create {}",
        paths.socket.display()
    ))
}

pub(crate) fn stop(home: &Path, name: &str) {
    let paths = Paths::for_instance(home, name);
    let pid_path = paths.socket.with_extension("pid");
    if let Some(pid) = helper_pid(&paths, name) {
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status();
    }
    if Path::new(POINTER_BIN).is_file() {
        let _ = Command::new(POINTER_BIN)
            .arg("--instance")
            .arg(name)
            .arg("--uid")
            .arg("0")
            .arg("--socket")
            .arg(&paths.socket)
            .arg("--lxc-config")
            .arg(&paths.lxc_config)
            .arg("--cleanup")
            .status();
    } else {
        let _ = fs::remove_file(&paths.socket);
        let _ = fs::remove_file(&pid_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_stale_pid_is_not_mistaken_for_the_helper() {
        let helper = argv("/usr/bin/bdroid-pointer --instance shell1 --uid 1000");
        assert!(is_pointer_process(&helper, "shell1"));
        assert!(!is_pointer_process(&helper, "shell2"));
        assert!(!is_pointer_process(
            &argv("/usr/bin/other --instance shell1"),
            "shell1"
        ));
        assert!(!is_pointer_process(
            &argv("/usr/bin/bdroid-pointer-helper --instance shell1"),
            "shell1"
        ));
    }
}
