// SPDX-License-Identifier: GPL-3.0-or-later
//! Thin client for `bdroidd`: one NDJSON request and one response per call.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::dbg_macro
    )
)]

use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use bdroid_proto::{
    AdbInstallParams, AdbOpParams, AdbOutput, AdbPackageParams, AdbPullParams, AdbPullResult,
    AdbPushParams, AdbPushResult, AdbResult, AdbScreenshotParams, AdbScreenshotResult,
    AdbShellParams, AdbUiDumpParams, AdbUiDumpResult, ArmTranslator, ArtifactInstallParams,
    ArtifactInstallPathParams, ArtifactInstallResult, CacheCleanParams, CacheCleanResult,
    CacheList, DaemonStatus, EnsureResult, ErrorKind, Event, GpuReport, HelloParams, HelloResult,
    ImageBindingResult, ImageDownloadOfficialParams, ImageDownloadParams, ImageDownloadResult,
    ImageUseParams, ImageView, ImageViewParams, InstanceList, InstanceLiveStatus, InstanceNetwork,
    InstanceOpParams, InstanceOpResult, InstancePlan, InstancePlanParams, InstanceResetResult,
    InstanceStatus, LogTailParams, LogTailResult, MAX_MESSAGE_BYTES, OpCancelParams,
    OpCancelResult, OpStarted, PROTOCOL_VERSION, PrepareInstanceParams, PrepareInstanceResult,
    Request, Response, RpcError, RuntimeBindingResult, RuntimeCatalog, RuntimeCatalogParams,
    RuntimeDefaultParams, RuntimeDefaultResult, RuntimeDownloadParams, RuntimeDownloadResult,
    RuntimeList, RuntimePatches, RuntimePatchesParams, RuntimeRollbackParams, RuntimeUseParams,
    TranslatorCacheResult, TranslatorDownloadParams, TranslatorInstallParams, TranslatorList,
    TranslatorRemoveParams, TranslatorResult,
};

#[derive(Debug)]
pub enum ClientError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Protocol(String),
    Rpc(RpcError),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Json(e) => write!(f, "invalid daemon response: {e}"),
            Self::Protocol(e) => write!(f, "{e}"),
            Self::Rpc(e) => match &e.hint {
                Some(hint) => write!(f, "{} (hint: {hint})", e.message),
                None => write!(f, "{}", e.message),
            },
        }
    }
}

impl std::error::Error for ClientError {}

impl From<std::io::Error> for ClientError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<RpcError> for ClientError {
    fn from(value: RpcError) -> Self {
        Self::Rpc(value)
    }
}

pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

/// A server-push connection opened with `events.subscribe` or `logs.subscribe`.
///
/// The daemon answers the subscribe request and then only writes notifications; use a
/// separate [`Client`] for RPC while this is open.
pub struct Subscription {
    reader: BufReader<UnixStream>,
    _writer: UnixStream,
    pending: Vec<u8>,
}

impl Subscription {
    /// Wait for one event. `Ok(None)` means the read timed out with no event; a
    /// closed daemon returns an error.
    pub fn next_event(&mut self) -> Result<Option<Event>, ClientError> {
        match self.reader.read_until(b'\n', &mut self.pending) {
            Ok(0) => {
                return Err(ClientError::Protocol(
                    "daemon closed the event stream".to_owned(),
                ));
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(ClientError::Io(e)),
        }
        #[derive(serde::Deserialize)]
        struct Notification {
            method: String,
            params: Event,
        }
        let note: Notification =
            serde_json::from_slice(&self.pending).map_err(ClientError::Json)?;
        self.pending.clear();
        if note.method != "event" {
            return Err(ClientError::Protocol(format!(
                "unexpected event method {:?}",
                note.method
            )));
        }
        Ok(Some(note.params))
    }

    /// Block until `op_id` finishes and decode its result. A lag marker is an error
    /// here: the dropped event may be this operation's `op.done`.
    pub fn wait<T: DeserializeOwned>(&mut self, op_id: &str) -> Result<T, ClientError> {
        self.wait_with(op_id, |_, _, _| {})
    }

    /// Like [`wait`](Self::wait), but reports every progress event for `op_id`.
    pub fn wait_with<T, F>(&mut self, op_id: &str, mut on_progress: F) -> Result<T, ClientError>
    where
        T: DeserializeOwned,
        F: FnMut(&str, u64, u64),
    {
        loop {
            match self.next_event()? {
                Some(Event::OpProgress {
                    op_id: progress,
                    phase,
                    done,
                    total,
                }) if progress == op_id => on_progress(&phase, done, total),
                Some(Event::OpDone {
                    op_id: done,
                    result,
                    error,
                }) if done == op_id => {
                    if let Some(error) = error {
                        return Err(ClientError::Rpc(error));
                    }
                    let value = result.unwrap_or(serde_json::Value::Null);
                    return serde_json::from_value(value).map_err(ClientError::Json);
                }
                Some(Event::Lagged { dropped }) => {
                    return Err(ClientError::Protocol(format!(
                        "event stream lagged by {dropped}; the operation may still be running"
                    )));
                }
                _ => {}
            }
        }
    }
}

impl Client {
    pub fn connect(path: &Path) -> Result<Self, ClientError> {
        let mut last = None;
        let mut stream = None;
        for _ in 0..20 {
            match UnixStream::connect(path) {
                Ok(value) => {
                    stream = Some(value);
                    break;
                }
                Err(e) => {
                    let retry = e.kind() == std::io::ErrorKind::ConnectionRefused;
                    last = Some(e);
                    if !retry {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        let stream = stream.ok_or_else(|| {
            ClientError::Io(last.unwrap_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "socket is not reachable")
            }))
        })?;
        // A daemon that accepts the socket and then stalls must not hang the caller
        // forever. `instance.up` and `session.start` may legitimately wait 600 s.
        stream.set_read_timeout(Some(std::time::Duration::from_secs(900)))?;
        let reader = BufReader::new(stream.try_clone()?);
        let mut client = Self {
            reader,
            writer: stream,
            next_id: 1,
        };
        client.hello()?;
        Ok(client)
    }

    /// Untyped request for a generic bridge (the launcher): the caller casts the
    /// result to the generated binding. Typed methods stay the preferred path.
    pub fn request(
        &mut self,
        method: &str,
        params: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, ClientError> {
        let response = self.call(method, params)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn hello(&mut self) -> Result<HelloResult, ClientError> {
        let params = HelloParams {
            client: "bdroid-cli".to_owned(),
            protocol: PROTOCOL_VERSION,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("hello", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Consume this connection into an event stream. A slow consumer gets
    /// `daemon.lagged` and loses the oldest events rather than stalling the daemon.
    pub fn subscribe(mut self) -> Result<Subscription, ClientError> {
        let response = self.call("events.subscribe", None)?;
        if let Some(error) = response.error {
            return Err(ClientError::Rpc(error));
        }
        // Long-lived: no event for a while is normal, so wake up and let the caller
        // decide whether to reconnect.
        self.writer
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
        Ok(Subscription {
            reader: self.reader,
            _writer: self.writer,
            pending: Vec::new(),
        })
    }

    fn start<T: serde::Serialize>(
        &mut self,
        method: &str,
        params: &T,
    ) -> Result<OpStarted, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Subscribe first, then start: events are not replayed, so a listener opened after
    /// the start could miss `op.done`.
    fn operation_reporting<T, P, F>(
        &mut self,
        method: &str,
        params: &P,
        on_progress: F,
    ) -> Result<T, ClientError>
    where
        T: DeserializeOwned,
        P: serde::Serialize,
        F: FnMut(&str, u64, u64),
    {
        let mut events = Client::connect(&self.socket_path())?.subscribe()?;
        let started = self.start(method, params)?;
        events.wait_with(&started.op_id, on_progress)
    }

    pub fn status(&mut self) -> Result<DaemonStatus, ClientError> {
        let response = self.call("daemon.status", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn list_instances(&mut self) -> Result<InstanceList, ClientError> {
        let response = self.call("instance.list", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn gpu_status(&mut self) -> Result<GpuReport, ClientError> {
        let response = self.call("gpu.status", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn logs_tail(&mut self, params: LogTailParams) -> Result<LogTailResult, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("logs.tail", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Consume this connection into a log stream. The daemon answers with the current tail,
    /// then writes only `log.line` events until the peer closes.
    pub fn subscribe_logs(
        mut self,
        params: LogTailParams,
    ) -> Result<(LogTailResult, Subscription), ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("logs.subscribe", Some(value))?;
        let snapshot = response
            .into_result::<LogTailResult>()
            .map_err(ClientError::Rpc)?;
        // Long-lived: no line for a while is normal, so wake up and let the caller decide
        // whether to reconnect.
        self.writer
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
        Ok((
            snapshot,
            Subscription {
                reader: self.reader,
                _writer: self.writer,
                pending: Vec::new(),
            },
        ))
    }

    pub fn instance_status(&mut self, name: &str) -> Result<InstanceLiveStatus, ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer: false,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.status", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Idempotent start: boot if needed, then start and connect ADB.
    pub fn ensure_instance(&mut self, name: &str) -> Result<EnsureResult, ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer: false,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.up", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn prepare_instance(
        &mut self,
        params: PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, ClientError> {
        self.instance_call("instance.prepare", params)
    }

    pub fn create_instance(
        &mut self,
        params: PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, ClientError> {
        self.instance_call("instance.create", params)
    }

    pub fn plan_instance(
        &mut self,
        params: InstancePlanParams,
    ) -> Result<InstancePlan, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.plan", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn delete_instance(
        &mut self,
        name: &str,
        force: bool,
    ) -> Result<InstanceOpResult, ClientError> {
        let params = bdroid_proto::InstanceDeleteParams {
            name: name.to_owned(),
            force,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.delete", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Erase Android user data; rootd refuses while the container is not stopped.
    pub fn reset_instance(&mut self, name: &str) -> Result<InstanceResetResult, ClientError> {
        let params = bdroid_proto::InstanceResetParams {
            name: name.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.reset", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn start_container(&mut self, name: &str) -> Result<InstanceOpResult, ClientError> {
        self.instance_op("container.start", name)
    }

    /// Daemon-internal variant that asks rootd for the relative-pointer helper.
    pub fn start_container_with_pointer(
        &mut self,
        name: &str,
        pointer: bool,
    ) -> Result<InstanceOpResult, ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("container.start", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn stop_container(&mut self, name: &str) -> Result<InstanceOpResult, ClientError> {
        self.instance_op("container.stop", name)
    }

    pub fn image_view(&mut self, params: ImageViewParams) -> Result<ImageView, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("image.view", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn download_official_image(
        &mut self,
        params: ImageDownloadOfficialParams,
    ) -> Result<ImageDownloadResult, ClientError> {
        self.download_official_image_with_progress(params, |_, _, _| {})
    }

    pub fn download_official_image_with_progress<F>(
        &mut self,
        params: ImageDownloadOfficialParams,
        on_progress: F,
    ) -> Result<ImageDownloadResult, ClientError>
    where
        F: FnMut(&str, u64, u64),
    {
        self.operation_reporting("image.download_official", &params, on_progress)
    }

    /// Start without waiting; use a [`Subscription`] for progress and `op.done`.
    pub fn start_official_image_download(
        &mut self,
        params: ImageDownloadOfficialParams,
    ) -> Result<OpStarted, ClientError> {
        self.start("image.download_official", &params)
    }

    pub fn download_image(
        &mut self,
        params: ImageDownloadParams,
    ) -> Result<ImageDownloadResult, ClientError> {
        self.download_image_with_progress(params, |_, _, _| {})
    }

    pub fn download_image_with_progress<F>(
        &mut self,
        params: ImageDownloadParams,
        on_progress: F,
    ) -> Result<ImageDownloadResult, ClientError>
    where
        F: FnMut(&str, u64, u64),
    {
        self.operation_reporting("image.download", &params, on_progress)
    }

    /// Start without waiting; use a [`Subscription`] for progress and `op.done`.
    pub fn start_image_download(
        &mut self,
        params: ImageDownloadParams,
    ) -> Result<OpStarted, ClientError> {
        self.start("image.download", &params)
    }

    pub fn use_image(&mut self, params: ImageUseParams) -> Result<ImageBindingResult, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("image.use", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn list_cache(&mut self) -> Result<CacheList, ClientError> {
        let response = self.call("cache.list", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn clean_cache(
        &mut self,
        params: CacheCleanParams,
    ) -> Result<CacheCleanResult, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("cache.clean", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn list_runtimes(&mut self) -> Result<RuntimeList, ClientError> {
        let response = self.call("runtime.list", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn runtime_patches(&mut self, id: &str) -> Result<RuntimePatches, ClientError> {
        let params = RuntimePatchesParams { id: id.to_owned() };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.patches", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn list_runtime_catalog(
        &mut self,
        params: RuntimeCatalogParams,
    ) -> Result<RuntimeCatalog, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.catalog", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn download_runtime(
        &mut self,
        id: &str,
        base: Option<String>,
    ) -> Result<RuntimeDownloadResult, ClientError> {
        self.download_runtime_with_progress(id, base, |_, _, _| {})
    }

    pub fn download_runtime_with_progress<F>(
        &mut self,
        id: &str,
        base: Option<String>,
        on_progress: F,
    ) -> Result<RuntimeDownloadResult, ClientError>
    where
        F: FnMut(&str, u64, u64),
    {
        let params = RuntimeDownloadParams {
            id: id.to_owned(),
            base,
        };
        self.operation_reporting("runtime.download", &params, on_progress)
    }

    /// Start without waiting; use a [`Subscription`] for progress and `op.done`.
    pub fn start_runtime_download(
        &mut self,
        id: &str,
        base: Option<String>,
    ) -> Result<OpStarted, ClientError> {
        let params = RuntimeDownloadParams {
            id: id.to_owned(),
            base,
        };
        self.start("runtime.download", &params)
    }

    pub fn start_session(&mut self, name: &str) -> Result<InstanceOpResult, ClientError> {
        self.instance_op("session.start", name)
    }

    /// The shell reports that the user closed its host window (ADR-0033).
    pub fn window_detached(&mut self, name: &str) -> Result<InstanceOpResult, ClientError> {
        self.instance_op("ui.detached", name)
    }

    /// Reopen a detached host window without restarting the guest (ADR-0046).
    pub fn window_open(&mut self, name: &str) -> Result<InstanceOpResult, ClientError> {
        self.instance_op("window.open", name)
    }

    pub fn use_runtime(
        &mut self,
        name: &str,
        runtime_id: &str,
    ) -> Result<RuntimeBindingResult, ClientError> {
        let params = RuntimeUseParams {
            name: name.to_owned(),
            runtime_id: runtime_id.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.use", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn set_runtime_default(
        &mut self,
        runtime_id: &str,
    ) -> Result<RuntimeDefaultResult, ClientError> {
        let params = RuntimeDefaultParams {
            runtime_id: runtime_id.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.default.set", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn rollback_runtime(&mut self, name: &str) -> Result<RuntimeBindingResult, ClientError> {
        let params = RuntimeRollbackParams {
            name: name.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.rollback", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn container_status(&mut self, name: &str) -> Result<InstanceStatus, ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer: false,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("container.status", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn adb_start(&mut self, name: &str) -> Result<AdbResult, ClientError> {
        self.adb_op("adb.start", name)
    }

    pub fn adb_stop(&mut self, name: &str) -> Result<AdbResult, ClientError> {
        self.adb_op("adb.stop", name)
    }

    pub fn instance_network(&mut self, name: &str) -> Result<InstanceNetwork, ClientError> {
        self.adb_call(
            "instance.network",
            InstanceOpParams {
                name: name.to_owned(),
                pointer: false,
            },
        )
    }

    /// Re-add rootd's missing per-bridge firewall rules. Idempotent and limited
    /// to rules rootd owns; foreign firewall tables are never touched.
    pub fn repair_network(&mut self, name: &str) -> Result<(), ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer: false,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("instance.repair_network", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn adb_connect(&mut self, name: &str) -> Result<AdbResult, ClientError> {
        self.adb_op("adb.connect", name)
    }

    pub fn adb_install(&mut self, name: &str, apk: &str) -> Result<AdbResult, ClientError> {
        let params = AdbInstallParams {
            name: name.to_owned(),
            apk: apk.to_owned(),
        };
        self.adb_call("adb.install", params)
    }

    pub fn adb_uninstall(&mut self, name: &str, package: &str) -> Result<AdbResult, ClientError> {
        let params = AdbPackageParams {
            name: name.to_owned(),
            package: package.to_owned(),
        };
        self.adb_call("adb.uninstall", params)
    }

    pub fn list_translators(&mut self) -> Result<TranslatorList, ClientError> {
        let response = self.call("translator.list", None)?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn download_translator(
        &mut self,
        translator: ArmTranslator,
    ) -> Result<TranslatorCacheResult, ClientError> {
        self.download_translator_with_progress(translator, |_, _, _| {})
    }

    pub fn download_translator_with_progress<F>(
        &mut self,
        translator: ArmTranslator,
        on_progress: F,
    ) -> Result<TranslatorCacheResult, ClientError>
    where
        F: FnMut(&str, u64, u64),
    {
        let params = TranslatorDownloadParams { translator };
        self.operation_reporting("translator.download", &params, on_progress)
    }

    /// Start without waiting; use a [`Subscription`] for progress and `op.done`.
    pub fn start_translator_download(
        &mut self,
        translator: ArmTranslator,
    ) -> Result<OpStarted, ClientError> {
        let params = TranslatorDownloadParams { translator };
        self.start("translator.download", &params)
    }

    /// Set the cooperative cancel flag; `false` means the operation already finished.
    pub fn cancel_operation(&mut self, op_id: &str) -> Result<OpCancelResult, ClientError> {
        let params = OpCancelParams {
            op_id: op_id.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("op.cancel", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn runtime_install(&mut self, path: &str) -> Result<(), ClientError> {
        let params = ArtifactInstallPathParams {
            path: path.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("runtime.install", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn image_install(&mut self, path: &str) -> Result<(), ClientError> {
        let params = ArtifactInstallPathParams {
            path: path.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("image.install", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    /// Install a runtime already in the download cache through the daemon, which calls
    /// rootd. This is the no-second-pkexec path used by `setup` and `create`.
    pub fn install_runtime_id(&mut self, id: &str) -> Result<ArtifactInstallResult, ClientError> {
        self.install_artifact("runtime.install", id)
    }

    /// Install an image already in the download cache through the daemon.
    pub fn install_image_id(&mut self, id: &str) -> Result<ArtifactInstallResult, ClientError> {
        self.install_artifact("image.install", id)
    }

    fn install_artifact(
        &mut self,
        method: &str,
        id: &str,
    ) -> Result<ArtifactInstallResult, ClientError> {
        let params = ArtifactInstallParams { id: id.to_owned() };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn translator_apply(
        &mut self,
        params: TranslatorInstallParams,
    ) -> Result<TranslatorResult, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("translator.apply", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn translator_remove(&mut self, name: &str) -> Result<TranslatorResult, ClientError> {
        let params = TranslatorRemoveParams {
            name: name.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("translator.remove", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn adb_shell(&mut self, name: &str, args: Vec<String>) -> Result<AdbOutput, ClientError> {
        self.adb_shell_with_timeout(name, args, 60)
    }

    pub fn adb_shell_with_timeout(
        &mut self,
        name: &str,
        args: Vec<String>,
        timeout_secs: u64,
    ) -> Result<AdbOutput, ClientError> {
        let params = AdbShellParams {
            name: name.to_owned(),
            args,
            timeout_secs,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call("adb.shell", Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn adb_pull(
        &mut self,
        name: &str,
        remote: &str,
        local: &str,
    ) -> Result<AdbPullResult, ClientError> {
        self.adb_call(
            "adb.pull",
            AdbPullParams {
                name: name.to_owned(),
                remote: remote.to_owned(),
                local: local.to_owned(),
            },
        )
    }

    pub fn adb_push(
        &mut self,
        name: &str,
        local: &str,
        remote: &str,
    ) -> Result<AdbPushResult, ClientError> {
        self.adb_call(
            "adb.push",
            AdbPushParams {
                name: name.to_owned(),
                local: local.to_owned(),
                remote: remote.to_owned(),
            },
        )
    }

    pub fn adb_ui_dump(&mut self, name: &str, out: &str) -> Result<AdbUiDumpResult, ClientError> {
        self.adb_call(
            "adb.ui_dump",
            AdbUiDumpParams {
                name: name.to_owned(),
                out: out.to_owned(),
            },
        )
    }

    pub fn adb_screenshot(
        &mut self,
        name: &str,
        out: &str,
    ) -> Result<AdbScreenshotResult, ClientError> {
        self.adb_call(
            "adb.screenshot",
            AdbScreenshotParams {
                name: name.to_owned(),
                out: out.to_owned(),
            },
        )
    }

    fn adb_call<T: serde::Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: T,
    ) -> Result<R, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    fn adb_op(&mut self, method: &str, name: &str) -> Result<AdbResult, ClientError> {
        let params = AdbOpParams {
            name: name.to_owned(),
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    fn instance_op(&mut self, method: &str, name: &str) -> Result<InstanceOpResult, ClientError> {
        let params = InstanceOpParams {
            name: name.to_owned(),
            pointer: false,
        };
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    fn instance_call(
        &mut self,
        method: &str,
        params: PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, ClientError> {
        let value = serde_json::to_value(params).map_err(ClientError::Json)?;
        let response = self.call(method, Some(value))?;
        response.into_result().map_err(ClientError::Rpc)
    }

    pub fn socket_path(&self) -> PathBuf {
        self.writer
            .peer_addr()
            .ok()
            .and_then(|addr| addr.as_pathname().map(Path::to_path_buf))
            .unwrap_or_default()
    }

    /// Bound each response read; `None` restores the platform default (no timeout).
    pub fn set_read_timeout(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ClientError> {
        self.writer.set_read_timeout(timeout)?;
        Ok(())
    }

    fn call(
        &mut self,
        method: &str,
        params: Option<serde_json::Value>,
    ) -> Result<Response, ClientError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let request = Request::new(id, method, params);
        let mut line = serde_json::to_vec(&request).map_err(ClientError::Json)?;
        line.push(b'\n');
        if line.len() > MAX_MESSAGE_BYTES {
            return Err(ClientError::Protocol(
                "request exceeds the 1 MiB limit".to_owned(),
            ));
        }
        self.writer.write_all(&line)?;
        self.writer.flush()?;

        let mut response_line = Vec::new();
        let read = self
            .reader
            .read_until(b'\n', &mut response_line)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                    ClientError::Protocol(
                        "daemon did not answer before the read timeout".to_owned(),
                    )
                }
                _ => ClientError::Io(e),
            })?;
        if read == 0 {
            return Err(ClientError::Protocol("daemon closed the socket".to_owned()));
        }
        if response_line.len() > MAX_MESSAGE_BYTES + 1 {
            return Err(ClientError::Protocol(
                "response exceeds the 1 MiB limit".to_owned(),
            ));
        }
        let response: Response =
            serde_json::from_slice(&response_line).map_err(ClientError::Json)?;
        if response.id != id {
            return Err(ClientError::Protocol(format!(
                "response id {} does not match request id {id}",
                response.id
            )));
        }
        Ok(response)
    }
}

impl ClientError {
    pub fn kind(&self) -> Option<ErrorKind> {
        match self {
            Self::Rpc(e) => Some(e.data.kind),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn a_daemon_hint_is_shown_after_the_message() {
        let error = ClientError::Rpc(
            RpcError::new(ErrorKind::Precondition, "download failed").with_hint("re-run to resume"),
        );
        assert_eq!(
            error.to_string(),
            "download failed (hint: re-run to resume)"
        );
    }

    #[test]
    fn handshake_then_status_and_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bdroidd.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            for (id, method, result) in [
                (
                    1,
                    "hello",
                    serde_json::json!({"protocol": 1, "daemon_version": "test", "features": []}),
                ),
                (
                    2,
                    "daemon.status",
                    serde_json::json!({"pid": 1, "version": "test", "protocol": 1, "instances": 0}),
                ),
                (3, "instance.list", serde_json::json!({"instances": []})),
            ] {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let req: Request = serde_json::from_str(&line).unwrap();
                assert_eq!(req.id, id);
                assert_eq!(req.method, method);
                let response = Response::ok(id, result);
                writeln!(writer, "{}", serde_json::to_string(&response).unwrap()).unwrap();
            }
        });
        let mut client = Client::connect(&path).unwrap();
        assert_eq!(client.status().unwrap().instances, 0);
        assert!(client.list_instances().unwrap().instances.is_empty());
        server.join().unwrap();
    }

    #[test]
    fn an_operation_waits_for_done_on_the_subscription() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bdroidd.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let reply = |writer: &mut std::os::unix::net::UnixStream, id, result| {
                let response = Response::ok(id, result);
                writeln!(writer, "{}", serde_json::to_string(&response).unwrap()).unwrap();
            };
            let hello =
                serde_json::json!({"protocol": 1, "daemon_version": "test", "features": []});

            let (main, _) = listener.accept().unwrap();
            let mut main_reader = BufReader::new(main.try_clone().unwrap());
            let mut main_writer = main;
            let mut line = String::new();
            main_reader.read_line(&mut line).unwrap();
            reply(&mut main_writer, 1, hello.clone());

            let (subscription, _) = listener.accept().unwrap();
            let mut subscription_reader = BufReader::new(subscription.try_clone().unwrap());
            let mut subscription_writer = subscription;
            line.clear();
            subscription_reader.read_line(&mut line).unwrap();
            reply(&mut subscription_writer, 1, hello);
            line.clear();
            subscription_reader.read_line(&mut line).unwrap();
            let req: Request = serde_json::from_str(&line).unwrap();
            assert_eq!(req.method, "events.subscribe");
            reply(&mut subscription_writer, req.id, serde_json::json!({}));

            line.clear();
            main_reader.read_line(&mut line).unwrap();
            let req: Request = serde_json::from_str(&line).unwrap();
            assert_eq!(req.method, "image.download");
            reply(
                &mut main_writer,
                req.id,
                serde_json::json!({"op_id": "op-1"}),
            );
            writeln!(
                subscription_writer,
                "{}",
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "event",
                    "params": {"kind": "op.done", "op_id": "op-1", "result": {"id": "x", "bundle": "/tmp/x"}},
                })
            )
            .unwrap();
        });

        let mut client = Client::connect(&path).unwrap();
        let result = client
            .download_image(ImageDownloadParams {
                url: "file:///unused".to_owned(),
            })
            .unwrap();
        assert_eq!(result.id, "x");
        server.join().unwrap();
    }
}
