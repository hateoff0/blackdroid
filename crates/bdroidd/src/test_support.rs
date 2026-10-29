// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared test fixtures.

use crate::Server;
use bdroid_proto::{PROTOCOL_VERSION, Request, Response};

pub(crate) fn server() -> (Server, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(
        dir.path().join("home"),
        dir.path().join("run/bdroidd.sock"),
        dir.path().join("run/rootd.sock"),
    );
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
