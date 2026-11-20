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
    std::thread::spawn(move || loop {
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
        .invoke_handler(tauri::generate_handler![rpc, doctor, read_file_b64, subscribe])
        .run(tauri::generate_context!())
}
