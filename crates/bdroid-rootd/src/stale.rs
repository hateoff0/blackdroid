// SPDX-License-Identifier: GPL-3.0-or-later
//! Stale process cleanup for a named instance.

use crate::server::RootdServer;
use std::fs;
use std::process::Command;

/// Which processes a caller may signal for an instance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StaleMode {
    /// A start never signals a process that still owns the bus name: that is the live
    /// supervisor, and killing it is how a healthy instance used to lose its guest.
    Start,
    /// A stop leaves the live supervisor alone too; `container stop` asks it to stop the
    /// container through the runtime's own path. A session left by a crash is signalled.
    Stop,
    /// A delete removes the instance tree and its binderfs, so its supervisor must exit as
    /// well; otherwise a recreate reuses a process whose prepared drivers point at the old
    /// mount. The caller stops the container before this mode is used.
    Delete,
}

/// Decide whether a discovered process is a stale one that may be signalled.
///
/// A process that still owns `id.waydro.Container-<name>` is the live supervisor, not a
/// stale leftover, unless the caller is deleting the instance. An unreadable bus is treated
/// as owned for the same reason. The session does not hold that name, so a stop or delete
/// still signals it.
fn stale_process(args: &[String], name: &str, mode: StaleMode, bus_owned: Option<bool>) -> bool {
    if !args.iter().any(|arg| arg.contains("waydroid")) {
        return false;
    }
    let named = args
        .windows(2)
        .any(|pair| (pair[0] == "-n" || pair[0] == "--name") && pair[1] == name);
    if !named {
        return false;
    }
    if args.iter().any(|arg| arg == "container") {
        return mode == StaleMode::Delete || bus_owned == Some(false);
    }
    mode != StaleMode::Start && args.iter().any(|arg| arg == "session")
}

/// Signal the processes of `name` that the mode allows.
pub(crate) fn kill_stale(server: &RootdServer, name: &str, mode: StaleMode) {
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    let bus = format!("id.waydro.Container-{name}");
    let bus_owned = crate::lifecycle::bus_owned(&bus);
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let Ok(raw) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let args: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();
        if !stale_process(&args, name, mode, bus_owned) {
            continue;
        }
        server.log("process.stale", &format!("pid={pid} args={args:?}"));
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_stale_process_is_signalled_only_without_a_live_owner() {
        let container = argv("waydroid -n gaming container start");
        assert!(stale_process(
            &container,
            "gaming",
            StaleMode::Start,
            Some(false)
        ));
        assert!(!stale_process(
            &container,
            "gaming",
            StaleMode::Start,
            Some(true)
        ));
        assert!(!stale_process(&container, "gaming", StaleMode::Start, None));
        assert!(!stale_process(
            &container,
            "gaming",
            StaleMode::Stop,
            Some(true)
        ));
        assert!(stale_process(
            &container,
            "gaming",
            StaleMode::Delete,
            Some(true)
        ));
        assert!(!stale_process(
            &container,
            "work",
            StaleMode::Start,
            Some(false)
        ));
        assert!(!stale_process(
            &argv("python3 /usr/bin/unrelated -n gaming"),
            "gaming",
            StaleMode::Start,
            Some(false)
        ));

        let session = argv("waydroid --name gaming session start");
        assert!(stale_process(
            &session,
            "gaming",
            StaleMode::Stop,
            Some(true)
        ));
        assert!(stale_process(
            &session,
            "gaming",
            StaleMode::Delete,
            Some(true)
        ));
        assert!(!stale_process(
            &session,
            "gaming",
            StaleMode::Start,
            Some(false)
        ));
    }
}
