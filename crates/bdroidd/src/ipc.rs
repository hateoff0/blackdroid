// SPDX-License-Identifier: GPL-3.0-or-later
//! Unix socket transport, connection loop and request dispatch.

use bdroid_core::ensure_private_dir;
use bdroid_proto::{
    AdbInstallParams, AdbOpParams, AdbPackageParams, AdbShellParams, CacheCleanParams,
    DaemonStatus, ErrorKind, HelloParams, HelloResult, ImageCatalogParams,
    ImageDownloadOfficialParams, ImageDownloadParams, ImageUseParams, InstanceOpParams,
    InstancePlanParams, InstanceState, JSONRPC_VERSION, MAX_MESSAGE_BYTES, PROTOCOL_VERSION,
    PrepareInstanceParams, Request, Response, RpcError, RuntimeCatalogParams, RuntimeDefaultParams,
    RuntimeDownloadParams, RuntimeRollbackParams, RuntimeUseParams, TranslatorDownloadParams,
    TranslatorInstallParams, TranslatorRemoveParams,
};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;

use crate::server::FEATURES;
use crate::server::Server;

pub(crate) fn ok<T: serde::Serialize>(id: u64, value: T) -> Response {
    match serde_json::to_value(value) {
        Ok(value) => Response::ok(id, value),
        Err(e) => Response::error(id, RpcError::new(ErrorKind::Internal, e.to_string())),
    }
}

pub(crate) fn write_response(stream: &mut UnixStream, response: &Response) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(response).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.flush()
}

impl Server {
    pub fn bind(&self) -> std::io::Result<UnixListener> {
        if let Some(parent) = self.socket.parent() {
            ensure_private_dir(parent)?;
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
        fs::set_permissions(&self.socket, fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    pub fn serve(&self) -> std::io::Result<()> {
        let listener = self.bind()?;
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(e) => {
                    eprintln!("bdroidd: accept: {e}");
                    continue;
                }
            };
            let server = self.clone();
            thread::spawn(move || {
                if let Err(e) = server.connection(stream) {
                    eprintln!("bdroidd: connection: {e}");
                }
            });
        }
        Ok(())
    }

    pub(crate) fn connection(&self, stream: UnixStream) -> std::io::Result<()> {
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
                let response = Response::error(
                    0,
                    RpcError::new(ErrorKind::InvalidParams, "message exceeds the 1 MiB limit"),
                );
                write_response(&mut writer, &response)?;
                return Ok(());
            }
            let response = match serde_json::from_slice::<Request>(&line) {
                Ok(request) => self.handle(&request, &mut hello_seen),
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

    pub fn handle(&self, request: &Request, hello_seen: &mut bool) -> Response {
        let id = request.id;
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
                            "client protocol {} does not match daemon protocol {PROTOCOL_VERSION}",
                            params.protocol
                        ),
                    )
                    .with_hint("restart the client with the daemon version"),
                );
                }
                *hello_seen = true;
                let result = HelloResult {
                    protocol: PROTOCOL_VERSION,
                    daemon_version: self.version.clone(),
                    features: FEATURES.iter().map(|f| (*f).to_owned()).collect(),
                };
                ok(id, result)
            }
            "daemon.status" => {
                let count = match self.instances() {
                    Ok(list) => list.instances.len(),
                    Err(e) => return Response::error(id, e),
                };
                let status = DaemonStatus {
                    pid: std::process::id(),
                    version: self.version.clone(),
                    protocol: PROTOCOL_VERSION,
                    instances: count,
                };
                ok(id, status)
            }
            "instance.list" => match self.instances() {
                Ok(mut list) => {
                    self.reconcile_states(&mut list);
                    ok(id, list)
                }
                Err(e) => Response::error(id, e),
            },
            "image.catalog" => {
                let params: ImageCatalogParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.official_catalog(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.download_official" => {
                let params: ImageDownloadOfficialParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.download_official_image(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.download" => {
                let params: ImageDownloadParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.download_image(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.use" => {
                let params: ImageUseParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.use_image(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.list" => match self.images() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, e),
            },
            "image.cached.list" => match self.cached_images() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, e),
            },
            "cache.list" => match self.cache_list() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, e),
            },
            "cache.clean" => {
                let params: CacheCleanParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.cache_clean(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "runtime.use" => {
                let params: RuntimeUseParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.use_runtime(&params.name, &params.runtime_id) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "runtime.rollback" => {
                let params: RuntimeRollbackParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.rollback_runtime(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "runtime.list" => match self.runtimes() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, e),
            },
            "runtime.catalog" => {
                let params: RuntimeCatalogParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.runtime_catalog(params) {
                    Ok(catalog) => ok(id, catalog),
                    Err(e) => Response::error(id, e),
                }
            }
            "runtime.download" => {
                let params: RuntimeDownloadParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.download_runtime(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "runtime.default.set" => {
                let params: RuntimeDefaultParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.set_runtime_default(&params.runtime_id) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "translator.list" => match self.translators() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, e),
            },
            "translator.download" => {
                let params: TranslatorDownloadParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.download_translator(params.translator) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "translator.apply" => {
                let mut params: TranslatorInstallParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                params.source_home = self.home.display().to_string();
                match self.translator_apply(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "translator.remove" => {
                let params: TranslatorRemoveParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.translator_remove(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.connect" => {
                let params: AdbOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_connect(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.install" => {
                let params: AdbInstallParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_package(&params.name, "install", &params.apk) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.uninstall" => {
                let params: AdbPackageParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_package(&params.name, "uninstall", &params.package) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.shell" => {
                let params: AdbShellParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_shell(&params.name, &params.args) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.start" | "adb.stop" => {
                let params: AdbOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let start = request.method == "adb.start";
                match self.adb_op(&params.name, start) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "session.start" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.start_session(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "container.start" | "container.stop" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let start = request.method == "container.start";
                match self.container_op(&params.name, start) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.plan" => {
                let params: InstancePlanParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.plan_instance(params) {
                    Ok(plan) => ok(id, plan),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.prepare" => {
                let params: PrepareInstanceParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.prepare_instance(params, false) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.delete" => {
                let params: bdroid_proto::InstanceDeleteParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.delete_instance(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.create" => {
                let params: PrepareInstanceParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.prepare_instance(params, true) {
                    Ok(result) => {
                        self.set_state(&result.id, InstanceState::Stopped);
                        ok(id, result)
                    }
                    Err(e) => Response::error(id, e),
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
    use bdroid_proto::{ErrorKind, HelloResult, PROTOCOL_VERSION, Request};

    #[test]
    fn hello_is_required_and_negotiates() {
        let (server, _dir) = server();
        let mut seen = false;
        let response = server.handle(&Request::new(1, "instance.list", None), &mut seen);
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::ProtoMismatch);
        let response = hello(&server, &mut seen);
        assert!(seen);
        let result: HelloResult = response.into_result().unwrap();
        assert_eq!(result.protocol, PROTOCOL_VERSION);
        assert!(result.features.contains(&"instance.list".to_owned()));
    }
}
