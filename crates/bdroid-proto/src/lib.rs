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

pub const PROTOCOL_VERSION: u32 = 1;
pub const JSONRPC_VERSION: &str = "2.0";
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
pub struct RpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub data: ErrorData,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct Request {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
pub struct Response {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
pub struct HelloParams {
    pub client: String,
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloResult {
    pub protocol: u32,
    pub daemon_version: String,
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub pid: u32,
    pub version: String,
    pub protocol: u32,
    pub instances: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Frozen,
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceSummary {
    pub id: String,
    pub name: String,
    pub state: InstanceState,
    pub display_mode: DisplayMode,
    #[serde(default)]
    pub adb_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceList {
    pub instances: Vec<InstanceSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareInstanceParams {
    pub name: String,
    pub mode: DisplayMode,
    pub scale: WindowScale,
    /// Explicit runtime for this instance. Absent: the daemon applies the user default,
    /// rootd applies its bootstrap runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default)]
    pub waydroid: WaydroidOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepareInstanceResult {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceOpParams {
    pub name: String,
    /// Start the per-instance relative-pointer helper; set by the daemon from
    /// the instance keymap, never by an unprivileged caller.
    #[serde(default)]
    pub pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceDeleteParams {
    pub name: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceOpResult {
    pub id: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceStatus {
    pub id: String,
    pub state: InstanceState,
    pub boot_completed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    Shell,
    Direct,
    /// No host window: the compositor renders offscreen and input is ADB-only.
    Headless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowScale {
    Stretch,
    Fit,
    Native,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmTranslator {
    #[default]
    None,
    Libndk,
    Libhoudini,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuMode {
    /// ANGLE on the NVK Vulkan HAL (the stock deployment's default).
    #[default]
    Angle,
    /// The driver mode's own GLES (NVIDIA NVRM for nvidia-prolapse).
    Native,
    /// The host glibc shim, ANGLE over the host NVIDIA Vulkan driver (mode E).
    GlibcShim,
    /// The host glibc shim with its native GL front (mode F).
    GlibcShimNative,
    /// Venus guest Mesa over the host render server (mode G).
    Venus,
}

/// Per-instance values written into the guest `[waydroid]` config that the patched runtime
/// reads: cgroup caps, a fixed display, and userdata. Absent fields leave the runtime default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Per-instance NVIDIA mode: angle (A) leaves `nvidia_native_gl=off`, native (B) sets
    /// `nvidia_native_gl=on`; both keep `nvidia-prolapse` with the gated vendor image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_mode: Option<GpuMode>,
    /// Per-instance ADB server. Absent keeps it enabled; `Some(false)` starts the guest
    /// without a host ADB server or a reserved port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct InstanceSection {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplaySection {
    pub mode: DisplayMode,
    pub scale: WindowScale,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSection {
    pub python: String,
    pub waydroid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
pub struct RuntimeUseParams {
    pub name: String,
    pub runtime_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeRollbackParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeDefaultParams {
    pub runtime_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeDefaultResult {
    pub runtime_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeBindingResult {
    pub id: String,
    pub runtime_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_runtime_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbOpParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbResult {
    pub id: String,
    pub port: u16,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbInstallParams {
    pub name: String,
    pub apk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbPackageParams {
    pub name: String,
    pub package: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbShellParams {
    pub name: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceNetwork {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbOutput {
    pub id: String,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslatorInstallParams {
    pub name: String,
    pub translator: ArmTranslator,
    pub source: Option<String>,
    pub source_home: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslatorRemoveParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslatorResult {
    pub id: String,
    pub translator: ArmTranslator,
    pub state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeFamily {
    Stock,
    Nvidia,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeInfo {
    pub id: String,
    pub family: RuntimeFamily,
    pub waydroid_version: String,
    pub patches: u32,
    pub tree: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wdn: Option<String>,
    pub modes: Vec<String>,
    pub capabilities: Vec<String>,
    pub default: bool,
    pub instances: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeList {
    pub runtimes: Vec<RuntimeInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageList {
    pub images: Vec<ImageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageUseParams {
    pub name: String,
    pub system: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDownloadParams {
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageCatalogParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// OTA base: `https://` mirror or a local `file://` tree. Defaults to the public OTA.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageCatalogEntry {
    pub id: String,
    pub android: String,
    pub variant: String,
    pub channel: String,
    pub size: u64,
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageCatalog {
    pub source: String,
    pub images: Vec<ImageCatalogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDownloadOfficialParams {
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
pub struct ImageDownloadResult {
    pub id: String,
    pub bundle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageBindingResult {
    pub name: String,
    pub image_system: String,
    pub image_vendor: String,
}

impl InstanceConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: 1,
            instance: InstanceSection { name: name.into() },
            display: DisplaySection {
                mode: DisplayMode::Shell,
                scale: WindowScale::Stretch,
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
    fn instance_schema_defaults_to_stretch() {
        let cfg = InstanceConfig::new("gaming");
        assert_eq!(cfg.display.mode, DisplayMode::Shell);
        assert_eq!(cfg.display.scale, WindowScale::Stretch);
        let text = toml_like(&cfg);
        assert!(text.contains("schema_version = 1"));
        assert!(text.contains("scale = \"stretch\""));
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
    fn gpu_modes_round_trip_through_json() {
        for (mode, name) in [
            (GpuMode::Angle, "angle"),
            (GpuMode::Native, "native"),
            (GpuMode::GlibcShim, "glibc_shim"),
            (GpuMode::GlibcShimNative, "glibc_shim_native"),
            (GpuMode::Venus, "venus"),
        ] {
            let value = serde_json::to_value(mode).unwrap();
            assert_eq!(value, serde_json::json!(name));
            assert_eq!(serde_json::from_value::<GpuMode>(value).unwrap(), mode);
        }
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
