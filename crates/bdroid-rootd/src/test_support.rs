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

pub(crate) const TEST_CONFIG: &str = "version = \"1.6.3\"\n\
     WORK_ROOT = os.environ.get(\"WAYDROID_ROOT\", \"/var/lib/waydroid\")\n";
pub(crate) const TEST_IMAGES: &str = "def shared_with_base(args):\n    pass\n";

pub(crate) fn write_bundle(root: &Path, id: &str, tamper: bool) -> PathBuf {
    let bundle = write_bundle_with(root, id, "print('ok')\n", TEST_CONFIG, TEST_IMAGES);
    if tamper {
        std::fs::write(bundle.join("waydroid/waydroid.py"), "print('tampered')\n").unwrap();
    }
    bundle
}

pub(crate) fn write_bundle_with(
    root: &Path,
    id: &str,
    waydroid_py: &str,
    config_py: &str,
    images_py: &str,
) -> PathBuf {
    use sha2::Digest;
    let bundle = root.join(id);
    let patches = r#"{"schema_version":1,"set":"test","base":"a33a5c0","tree":"cec29ae","waydroid_version":"1.6.3","features":{"instance-images":1,"private-root":1,"data-image":2}}"#;
    let files = [
        ("waydroid/waydroid.py", waydroid_py),
        ("waydroid/tools/config/__init__.py", config_py),
        ("waydroid/tools/helpers/images.py", images_py),
        ("waydroid/patches.json", patches),
    ];
    let mut sums = String::new();
    for (relative, body) in files {
        let path = bundle.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, body).unwrap();
        let digest = format!("{:x}", sha2::Sha256::digest(body.as_bytes()));
        sums.push_str(&format!("{digest}  {relative}\n"));
    }
    std::fs::write(bundle.join("SHA256SUMS"), sums).unwrap();
    let sums = std::fs::read(bundle.join("SHA256SUMS")).unwrap();
    let bundle_hash = format!("{:x}", sha2::Sha256::digest(&sums));
    let manifest = format!(
        r#"schema_version = 2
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
tree = "cec29ae"
features = {{ "instance-images" = 1, "private-root" = 1, "data-image" = 2 }}
[wdn]
version = "0.2.0"
precondition_sha256 = "def"
[images]
system = "official-a13"
vendor = "nvidia-a13"
"#
    );
    std::fs::write(bundle.join("runtime.toml"), manifest).unwrap();
    bundle
}
