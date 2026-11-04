// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test fixtures.

use crate::Server;
use bdroid_proto::{PROTOCOL_VERSION, Request, Response};
use std::path::Path;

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

pub(crate) fn write_runtime(root: &Path, id: &str) {
    let dir = root.join("runtimes").join(id);
    std::fs::create_dir_all(dir.join("waydroid")).unwrap();
    std::fs::write(dir.join("waydroid/waydroid.py"), "print('ok')\n").unwrap();
    std::fs::write(
        dir.join("runtime.toml"),
        format!(
            r#"schema_version = 1
id = "{id}"
family = "stock"
waydroid_version = "1.6.3"
base = "a33a5c0"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "deadbeef"
modes = ["M"]
[patch_set]
name = "test"
patches = 27
tree = "cec29ae"
sha256 = "abc"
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
