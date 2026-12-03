// SPDX-License-Identifier: GPL-3.0-or-later
//! Unix socket transport, connection loop and request dispatch.

use bdroid_core::InstanceName;
use bdroid_core::ensure_private_dir;
use bdroid_proto::{
    AdbInstallParams, AdbOpParams, AdbPackageParams, AdbPullParams, AdbPushParams,
    AdbScreenshotParams, AdbShellParams, AdbUiDumpParams, ArtifactInstallParams,
    ArtifactInstallResult, CacheCleanParams, DaemonStatus, ErrorKind, Event, HelloParams,
    HelloResult, ImageDownloadOfficialParams, ImageDownloadParams, ImageUseParams, ImageViewParams,
    InstanceOpParams, InstancePlanParams, InstanceState, JSONRPC_VERSION, LogTailParams,
    LogTailResult, MAX_MESSAGE_BYTES, OpCancelParams, OpCancelResult, OpStarted, PROTOCOL_VERSION,
    PrepareInstanceParams, Request, Response, RpcError, RuntimeCatalogParams, RuntimeDefaultParams,
    RuntimeDownloadParams, RuntimePatchesParams, RuntimeRollbackParams, RuntimeUseParams,
    TranslatorDownloadParams, TranslatorInstallParams, TranslatorRemoveParams,
};
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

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
    if line.len() > MAX_MESSAGE_BYTES {
        // The client rejects a line over the protocol cap, which would turn a
        // too-large result into a transport failure with no JSON-RPC error.
        let fallback = Response::error(
            response.id,
            RpcError::new(
                ErrorKind::Internal,
                "response exceeds the 1 MiB protocol limit",
            )
            .with_hint("ask for less data or write large artifacts to a host file"),
        );
        line = serde_json::to_vec(&fallback).map_err(std::io::Error::other)?;
    }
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
                Ok(request) => {
                    // The feature audit reads method names from `"method" =>` arms.
                    #[allow(clippy::match_like_matches_macro)]
                    let streaming = match request.method.as_str() {
                        "events.subscribe" | "logs.subscribe" => true,
                        _ => false,
                    };
                    if streaming && hello_seen && request.jsonrpc == JSONRPC_VERSION {
                        if request.method == "events.subscribe" {
                            // Register before the ack: an event published after the client
                            // reads the response must already be queued for it.
                            let (events, lagged, subscriber) = self.subscribe();
                            let ack = Response::ok(request.id, serde_json::json!({}));
                            write_response(&mut writer, &ack)?;
                            let streamed = stream_events(&mut writer, events, lagged);
                            self.unsubscribe(subscriber);
                            return streamed;
                        }
                        let params: LogTailParams = match request.params() {
                            Ok(params) => params,
                            Err(e) => {
                                write_response(&mut writer, &Response::error(request.id, e))?;
                                continue;
                            }
                        };
                        let (snapshot, path, offset) = match self.log_snapshot(params) {
                            Ok(value) => value,
                            Err(e) => {
                                write_response(&mut writer, &Response::error(request.id, e))?;
                                continue;
                            }
                        };
                        write_response(&mut writer, &ok(request.id, snapshot))?;
                        return follow_log(&mut writer, &path, offset);
                    }
                    self.handle(&request, &mut hello_seen)
                }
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
                    features: FEATURES.iter().map(|f| (*f).to_owned()).collect(),
                };
                ok(id, status)
            }
            "gpu.status" => ok(id, bdroid_core::gpu::report()),
            "logs.tail" => {
                let params: LogTailParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.log_tail(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.list" => match self.instances() {
                Ok(mut list) => {
                    self.reconcile_states(&mut list);
                    ok(id, list)
                }
                Err(e) => Response::error(id, e),
            },
            "instance.status" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.instance_status(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.up" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.ensure_instance(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.view" => {
                let params: ImageViewParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.image_view(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "image.download_official" => {
                let params: ImageDownloadOfficialParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let server = self.clone();
                let op_id = self.start_operation(move |context| {
                    let result = server.download_official_image(params, &context)?;
                    crate::ops::value(result)
                });
                ok(id, OpStarted { op_id })
            }
            "image.download" => {
                let params: ImageDownloadParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let server = self.clone();
                let op_id = self.start_operation(move |context| {
                    let result = server.download_image(params, &context)?;
                    crate::ops::value(result)
                });
                ok(id, OpStarted { op_id })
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
            "runtime.patches" => {
                let params: RuntimePatchesParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.runtime_patches(&params.id) {
                    Ok(patches) => ok(id, patches),
                    Err(e) => Response::error(id, e),
                }
            }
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
                let server = self.clone();
                let op_id = self.start_operation(move |context| {
                    let result = server.download_runtime(params, &context)?;
                    crate::ops::value(result)
                });
                ok(id, OpStarted { op_id })
            }
            "runtime.install" | "image.install" => {
                let params: ArtifactInstallParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                if !crate::runtime_catalog::valid_id(&params.id) {
                    return Response::error(
                        id,
                        RpcError::new(ErrorKind::InvalidParams, "invalid artifact id"),
                    );
                }
                let image = request.method == "image.install";
                let cache = if image {
                    bdroid_core::image_cache_dir(&self.home)
                } else {
                    bdroid_core::runtime_cache_dir(&self.home)
                };
                let path = cache.join(&params.id);
                if !path.is_dir() {
                    return Response::error(
                        id,
                        RpcError::new(
                            ErrorKind::NotFound,
                            format!("{} is not in the download cache", params.id),
                        )
                        .with_hint("download it first"),
                    );
                }
                let path_text = path.display().to_string();
                let install = match self.rootd() {
                    Ok(mut client) => (if image {
                        client.image_install(&path_text)
                    } else {
                        client.runtime_install(&path_text)
                    })
                    .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string())),
                    Err(e) => Err(e),
                };
                match install {
                    Ok(()) => ok(
                        id,
                        ArtifactInstallResult {
                            id: params.id,
                            path: path_text,
                        },
                    ),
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
                let server = self.clone();
                let op_id = self.start_operation(move |context| {
                    let result = server.download_translator(params.translator, &context)?;
                    crate::ops::value(result)
                });
                ok(id, OpStarted { op_id })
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
                match self.adb_shell(&params.name, &params.args, params.timeout_secs) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.pull" => {
                let params: AdbPullParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_pull(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.push" => {
                let params: AdbPushParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_push(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.screenshot" => {
                let params: AdbScreenshotParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_screenshot(params) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "adb.ui_dump" => {
                let params: AdbUiDumpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.adb_ui_dump(params) {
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
            "ui.detached" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.report_window_detached(&params.name) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, e),
                }
            }
            "window.open" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.open_window(&params.name) {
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
            "instance.repair_network" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.rootd() {
                    Ok(mut client) => match client.repair_network(&params.name) {
                        Ok(()) => ok(id, ()),
                        Err(e) => Response::error(
                            id,
                            RpcError::new(ErrorKind::Precondition, e.to_string()),
                        ),
                    },
                    Err(e) => Response::error(id, e),
                }
            }
            "instance.reset" => {
                let params: bdroid_proto::InstanceResetParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.reset_instance(&params.name) {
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
            "op.cancel" => {
                let params: OpCancelParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                let cancelled = self.cancel_operation(&params.op_id);
                ok(
                    id,
                    OpCancelResult {
                        op_id: params.op_id,
                        cancelled,
                    },
                )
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

    fn log_target(&self, params: &LogTailParams) -> Result<(PathBuf, &'static str), RpcError> {
        if params.rootd {
            return Ok((bdroid_core::rootd_log(), "rootd"));
        }
        let name = params.name.as_deref().ok_or_else(|| {
            RpcError::new(ErrorKind::InvalidParams, "pass an instance name or rootd")
        })?;
        let name = InstanceName::new(name)
            .map_err(|error| RpcError::new(ErrorKind::InvalidParams, error.to_string()))?;
        let stream = if params.shell { "shell" } else { "session" };
        Ok((
            bdroid_core::instance_log(&self.home, name.as_str(), params.shell),
            stream,
        ))
    }

    /// The tail plus the byte offset just past it, so a follower can continue without a gap.
    fn log_snapshot(
        &self,
        params: LogTailParams,
    ) -> Result<(LogTailResult, PathBuf, u64), RpcError> {
        const MAX_LINES: usize = 1000;
        if params.lines == 0 || params.lines > MAX_LINES {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                format!("lines must be between 1 and {MAX_LINES}"),
            ));
        }
        let (path, stream) = self.log_target(&params)?;
        let (lines, truncated, offset) = bdroid_core::tail_with_offset(&path, params.lines)
            .map_err(|error| {
                let kind = if error.kind() == std::io::ErrorKind::NotFound {
                    ErrorKind::NotFound
                } else {
                    ErrorKind::Internal
                };
                RpcError::new(kind, format!("cannot read {}: {error}", path.display()))
            })?;
        Ok((
            LogTailResult {
                path: path.display().to_string(),
                stream: stream.to_owned(),
                lines,
                truncated,
            },
            path,
            offset,
        ))
    }

    fn log_tail(&self, params: LogTailParams) -> Result<LogTailResult, RpcError> {
        self.log_snapshot(params).map(|(result, _, _)| result)
    }
}

/// Stream appended lines for one `logs.subscribe` connection. The ack already carried the
/// tail and the byte offset; a reader thread only watches for EOF so an idle follower exits.
fn follow_log(
    writer: &mut UnixStream,
    path: &std::path::Path,
    mut offset: u64,
) -> std::io::Result<()> {
    let mut reader = writer.try_clone()?;
    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    thread::spawn(move || {
        let mut buf = [0u8; 64];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => {
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                Ok(_) => {}
            }
        }
    });
    let mut pending: Vec<u8> = Vec::new();
    loop {
        if closed.load(Ordering::Relaxed) {
            return Ok(());
        }
        let len = fs::metadata(path).map_or(0, |meta| meta.len());
        // shortcut: rotation is detected by a shorter file; a replacement that is already
        // larger than the old offset would lose its first bytes.
        if len < offset {
            offset = 0;
            pending.clear();
        }
        if len > offset {
            let mut file = fs::File::open(path)?;
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            file.take(len - offset).read_to_end(&mut bytes)?;
            offset = len;
            pending.extend_from_slice(&bytes);
            while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=position).collect();
                let text = String::from_utf8_lossy(&line[..line.len().saturating_sub(1)]);
                write_event(
                    writer,
                    &Event::LogLine {
                        line: text.into_owned(),
                    },
                )?;
            }
            continue;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Write an event until the peer closes. The socket is server-to-client after the
/// subscribe ack; a reader thread only watches for EOF so an idle subscription is
/// reaped instead of leaking a thread and a queue.
fn stream_events(
    writer: &mut UnixStream,
    events: Receiver<Event>,
    lagged: Arc<AtomicU64>,
) -> std::io::Result<()> {
    let mut reader = writer.try_clone()?;
    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    thread::spawn(move || {
        let mut buf = [0u8; 64];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => {
                    flag.store(true, Ordering::Relaxed);
                    return;
                }
                Ok(_) => {}
            }
        }
    });
    loop {
        match events.recv_timeout(Duration::from_millis(500)) {
            Ok(event) => {
                let dropped = lagged.swap(0, Ordering::Relaxed);
                if dropped > 0 {
                    write_event(writer, &Event::Lagged { dropped })?;
                }
                write_event(writer, &event)?;
            }
            Err(RecvTimeoutError::Timeout) => {
                let dropped = lagged.swap(0, Ordering::Relaxed);
                if dropped > 0 {
                    write_event(writer, &Event::Lagged { dropped })?;
                }
                if closed.load(Ordering::Relaxed) {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

fn write_event(writer: &mut UnixStream, event: &Event) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(&serde_json::json!({
        "jsonrpc": JSONRPC_VERSION,
        "method": "event",
        "params": event,
    }))
    .map_err(std::io::Error::other)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use crate::Server;
    use crate::test_support::*;
    use bdroid_proto::{
        EnsureResult, ErrorKind, GpuMode, GpuReport, HelloResult, InstanceList, InstanceLiveStatus,
        InstanceOpResult, InstanceState, LogTailResult, MAX_MESSAGE_BYTES, PROTOCOL_VERSION,
        Request, Response, WindowState,
    };

    /// `hello.features` is the method list an agent discovers at runtime, so it must
    /// match the dispatcher exactly. Read the production half of this file.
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
    fn an_oversized_response_becomes_a_small_error() {
        use std::io::BufRead;
        let (mut writer, reader) = std::os::unix::net::UnixStream::pair().unwrap();
        let huge = Response::ok(
            9,
            serde_json::json!({"blob": "x".repeat(MAX_MESSAGE_BYTES)}),
        );
        super::write_response(&mut writer, &huge).unwrap();
        let mut line = String::new();
        std::io::BufReader::new(reader)
            .read_line(&mut line)
            .unwrap();
        assert!(line.len() <= MAX_MESSAGE_BYTES + 1);
        let response: Response = serde_json::from_str(&line).unwrap();
        assert_eq!(response.id, 9);
        let error = response.error.unwrap();
        assert_eq!(error.data.kind, ErrorKind::Internal);
        assert!(error.hint.is_some());
    }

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
        assert!(result.features.contains(&"instance.status".to_owned()));
    }

    /// The launcher's Install button sends an id; the daemon resolves it to its own
    /// download cache, so an id that was never downloaded must not reach rootd.
    #[test]
    fn install_requires_a_cached_bundle() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "image.install",
                Some(serde_json::json!({ "id": "missing" })),
            ),
            &mut seen,
        );
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::NotFound);
    }

    #[test]
    fn gpu_status_lists_every_product_mode() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "gpu.status", None), &mut seen);
        let report: GpuReport = response.into_result().unwrap();
        assert_eq!(report.modes.len(), 4);
        assert!(report.modes.iter().any(|mode| mode.mode == GpuMode::Mesa));
    }

    #[test]
    fn logs_tail_reads_an_instance_stream_and_bounds_it() {
        let (server, _dir) = server();
        let logs = server.home.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("gaming-session.log"), "one\ntwo\nthree\n").unwrap();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "logs.tail",
                Some(serde_json::json!({"name": "gaming", "lines": 2})),
            ),
            &mut seen,
        );
        let result: LogTailResult = response.into_result().unwrap();
        assert_eq!(result.lines, ["two", "three"]);
        assert!(result.truncated);
        assert_eq!(result.stream, "session");
        let response = server.handle(
            &Request::new(
                3,
                "logs.tail",
                Some(serde_json::json!({"name": "../escape", "lines": 2})),
            ),
            &mut seen,
        );
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::InvalidParams);
    }

    #[test]
    fn instance_list_reports_the_live_adb_port_not_the_instance_file() {
        let (server, dir) = server();
        let instances = dir.path().join("root/instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("home/adb")).unwrap();
        std::fs::write(dir.path().join("home/adb/gaming.port"), "5556\n").unwrap();

        let mut seen = false;
        hello(&server, &mut seen);
        let list = server.handle(&Request::new(2, "instance.list", None), &mut seen);
        let list: InstanceList = list.into_result().unwrap();
        let gaming = list
            .instances
            .iter()
            .find(|instance| instance.id == "gaming")
            .unwrap();
        assert_eq!(gaming.adb_port, 5556);
    }

    #[test]
    fn instance_status_merges_rootd_boot_state_with_the_live_adb_port() {
        let (server, dir) = server();
        let server = server
            .with_lease_dir(dir.path().join("leases"))
            .with_shell_runtime(dir.path().join("run"));
        let instances = dir.path().join("root/instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("home/adb")).unwrap();
        std::fs::write(dir.path().join("home/adb/gaming.port"), "5557\n").unwrap();
        std::fs::create_dir_all(dir.path().join("leases")).unwrap();
        std::fs::write(
            dir.path().join("leases/dnsmasq.waydroid-gaming.leases"),
            "0 02:00:00:00:00:01 192.168.245.50 gaming *\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("run/bdroid-shells")).unwrap();
        std::fs::write(
            dir.path().join("run/bdroid-shells/gaming.foreground"),
            "com.example.game\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("run")).unwrap();
        let (stop, handle) =
            fake_rootd(&dir.path().join("run/rootd.sock"), &dir.path().join("root"));

        server.set_window("gaming", WindowState::Open);
        let mut seen = false;
        hello(&server, &mut seen);
        let status = server.handle(
            &Request::new(
                2,
                "instance.status",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        let status: InstanceLiveStatus = status.into_result().unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        handle.join().unwrap();
        assert_eq!(status.id, "gaming");
        assert_eq!(status.state, InstanceState::Running);
        assert!(status.boot_completed);
        assert_eq!(status.adb_port, 5557);
        assert_eq!(status.display_mode, Some(bdroid_proto::DisplayMode::Shell));
        assert_eq!(status.adb_ip.as_deref(), Some("192.168.245.50"));
        assert_eq!(status.adb_serial.as_deref(), Some("192.168.245.50:5555"));
        assert_eq!(status.foreground.as_deref(), Some("com.example.game"));
        assert_eq!(status.window, Some(WindowState::Open));
    }

    #[test]
    fn ui_detached_marks_only_a_tracked_window() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let detached = server.handle(
            &Request::new(
                2,
                "ui.detached",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        assert_eq!(detached.error.unwrap().data.kind, ErrorKind::Precondition);

        server.set_window("gaming", WindowState::Open);
        let (events, _lagged, _id) = server.subscribe();
        let detached = server.handle(
            &Request::new(
                3,
                "ui.detached",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        let detached: InstanceOpResult = detached.into_result().unwrap();
        assert_eq!(detached.state, "detached");
        assert_eq!(
            events.try_recv().unwrap(),
            bdroid_proto::Event::Window {
                id: "gaming".to_owned(),
                window: WindowState::Detached,
            }
        );
        assert_eq!(server.window("gaming"), Some(WindowState::Detached));
    }

    #[test]
    fn up_on_a_booted_guest_only_ensures_adb() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let user_home = dir.path().join("home");
        let root_home = dir.path().join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let leases = dir.path().join("leases");
        std::fs::create_dir_all(&leases).unwrap();
        std::fs::write(
            leases.join("dnsmasq.waydroid-gaming.leases"),
            "0 02:00:00:00:00:01 192.168.245.50 gaming *\n",
        )
        .unwrap();
        let adb = dir.path().join("adb");
        std::fs::write(
            &adb,
            "#!/bin/sh\ncase \"$*\" in *devices*) echo '192.168.245.50:5555 device';; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(dir.path().join("run")).unwrap();
        let (stop, handle) = fake_rootd(&dir.path().join("run/rootd.sock"), &root_home);
        let server = Server::with_root_home(
            user_home,
            root_home,
            dir.path().join("run/bd.sock"),
            dir.path().join("run/rootd.sock"),
        )
        .with_lease_dir(leases)
        .with_adb_bin(adb);

        let mut seen = false;
        hello(&server, &mut seen);
        let result = server.handle(
            &Request::new(
                2,
                "instance.up",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        let result: EnsureResult = result.into_result().unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        handle.join().unwrap();
        assert_eq!(result.id, "gaming");
        assert_eq!(result.state, InstanceState::Running);
        assert!(result.boot_completed);
        assert_eq!(result.action, "already-running");
        assert_eq!(result.adb, "connected 192.168.245.50:5555");
        assert_eq!(result.adb_serial.as_deref(), Some("192.168.245.50:5555"));
        assert!((5555..=5599).contains(&result.adb_port), "{result:?}");
    }

    #[test]
    fn events_subscribe_streams_state_changes() {
        use std::io::{BufRead, BufReader, Write};

        let (server, _dir) = server();
        let (mut client, server_end) = std::os::unix::net::UnixStream::pair().unwrap();
        let worker = server.clone();
        let handle = std::thread::spawn(move || worker.connection(server_end));
        let mut reader = BufReader::new(client.try_clone().unwrap());

        let hello = Request::new(
            1,
            "hello",
            Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
        );
        client
            .write_all(format!("{}\n", serde_json::to_string(&hello).unwrap()).as_bytes())
            .unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();

        let subscribe = Request::new(2, "events.subscribe", None);
        client
            .write_all(format!("{}\n", serde_json::to_string(&subscribe).unwrap()).as_bytes())
            .unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let ack: Response = serde_json::from_str(&line).unwrap();
        assert!(ack.error.is_none());

        server.set_state("gaming", InstanceState::Running);
        line.clear();
        reader.read_line(&mut line).unwrap();
        let note: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(note["method"], "event");
        let event: bdroid_proto::Event = serde_json::from_value(note["params"].clone()).unwrap();
        assert_eq!(
            event,
            bdroid_proto::Event::InstanceState {
                id: "gaming".to_owned(),
                state: InstanceState::Running,
            }
        );

        drop(reader);
        drop(client);
        handle.join().unwrap().unwrap();
    }

    #[test]
    fn logs_subscribe_streams_the_tail_and_then_new_lines() {
        use std::io::{BufRead, BufReader, Write};

        let (server, _dir) = server();
        let path = bdroid_core::instance_log(&server.home, "gaming", false);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "old\n").unwrap();

        let (mut client, server_end) = std::os::unix::net::UnixStream::pair().unwrap();
        let worker = server.clone();
        let handle = std::thread::spawn(move || worker.connection(server_end));
        let mut reader = BufReader::new(client.try_clone().unwrap());

        let hello = Request::new(
            1,
            "hello",
            Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
        );
        client
            .write_all(format!("{}\n", serde_json::to_string(&hello).unwrap()).as_bytes())
            .unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();

        let subscribe = Request::new(
            2,
            "logs.subscribe",
            Some(serde_json::json!({"name": "gaming", "lines": 10})),
        );
        client
            .write_all(format!("{}\n", serde_json::to_string(&subscribe).unwrap()).as_bytes())
            .unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let ack: Response = serde_json::from_str(&line).unwrap();
        let snapshot: LogTailResult = ack.into_result().unwrap();
        assert_eq!(snapshot.lines, ["old"]);

        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(file, "new").unwrap();

        line.clear();
        reader.read_line(&mut line).unwrap();
        let note: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(note["method"], "event");
        let event: bdroid_proto::Event = serde_json::from_value(note["params"].clone()).unwrap();
        assert_eq!(
            event,
            bdroid_proto::Event::LogLine {
                line: "new".to_owned()
            }
        );

        drop(reader);
        drop(client);
        handle.join().unwrap().unwrap();
    }

    #[test]
    fn an_image_download_runs_as_an_operation_and_reports_done() {
        let (server, _dir) = server();
        let (events, _lagged, _id) = server.subscribe();
        let mut seen = false;
        server.handle(
            &Request::new(
                1,
                "hello",
                Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
            ),
            &mut seen,
        );
        let response = server.handle(
            &Request::new(
                2,
                "image.download",
                Some(serde_json::json!({"url": "ftp://example.invalid"})),
            ),
            &mut seen,
        );
        let started: bdroid_proto::OpStarted = response.into_result().unwrap();
        let event = events
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        match event {
            bdroid_proto::Event::OpDone {
                op_id,
                result,
                error,
            } => {
                assert_eq!(op_id, started.op_id);
                assert!(result.is_none());
                assert_eq!(
                    error.expect("the invalid URL fails").data.kind,
                    ErrorKind::InvalidParams
                );
            }
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn cancelling_an_unknown_operation_is_false() {
        let (server, _dir) = server();
        let mut seen = false;
        server.handle(
            &Request::new(
                1,
                "hello",
                Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
            ),
            &mut seen,
        );
        let response = server.handle(
            &Request::new(2, "op.cancel", Some(serde_json::json!({"op_id": "op-404"}))),
            &mut seen,
        );
        let result: bdroid_proto::OpCancelResult = response.into_result().unwrap();
        assert_eq!(result.op_id, "op-404");
        assert!(!result.cancelled);
    }
}
