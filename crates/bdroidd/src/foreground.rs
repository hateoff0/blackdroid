// SPDX-License-Identifier: GPL-3.0-or-later
//! Foreground Android package detection for per-app keymap profiles.
//!
//! The shell owns host input and has no ADB connection. The daemon already owns the
//! per-instance ADB server, so it polls the resumed activity and publishes the package
//! name in a small runtime file. The shell watches that file and selects
//! `keymaps/<instance>/<package>.json`, falling back to the instance profile.

use bdroid_core::valid_package;
use bdroid_proto::RpcError;
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::server::Server;

const POLL: Duration = Duration::from_secs(2);
const STOP_SLICE: Duration = Duration::from_millis(100);
/// Do not switch to the instance fallback on a single transient ADB hiccup.
const ERROR_LIMIT: u32 = 2;
const ADB_TIMEOUT_SECS: u64 = 5;

impl Server {
    /// Runtime file the shell watches; an empty file means "use the instance profile".
    pub(crate) fn foreground_path(&self, name: &str) -> PathBuf {
        self.shell_runtime
            .join("bdroid-shells")
            .join(format!("{name}.foreground"))
    }

    /// Start the monitor when both the shell and the instance ADB server are up.
    pub(crate) fn start_foreground_monitor(&self, name: &str) {
        if self.adb_port(name).is_err() || !self.shell_running(name) {
            return;
        }
        let Ok(mut monitors) = self.foreground_monitors.lock() else {
            return;
        };
        if monitors.contains_key(name) {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        monitors.insert(name.to_owned(), Arc::clone(&stop));
        drop(monitors);
        // Re-check after publishing the stop flag: a concurrent shell/ADB stop may
        // have run while this call waited for the registry lock.
        if self.adb_port(name).is_err() || !self.shell_running(name) {
            self.stop_foreground_monitor(name);
            return;
        }
        let server = self.clone();
        let name = name.to_owned();
        let label = name.clone();
        if let Err(error) = thread::Builder::new()
            .name("bdroid-foreground".to_owned())
            .spawn(move || server.monitor_foreground(&name, &stop))
        {
            eprintln!("bdroidd: cannot start the foreground monitor for {label}: {error}");
            self.stop_foreground_monitor(&label);
        }
    }

    pub(crate) fn stop_foreground_monitor(&self, name: &str) {
        if let Ok(mut monitors) = self.foreground_monitors.lock()
            && let Some(stop) = monitors.remove(name)
        {
            stop.store(true, Ordering::Relaxed);
        }
        let _ = fs::remove_file(self.foreground_path(name));
    }

    fn shell_running(&self, name: &str) -> bool {
        self.shells
            .lock()
            .is_ok_and(|shells| shells.contains_key(name))
    }

    fn monitor_foreground(&self, name: &str, stop: &AtomicBool) {
        let mut last: Option<String> = None;
        let mut errors = 0u32;
        while !stop.load(Ordering::Relaxed) {
            match self.foreground_package(name) {
                Ok(Some(package)) if valid_package(&package) => {
                    errors = 0;
                    if last.as_deref() != Some(package.as_str()) && !stop.load(Ordering::Relaxed) {
                        if let Err(error) = self.write_foreground(name, Some(&package)) {
                            eprintln!("bdroidd: foreground for {name}: {error}");
                        } else {
                            last = Some(package);
                        }
                    }
                }
                Ok(_) => {
                    errors = 0;
                    if last.take().is_some() {
                        let _ = self.write_foreground(name, None);
                    }
                }
                Err(error) => {
                    errors += 1;
                    if errors == ERROR_LIMIT {
                        eprintln!("bdroidd: foreground for {name}: {error:?}");
                    }
                    if errors >= ERROR_LIMIT && last.take().is_some() {
                        let _ = self.write_foreground(name, None);
                    }
                }
            }
            for _ in 0..POLL.as_millis() / STOP_SLICE.as_millis() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(STOP_SLICE);
            }
        }
    }

    fn write_foreground(&self, name: &str, package: Option<&str>) -> std::io::Result<()> {
        let path = self.foreground_path(name);
        if let Some(parent) = path.parent() {
            bdroid_core::ensure_private_dir(parent)?;
        }
        let temporary = path.with_extension("foreground.tmp");
        let text = package
            .map(|package| format!("{package}\n"))
            .unwrap_or_default();
        fs::write(&temporary, text)?;
        fs::rename(&temporary, &path)
    }

    fn foreground_package(&self, name: &str) -> Result<Option<String>, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let serial = format!("{ip}:5555");
        let activity = self.adb_output(
            port,
            &["shell", "dumpsys", "activity", "activities"],
            Some(&serial),
            ADB_TIMEOUT_SECS,
        );
        if let Ok(output) = activity
            && let Some(package) = parse_foreground(&output)
        {
            return Ok(Some(package));
        }
        let window = self.adb_output(
            port,
            &["shell", "dumpsys", "window"],
            Some(&serial),
            ADB_TIMEOUT_SECS,
        )?;
        Ok(parse_foreground(&window))
    }
}

/// Extract the package from `dumpsys activity activities` or `dumpsys window`.
///
/// The resumed activity wins over the focused window: a notification shade or a
/// system dialog can hold focus while the game is still the resumed activity.
fn parse_foreground(output: &str) -> Option<String> {
    const KEYS: [&str; 4] = [
        "topResumedActivity=",
        "mResumedActivity:",
        "mFocusedApp=",
        "mCurrentFocus=",
    ];
    for key in KEYS {
        for line in output.lines() {
            let Some(rest) = line.trim_start().strip_prefix(key) else {
                continue;
            };
            if let Some(package) = component_package(rest) {
                return Some(package);
            }
        }
    }
    None
}

fn component_package(text: &str) -> Option<String> {
    let token = text.split_whitespace().find(|token| token.contains('/'))?;
    let package = token.split('/').next()?;
    valid_package(package).then(|| package.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_top_resumed_activity() {
        let output =
            "  topResumedActivity=ActivityRecord{1a2b u0 com.example.game/.MainActivity t42}\n";
        assert_eq!(
            parse_foreground(output).as_deref(),
            Some("com.example.game")
        );
    }

    #[test]
    fn reads_older_resumed_activity_lines() {
        let output =
            "  mResumedActivity: ActivityRecord{1a2b u0 com.example.game/.MainActivity t42}\n";
        assert_eq!(
            parse_foreground(output).as_deref(),
            Some("com.example.game")
        );
    }

    #[test]
    fn reads_the_focused_window_and_focused_app() {
        let window =
            "  mCurrentFocus=Window{1a2b u0 com.example.game/com.example.game.MainActivity}\n";
        assert_eq!(
            parse_foreground(window).as_deref(),
            Some("com.example.game")
        );
        let app = "  mFocusedApp=ActivityRecord{1a2b u0 com.example.game/.MainActivity t42}\n";
        assert_eq!(parse_foreground(app).as_deref(), Some("com.example.game"));
    }

    #[test]
    fn resumed_activity_wins_over_the_focused_window() {
        let output = concat!(
            "  mCurrentFocus=Window{1a2b u0 com.android.systemui/",
            "com.android.systemui.statusbar.phone.StatusBar}\n",
            "  topResumedActivity=ActivityRecord{1a2b u0 com.example.game/.MainActivity t42}\n",
        );
        assert_eq!(
            parse_foreground(output).as_deref(),
            Some("com.example.game")
        );
    }

    #[test]
    fn ignores_null_and_malformed_focus() {
        assert_eq!(parse_foreground("  mCurrentFocus=null\n"), None);
        assert_eq!(
            parse_foreground("  mCurrentFocus=Window{1a2b u0 ../escape/.Main}\n"),
            None
        );
        assert_eq!(
            parse_foreground("  mCurrentFocus=Window{1a2b u0 com.example.game}\n"),
            None
        );
        assert_eq!(parse_foreground(""), None);
    }

    #[test]
    fn accepts_system_packages() {
        let output = "  mFocusedApp=ActivityRecord{1a2b u0 android/.Main t1}\n";
        assert_eq!(parse_foreground(output).as_deref(), Some("android"));
    }
}
