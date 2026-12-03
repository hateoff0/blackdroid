// SPDX-License-Identifier: GPL-3.0-or-later
//! Unix socket transport, peer credentials, request dispatch.

use bdroid_core::list_instances;
use bdroid_proto::{
    ArtifactInstallPathParams, DaemonStatus, ErrorKind, HelloParams, HelloResult, ImageUseParams,
    InstanceDeleteParams, InstanceList, InstanceOpParams, InstanceResetParams, JSONRPC_VERSION,
    MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PrepareInstanceParams, Request, Response, RpcError,
    RuntimeRollbackParams, RuntimeUseParams, TranslatorInstallParams, TranslatorRemoveParams,
};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;

use crate::config::ALLOWLIST;
use crate::server::RootdServer;

pub const FEATURES: &[&str] = &[
    "container.start",
    "container.status",
    "container.stop",
    "daemon.status",
    "image.install",
    "image.use",
    "instance.delete",
    "instance.list",
    "instance.network",
    "instance.prepare",
    "instance.repair_network",
    "instance.reset",
    "runtime.install",
    "runtime.rollback",
    "runtime.use",
    "translator.apply",
    "translator.remove",
];

pub fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    getsockopt(stream, PeerCredentials)
        .map(|credentials| credentials.uid())
        .map_err(std::io::Error::other)
}

fn ok<T: serde::Serialize>(id: u64, value: T) -> Response {
    match serde_json::to_value(value) {
        Ok(value) => Response::ok(id, value),
        Err(e) => Response::error(id, RpcError::new(ErrorKind::Internal, e.to_string())),
    }
}

fn write_response(stream: &mut UnixStream, response: &Response) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(response).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.flush()
}

impl RootdServer {
    pub fn bind(&self) -> std::io::Result<UnixListener> {
        if let Some(parent) = self.socket.parent() {
            fs::create_dir_all(parent)?;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o755))?;
        }
        if self.socket.exists() {
            let meta = fs::metadata(&self.socket)?;
            if !meta.file_type().is_socket() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!("{} exists and is not a socket", self.socket.display()),
                ));
            }
            fs::remove_file(&self.socket)?;
        }
        let listener = UnixListener::bind(&self.socket)?;
        fs::set_permissions(&self.socket, fs::Permissions::from_mode(0o666))?;
        Ok(listener)
    }

    pub fn serve(&self) -> std::io::Result<()> {
        let listener = self.bind()?;
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(e) => {
                    eprintln!("bdroid-rootd: accept: {e}");
                    continue;
                }
            };
            let uid = match peer_uid(&stream) {
                Ok(uid) => uid,
                Err(e) => {
                    eprintln!("bdroid-rootd: peer credentials: {e}");
                    continue;
                }
            };
            let server = self.clone();
            thread::spawn(move || {
                if let Err(e) = server.connection(stream, uid) {
                    eprintln!("bdroid-rootd: connection: {e}");
                }
            });
        }
        Ok(())
    }

    fn connection(&self, stream: UnixStream, uid: u32) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = stream;
        let mut hello_seen = false;
        loop {
            let mut line = Vec::new();
            let read = reader.read_until(b'\n', &mut line)?;
            if read == 0 {
                return Ok(());
            }
            if line.len() > MAX_MESSAGE_BYTES + 1 {
                write_response(
                    &mut writer,
                    &Response::error(
                        0,
                        RpcError::new(ErrorKind::InvalidParams, "message exceeds the 1 MiB limit"),
                    ),
                )?;
                return Ok(());
            }
            let response = match serde_json::from_slice::<Request>(&line) {
                Ok(request) => self.handle(&request, uid, &mut hello_seen),
                Err(e) => Response::error(
                    0,
                    RpcError::new(
                        ErrorKind::InvalidParams,
                        format!("invalid JSON-RPC request: {e}"),
                    ),
                ),
            };
            write_response(&mut writer, &response)?;
        }
    }

    pub(crate) fn handle(&self, request: &Request, uid: u32, hello_seen: &mut bool) -> Response {
        let id = request.id;
        if !self.allow.contains(&uid) {
            return Response::error(
                id,
                RpcError::new(
                    ErrorKind::AuthDenied,
                    format!("uid {uid} is not in {ALLOWLIST}"),
                ),
            );
        }
        if request.jsonrpc != JSONRPC_VERSION {
            return Response::error(
                id,
                RpcError::new(ErrorKind::InvalidParams, "jsonrpc must be \"2.0\""),
            );
        }
        if !*hello_seen && request.method != "hello" {
            return Response::error(
                id,
                RpcError::new(ErrorKind::ProtoMismatch, "the first command must be hello"),
            );
        }
        match request.method.as_str() {
            "hello" => {
                let params: HelloParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                if params.protocol != PROTOCOL_VERSION {
                    return Response::error(
                        id,
                        RpcError::new(
                            ErrorKind::ProtoMismatch,
                            format!(
                                "client protocol {} does not match rootd protocol {PROTOCOL_VERSION}",
                                params.protocol
                            ),
                        ),
                    );
                }
                *hello_seen = true;
                ok(
                    id,
                    HelloResult {
                        protocol: PROTOCOL_VERSION,
                        daemon_version: self.version.clone(),
                        features: FEATURES.iter().map(|f| (*f).to_owned()).collect(),
                    },
                )
            }
            "daemon.status" => {
                let count = match list_instances(&self.home) {
                    Ok(list) => list.instances.len(),
                    Err(e) => {
                        return Response::error(
                            id,
                            RpcError::new(ErrorKind::Internal, e.to_string()),
                        );
                    }
                };
                ok(
                    id,
                    DaemonStatus {
                        pid: std::process::id(),
                        version: self.version.clone(),
                        protocol: PROTOCOL_VERSION,
                        instances: count,
                        features: FEATURES.iter().map(|f| (*f).to_owned()).collect(),
                    },
                )
            }
            "instance.list" => match list_instances(&self.home) {
                Ok(list) => ok(
                    id,
                    InstanceList {
                        instances: list.instances,
                    },
                ),
                Err(e) => Response::error(id, RpcError::new(ErrorKind::Internal, e.to_string())),
            },
            "container.start" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.container(&params.name, true, uid, params.pointer) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::StartFailed, e.to_string()))
                    }
                }
            }
            "image.use" => match request.params::<ImageUseParams>() {
                Ok(params) => match self.use_image(&params) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                },
                Err(e) => Response::error(id, e),
            },
            "instance.network" => match request.params::<InstanceOpParams>() {
                Ok(params) => match self.network(&params.name) {
                    Ok(network) => ok(id, network),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                },
                Err(e) => Response::error(id, e),
            },
            "instance.repair_network" => match request.params::<InstanceOpParams>() {
                Ok(params) => match self.repair_network(&params.name) {
                    Ok(()) => ok(id, ()),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                },
                Err(e) => Response::error(id, e),
            },
            "runtime.use" => {
                let params: RuntimeUseParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.use_runtime(&params.name, &params.runtime_id) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "runtime.rollback" => {
                let params: RuntimeRollbackParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.rollback_runtime(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "translator.apply" => {
                let params: TranslatorInstallParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.apply_translator(&params) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "translator.remove" => {
                let params: TranslatorRemoveParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.remove_translator(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "runtime.install" | "image.install" => {
                let params: ArtifactInstallPathParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let bundle = std::path::Path::new(&params.path);
                let installed = if request.method.as_str() == "image.install" {
                    crate::install::install_image(bundle, &self.images_dir)
                } else {
                    crate::install::install_runtime(bundle, &self.runtimes_dir)
                };
                match installed {
                    Ok(()) => ok(id, serde_json::Value::Null),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "container.status" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.status(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, RpcError::new(ErrorKind::State, e.to_string())),
                }
            }
            "container.stop" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.container(&params.name, false, uid, false) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, RpcError::new(ErrorKind::State, e.to_string())),
                }
            }
            "instance.delete" => {
                let params: InstanceDeleteParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.delete_instance(&params, uid) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "instance.reset" => {
                let params: InstanceResetParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.reset_data(&params.name, uid) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            "instance.prepare" => {
                let params: PrepareInstanceParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.prepare(&params) {
                    Ok(result) => ok(id, result),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
            other => Response::error(
                id,
                RpcError::new(ErrorKind::NotFound, format!("unknown method {other:?}")),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use bdroid_proto::{ErrorKind, Request};

    /// `hello.features` must list every method this peer dispatches, so an agent can
    /// discover the rootd surface without reading the source.
    #[test]
    fn features_cover_every_dispatched_method() {
        let source = include_str!("ipc.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or_default();
        let mut methods: Vec<&str> = Vec::new();
        for line in production.lines() {
            let Some((left, _)) = line.trim().split_once("=>") else {
                continue;
            };
            let left = left.trim();
            if !left.starts_with('"') {
                continue;
            }
            methods.extend(
                left.split('|')
                    .map(|part| part.trim().trim_matches('"'))
                    .filter(|name| *name != "hello"),
            );
        }
        methods.sort_unstable();
        methods.dedup();
        let mut features = super::FEATURES.to_vec();
        features.sort_unstable();
        assert_eq!(features, methods);
    }

    #[test]
    fn rejects_uid_outside_allowlist() {
        let (server, _dir) = server();
        let response = server.handle(&Request::new(1, "instance.list", None), 1001, &mut false);
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::AuthDenied);
    }

    /// The launcher's Install button reaches rootd through this dispatch; the daemon
    /// has already resolved the cache id into a bundle path.
    #[test]
    fn runtime_install_over_the_socket_lands_the_bundle() {
        let (mut server, dir) = server();
        server.runtimes_dir = dir.path().join("runtimes");
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "runtime.install",
                Some(serde_json::json!({ "path": bundle.display().to_string() })),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{:?}", response.error);
        assert!(
            server
                .runtimes_dir
                .join("test-runtime/waydroid/waydroid.py")
                .is_file()
        );
    }
}
