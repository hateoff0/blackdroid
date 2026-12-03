// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol types for the `bdroidd` socket. No I/O and no process spawning live here.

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

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const PROTOCOL_VERSION: u32 = 1;
pub const JSONRPC_VERSION: &str = "2.0";
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ErrorKind {
    InvalidParams,
    NotFound,
    Exists,
    State,
    Precondition,
    AuthDenied,
    Cancelled,
    RootdUnavailable,
    DaemonUnavailable,
    ProtoMismatch,
    StartFailed,
    Internal,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidParams => "E_INVALID_PARAMS",
            Self::NotFound => "E_NOT_FOUND",
            Self::Exists => "E_EXISTS",
            Self::State => "E_STATE",
            Self::Precondition => "E_PRECONDITION",
            Self::AuthDenied => "E_AUTH_DENIED",
            Self::Cancelled => "E_CANCELLED",
            Self::RootdUnavailable => "E_ROOTD_UNAVAILABLE",
            Self::DaemonUnavailable => "E_DAEMON_UNAVAILABLE",
            Self::ProtoMismatch => "E_PROTO_MISMATCH",
            Self::StartFailed => "E_START_FAILED",
            Self::Internal => "E_INTERNAL",
        }
    }

    /// JSON-RPC reserved codes for transport-level problems; the product kind travels in
    /// `data.kind`, so the numeric code is only the category.
    pub fn code(self) -> i32 {
        match self {
            Self::InvalidParams => -32602,
            Self::DaemonUnavailable | Self::RootdUnavailable => -32001,
            Self::ProtoMismatch => -32002,
            Self::NotFound => -32004,
            Self::Exists => -32005,
            Self::State => -32006,
            Self::Precondition => -32007,
            Self::AuthDenied => -32008,
            Self::Cancelled => -32009,
            Self::StartFailed => -32010,
            Self::Internal => -32603,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub data: ErrorData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ErrorData {
    pub kind: ErrorKind,
}

impl RpcError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            code: kind.code(),
            message: message.into(),
            hint: None,
            data: ErrorData { kind },
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Request {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub params: Option<Value>,
}

impl Request {
    pub fn new(id: u64, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id,
            method: method.into(),
            params,
        }
    }

    pub fn params<T: for<'de> Deserialize<'de>>(&self) -> Result<T, RpcError> {
        let value = self.params.clone().unwrap_or(Value::Null);
        serde_json::from_value(value)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Response {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: u64, error: RpcError) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id,
            result: None,
            error: Some(error),
        }
    }

    pub fn into_result<T: for<'de> Deserialize<'de>>(self) -> Result<T, RpcError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let value = self.result.ok_or_else(|| {
            RpcError::new(
                ErrorKind::Internal,
                "daemon returned neither result nor error",
            )
        })?;
        serde_json::from_value(value)
            .map_err(|e| RpcError::new(ErrorKind::Internal, format!("invalid result: {e}")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct HelloParams {
    pub client: String,
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct HelloResult {
    pub protocol: u32,
    pub daemon_version: String,
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DaemonStatus {
    pub pid: u32,
    pub version: String,
    pub protocol: u32,
    pub instances: usize,
    /// Methods this daemon dispatches, excluding `hello`; the same list `hello` returns.
    #[serde(default)]
    pub features: Vec<String>,
}

/// `logs.tail`: one of `name` and `rootd` selects the stream; `shell` picks the compositor
/// log for an instance. `lines` defaults to 200 and is capped by the daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LogTailParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub rootd: bool,
    #[serde(default)]
    pub shell: bool,
    #[serde(default = "default_tail_lines")]
    pub lines: usize,
}

fn default_tail_lines() -> usize {
    200
}

/// The newest `lines` of one log. `truncated` means older output was omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LogTailResult {
    pub path: String,
    /// `session`, `shell` or `rootd`.
    pub stream: String,
    pub lines: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum WindowState {
    /// The host window exists and presents frames.
    Open,
    /// The user closed the window; the instance keeps rendering offscreen (ADR-0033).
    Detached,
    /// The instance renders offscreen by design (ADR-0032).
    Headless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum InstanceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Frozen,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceSummary {
    pub id: String,
    pub name: String,
    pub state: InstanceState,
    pub display_mode: DisplayMode,
    #[serde(default)]
    pub display_scale: WindowScale,
    #[serde(default)]
    pub adb_port: u16,
    /// Host window state; absent when the instance has no display or is stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_vendor: Option<String>,
    #[serde(default)]
    pub translator: ArmTranslator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_mode: Option<GpuMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_gl: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceList {
    pub instances: Vec<InstanceSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PrepareInstanceParams {
    pub name: String,
    /// Absent keeps the current display mode; `create` supplies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<DisplayMode>,
    /// Absent keeps the current scale; `create` supplies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<WindowScale>,
    /// Explicit runtime for this instance. Absent: the daemon applies the user default,
    /// rootd applies its bootstrap runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    /// Translator to bind. Absent preserves the existing binding and is the normal
    /// `prepare`; create passes `auto` (or an explicit choice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translator: Option<TranslatorChoice>,
    /// Installed image ids. `image_vendor` defaults to `image_system`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_vendor: Option<String>,
    /// Replaces the stored section as a whole: a client that changes one field sends the
    /// complete section, otherwise the omitted fields fall back to the runtime defaults.
    #[serde(default)]
    pub waydroid: WaydroidOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PrepareInstanceResult {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstancePlanParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translator: Option<TranslatorChoice>,
    /// `auto` (or absent) lets the daemon follow the runtime manifest's image requirements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_vendor: Option<String>,
    /// Concrete renderer, already resolved by the client (`auto` never reaches the daemon).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_mode: Option<GpuMode>,
    #[serde(default)]
    pub native_gl: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlanItem {
    /// `image`, `runtime` or `translator`.
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstancePlan {
    pub name: String,
    /// Concrete runtime; absent means rootd's bootstrap runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    pub runtime_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_vendor: Option<String>,
    pub image_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translator: Option<ArmTranslator>,
    pub translator_reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_mode: Option<GpuMode>,
    #[serde(default)]
    pub native_gl: bool,
    /// Missing payloads the daemon can fetch without root.
    pub downloads: Vec<PlanItem>,
    /// Verified cache entries that need the pkexec installer.
    pub installs: Vec<PlanItem>,
    /// Preconditions that block the create.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceOpParams {
    pub name: String,
    /// Start the per-instance relative-pointer helper; set by the daemon from
    /// the instance keymap, never by an unprivileged caller.
    #[serde(default)]
    pub pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceDeleteParams {
    pub name: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceResetParams {
    pub name: String,
}

/// A successful reset has already erased the data; the flag names what changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceResetResult {
    pub id: String,
    pub data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceOpResult {
    pub id: String,
    pub state: String,
    /// Soft instance-limit notice; the operation was allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceStatus {
    pub id: String,
    pub state: InstanceState,
    pub boot_completed: bool,
}

/// Live state of one instance, including the ADB port it currently holds.
///
/// The port is runtime state (`$BDROID_HOME/adb/<name>.port`), not a field of
/// `instance.toml`: a stopped instance reports 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceLiveStatus {
    pub id: String,
    pub state: InstanceState,
    pub boot_completed: bool,
    #[serde(default)]
    pub adb_port: u16,
    /// Configured display mode, when the instance file is readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_mode: Option<DisplayMode>,
    /// Stored waydroid options, so a client can re-prepare without losing them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waydroid: Option<WaydroidOptions>,
    /// Host window state; absent when the instance has no display or is stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    /// Guest address and ADB serial, when ADB is running and the IP is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_serial: Option<String>,
    /// Foreground package from the shell monitor; `None` without a running shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
}

/// Returned immediately by a long operation. Subscribe before starting it; events are
/// not replayed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OpStarted {
    pub op_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OpCancelParams {
    pub op_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OpCancelResult {
    pub op_id: String,
    /// `false` when the operation already finished.
    pub cancelled: bool,
}

/// One server-pushed notification on an `events.subscribe` or `logs.subscribe` connection.
///
/// The wire envelope is `{"jsonrpc":"2.0","method":"event","params":{...}}`;
/// `params` is this tagged enum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Event {
    /// A cached instance state changed; refetch `instance.status` for live fields.
    #[serde(rename = "instance.state")]
    InstanceState { id: String, state: InstanceState },
    /// The host window opened, detached or became headless (ADR-0033, ADR-0045).
    #[serde(rename = "window.state")]
    Window { id: String, window: WindowState },
    /// A line appended after the tail carried by the `logs.subscribe` ack.
    #[serde(rename = "log.line")]
    LogLine { line: String },
    /// Bytes or a phase changed. `total` is 0 when the size is unknown.
    #[serde(rename = "op.progress")]
    OpProgress {
        op_id: String,
        phase: String,
        done: u64,
        total: u64,
    },
    /// Terminal: exactly one of `result` and `error` is present.
    #[serde(rename = "op.done")]
    OpDone {
        op_id: String,
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<RpcError>,
    },
    /// The subscriber fell behind and this many events were dropped.
    #[serde(rename = "daemon.lagged")]
    Lagged { dropped: u64 },
}

/// Result of the idempotent `instance.up`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct EnsureResult {
    pub id: String,
    pub state: InstanceState,
    pub boot_completed: bool,
    #[serde(default)]
    pub adb_port: u16,
    /// `started`, `waited` or `already-running`.
    pub action: String,
    /// `connected <ip>:5555` or `disabled`.
    pub adb: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_serial: Option<String>,
    /// Soft instance-limit notice; the start was allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum DisplayMode {
    #[default]
    Shell,
    Direct,
    /// No host window: the compositor renders offscreen and input is ADB-only.
    Headless,
}

impl DisplayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Direct => "direct",
            Self::Headless => "headless",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum WindowScale {
    Stretch,
    #[default]
    Fit,
    Native,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ArmTranslator {
    #[default]
    None,
    Libndk,
    Libhoudini,
}

impl ArmTranslator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Libndk => "libndk",
            Self::Libhoudini => "libhoudini",
        }
    }
}

/// How the guest renders. This is a renderer, not a runtime family: `mesa` belongs to the
/// `mesa` runtime, while the NVIDIA modes need an `nvidia` runtime and its host assets.
///
/// `native_gl` is a separate flag (`WaydroidOptions::native_gl`), not a mode: it selects the
/// mode's own GLES instead of ANGLE. Only `nvidia-prolapse` and `glibc-shim` have one; `venus`
/// and `mesa` refuse it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum GpuMode {
    /// Stock Waydroid renderer on the host render node (mode M).
    #[default]
    Mesa,
    /// NVIDIA: our vendor image, ANGLE over the Rust RM (modes A/B).
    #[serde(alias = "nvidia_prolapse", alias = "angle", alias = "native")]
    NvidiaProlapse,
    /// NVIDIA: the host glibc shim over the installed driver (modes E/F).
    #[serde(alias = "glibc_shim", alias = "glibc_shim_native")]
    GlibcShim,
    /// Venus guest Mesa over the host render server (mode G).
    Venus,
}

impl GpuMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mesa => "mesa",
            Self::NvidiaProlapse => "nvidia-prolapse",
            Self::GlibcShim => "glibc-shim",
            Self::Venus => "venus",
        }
    }

    /// Whether `--native-gl` is meaningful for this renderer.
    pub fn supports_native_gl(self) -> bool {
        matches!(self, Self::NvidiaProlapse | Self::GlibcShim)
    }
}

/// One host render node and its DRM driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct GpuRenderer {
    pub node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
}

/// One product renderer and whether its host assets are present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct GpuModeStatus {
    pub mode: GpuMode,
    /// `ready`, `stale`, `missing` or `unavailable`.
    pub state: String,
    /// `yes`, `missing` or `-` when the mode has no native GL front.
    pub native_gl: String,
    pub detail: String,
}

/// `gpu.status`: read-only host inventory. Nothing is downloaded or changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct GpuReport {
    pub renderers: Vec<GpuRenderer>,
    pub modes: Vec<GpuModeStatus>,
    /// Renderer in the base `waydroid.cfg`; `None` until the host has one. A cfg
    /// without an NVIDIA key means `mesa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_mode: Option<GpuMode>,
    /// `nvidia_native_gl` in the same cfg; `None` when the key is absent, which the
    /// switch treats as off. Only `nvidia-prolapse` and `glibc-shim` use it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_native_gl: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<GpuMode>,
    pub recommended_reason: String,
}

/// Per-instance values written into the guest `[waydroid]` config that the patched runtime
/// reads: cgroup caps, a fixed display, and userdata. Absent fields leave the runtime default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WaydroidOptions {
    /// cgroup memory cap, MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_limit_mib: Option<u32>,
    /// Soft cgroup memory cap, MiB: reclaim and throttle above it without an OOM kill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_high_mib: Option<u32>,
    /// cgroup CPU cap, whole cores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pids_limit: Option<u32>,
    /// cgroup block I/O cap, MiB/s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub io_limit_mib: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lcd_density: Option<u32>,
    /// Fixed guest refresh rate, Hz: the rate hwcomposer advertises for this instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_hz: Option<u32>,
    /// Optional fixed-size ext4 userdata image, MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_size_mib: Option<u32>,
    /// Absolute custom userdata path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_data: Option<String>,
    /// Per-instance renderer. Absent leaves the runtime's own default (the NVIDIA runtime
    /// writes `nvidia-prolapse`; a mesa runtime stays on Mesa).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_mode: Option<GpuMode>,
    /// Use the renderer's own GLES instead of ANGLE. Only valid with `nvidia-prolapse`
    /// (`nvrm`) and `glibc-shim` (`nvnative`); absent means off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_gl: Option<bool>,
    /// Per-instance ADB server. Absent keeps it enabled; `Some(false)` starts the guest
    /// without a host ADB server or a reserved port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb: Option<bool>,
}

/// Current on-disk `instance.toml` schema. Schema 3 names the GPU renderer and carries
/// `native_gl` separately; older files are read through the legacy aliases.
pub const INSTANCE_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceConfig {
    pub schema_version: u32,
    pub instance: InstanceSection,
    pub display: DisplaySection,
    #[serde(default)]
    pub waydroid: WaydroidOptions,
    #[serde(default)]
    pub adb: AdbSection,
    #[serde(default)]
    pub translator: ArmTranslator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_vendor: Option<String>,
    /// Legacy development bootstrap; schema 2 migrates this into runtime_id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeSection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceSection {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DisplaySection {
    pub mode: DisplayMode,
    pub scale: WindowScale,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeSection {
    pub python: String,
    pub waydroid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbSection {
    /// Host ADB server port while this instance is running; 0 when stopped or disabled.
    #[serde(default)]
    pub port: u16,
    /// Whether a start allocates a host ADB server. Older files omit it and keep it on.
    #[serde(default = "adb_enabled_default")]
    pub enabled: bool,
}

fn adb_enabled_default() -> bool {
    true
}

impl Default for AdbSection {
    fn default() -> Self {
        Self {
            port: 0,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeUseParams {
    pub name: String,
    pub runtime_id: String,
}

/// Promote a cached runtime or image bundle to the system-wide installed set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ArtifactInstallParams {
    pub id: String,
}

/// Resolved at the daemon: the id alone identifies the bundle inside its cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ArtifactInstallPathParams {
    pub path: String,
}

/// The daemon answers with the id it received and the cache path it installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ArtifactInstallResult {
    pub id: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeRollbackParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeDefaultParams {
    pub runtime_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeDefaultResult {
    pub runtime_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeBindingResult {
    pub id: String,
    pub runtime_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_runtime_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbOpParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbResult {
    pub id: String,
    pub port: u16,
    /// Human-readable state (`connected <serial>`, `installed`, `failed`, …).
    pub state: String,
    /// Guest address and ADB serial, typed so agents do not parse `state`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// Package commands keep stdout: `adb install` prints `Failure [reason]` there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Guest exit status for package commands; 0 for control commands.
    #[serde(default)]
    pub exit_code: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbInstallParams {
    pub name: String,
    pub apk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbPackageParams {
    pub name: String,
    pub package: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbShellParams {
    pub name: String,
    pub args: Vec<String>,
    /// Host-side bound for the call; a stuck guest must not hang the daemon forever.
    #[serde(default = "default_shell_timeout")]
    pub timeout_secs: u64,
}

fn default_shell_timeout() -> u64 {
    60
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbPullParams {
    pub name: String,
    /// Guest path.
    pub remote: String,
    /// Host path; written by the daemon, not streamed through JSON.
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbPullResult {
    pub id: String,
    pub remote: String,
    pub local: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbPushParams {
    pub name: String,
    /// Host path; read by the daemon, not streamed through JSON.
    pub local: String,
    /// Guest path.
    pub remote: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbPushResult {
    pub id: String,
    pub local: String,
    pub remote: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbScreenshotParams {
    pub name: String,
    /// Host PNG path; the daemon writes it and returns only its size.
    pub out: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbScreenshotResult {
    pub id: String,
    pub out: String,
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbUiDumpParams {
    pub name: String,
    /// Absolute host XML path, written by the daemon.
    pub out: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbUiDumpResult {
    pub id: String,
    pub out: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InstanceNetwork {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
}

/// Result of one `adb shell` call.
///
/// A non-zero guest exit is a normal result, not a transport error: stdout and stderr
/// are still returned and `exit_code` carries the guest status. `timed_out` marks a
/// call killed by the host timeout; `truncated` marks stdout cut at the protocol cap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AdbOutput {
    pub id: String,
    /// Guest stdout, verbatim.
    pub output: String,
    /// Guest exit status; 128 + signal when the command was killed by a signal.
    #[serde(default)]
    pub exit_code: i32,
    /// Guest stderr, verbatim.
    #[serde(default)]
    pub stderr: String,
    /// The host timeout killed the call before ADB returned.
    #[serde(default)]
    pub timed_out: bool,
    /// stdout exceeded the transport cap and was cut at a UTF-8 boundary.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorInstallParams {
    pub name: String,
    pub translator: ArmTranslator,
    pub source: Option<String>,
    /// Set by the daemon from its own home before forwarding to rootd; clients omit it.
    #[serde(default)]
    pub source_home: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorRemoveParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorResult {
    pub id: String,
    pub translator: ArmTranslator,
    pub state: String,
}

/// One known translator, whether its payload is cached, and which instances use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorInfo {
    pub translator: ArmTranslator,
    /// Cache directory and CLI name (`libndk`, `libhoudini`).
    pub name: String,
    /// Upstream revision the payload is pinned to.
    pub pin: String,
    pub source: String,
    /// The extracted payload is present and ready to apply.
    pub cached: bool,
    /// Pinned archive size, the download the user would pay for.
    pub bytes: u64,
    /// On-disk size of the extracted payload; 0 while absent.
    pub cached_bytes: u64,
    pub instances: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorList {
    pub translators: Vec<TranslatorInfo>,
    /// What `auto` resolves to on this host, and why.
    pub auto: ArmTranslator,
    pub auto_reason: String,
}

/// Create-time translator input. `auto` is a policy resolved once against the host; the
/// instance file always stores the concrete `ArmTranslator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum TranslatorChoice {
    Auto,
    None,
    Libndk,
    Libhoudini,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorDownloadParams {
    pub translator: ArmTranslator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TranslatorCacheResult {
    pub translator: ArmTranslator,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum RuntimeFamily {
    Mesa,
    Nvidia,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeInfo {
    pub id: String,
    pub family: RuntimeFamily,
    pub waydroid_version: String,
    pub features: BTreeMap<String, u32>,
    pub tree: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wdn: Option<String>,
    pub modes: Vec<String>,
    pub capabilities: Vec<String>,
    pub default: bool,
    pub instances: usize,
    /// Present in `/var/lib/bdroid/runtimes`; false for a catalog/cache-only row.
    #[serde(default)]
    pub installed: bool,
    /// A verified bundle is waiting in `~/.local/share/bdroid/cache/runtimes`.
    #[serde(default)]
    pub cached: bool,
    /// Bundle size when known (catalog or installed tree); 0 otherwise.
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeList {
    pub runtimes: Vec<RuntimeInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimePatchesParams {
    pub id: String,
}

/// Provenance recorded in a runtime manifest, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimePatches {
    pub id: String,
    pub family: RuntimeFamily,
    pub base: String,
    pub set: String,
    pub tree: String,
    pub waydroid_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wdn: Option<String>,
    pub features: BTreeMap<String, u32>,
    /// Installed in `/var/lib/bdroid/runtimes`; false for a cache-only bundle.
    #[serde(default)]
    pub installed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeCatalogParams {
    /// Release base: the public runtime catalog, an `https://` mirror, or a local
    /// `file://` tree with `runtimes.toml`. Falls back to `BDROID_CATALOG_DIR`, then to the
    /// last fetched base, then to the public catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Ignore the cached index and fetch `runtimes.toml` again.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeCatalogEntry {
    pub id: String,
    pub family: RuntimeFamily,
    pub waydroid_version: String,
    pub features: BTreeMap<String, u32>,
    pub tree: String,
    pub modes: Vec<String>,
    /// Size of the bundle payload in the cache (the archive when `archive` is set).
    pub size: u64,
    /// SHA-256 of the bundle's `SHA256SUMS`, the same value `runtime.toml` carries.
    pub bundle_sha256: String,
    /// Release base: a directory containing `runtime.toml` and `SHA256SUMS`, or the
    /// directory holding `archive` when that is set.
    pub url: String,
    /// Archive asset name relative to `url`; when set, the bundle is downloaded and
    /// extracted instead of fetched file by file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    /// SHA-256 of `archive`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_sha256: Option<String>,
    #[serde(default)]
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeCatalog {
    pub source: String,
    #[serde(default)]
    pub from_cache: bool,
    pub runtimes: Vec<RuntimeCatalogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeDownloadParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RuntimeDownloadResult {
    pub id: String,
    pub bundle: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageInfo {
    pub id: String,
    pub android: String,
    pub variant: String,
    pub channel: String,
    pub system_sha256: String,
    pub vendor_sha256: String,
    #[serde(default)]
    pub system_size: u64,
    #[serde(default)]
    pub vendor_size: u64,
    /// Instance ids whose system or vendor image is this id.
    #[serde(default)]
    pub used_by: Vec<String>,
    /// Present in `/var/lib/bdroid/images`.
    #[serde(default)]
    pub installed: bool,
    /// Present in the unprivileged image cache.
    #[serde(default)]
    pub cached: bool,
    /// Present in the official catalog.
    #[serde(default)]
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageList {
    pub images: Vec<ImageInfo>,
}

/// One merged inventory row: installed, cached and catalog layers for an image id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageViewParams {
    /// Skip the catalog and return installed and cached images only.
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub refresh: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageView {
    pub images: Vec<ImageInfo>,
    /// Catalog source; absent when skipped or unreachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub from_cache: bool,
    /// Catalog failure; local rows are still valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_error: Option<String>,
}

/// One artifact payload in the unprivileged cache (`~/.local/share/bdroid/cache`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CacheEntry {
    /// `image` or `translator`.
    pub kind: String,
    pub id: String,
    pub bytes: u64,
    /// An incomplete or in-flight transfer, not a usable payload.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CacheList {
    pub entries: Vec<CacheEntry>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CacheCleanParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Remove complete payloads too; without it only `.partial` transfers are removed.
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CacheCleanResult {
    pub removed: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageUseParams {
    pub name: String,
    pub system: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageDownloadParams {
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageCatalogParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// OTA base: `https://` mirror or a local `file://` tree. Defaults to the public OTA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Ignore the cached catalog index and fetch the OTA metadata again.
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageCatalogEntry {
    pub id: String,
    pub android: String,
    pub variant: String,
    pub channel: String,
    pub size: u64,
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageCatalog {
    pub source: String,
    /// False when this response refreshed the OTA metadata, true when it came from the
    /// local index. `--refresh` always produces false.
    #[serde(default)]
    pub from_cache: bool,
    pub images: Vec<ImageCatalogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageDownloadOfficialParams {
    /// Exact catalog id. When set, it selects the system/vendor types and must still match
    /// the current OTA entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_type: Option<String>,
    /// OTA base: `https://` mirror or a local `file://` tree. Defaults to the public OTA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageDownloadResult {
    pub id: String,
    pub bundle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ImageBindingResult {
    pub name: String,
    pub image_system: String,
    pub image_vendor: String,
}

impl InstanceConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: INSTANCE_SCHEMA_VERSION,
            instance: InstanceSection { name: name.into() },
            display: DisplaySection {
                mode: DisplayMode::Shell,
                scale: WindowScale::Fit,
            },
            waydroid: WaydroidOptions::default(),
            adb: AdbSection::default(),
            translator: ArmTranslator::None,
            runtime_id: None,
            previous_runtime_id: None,
            image_system: None,
            image_vendor: None,
            runtime: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "ts")]
    macro_rules! exported {
        ($($ty:ty),* $(,)?) => {
            const EXPORTED: &[&str] = &[$(stringify!($ty)),*];

            fn export(config: &ts_rs::Config) {
                $(
                    <$ty as ts_rs::TS>::export(config).expect("export TypeScript binding");
                )*
            }
        };
    }

    #[cfg(feature = "ts")]
    exported![
        ErrorKind,
        RpcError,
        ErrorData,
        Request,
        Response,
        HelloParams,
        HelloResult,
        DaemonStatus,
        LogTailParams,
        LogTailResult,
        WindowState,
        InstanceState,
        Event,
        OpStarted,
        OpCancelParams,
        OpCancelResult,
        InstanceSummary,
        InstanceList,
        PrepareInstanceParams,
        PrepareInstanceResult,
        InstancePlanParams,
        PlanItem,
        InstancePlan,
        InstanceOpParams,
        InstanceDeleteParams,
        InstanceResetParams,
        InstanceResetResult,
        InstanceOpResult,
        InstanceStatus,
        InstanceLiveStatus,
        EnsureResult,
        DisplayMode,
        WindowScale,
        ArmTranslator,
        GpuMode,
        GpuRenderer,
        GpuModeStatus,
        GpuReport,
        WaydroidOptions,
        InstanceConfig,
        InstanceSection,
        DisplaySection,
        RuntimeSection,
        AdbSection,
        RuntimeUseParams,
        ArtifactInstallParams,
        ArtifactInstallPathParams,
        ArtifactInstallResult,
        RuntimeRollbackParams,
        RuntimeDefaultParams,
        RuntimeDefaultResult,
        RuntimeBindingResult,
        AdbOpParams,
        AdbResult,
        AdbInstallParams,
        AdbPackageParams,
        AdbShellParams,
        AdbPullParams,
        AdbPullResult,
        AdbPushParams,
        AdbPushResult,
        AdbScreenshotParams,
        AdbScreenshotResult,
        AdbUiDumpParams,
        AdbUiDumpResult,
        InstanceNetwork,
        AdbOutput,
        TranslatorInstallParams,
        TranslatorRemoveParams,
        TranslatorResult,
        TranslatorInfo,
        TranslatorList,
        TranslatorChoice,
        TranslatorDownloadParams,
        TranslatorCacheResult,
        RuntimeFamily,
        RuntimeInfo,
        RuntimeList,
        RuntimePatchesParams,
        RuntimePatches,
        RuntimeCatalogParams,
        RuntimeCatalogEntry,
        RuntimeCatalog,
        RuntimeDownloadParams,
        RuntimeDownloadResult,
        ImageInfo,
        ImageList,
        ImageViewParams,
        ImageView,
        CacheEntry,
        CacheList,
        CacheCleanParams,
        CacheCleanResult,
        ImageUseParams,
        ImageDownloadParams,
        ImageCatalogParams,
        ImageCatalogEntry,
        ImageCatalog,
        ImageDownloadOfficialParams,
        ImageDownloadResult,
        ImageBindingResult,
    ];

    #[cfg(feature = "ts")]
    fn binding_files(dir: &std::path::Path) -> std::collections::BTreeMap<String, String> {
        let mut files = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(dir).expect("read bindings directory") {
            let path = entry.expect("directory entry").path();
            if path.extension().is_some_and(|extension| extension == "ts") {
                files.insert(
                    path.file_name()
                        .expect("file name")
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read_to_string(&path).expect("read binding"),
                );
            }
        }
        files
    }

    #[cfg(feature = "ts")]
    #[test]
    #[ignore = "run via `cargo xtask types`"]
    fn export_typescript_bindings() {
        let out = std::path::PathBuf::from(
            std::env::var("BDROID_TS_OUT").expect("BDROID_TS_OUT is set by `cargo xtask types`"),
        );
        std::fs::create_dir_all(&out).expect("create bindings directory");
        export(
            &ts_rs::Config::new()
                .with_out_dir(&out)
                .with_large_int("number"),
        );

        let mut names: Vec<String> = binding_files(&out)
            .keys()
            .filter_map(|name| name.strip_suffix(".ts").map(str::to_owned))
            .filter(|name| name != "index")
            .collect();
        names.sort();
        let mut index = String::from("// Generated by `cargo xtask types`; do not edit.\n\n");
        for name in &names {
            index.push_str(&format!("export * from \"./{name}\";\n"));
        }
        std::fs::write(out.join("index.ts"), index).expect("write index.ts");
        println!("types: exported {} bindings", names.len());

        if let Ok(expected) = std::env::var("BDROID_TS_CHECK") {
            let expected = binding_files(std::path::Path::new(&expected));
            let actual = binding_files(&out);
            assert_eq!(
                actual.keys().collect::<Vec<_>>(),
                expected.keys().collect::<Vec<_>>(),
                "TypeScript binding files are stale; run `cargo xtask types`"
            );
            for (name, body) in &expected {
                assert_eq!(
                    actual.get(name),
                    Some(body),
                    "{name} is stale; run `cargo xtask types`"
                );
            }
        }
    }

    #[cfg(feature = "ts")]
    #[test]
    fn every_public_dto_has_a_typescript_binding() {
        let mut missing = Vec::new();
        for line in include_str!("lib.rs").lines() {
            let Some(rest) = line
                .strip_prefix("pub struct ")
                .or_else(|| line.strip_prefix("pub enum "))
            else {
                continue;
            };
            let name = rest
                .split([' ', '{', '<', ';'])
                .next()
                .expect("declaration name");
            if !EXPORTED.contains(&name) {
                missing.push(name.to_owned());
            }
        }
        assert!(
            missing.is_empty(),
            "public DTOs missing from the TypeScript export list: {missing:?}"
        );
    }

    #[test]
    fn request_round_trips_with_params() {
        let req = Request::new(
            7,
            "hello",
            Some(serde_json::json!({"client":"test","protocol":1})),
        );
        let text = serde_json::to_string(&req).unwrap();
        let parsed: Request = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed, req);
        let params: HelloParams = parsed.params().unwrap();
        assert_eq!(params.protocol, PROTOCOL_VERSION);
    }

    #[test]
    fn error_keeps_the_stable_kind() {
        let err = RpcError::new(ErrorKind::NotFound, "no such instance");
        let value = serde_json::to_value(&err).unwrap();
        assert_eq!(value["data"]["kind"], "not_found");
        assert_eq!(value["code"], -32004);
        assert_eq!(err.data.kind.as_str(), "E_NOT_FOUND");
    }

    #[test]
    fn instance_schema_defaults_to_fit() {
        let cfg = InstanceConfig::new("gaming");
        assert_eq!(cfg.display.mode, DisplayMode::Shell);
        assert_eq!(cfg.display.scale, WindowScale::Fit);
        let text = toml_like(&cfg);
        assert!(text.contains("schema_version = 3"));
        assert!(text.contains("scale = \"fit\""));
    }

    #[test]
    fn headless_display_mode_round_trips_through_json() {
        let value = serde_json::to_value(DisplayMode::Headless).unwrap();
        assert_eq!(value, serde_json::json!("headless"));
        assert_eq!(
            serde_json::from_value::<DisplayMode>(value).unwrap(),
            DisplayMode::Headless
        );
    }

    #[test]
    fn gpu_modes_round_trip_through_json_with_their_product_names() {
        for (mode, name) in [
            (GpuMode::Mesa, "mesa"),
            (GpuMode::NvidiaProlapse, "nvidia-prolapse"),
            (GpuMode::GlibcShim, "glibc-shim"),
            (GpuMode::Venus, "venus"),
        ] {
            let value = serde_json::to_value(mode).unwrap();
            assert_eq!(value, serde_json::json!(name));
            assert_eq!(serde_json::from_value::<GpuMode>(value).unwrap(), mode);
        }
    }

    #[test]
    fn legacy_gpu_names_are_still_read() {
        for name in ["angle", "native", "nvidia_prolapse"] {
            let mode: GpuMode = serde_json::from_value(serde_json::json!(name)).unwrap();
            assert_eq!(mode, GpuMode::NvidiaProlapse, "{name}");
        }
        for name in ["glibc_shim", "glibc_shim_native"] {
            let mode: GpuMode = serde_json::from_value(serde_json::json!(name)).unwrap();
            assert_eq!(mode, GpuMode::GlibcShim, "{name}");
        }
    }

    #[test]
    fn native_gl_is_limited_to_the_modes_that_have_their_own_gles() {
        assert!(GpuMode::NvidiaProlapse.supports_native_gl());
        assert!(GpuMode::GlibcShim.supports_native_gl());
        assert!(!GpuMode::Mesa.supports_native_gl());
        assert!(!GpuMode::Venus.supports_native_gl());
    }

    fn toml_like(cfg: &InstanceConfig) -> String {
        // The daemon owns TOML via bdroid-core; this keeps proto's test dependency-free.
        format!(
            "schema_version = {}\nscale = \"{}\"",
            cfg.schema_version,
            match cfg.display.scale {
                WindowScale::Stretch => "stretch",
                WindowScale::Fit => "fit",
                WindowScale::Native => "native",
            }
        )
    }
}
