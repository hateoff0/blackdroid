// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test fixtures.

use crate::Server;
use bdroid_proto::{PROTOCOL_VERSION, Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) fn server() -> (Server, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::with_root_home(
        dir.path().join("home"),
        dir.path().join("root"),
        dir.path().join("run/bdroidd.sock"),
        dir.path().join("run/rootd.sock"),
    )
    .with_config_path(dir.path().join("config.toml"));
    (server, dir)
}

pub(crate) fn hello(server: &Server, seen: &mut bool) -> Response {
    let request = Request::new(
        1,
        "hello",
        Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
    );
    server.handle(&request, seen)
}

pub(crate) fn fake_rootd(
    socket: &Path,
    home: &Path,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    fake_rootd_calls(socket, home, Arc::new(Mutex::new(Vec::new())))
}

pub(crate) fn fake_rootd_calls(
    socket: &Path,
    home: &Path,
    calls: Arc<Mutex<Vec<String>>>,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    fake_rootd_with(socket, home, calls, None)
}

/// Like `fake_rootd_calls`, but one method answers with a precondition error so the daemon's
/// rollback paths can be exercised.
pub(crate) fn fake_rootd_failing(
    socket: &Path,
    home: &Path,
    calls: Arc<Mutex<Vec<String>>>,
    fail: &'static str,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    fake_rootd_with(socket, home, calls, Some(fail))
}

fn fake_rootd_with(
    socket: &Path,
    home: &Path,
    calls: Arc<Mutex<Vec<String>>>,
    fail: Option<&'static str>,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let listener = UnixListener::bind(socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let home = home.to_owned();
    let handle = std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    // Like the real rootd, serve every connection independently: a caller
                    // may keep one open while issuing another call (prepare then bind).
                    let home = home.clone();
                    let calls = calls.clone();
                    std::thread::spawn(move || serve_rootd(stream, &home, &calls, fail));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (stop, handle)
}

fn param_str<'a>(request: &'a Request, key: &str) -> Option<&'a str> {
    request
        .params
        .as_ref()
        .and_then(|params| params.get(key))
        .and_then(|value| value.as_str())
}

fn serve_rootd(stream: UnixStream, home: &Path, calls: &Mutex<Vec<String>>, fail: Option<&str>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            return;
        };
        if let Ok(mut calls) = calls.lock() {
            calls.push(request.method.clone());
        }
        if fail == Some(request.method.as_str()) {
            let error = bdroid_proto::RpcError::new(
                bdroid_proto::ErrorKind::Precondition,
                format!("{} refused by the test rootd", request.method),
            );
            let response = Response::error(request.id, error);
            let mut text = serde_json::to_string(&response).unwrap();
            text.push('\n');
            if writer.write_all(text.as_bytes()).is_err() {
                return;
            }
            continue;
        }
        let result = match request.method.as_str() {
            "hello" => serde_json::json!({
                "protocol": PROTOCOL_VERSION,
                "daemon_version": "test",
                "features": [],
            }),
            "instance.list" => bdroid_core::list_instances(home)
                .ok()
                .and_then(|list| serde_json::to_value(list).ok())
                .unwrap_or_else(|| serde_json::json!({ "instances": [] })),
            "container.status" => {
                let name = request
                    .params
                    .as_ref()
                    .and_then(|params| params.get("name"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("gaming");
                serde_json::json!({
                    "id": name,
                    "state": "running",
                    "boot_completed": true,
                })
            }
            "container.start" => {
                let name = request
                    .params
                    .as_ref()
                    .and_then(|params| params.get("name"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("gaming");
                serde_json::json!({"id": name, "state": "running"})
            }
            "container.stop" => serde_json::json!({"id": "gaming", "state": "stopped"}),
            "instance.prepare" | "instance.create" => {
                let name = param_str(&request, "name").unwrap_or("gaming");
                serde_json::json!({"id": name, "name": name})
            }
            "image.use" => {
                let name = param_str(&request, "name").unwrap_or("gaming");
                let system = param_str(&request, "system").unwrap_or("official-a13");
                let vendor = param_str(&request, "vendor").unwrap_or(system);
                serde_json::json!({
                    "name": name,
                    "image_system": system,
                    "image_vendor": vendor,
                })
            }
            "translator.apply" => {
                let name = param_str(&request, "name").unwrap_or("gaming");
                let translator = param_str(&request, "translator").unwrap_or("none");
                serde_json::json!({
                    "id": name,
                    "translator": translator,
                    "state": "applied",
                })
            }
            "instance.delete" => serde_json::json!({"id": "gaming", "state": "deleted"}),
            _ => serde_json::json!({}),
        };
        let response = Response::ok(request.id, result);
        let mut text = serde_json::to_string(&response).unwrap();
        text.push('\n');
        if writer.write_all(text.as_bytes()).is_err() {
            return;
        }
    }
}

pub(crate) fn write_runtime(root: &Path, id: &str) {
    let dir = root.join("runtimes").join(id);
    std::fs::create_dir_all(dir.join("waydroid")).unwrap();
    std::fs::write(dir.join("waydroid/waydroid.py"), "print('ok')\n").unwrap();
    std::fs::write(
        dir.join("runtime.toml"),
        format!(
            r#"schema_version = 2
id = "{id}"
family = "mesa"
waydroid_version = "1.6.3"
base = "a33a5c0"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "deadbeef"
modes = ["M"]
[patch_set]
name = "test"
tree = "cec29ae"
features = {{ "instance-images" = 1 }}
"#
        ),
    )
    .unwrap();
}

pub(crate) fn write_image(root: &Path, id: &str) {
    let dir = root.join("images").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("image.toml"),
        format!(
            r#"schema_version = 1
id = "{id}"
android = "13"
variant = "VANILLA"
channel = "official"
system_sha256 = "aa"
vendor_sha256 = "bb"
"#
        ),
    )
    .unwrap();
}
