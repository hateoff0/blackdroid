// SPDX-License-Identifier: GPL-3.0-or-later
//! Launcher bridge: one generic RPC command over the typed `bdroid-client`.
//! Every daemon method is reachable; the Vue side casts results to the generated
//! bindings, so the protocol has one source of truth.

use bdroid_client::Client;
use serde_json::Value;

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
    let dir = app.path().download_dir().map_err(|error| error.to_string())?;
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
    let dir = app.path().download_dir().map_err(|error| error.to_string())?;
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
        loop {
            let mut delay = std::time::Duration::from_secs(1);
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

pub fn run() -> tauri::Result<()> {
    let builder = tauri::Builder::default();
    // Debug-only bridge for agent-driven UI checks; it is not part of a release build.
    #[cfg(feature = "mcp")]
    let builder = builder.plugin(tauri_plugin_mcp_bridge::init_with_config(
        tauri_plugin_mcp_bridge::Config::localhost_only(),
    ));
    builder
        .invoke_handler(tauri::generate_handler![
            rpc,
            doctor,
            read_file_b64,
            subscribe,
            config_list,
            config_set,
            config_unset,
            window_state_save,
            window_state_reset,
            save_upload_b64,
            save_pulled,
            bugreport
        ])
        .setup(|app| {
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
                builder.build()?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
}
