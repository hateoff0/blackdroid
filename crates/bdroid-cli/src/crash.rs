// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid crash`: the newest tombstone or crash-buffer block for an instance.

use bdroid_client::Client;
use bdroid_core::crash::{Tombstone, crash_block, parse_tombstone};
use bdroid_core::{InstanceName, user_home, valid_package, waydroid_tombstones_dir};
use serde_json::json;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

/// Tombstones can be hundreds of kilobytes of memory dump; the header is at
/// the top. Reading a bounded head keeps a corrupt file from eating memory.
const MAX_HEAD_BYTES: u64 = 64 * 1024;
/// The crash buffer is a ring; 200 lines cover several recent Java crashes.
const MAX_LOG_LINES: &str = "200";
const BLOCK_LINES: usize = 60;
const ADB_TIMEOUT_SECS: u64 = 5;

pub(crate) fn run(
    socket: &Path,
    name: &str,
    package: Option<&str>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let name = InstanceName::new(name).map_err(|e| crate::refused(e.to_string()))?;
    if let Some(package) = package
        && !valid_package(package)
    {
        return Err(crate::refused(format!("invalid package name: {package}")));
    }

    let dir = waydroid_tombstones_dir(&user_home(), name.as_str());
    if let Some(found) = find_tombstone(&dir, package)? {
        return report_tombstone(name.as_str(), found, json);
    }

    // Java crashes do not produce a native tombstone; ask the guest buffer.
    let guest = crash_from_guest(socket, name.as_str(), package);
    if !guest.block.is_empty() {
        return report_log(name.as_str(), &guest.block, json);
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": name.as_str(),
                "found": false,
                "guest_log_checked": guest.checked,
            }))?
        );
    } else {
        let filter = package.map(|p| format!(" ({p})")).unwrap_or_default();
        println!("no crash found for {}{filter}", name.as_str());
        if !guest.checked {
            println!(
                "note: the guest crash buffer was not available; only host tombstones were checked"
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

struct Found {
    path: PathBuf,
    text: String,
    tombstone: Tombstone,
}

fn find_tombstone(
    dir: &Path,
    package: Option<&str>,
) -> Result<Option<Found>, Box<dyn std::error::Error>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(crate::refused(format!(
                "cannot read {}: {error}",
                dir.display()
            )));
        }
    };
    let mut files: Vec<(PathBuf, SystemTime)> = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if !file_name.starts_with("tombstone_") || file_name.ends_with(".pb") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((path, modified));
    }
    // Newest first: the crash the user just saw should win over an old one.
    files.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    for (path, _) in files {
        let Some(text) = read_head(&path) else {
            continue;
        };
        let Some(tombstone) = parse_tombstone(&text) else {
            continue;
        };
        if let Some(package) = package
            && !tombstone.matches(package)
        {
            continue;
        }
        return Ok(Some(Found {
            path,
            text,
            tombstone,
        }));
    }
    Ok(None)
}

fn read_head(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_HEAD_BYTES).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn report_tombstone(
    name: &str,
    found: Found,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let Found {
        path,
        text,
        tombstone,
    } = found;
    let lines: Vec<&str> = text.lines().take(BLOCK_LINES).collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": name,
                "found": true,
                "source": "tombstone",
                "path": path,
                "timestamp": tombstone.timestamp,
                "package": tombstone.process,
                "cmdline": tombstone.cmdline,
                "pid": tombstone.pid,
                "signal": tombstone.signal,
                "cause": tombstone.cause,
                "top_frame": tombstone.top_frame,
                "lines": lines,
            }))?
        );
    } else {
        println!("source:   tombstone");
        println!("path:     {}", path.display());
        if let Some(value) = &tombstone.timestamp {
            println!("time:     {value}");
        }
        println!("package:  {}", tombstone.process);
        if let Some(pid) = tombstone.pid {
            println!("pid:      {pid}");
        }
        if let Some(value) = &tombstone.signal {
            println!("signal:   {value}");
        }
        if let Some(value) = &tombstone.cause {
            println!("cause:    {value}");
        }
        if let Some(value) = &tombstone.top_frame {
            println!("top:      {value}");
        }
        println!();
        for line in lines {
            println!("{line}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn report_log(
    name: &str,
    block: &[String],
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": name,
                "found": true,
                "source": "logcat-crash",
                "lines": block,
            }))?
        );
    } else {
        println!("source:   logcat -b crash (no tombstone)");
        for line in block {
            println!("{line}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

struct GuestCrash {
    block: Vec<String>,
    /// The buffer was read successfully, even if it held no crash.
    checked: bool,
}

fn crash_from_guest(socket: &Path, name: &str, package: Option<&str>) -> GuestCrash {
    let Ok(mut client) = Client::connect(socket) else {
        return GuestCrash {
            block: Vec::new(),
            checked: false,
        };
    };
    let args = vec![
        "logcat".to_owned(),
        "-b".to_owned(),
        "crash".to_owned(),
        "-d".to_owned(),
        "-t".to_owned(),
        MAX_LOG_LINES.to_owned(),
    ];
    let Ok(output) = client.adb_shell_with_timeout(name, args, ADB_TIMEOUT_SECS) else {
        return GuestCrash {
            block: Vec::new(),
            checked: false,
        };
    };
    if output.timed_out || output.exit_code != 0 {
        return GuestCrash {
            block: Vec::new(),
            checked: false,
        };
    }
    GuestCrash {
        block: crash_block(&output.output, package).unwrap_or_default(),
        checked: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fixture(package: &str) -> String {
        format!(
            "*** *** *** *** *** *** *** *** *** *** *** *** *** *** *** ***\n\
             Timestamp: 2026-12-02 10:00:00.000000000+0000\n\
             Cmdline: {package}\n\
             pid: 42, tid: 43, name: RenderThread  >>> {package} <<<\n\
             signal 11 (SIGSEGV), code 1 (SEGV_MAPERR), fault addr --------\n\
             Cause: null pointer dereference\n\
             backtrace:\n\
                   #00 pc 0000000000012345  /system/lib64/libc.so (abort+1)\n"
        )
    }

    fn write_at(path: &Path, text: &str, age: Duration) {
        fs::write(path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_times(
            std::fs::FileTimes::new().set_modified(SystemTime::now().checked_sub(age).unwrap()),
        )
        .unwrap();
    }

    #[test]
    fn newest_matching_tombstone_wins() {
        let dir = tempfile::tempdir().unwrap();
        write_at(
            &dir.path().join("tombstone_01"),
            &fixture("com.example.old"),
            Duration::from_secs(3600),
        );
        write_at(
            &dir.path().join("tombstone_02"),
            &fixture("com.example.game"),
            Duration::from_secs(60),
        );
        fs::write(dir.path().join("tombstone_02.pb"), "protobuf").unwrap();

        let found = find_tombstone(dir.path(), Some("com.example.game"))
            .unwrap()
            .unwrap();
        assert_eq!(found.tombstone.process, "com.example.game");
        assert!(found.path.ends_with("tombstone_02"));

        let newest = find_tombstone(dir.path(), None).unwrap().unwrap();
        assert_eq!(newest.tombstone.process, "com.example.game");
        assert!(
            find_tombstone(dir.path(), Some("com.example.absent"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn missing_directory_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            find_tombstone(&dir.path().join("absent"), None)
                .unwrap()
                .is_none()
        );
    }
}
