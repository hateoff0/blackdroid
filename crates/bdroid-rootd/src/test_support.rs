// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test fixtures.

use crate::RootdServer;
use bdroid_proto::{PROTOCOL_VERSION, Request, Response};
use std::path::{Path, PathBuf};

pub(crate) fn server() -> (RootdServer, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let server = RootdServer::new(
        dir.path().join("home"),
        dir.path().join("run/rootd.sock"),
        vec![1000],
    );
    (server, dir)
}

pub(crate) fn hello(server: &RootdServer, seen: &mut bool) -> Response {
    server.handle(
        &Request::new(
            1,
            "hello",
            Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
        ),
        1000,
        seen,
    )
}

pub(crate) fn write_bundle(root: &Path, id: &str, tamper: bool) -> PathBuf {
    use sha2::Digest;
    let bundle = root.join(id);
    std::fs::create_dir_all(bundle.join("waydroid")).unwrap();
    std::fs::write(bundle.join("waydroid/waydroid.py"), "print('ok')\n").unwrap();
    let payload = std::fs::read(bundle.join("waydroid/waydroid.py")).unwrap();
    let digest = format!("{:x}", sha2::Sha256::digest(&payload));
    std::fs::write(
        bundle.join("SHA256SUMS"),
        format!("{digest}  waydroid/waydroid.py\n"),
    )
    .unwrap();
    let sums = std::fs::read(bundle.join("SHA256SUMS")).unwrap();
    let bundle_hash = format!("{:x}", sha2::Sha256::digest(&sums));
    let manifest = format!(
        r#"schema_version = 1
id = "{id}"
family = "nvidia"
waydroid_version = "1.6.3"
base = "a33a5c0"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "{bundle_hash}"
capabilities = ["multi-instance"]
modes = ["A"]
[patch_set]
name = "test"
patches = 27
tree = "cec29ae"
sha256 = "abc"
[wdn]
version = "0.2.0-rc10"
precondition_sha256 = "def"
[images]
system = "official-a13"
vendor = "nvidia-a13"
"#
    );
    std::fs::write(bundle.join("runtime.toml"), manifest).unwrap();
    if tamper {
        std::fs::write(bundle.join("waydroid/waydroid.py"), "print('tampered')\n").unwrap();
    }
    bundle
}
