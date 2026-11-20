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

pub fn run() -> tauri::Result<()> {
    let builder = tauri::Builder::default();
    // Debug-only bridge for agent-driven UI checks; it is not part of a release build.
    #[cfg(feature = "mcp")]
    let builder = builder.plugin(tauri_plugin_mcp_bridge::init_with_config(
        tauri_plugin_mcp_bridge::Config::localhost_only(),
    ));
    builder
        .invoke_handler(tauri::generate_handler![rpc])
        .run(tauri::generate_context!())
}
