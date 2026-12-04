// SPDX-License-Identifier: GPL-3.0-or-later
//! Launcher bridge: one generic RPC command over the typed `bdroid-client`.
//! Every daemon method is reachable; the Vue side casts results to the generated
//! bindings, so the protocol has one source of truth.

use bdroid_client::Client;
use serde_json::Value;

mod autostart;
mod tray;

/// Run one daemon request on a worker thread. Tauri's sync commands run on the
/// main thread; the daemon may take up to its 900 s timeout.
#[tauri::command(async)]
fn rpc(method: String, params: Option<Value>) -> Result<Value, String> {
    let path = bdroid_core::socket_path();
    let mut client = Client::connect(&path).map_err(|error| error.to_string())?;
    client
        .request(&method, params)
        .map_err(|error| error.to_string())
}

/// Collects a bug report bundle with the CLI straight into Downloads; the stamp keeps the
/// directory unique, which is what the CLI's no-clobber guard needs.
#[tauri::command(async)]
fn bugreport(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let dir = app
        .path()
        .download_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let out = dir.join(format!("bdroid-bugreport-{stamp}"));
    let output = std::process::Command::new("bdroid")
        .args(["bugreport", "--out", &out.display().to_string()])
        .output()
        .map_err(|error| format!("cannot run bdroid bugreport: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(out.display().to_string())
}

/// Installed runtimes and images live under root-owned `/var/lib/bdroid`, so the
/// launcher removes them through the CLI, which elevates with pkexec.
#[tauri::command(async)]
fn remove_artifact(kind: String, id: String) -> Result<(), String> {
    if !matches!(kind.as_str(), "runtime" | "image") {
        return Err(format!("unknown artifact kind {kind:?}"));
    }
    if id.is_empty() || id.starts_with('-') {
        return Err(format!("invalid artifact id {id:?}"));
    }
    let output = std::process::Command::new("bdroid")
        .args(["--json", &kind, "remove", &id])
        .output()
        .map_err(|error| format!("cannot run bdroid {kind} remove: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr.trim();
    if !message.is_empty() {
        return Err(message.to_owned());
    }
    // `--json` failures print `{"message": ...}` on stdout.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(stdout.trim()).unwrap_or(Value::Null);
    Err(value["message"]
        .as_str()
        .unwrap_or("the artifact could not be removed")
        .to_owned())
}

/// The privileged launcher actions, as exact CLI argv. A whitelist, not a shell:
/// the webview cannot add flags or target another command.
fn host_action_args<'a>(
    action: &str,
    value: Option<&'a str>,
    native_gl: Option<&'a str>,
) -> Result<Vec<&'a str>, String> {
    match (action, value) {
        ("gpu-switch", Some(mode @ ("nvidia-prolapse" | "glibc-shim"))) => {
            let mut args = vec!["gpu", "switch", mode];
            match native_gl {
                Some(gl @ ("on" | "off")) => {
                    args.push("--native-gl");
                    args.push(gl);
                }
                None => {}
                Some(gl) => return Err(format!("invalid native GL value {gl:?}")),
            }
            args.push("--yes");
            Ok(args)
        }
        ("gpu-switch", Some("venus")) if native_gl.is_none() => {
            Ok(vec!["gpu", "switch", "venus", "--yes"])
        }
        ("uninstall-launcher", None) if native_gl.is_none() => Ok(vec!["uninstall", "--launcher"]),
        ("uninstall-keep-data", None) if native_gl.is_none() => {
            Ok(vec!["uninstall", "--keep-data"])
        }
        ("uninstall-all", None) if native_gl.is_none() => Ok(vec!["uninstall", "--purge", "--yes"]),
        _ => Err(format!("unknown host action {action:?}")),
    }
}

/// Run one privileged action through the CLI, which elevates with pkexec.
#[tauri::command(async)]
fn host_action(
    action: String,
    value: Option<String>,
    native_gl: Option<String>,
) -> Result<(), String> {
    let args = host_action_args(&action, value.as_deref(), native_gl.as_deref())?;
    let output = std::process::Command::new("bdroid")
        .args(&args)
        .output()
        .map_err(|error| format!("cannot run bdroid: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr.trim();
    if !message.is_empty() {
        Err(message.to_owned())
    } else if !stdout.trim().is_empty() {
        Err(stdout.trim().to_owned())
    } else {
        // A canceled pkexec prompt writes nothing; keep the toast readable.
        Err(format!(
            "bdroid {} exited {}",
            args.join(" "),
            output.status
        ))
    }
}

/// Temporary doctor bridge: the daemon has no doctor RPC yet, so the launcher runs
/// the CLI and reads its JSON. Remove when `doctor` becomes a daemon method.
#[tauri::command(async)]
fn doctor() -> Result<Value, String> {
    let output = std::process::Command::new("bdroid")
        .args(["doctor", "--json"])
        .output()
        .map_err(|error| format!("cannot run bdroid doctor: {error}"))?;
    // The CLI exits with 1 when a check fails but still prints the report.
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cannot parse bdroid doctor: {error}"))
}

/// Read-only catalog check. The daemon has no update RPC yet, so reuse the CLI's
/// version comparison; a catalog error still returns the report with its warnings.
#[tauri::command(async)]
fn check_updates(refresh: bool) -> Result<Value, String> {
    let mut command = std::process::Command::new("bdroid");
    command.args(["--json", "update", "check"]);
    if refresh {
        command.arg("--refresh");
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run bdroid update check: {error}"))?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        if stderr.is_empty() {
            format!("cannot parse bdroid update check: {error}")
        } else {
            format!("cannot parse bdroid update check: {error}: {stderr}")
        }
    })?;
    if value.get("runtimes").is_none() || value.get("images").is_none() {
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("bdroid update check did not return a report");
        return Err(message.to_owned());
    }
    Ok(value)
}

/// Window geometry survives in a file because Wayland refuses any resize of a
/// mapped window: the saved size must be applied when the window is created.
fn window_state_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("window.json"))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn window_state_save(app: tauri::AppHandle, state: Value) -> Result<(), String> {
    let path = window_state_path(&app)?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, state.to_string()).map_err(|error| error.to_string())
}

#[tauri::command]
fn window_state_reset(app: tauri::AppHandle) -> Result<(), String> {
    let path = window_state_path(&app)?;
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Stages an uploaded file (APK, or anything for adb push) in the temp dir;
/// the webview file picker cannot expose real paths, so bytes travel through here.
#[tauri::command]
fn save_upload_b64(name: String, data: String) -> Result<String, String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if name.is_empty() || name.contains('/') || name.contains("\\") || name.contains("..") {
        return Err("only plain file names are accepted".to_owned());
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|error| format!("bad upload payload: {error}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let path = std::env::temp_dir().join(format!("bdroid-upload-{stamp}-{name}"));
    std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Moves a file the daemon just pulled out of the guest into the user's
/// Downloads directory; returns the final path for the toast.
#[tauri::command]
fn save_pulled(app: tauri::AppHandle, path: String, name: String) -> Result<String, String> {
    use tauri::Manager;
    let file = std::path::Path::new(&name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "bad file name".to_owned())?;
    let dir = app
        .path()
        .download_dir()
        .map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let mut dest = dir.join(file);
    if dest.exists() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        dest = dir.join(format!("{stamp}-{file}"));
    }
    if std::fs::rename(&path, &dest).is_err() {
        std::fs::copy(&path, &dest).map_err(|error| error.to_string())?;
        let _ = std::fs::remove_file(&path);
    }
    Ok(dest.display().to_string())
}

// Per-instance keymaps live in ~/.config/bdroid/keymaps and are edited here
// directly; the running shell reloads its profile file when it changes.

/// One row of the launcher's keymap card: the instance default plus one entry
/// per app overlay. A profile that cannot be parsed still shows, with the parse
/// failure as its only warning, so one broken file cannot hide the others.
#[derive(serde::Serialize)]
struct KeymapProfileSummary {
    /// `None` is the instance default profile.
    package: Option<String>,
    mappings: usize,
    warnings: Vec<String>,
    mouse_as_touch: bool,
}

fn keymap_file(name: &str, package: Option<&str>) -> Result<std::path::PathBuf, String> {
    let name = bdroid_core::InstanceName::new(name).map_err(|error| error.to_string())?;
    match package {
        None => Ok(bdroid_core::keymap_path(name.as_str())),
        Some(package) => bdroid_core::keymap_package_path(name.as_str(), package)
            .ok_or_else(|| format!("invalid package name: {package}")),
    }
}

fn keymap_summary(path: &std::path::Path, package: Option<String>) -> KeymapProfileSummary {
    match bdroid_core::keymap::KeymapProfile::load(path) {
        Ok(profile) => KeymapProfileSummary {
            package,
            mappings: profile.mappings.len(),
            warnings: profile
                .diagnostics()
                .iter()
                .map(ToString::to_string)
                .collect(),
            mouse_as_touch: profile.mouse_as_touch,
        },
        Err(error) => KeymapProfileSummary {
            package,
            mappings: 0,
            warnings: vec![error.to_string()],
            mouse_as_touch: false,
        },
    }
}

fn keymap_write(
    path: &std::path::Path,
    profile: &bdroid_core::keymap::KeymapProfile,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut text = serde_json::to_string_pretty(profile).map_err(|error| error.to_string())?;
    text.push('\n');
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, path).map_err(|error| error.to_string())
}

/// The default profile first, then app overlays sorted by package.
#[tauri::command(async)]
fn keymap_list(name: String) -> Result<Vec<KeymapProfileSummary>, String> {
    let default = keymap_file(&name, None)?;
    let mut profiles = Vec::new();
    if default.is_file() {
        profiles.push(keymap_summary(&default, None));
    }
    let overlays = default
        .parent()
        .zip(default.file_stem())
        .map(|(dir, stem)| dir.join(stem))
        .ok_or_else(|| "keymap path has no parent".to_owned())?;
    if overlays.is_dir() {
        let mut files: Vec<_> = std::fs::read_dir(&overlays)
            .map_err(|error| error.to_string())?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        files.sort();
        for file in files {
            let package = file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_owned);
            profiles.push(keymap_summary(&file, package));
        }
    }
    Ok(profiles)
}

/// Creates the default profile unless it already exists (same defaults as
/// `bdroid keymap init`).
#[tauri::command]
fn keymap_init(name: String, package: Option<String>) -> Result<(), String> {
    let path = keymap_file(&name, package.as_deref())?;
    if path.exists() {
        return Err("profile already exists".to_owned());
    }
    keymap_write(&path, &bdroid_core::keymap::KeymapProfile::empty(1280, 720))
}

/// Validates and installs a staged profile file as the default or an overlay,
/// replacing what was there.
#[tauri::command]
fn keymap_import(
    name: String,
    package: Option<String>,
    path: String,
) -> Result<KeymapProfileSummary, String> {
    let profile = bdroid_core::keymap::KeymapProfile::load(std::path::Path::new(&path))
        .map_err(|error| format!("not a valid keymap profile: {error}"))?;
    let target = keymap_file(&name, package.as_deref())?;
    keymap_write(&target, &profile)?;
    Ok(keymap_summary(&target, package))
}

#[tauri::command]
fn keymap_set_mouse_as_touch(
    name: String,
    package: Option<String>,
    on: bool,
) -> Result<(), String> {
    let path = keymap_file(&name, package.as_deref())?;
    let mut profile =
        bdroid_core::keymap::KeymapProfile::load(&path).map_err(|error| error.to_string())?;
    profile.mouse_as_touch = on;
    keymap_write(&path, &profile)
}

#[tauri::command]
fn keymap_delete(name: String, package: Option<String>) -> Result<(), String> {
    let path = keymap_file(&name, package.as_deref())?;
    if path.is_file() {
        std::fs::remove_file(&path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The shared UI language: `language` is the `user.language` value, `resolved`
/// is what the shell and the launcher actually draw. One resolver, in `bdroid-core`.
#[tauri::command(async)]
fn language() -> Result<(String, String), String> {
    let config = bdroid_core::load_user_config(&bdroid_core::config_path())
        .map_err(|error| error.to_string())?;
    Ok((
        config.language.as_str().to_owned(),
        config.language.resolved().as_str().to_owned(),
    ))
}

/// Typed global settings registry, via the CLI until a daemon RPC lands.
#[tauri::command]
fn config_list() -> Result<Value, String> {
    let output = std::process::Command::new("bdroid")
        .args(["config", "list", "--json"])
        .output()
        .map_err(|error| format!("cannot run bdroid config: {error}"))?;
    serde_json::from_slice(&output.stdout)
        .map_err(|_| String::from("cannot parse bdroid config list"))
}

#[tauri::command]
fn config_set(key: String, value: String) -> Result<Value, String> {
    let output = std::process::Command::new("bdroid")
        .args(["config", "set", &key, &value, "--json"])
        .output()
        .map_err(|error| format!("cannot run bdroid config: {error}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if text.is_empty() {
            format!("bdroid config set failed: {}", output.status)
        } else {
            text
        });
    }
    Ok(serde_json::from_slice(&output.stdout).unwrap_or(Value::Null))
}

#[tauri::command]
fn config_unset(key: String) -> Result<Value, String> {
    let output = std::process::Command::new("bdroid")
        .args(["config", "unset", &key, "--json"])
        .output()
        .map_err(|error| format!("cannot run bdroid config: {error}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if text.is_empty() {
            format!("bdroid config unset failed: {}", output.status)
        } else {
            text
        });
    }
    Ok(serde_json::from_slice(&output.stdout).unwrap_or(Value::Null))
}

/// Read a file as base64 and delete it. Used to hand the guest screenshot,
/// which the daemon writes to a host path, to the webview without a file dialog.
#[tauri::command]
fn read_file_b64(path: String) -> Result<String, String> {
    use base64::Engine as _;
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(&path);
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Forward daemon events to the webview. The thread reconnects when the daemon
/// restarts and tells the launcher to fall back to polling while it is down.
#[tauri::command]
fn subscribe(events: tauri::ipc::Channel<Value>) {
    std::thread::spawn(move || {
        let mut delay = std::time::Duration::from_secs(1);
        loop {
            let path = bdroid_core::socket_path();
            let connected = Client::connect(&path).and_then(|client| client.subscribe());
            let mut subscription = match connected {
                Ok(subscription) => subscription,
                Err(_) => {
                    let _ = events.send(serde_json::json!({ "kind": "disconnected" }));
                    std::thread::sleep(delay);
                    delay = std::time::Duration::from_secs(5);
                    continue;
                }
            };
            let _ = events.send(serde_json::json!({ "kind": "subscribed" }));
            loop {
                match subscription.next_event() {
                    Ok(Some(event)) => match serde_json::to_value(event) {
                        Ok(value) => {
                            if events.send(value).is_err() {
                                return;
                            }
                        }
                        Err(_) => continue,
                    },
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
            let _ = events.send(serde_json::json!({ "kind": "disconnected" }));
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
}

/// Stream one log file to the webview. The first message is the current tail; the rest are
/// appended lines until the frontend drops the channel.
#[tauri::command]
fn subscribe_logs(
    name: Option<String>,
    rootd: bool,
    shell: bool,
    lines: usize,
    events: tauri::ipc::Channel<Value>,
) {
    std::thread::spawn(move || {
        let path = bdroid_core::socket_path();
        let params = bdroid_proto::LogTailParams {
            name,
            rootd,
            shell,
            lines,
        };
        let connected = Client::connect(&path).and_then(|client| client.subscribe_logs(params));
        let (snapshot, mut subscription) = match connected {
            Ok(value) => value,
            Err(error) => {
                let _ = events.send(serde_json::json!({
                    "kind": "error",
                    "message": error.to_string(),
                }));
                return;
            }
        };
        if events
            .send(serde_json::json!({ "kind": "log.snapshot", "result": snapshot }))
            .is_err()
        {
            return;
        }
        loop {
            match subscription.next_event() {
                Ok(Some(bdroid_proto::Event::LogLine { line })) => {
                    if events
                        .send(serde_json::json!({ "kind": "log.line", "line": line }))
                        .is_err()
                    {
                        return;
                    }
                }
                Ok(Some(_)) | Ok(None) => continue,
                Err(_) => {
                    let _ = events.send(serde_json::json!({ "kind": "disconnected" }));
                    return;
                }
            }
        }
    });
}

/// Bring the launcher window back from the tray or a second launch.
fn show_main(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window("main") {
        // Tauri can still consider a Wayland window visible after the close
        // button hid it, making show() a no-op. A hide/show pair remaps it.
        if tray::take_hidden(app) {
            let _ = window.hide();
        }
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn run() -> tauri::Result<()> {
    use tauri::Manager;
    // Must be the first plugin: a second launch hands its arguments to the running
    // instance and exits before it creates another window.
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }));
    // Debug-only bridge for agent-driven UI checks; it is not part of a release build.
    #[cfg(feature = "mcp")]
    let builder = builder.plugin(tauri_plugin_mcp_bridge::init_with_config(
        tauri_plugin_mcp_bridge::Config::localhost_only(),
    ));
    builder
        .invoke_handler(tauri::generate_handler![
            rpc,
            doctor,
            check_updates,
            remove_artifact,
            host_action,
            read_file_b64,
            subscribe,
            subscribe_logs,
            language,
            config_list,
            config_set,
            config_unset,
            window_state_save,
            window_state_reset,
            autostart::autostart_enabled,
            autostart::set_autostart,
            tray::tray_status,
            tray::tray_set_enabled,
            save_upload_b64,
            save_pulled,
            keymap_list,
            keymap_init,
            keymap_import,
            keymap_set_mouse_as_touch,
            keymap_delete,
            bugreport
        ])
        .setup(|app| {
            autostart::upgrade_existing(app.handle());
            // Create the tray before the window: whether it is active decides the
            // startup visibility. The same state backs the Settings toggle and
            // the close handler, so both apply without a restart.
            let tray_state = tray::init(app.handle());
            let show = tray::plan(
                tray_state.active(),
                std::env::args().any(|arg| arg == "--hidden"),
            );
            app.manage(tray_state);
            // The main window has `"create": false`: geometry from the previous
            // session has to land before the first map, or Wayland ignores it.
            let handle = app.handle().clone();
            if let Some(cfg) = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
            {
                let mut builder = tauri::WebviewWindowBuilder::from_config(&handle, cfg)?;
                if !show {
                    builder = builder.visible(false);
                }
                let saved = window_state_path(&handle)
                    .ok()
                    .and_then(|path| std::fs::read_to_string(path).ok())
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok());
                if let Some(saved) = saved.as_ref() {
                    if let (Some(width), Some(height)) =
                        (saved["width"].as_f64(), saved["height"].as_f64())
                    {
                        builder = builder.inner_size(width, height);
                    }
                    if let (Some(x), Some(y)) = (saved["x"].as_f64(), saved["y"].as_f64()) {
                        builder = builder.position(x, y);
                    }
                }
                let window = builder.build()?;
                // Hiding is decided at close time: the tray can be switched off
                // in Settings while this window is already open.
                let hide = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event
                        && tray::active(hide.app_handle())
                    {
                        tray::note_hidden(hide.app_handle());
                        let _ = hide.hide();
                        api.prevent_close();
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_artifact_rejects_unknown_kinds_and_option_ids() {
        assert!(remove_artifact("kernel".to_owned(), "x".to_owned()).is_err());
        assert!(remove_artifact("runtime".to_owned(), String::new()).is_err());
        assert!(remove_artifact("image".to_owned(), "-rf".to_owned()).is_err());
    }

    #[test]
    fn host_action_only_runs_known_commands() {
        assert_eq!(
            host_action_args("gpu-switch", Some("glibc-shim"), None).unwrap(),
            vec!["gpu", "switch", "glibc-shim", "--yes"]
        );
        assert_eq!(
            host_action_args("gpu-switch", Some("glibc-shim"), Some("on")).unwrap(),
            vec!["gpu", "switch", "glibc-shim", "--native-gl", "on", "--yes"]
        );
        assert_eq!(
            host_action_args("uninstall-launcher", None, None).unwrap(),
            vec!["uninstall", "--launcher"]
        );
        assert_eq!(
            host_action_args("uninstall-all", None, None).unwrap(),
            vec!["uninstall", "--purge", "--yes"]
        );
        assert_eq!(
            host_action_args("uninstall-keep-data", None, None).unwrap(),
            vec!["uninstall", "--keep-data"]
        );
        for (action, value, native_gl) in [
            ("gpu-switch", Some("mesa"), None),
            ("gpu-switch", Some("--help"), None),
            ("gpu-switch", None, None),
            ("gpu-switch", Some("venus"), Some("off")),
            ("gpu-switch", Some("glibc-shim"), Some("--help")),
            ("uninstall-launcher", Some("--purge"), None),
            ("uninstall-keep-data", Some("--purge"), None),
            ("uninstall-all", None, Some("on")),
            ("unknown", None, None),
        ] {
            assert!(
                host_action_args(action, value, native_gl).is_err(),
                "{action} {value:?} {native_gl:?}"
            );
        }
    }

    /// The keymap paths follow `$XDG_CONFIG_HOME`, so the environment tweak lives
    /// in this single sequential test.
    #[allow(unsafe_code, clippy::unwrap_used, clippy::expect_used)]
    #[test]
    fn keymap_commands_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", dir.path()) };
        let profile = |package: Option<&str>| {
            keymap_list("demo".to_owned())
                .expect("list")
                .into_iter()
                .find(|row| row.package.as_deref() == package)
                .expect("profile")
        };

        keymap_init("demo".to_owned(), None).expect("init");
        assert!(
            keymap_init("demo".to_owned(), None).is_err(),
            "refuses to clobber"
        );
        keymap_set_mouse_as_touch("demo".to_owned(), None, true).expect("toggle");
        assert!(profile(None).mouse_as_touch);

        let junk = dir.path().join("junk.json");
        std::fs::write(&junk, "not json").expect("write junk");
        assert!(
            keymap_import(
                "demo".to_owned(),
                Some("com.x".to_owned()),
                junk.display().to_string()
            )
            .is_err()
        );
        let good = dir.path().join("good.json");
        std::fs::write(
            &good,
            r#"{"version":"0.0.1","original_size":{"width":1280,"height":720},"mappings":[]}"#,
        )
        .expect("write good");
        keymap_import(
            "demo".to_owned(),
            Some("com.x".to_owned()),
            good.display().to_string(),
        )
        .expect("import");
        let profiles = keymap_list("demo".to_owned()).expect("list");
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[1].package.as_deref(), Some("com.x"));

        keymap_set_mouse_as_touch("demo".to_owned(), None, false).expect("toggle back");
        assert!(!profile(None).mouse_as_touch);
        assert!(!profile(Some("com.x")).mouse_as_touch);

        keymap_delete("demo".to_owned(), Some("com.x".to_owned())).expect("delete");
        assert_eq!(keymap_list("demo".to_owned()).expect("list").len(), 1);
    }
}
