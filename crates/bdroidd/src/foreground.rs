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

    /// Runtime flag: Android has an editor focused, so key bindings must pause.
    pub(crate) fn ime_path(&self, name: &str) -> PathBuf {
        self.shell_runtime
            .join("bdroid-shells")
            .join(format!("{name}.ime"))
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
        let _ = fs::remove_file(self.ime_path(name));
    }

    fn shell_running(&self, name: &str) -> bool {
        self.shells
            .lock()
            .is_ok_and(|shells| shells.contains_key(name))
    }

    fn monitor_foreground(&self, name: &str, stop: &AtomicBool) {
        let mut last: Option<String> = None;
        let mut last_ime = false;
        let mut errors = 0u32;
        while !stop.load(Ordering::Relaxed) {
            match self.foreground_state(name) {
                Ok(state) => {
                    errors = 0;
                    let ForegroundState { package, ime } = state;
                    match package.filter(|package| valid_package(package)) {
                        Some(package) => {
                            if last.as_deref() != Some(package.as_str())
                                && !stop.load(Ordering::Relaxed)
                            {
                                if let Err(error) = self.write_foreground(name, Some(&package)) {
                                    eprintln!("bdroidd: foreground for {name}: {error}");
                                } else {
                                    last = Some(package);
                                }
                            }
                        }
                        None => {
                            if last.take().is_some() {
                                let _ = self.write_foreground(name, None);
                            }
                        }
                    }
                    let ime = last.is_some() && ime;
                    if last_ime != ime {
                        if let Err(error) = self.write_ime(name, ime) {
                            eprintln!("bdroidd: IME state for {name}: {error}");
                        } else {
                            last_ime = ime;
                        }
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
                    if errors >= ERROR_LIMIT && last_ime {
                        let _ = self.write_ime(name, false);
                        last_ime = false;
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

    fn write_ime(&self, name: &str, active: bool) -> std::io::Result<()> {
        let path = self.ime_path(name);
        if let Some(parent) = path.parent() {
            bdroid_core::ensure_private_dir(parent)?;
        }
        let temporary = path.with_extension("ime.tmp");
        fs::write(&temporary, if active { "1\n" } else { "" })?;
        fs::rename(&temporary, &path)
    }

    fn foreground_state(&self, name: &str) -> Result<ForegroundState, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let serial = format!("{ip}:5555");
        let activity = self.adb_output(
            port,
            &["shell", "dumpsys", "activity", "activities"],
            Some(&serial),
            ADB_TIMEOUT_SECS,
        );
        let package = match activity {
            Ok(output) => parse_foreground(&output),
            Err(_) => None,
        };
        let package = match package {
            Some(package) => Some(package),
            None => {
                let window = self.adb_output(
                    port,
                    &["shell", "dumpsys", "window"],
                    Some(&serial),
                    ADB_TIMEOUT_SECS,
                )?;
                parse_foreground(&window)
            }
        };
        // An editor needs the physical keyboard. `mInputStarted` alone can outlive
        // the connection, so require a focused window too.
        let ime = package.is_some()
            && self
                .adb_output(
                    port,
                    &["shell", "dumpsys", "input_method"],
                    Some(&serial),
                    ADB_TIMEOUT_SECS,
                )
                .is_ok_and(|output| parse_ime(&output));
        Ok(ForegroundState { package, ime })
    }
}

struct ForegroundState {
    package: Option<String>,
    ime: bool,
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

/// True when Android has an editor focused for the physical keyboard.
///
/// `mInputStarted` is true for the home screen too, so the served input
/// connection is the proof that a text editor actually owns the keyboard.
fn parse_ime(output: &str) -> bool {
    let mut started = false;
    let mut focused = false;
    let mut connection = false;
    for line in output.lines() {
        let line = line.trim_start();
        if let Some(value) = line.strip_prefix("mInputStarted=") {
            // Android prints three flags on this line:
            // `mInputStarted=true mInputViewStarted=true mCandidatesViewStarted=false`.
            started = value.split_whitespace().next() == Some("true");
        } else if let Some(value) = line.strip_prefix("mCurFocusedWindow=") {
            let value = value.trim();
            focused = !value.is_empty() && value != "null";
        } else if let Some(value) = line.strip_prefix("mServedInputConnection=") {
            let value = value.trim();
            connection = !value.is_empty() && value != "null";
        }
    }
    started && focused && connection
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

    #[test]
    fn detects_a_focused_editor() {
        // Android 13 prints the three flags on one line.
        let output = concat!(
            "  mInputShown=true\n",
            "  mCurFocusedWindow=android.os.BinderProxy@54fe8aa softInputMode=",
            "STATE_UNSPECIFIED|ADJUST_PAN|IS_FORWARD_NAVIGATION client=ClientState{abd7274}\n",
            "  mServedInputConnection=RemoteInputConnectionImpl{connection=",
            "com.android.internal.inputmethod.EditableInputConnection@4d4328c finished=false ",
            "mServedView=android.widget.SearchView$SearchAutoComplete{1088dd7}}\n",
            "  mInputStarted=true mInputViewStarted=true mCandidatesViewStarted=false\n",
        );
        assert!(parse_ime(output));
    }

    #[test]
    fn ignores_the_home_screen_started_input_without_a_connection() {
        let output = concat!(
            "  mCurFocusedWindow=android.os.BinderProxy@602d18d softInputMode=STATE_UNSPECIFIED\n",
            "  mInputShown=false\n",
            "  mServedInputConnection=null\n",
            "  mInputStarted=true\n",
        );
        assert!(!parse_ime(output));
    }

    #[test]
    fn ignores_a_started_flag_without_a_focused_window() {
        let output = concat!(
            "  mInputStarted=true\n",
            "  mCurFocusedWindow=null\n",
            "  mServedInputConnection=RemoteInputConnectionImpl{connection=editor}\n",
        );
        assert!(!parse_ime(output));
    }

    #[test]
    fn ignores_a_focused_window_without_a_started_input() {
        let output = concat!(
            "  mInputStarted=false\n",
            "  mCurFocusedWindow=Window{1a2b u0 com.example.game/",
            "com.example.game.MainActivity}\n",
            "  mServedInputConnection=RemoteInputConnectionImpl{connection=editor}\n",
        );
        assert!(!parse_ime(output));
    }

    #[test]
    fn ignores_a_focused_window_without_a_connection() {
        let output = concat!(
            "  mInputStarted=true\n",
            "  mCurFocusedWindow=Window{1a2b u0 com.example.game/",
            "com.example.game.MainActivity}\n",
            "  mServedInputConnection=null\n",
        );
        assert!(!parse_ime(output));
    }

    #[test]
    fn the_last_focus_line_wins() {
        let output = concat!(
            "  mInputStarted=true\n",
            "  mServedInputConnection=RemoteInputConnectionImpl{connection=editor}\n",
            "  mCurFocusedWindow=Window{1a2b u0 com.example.game/MainActivity}\n",
            "  mCurFocusedWindow=null\n",
        );
        assert!(!parse_ime(output));
    }

    #[test]
    fn an_empty_ime_dump_is_not_editing() {
        assert!(!parse_ime(""));
    }
}
