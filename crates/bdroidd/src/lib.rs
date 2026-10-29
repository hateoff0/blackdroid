// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroidd`: the unprivileged user daemon. It owns the instance directory registry
//! and serves the JSON-RPC socket; privileged lifecycle operations belong to `bdroid-rootd`.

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

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bdroid_client::Client;
use bdroid_core::{
    InstanceName, ensure_private_dir, home as default_home, list_instances, load_instance,
    socket_path as default_socket,
};
use bdroid_proto::{
    AdbInstallParams, AdbOpParams, AdbOutput, AdbPackageParams, AdbResult, AdbShellParams,
    ArmTranslator, DaemonStatus, ErrorKind, HelloParams, HelloResult, ImageBindingResult,
    ImageCatalog, ImageCatalogEntry, ImageCatalogParams, ImageDownloadOfficialParams,
    ImageDownloadParams, ImageDownloadResult, ImageList, ImageUseParams, InstanceList,
    InstanceOpParams, InstanceOpResult, InstanceState, InstanceStatus, JSONRPC_VERSION,
    MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PrepareInstanceParams, PrepareInstanceResult, Request,
    Response, RpcError, RuntimeBindingResult, RuntimeList, RuntimeRollbackParams, RuntimeUseParams,
    TranslatorInstallParams, TranslatorRemoveParams, TranslatorResult,
};

pub const FEATURES: &[&str] = &[
    "daemon.status",
    "instance.create",
    "image.catalog",
    "image.download",
    "image.download_official",
    "image.list",
    "image.use",
    "instance.list",
    "runtime.list",
    "runtime.rollback",
    "runtime.use",
    "session.start",
];

pub const DEFAULT_ROOTD_SOCKET: &str = "/run/bdroid/rootd.sock";
pub const DEFAULT_ROOT_HOME: &str = "/var/lib/bdroid";

#[derive(Debug, Clone)]
pub struct Server {
    home: PathBuf,
    root_home: PathBuf,
    socket: PathBuf,
    rootd_socket: PathBuf,
    lease_dir: PathBuf,
    adb_bin: PathBuf,
    states: Arc<Mutex<HashMap<String, InstanceState>>>,
    version: String,
}

impl Server {
    pub fn new(home: PathBuf, socket: PathBuf, rootd_socket: PathBuf) -> Self {
        Self::with_root_home(home, PathBuf::from(DEFAULT_ROOT_HOME), socket, rootd_socket)
    }

    pub fn with_root_home(
        home: PathBuf,
        root_home: PathBuf,
        socket: PathBuf,
        rootd_socket: PathBuf,
    ) -> Self {
        Self {
            home,
            root_home,
            socket,
            rootd_socket,
            lease_dir: PathBuf::from("/var/lib/misc"),
            adb_bin: PathBuf::from("adb"),
            states: Arc::new(Mutex::new(HashMap::new())),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    pub fn from_env() -> Self {
        Self::with_root_home(
            default_home(),
            PathBuf::from(DEFAULT_ROOT_HOME),
            default_socket(),
            PathBuf::from(DEFAULT_ROOTD_SOCKET),
        )
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn rootd_socket(&self) -> &Path {
        &self.rootd_socket
    }

    pub fn root_home(&self) -> &Path {
        &self.root_home
    }

    pub fn with_lease_dir(mut self, dir: PathBuf) -> Self {
        self.lease_dir = dir;
        self
    }

    pub fn with_adb_bin(mut self, bin: PathBuf) -> Self {
        self.adb_bin = bin;
        self
    }

    fn state(&self, name: &str) -> Option<InstanceState> {
        self.states
            .lock()
            .ok()
            .and_then(|states| states.get(name).copied())
    }

    fn set_state(&self, name: &str, state: InstanceState) {
        if let Ok(mut states) = self.states.lock() {
            states.insert(name.to_owned(), state);
        }
    }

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

    fn connection(&self, stream: UnixStream) -> std::io::Result<()> {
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
                    for instance in &mut list.instances {
                        if let Some(state) = self.state(&instance.id) {
                            instance.state = state;
                        }
                    }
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
            "instance.create" => {
                let params: PrepareInstanceParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.prepare_instance(params) {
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

impl Server {
    fn rootd(&self) -> Result<Client, RpcError> {
        let mut last = None;
        for _ in 0..100 {
            match Client::connect(&self.rootd_socket) {
                Ok(client) => return Ok(client),
                Err(e) => {
                    let retry = matches!(
                        &e,
                        bdroid_client::ClientError::Io(io)
                            if io.kind() == std::io::ErrorKind::ConnectionRefused
                    );
                    last = Some(e.to_string());
                    if !retry {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        Err(RpcError::new(
            ErrorKind::RootdUnavailable,
            last.unwrap_or_else(|| "rootd is not reachable".to_owned()),
        )
        .with_hint("check bdroid-rootd and this uid in /etc/bdroid/rootd.toml"))
    }

    fn instances(&self) -> Result<InstanceList, RpcError> {
        match self.rootd() {
            Ok(mut client) => client
                .list_instances()
                .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string())),
            Err(_) => list_instances(&self.home)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string())),
        }
    }

    fn prepare_instance(
        &self,
        params: PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .prepare_instance(&params.name, params.mode, params.scale)
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    fn start_session(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
        let name = InstanceName::new(name)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))?;
        load_instance(self.root_home(), name.as_str())
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let runtime = {
            let mut rootd = self.rootd()?;
            rootd
                .instance_runtime(name.as_str())
                .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?
        };
        let log_dir = self.home.join("logs");
        ensure_private_dir(&log_dir)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let log = log_dir.join(format!("{}-session.log", name.as_str()));
        rotate_log(&log);
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let child = Command::new(&runtime.python)
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name.as_str())
            .arg("session")
            .arg("start")
            .env("WAYDROID_ROOT", self.root_home())
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
        self.set_state(name.as_str(), InstanceState::Starting);
        let deadline = Instant::now() + Duration::from_secs(600);
        let started = Instant::now();
        loop {
            let status = self.container_status(name.as_str())?;
            match status.state {
                InstanceState::Running if status.boot_completed => {
                    self.set_state(name.as_str(), InstanceState::Running);
                    return Ok(InstanceOpResult {
                        id: name.as_str().to_owned(),
                        state: format!("running pid {}", child.id()),
                    });
                }
                InstanceState::Stopped | InstanceState::Frozen | InstanceState::Broken => {
                    if started.elapsed() < Duration::from_secs(15) {
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    return Err(RpcError::new(
                        ErrorKind::StartFailed,
                        format!("session {} is {:?}", name.as_str(), status.state),
                    ));
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("{} did not boot within 600s", name.as_str()),
                ));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn download_image(&self, params: ImageDownloadParams) -> Result<ImageDownloadResult, RpcError> {
        let base = params.url.trim_end_matches('/');
        if !(base.starts_with("https://") || base.starts_with("file://")) {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "image URL must be https:// or file://",
            ));
        }
        let cache = self.home.join("cache/images");
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let text = curl_text(&format!("{base}/image.toml"))?;
        let manifest: bdroid_core::ImageManifest = toml::from_str(&text)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        if manifest.schema_version != bdroid_core::IMAGE_SCHEMA_VERSION {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "unsupported image schema",
            ));
        }
        if manifest.id.is_empty()
            || manifest.id == "."
            || manifest.id == ".."
            || manifest.id.contains('/')
            || manifest.id.contains('\\')
        {
            return Err(RpcError::new(ErrorKind::Precondition, "invalid image id"));
        }
        let staging =
            cache
                .join(".staging")
                .join(format!("{}-{}", manifest.id, std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let result = (|| -> Result<(), RpcError> {
            std::fs::write(staging.join("image.toml"), &text)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            for (name, expected, size) in [
                ("system.img", &manifest.system_sha256, manifest.system_size),
                ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
            ] {
                let path = staging.join(name);
                download_to(&format!("{base}/{name}"), &path, size)?;
                let actual = hash_file(&path)?;
                if actual != *expected {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!("hash mismatch for {name}: expected {expected}, got {actual}"),
                    ));
                }
            }
            let target = cache.join(&manifest.id);
            if target.exists() {
                std::fs::remove_dir_all(&target)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            }
            std::fs::rename(&staging, &target)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result?;
        Ok(ImageDownloadResult {
            id: manifest.id.clone(),
            bundle: cache.join(&manifest.id).display().to_string(),
        })
    }

    fn official_catalog(&self, params: ImageCatalogParams) -> Result<ImageCatalog, RpcError> {
        let arch = params.arch.unwrap_or_else(|| match std::env::consts::ARCH {
            "x86_64" => "x86_64".to_owned(),
            "aarch64" => "arm64".to_owned(),
            "arm" => "arm".to_owned(),
            other => other.to_owned(),
        });
        let base =
            std::env::var("BDROID_OTA_BASE").unwrap_or_else(|_| "https://ota.waydro.id".to_owned());
        let vendor_entry = latest_ota(
            &format!("{base}/vendor/waydroid_{arch}/MAINLINE.json"),
            None,
        )?;
        let mut images = Vec::new();
        for system_type in ["VANILLA", "GAPPS"] {
            let system_entry = latest_ota(
                &format!("{base}/system/lineage/waydroid_{arch}/{system_type}.json"),
                params.android_version.as_deref(),
            )?;
            let id = official_id(&arch, system_type, "MAINLINE", &system_entry, &vendor_entry);
            images.push(ImageCatalogEntry {
                id: id.clone(),
                android: android_major(&system_entry.version)
                    .unwrap_or(&system_entry.version)
                    .to_owned(),
                variant: system_entry.romtype.clone(),
                channel: "official".to_owned(),
                size: system_entry.size + vendor_entry.size,
                cached: self.home.join("cache/images").join(id).is_dir(),
            });
        }
        Ok(ImageCatalog {
            source: format!("{base} ({arch})"),
            images,
        })
    }

    fn download_official_image(
        &self,
        params: ImageDownloadOfficialParams,
    ) -> Result<ImageDownloadResult, RpcError> {
        let arch = params.arch.unwrap_or_else(|| match std::env::consts::ARCH {
            "x86_64" => "x86_64".to_owned(),
            "aarch64" => "arm64".to_owned(),
            "arm" => "arm".to_owned(),
            other => other.to_owned(),
        });
        let system_type = params.system_type.unwrap_or_else(|| "VANILLA".to_owned());
        let vendor_type = params.vendor_type.unwrap_or_else(|| "MAINLINE".to_owned());
        let base =
            std::env::var("BDROID_OTA_BASE").unwrap_or_else(|_| "https://ota.waydro.id".to_owned());
        let system_entry = latest_ota(
            &format!("{base}/system/lineage/waydroid_{arch}/{system_type}.json"),
            params.android_version.as_deref(),
        )?;
        let vendor_entry = latest_ota(
            &format!("{base}/vendor/waydroid_{arch}/{vendor_type}.json"),
            None,
        )?;
        let id = official_id(
            &arch,
            &system_type,
            &vendor_type,
            &system_entry,
            &vendor_entry,
        );
        let cache = self.home.join("cache/images");
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let staging = cache
            .join(".staging")
            .join(format!("{id}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let result = (|| -> Result<bdroid_core::ImageManifest, RpcError> {
            for (entry, name) in [(&system_entry, "system"), (&vendor_entry, "vendor")] {
                let archive = staging.join(format!("{name}.zip"));
                download_to(&entry.url, &archive, entry.size)?;
                let actual = hash_file(&archive)?;
                if actual != entry.id {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!(
                            "{name} archive hash mismatch: expected {}, got {actual}",
                            entry.id
                        ),
                    ));
                }
                let extract = staging.join(format!("{name}-extract"));
                std::fs::create_dir_all(&extract)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
                let file = format!("{name}.img");
                let output = Command::new("unzip")
                    .args(["-q", "-o", "-j"])
                    .arg(&archive)
                    .arg(&file)
                    .args(["-d"])
                    .arg(&extract)
                    .output()
                    .map_err(|e| {
                        RpcError::new(ErrorKind::Precondition, format!("cannot run unzip: {e}"))
                    })?;
                if !output.status.success() {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!(
                            "cannot extract {file}: {}",
                            String::from_utf8_lossy(&output.stderr).trim()
                        ),
                    ));
                }
                let extracted = extract.join(&file);
                if !extracted.is_file() {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!("{file} is missing from the official archive"),
                    ));
                }
                std::fs::rename(&extracted, staging.join(&file))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
                let _ = std::fs::remove_file(&archive);
                let _ = std::fs::remove_dir_all(&extract);
            }
            let system_sha = hash_file(&staging.join("system.img"))?;
            let vendor_sha = hash_file(&staging.join("vendor.img"))?;
            let manifest = bdroid_core::ImageManifest {
                schema_version: bdroid_core::IMAGE_SCHEMA_VERSION,
                id: id.clone(),
                android: system_entry.version.clone(),
                variant: system_entry.romtype.clone(),
                channel: "official".to_owned(),
                system_sha256: system_sha,
                vendor_sha256: vendor_sha,
                system_size: std::fs::metadata(staging.join("system.img"))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                    .len(),
                vendor_size: std::fs::metadata(staging.join("vendor.img"))
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                    .len(),
            };
            std::fs::write(
                staging.join("image.toml"),
                toml::to_string(&manifest)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?,
            )
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            let target = cache.join(&manifest.id);
            if target.exists() {
                std::fs::remove_dir_all(&target)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            }
            std::fs::rename(&staging, &target)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            Ok(manifest)
        })();
        let manifest = match result {
            Ok(manifest) => manifest,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
        Ok(ImageDownloadResult {
            id: manifest.id.clone(),
            bundle: cache.join(&manifest.id).display().to_string(),
        })
    }

    fn use_image(&self, params: ImageUseParams) -> Result<ImageBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .use_image(params)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    fn images(&self) -> Result<ImageList, RpcError> {
        let mut client = self.rootd()?;
        client
            .list_images()
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    fn use_runtime(&self, name: &str, runtime_id: &str) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .use_runtime(name, runtime_id)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    fn rollback_runtime(&self, name: &str) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .rollback_runtime(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }

    fn runtimes(&self) -> Result<RuntimeList, RpcError> {
        let mut client = self.rootd()?;
        client
            .list_runtimes()
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    fn translator_apply(
        &self,
        mut params: TranslatorInstallParams,
    ) -> Result<TranslatorResult, RpcError> {
        if params.source.is_none() {
            params.source = Some(
                self.ensure_translator(params.translator)?
                    .display()
                    .to_string(),
            );
        }
        params.source_home = self.home.display().to_string();
        let mut client = self.rootd()?;
        client
            .translator_apply(params)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    fn ensure_translator(&self, translator: ArmTranslator) -> Result<PathBuf, RpcError> {
        let pin = match translator {
            ArmTranslator::Libndk => TranslatorPin {
                name: "libndk",
                url: "https://github.com/supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/68734c52556d3d7a6db34c603dd9276915c29f2f.zip",
                md5: "0b2207c490fcb400aa5c87fcf0d52d38",
                detect: "lib/libndk_translation.so",
                props: &[
                    (
                        "ro.product.cpu.abilist",
                        "x86_64,arm64-v8a,x86,armeabi-v7a,armeabi",
                    ),
                    ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
                    ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
                    ("ro.dalvik.vm.native.bridge", "libndk_translation.so"),
                    ("ro.enable.native.bridge.exec", "1"),
                    ("ro.vendor.enable.native.bridge.exec", "1"),
                    ("ro.vendor.enable.native.bridge.exec64", "1"),
                    ("ro.ndk_translation.version", "0.2.3"),
                    ("ro.dalvik.vm.isa.arm", "x86"),
                    ("ro.dalvik.vm.isa.arm64", "x86_64"),
                ],
                init_rc: None,
            },
            ArmTranslator::Libhoudini => TranslatorPin {
                name: "libhoudini",
                url: "https://github.com/supremegamers/vendor_intel_proprietary_houdini/archive/debc3dc91cf12b5c5b8a1c546a5b0b7bf7f838a8.zip",
                md5: "cb7ffac26d47ec7c89df43818e126b47",
                detect: "lib/libhoudini.so",
                props: &[
                    (
                        "ro.product.cpu.abilist",
                        "x86_64,arm64-v8a,x86,armeabi-v7a,armeabi",
                    ),
                    ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
                    ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
                    ("ro.dalvik.vm.native.bridge", "libhoudini.so"),
                    ("ro.enable.native.bridge.exec", "1"),
                    ("ro.dalvik.vm.isa.arm", "x86"),
                    ("ro.dalvik.vm.isa.arm64", "x86_64"),
                ],
                init_rc: Some(HOUDINI_INIT_RC),
            },
            ArmTranslator::None => {
                return Err(RpcError::new(
                    ErrorKind::InvalidParams,
                    "translator is none",
                ));
            }
        };
        let cache = self.home.join("translators").join(pin.name);
        if cache.join(pin.detect).is_file() {
            return Ok(cache);
        }
        if let Some(parent) = cache.parent() {
            ensure_private_dir(parent)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let archive = cache.with_extension("zip");
        let curl = Command::new("curl")
            .args(["-fL", "--connect-timeout", "15", "--max-time", "300", "-o"])
            .arg(&archive)
            .arg(pin.url)
            .output()
            .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
        if !curl.status.success() {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator download failed: {}",
                    String::from_utf8_lossy(&curl.stderr).trim()
                ),
            ));
        }
        let digest = Command::new("md5sum").arg(&archive).output().map_err(|e| {
            RpcError::new(ErrorKind::Precondition, format!("cannot run md5sum: {e}"))
        })?;
        let actual = String::from_utf8_lossy(&digest.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        if actual != pin.md5 {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator md5 mismatch: expected {}, got {actual}",
                    pin.md5
                ),
            ));
        }
        let unzip = Command::new("unzip")
            .args(["-q", "-o"])
            .arg(&archive)
            .arg("-d")
            .arg(&cache)
            .output()
            .map_err(|e| {
                RpcError::new(ErrorKind::Precondition, format!("cannot run unzip: {e}"))
            })?;
        let _ = std::fs::remove_file(&archive);
        if !unzip.status.success() {
            let _ = std::fs::remove_dir_all(&cache);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator unzip failed: {}",
                    String::from_utf8_lossy(&unzip.stderr).trim()
                ),
            ));
        }
        flatten_prebuilts(&cache).map_err(|e| RpcError::new(ErrorKind::Internal, e))?;
        let mut manifest = String::from("[properties]\n");
        for (key, value) in pin.props {
            manifest.push_str(&format!("\"{key}\" = \"{value}\"\n"));
        }
        std::fs::write(cache.join("translator.toml"), manifest)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if let Some(rc) = pin.init_rc {
            let init = cache.join("etc/init");
            std::fs::create_dir_all(&init)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            std::fs::write(init.join("houdini.rc"), rc)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        Ok(cache)
    }

    fn translator_remove(&self, name: &str) -> Result<TranslatorResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .translator_remove(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }

    fn adb_port(&self, name: &str) -> Result<u16, RpcError> {
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::NotFound, e.to_string()))?;
        let port = record.config.adb.port;
        if port == 0 {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "instance has no adb port; recreate or re-prepare it",
            ));
        }
        Ok(port)
    }

    fn guest_ip(&self, name: &str) -> Result<String, RpcError> {
        if let Some(ip) = self.lease_ip(name) {
            return Ok(ip);
        }
        let mut rootd = self.rootd()?;
        rootd
            .instance_network(name)
            .ok()
            .and_then(|network| network.ip)
            .ok_or_else(|| {
                RpcError::new(
                    ErrorKind::Precondition,
                    "no DHCP lease or guest IP; start the instance and wait for boot",
                )
            })
    }

    fn adb_output(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
    ) -> Result<String, RpcError> {
        let mut command = Command::new(&self.adb_bin);
        command.arg("-P").arg(port.to_string()).args(args);
        if let Some(serial) = serial {
            command.env("ANDROID_SERIAL", serial);
        }
        let output = command
            .output()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
        if !output.status.success() {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!(
                    "adb {} failed: {}",
                    args.join(" "),
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn lease_ip(&self, name: &str) -> Option<String> {
        let path = self
            .lease_dir
            .join(format!("dnsmasq.waydroid-{name}.leases"));
        let text = std::fs::read_to_string(path).ok()?;
        text.lines()
            .rev()
            .find_map(|line| line.split_whitespace().nth(2).map(str::to_owned))
    }

    fn adb_op(&self, name: &str, start: bool) -> Result<AdbResult, RpcError> {
        let port = self.adb_port(name)?;
        let action = if start { "start-server" } else { "kill-server" };
        self.adb_output(port, &[action], None)?;
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: if start { "started" } else { "stopped" }.to_owned(),
        })
    }

    fn adb_connect(&self, name: &str) -> Result<AdbResult, RpcError> {
        let port = self.adb_port(name)?;
        let ip = match self.lease_ip(name) {
            Some(ip) => ip,
            None => {
                let mut rootd = self.rootd()?;
                rootd
                    .instance_network(name)
                    .ok()
                    .and_then(|network| network.ip)
                    .ok_or_else(|| {
                        RpcError::new(
                            ErrorKind::Precondition,
                            "no DHCP lease or guest IP; start the instance and wait for boot",
                        )
                    })?
            }
        };
        self.adb_output(port, &["start-server"], None)?;
        self.adb_output(port, &["connect", &format!("{ip}:5555")], None)?;
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: format!("connected {ip}:5555"),
        })
    }

    fn adb_package(&self, name: &str, action: &str, value: &str) -> Result<AdbResult, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let args: Vec<&str> = if action == "install" {
            vec!["install", "-r", value]
        } else {
            vec!["uninstall", value]
        };
        let serial = format!("{ip}:5555");
        self.adb_output(port, &args, Some(&serial))?;
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: if action == "install" {
                "installed".to_owned()
            } else {
                "uninstalled".to_owned()
            },
        })
    }

    fn adb_shell(&self, name: &str, args: &[String]) -> Result<AdbOutput, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let mut full = vec!["shell".to_owned()];
        full.extend(args.iter().cloned());
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        let serial = format!("{ip}:5555");
        let output = self.adb_output(port, &refs, Some(&serial))?;
        Ok(AdbOutput {
            id: name.to_owned(),
            output,
        })
    }

    fn container_op(&self, name: &str, start: bool) -> Result<InstanceOpResult, RpcError> {
        let mut client = self.rootd()?;
        self.set_state(
            name,
            if start {
                InstanceState::Starting
            } else {
                InstanceState::Stopping
            },
        );
        if start {
            client
                .start_container(name)
                .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))
        } else {
            let result = client
                .stop_container(name)
                .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))?;
            self.set_state(name, InstanceState::Stopped);
            Ok(result)
        }
    }

    fn container_status(&self, name: &str) -> Result<InstanceStatus, RpcError> {
        let mut client = self.rootd()?;
        client
            .container_status(name)
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }
}

struct TranslatorPin {
    name: &'static str,
    url: &'static str,
    md5: &'static str,
    detect: &'static str,
    props: &'static [(&'static str, &'static str)],
    init_rc: Option<&'static str>,
}

const HOUDINI_INIT_RC: &str = r#"on early-init
    mount binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc

on property:ro.enable.native.bridge.exec=1
    exec -- /system/bin/sh -c "echo ':arm_exe:M::\\x7f\\x45\\x4c\\x46\\x01\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x02\\x00\\x28::/system/bin/houdini:P' > /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm_dyn:M::\\x7f\\x45\\x4c\\x46\\x01\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x03\\x00\\x28::/system/bin/houdini:P' >> /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm64_exe:M::\\x7f\\x45\\x4c\\x46\\x02\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x02\\x00\\xb7::/system/bin/houdini64:P' >> /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm64_dyn:M::\\x7f\\x45\\x4c\\x46\\x02\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x03\\x00\\xb7::/system/bin/houdini64:P' >> /proc/sys/fs/binfmt_misc/register"
"#;

fn flatten_prebuilts(root: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(root).map_err(|e| e.to_string())?;
    let dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    for dir in dirs {
        let payload = dir.join("prebuilts");
        if !payload.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&payload).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let dest = root.join(entry.file_name());
            if dest.exists() {
                return Err(format!("extract target {} already exists", dest.display()));
            }
            std::fs::rename(entry.path(), dest).map_err(|e| e.to_string())?;
        }
        std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct OtaEntry {
    datetime: i64,
    filename: String,
    id: String,
    size: u64,
    url: String,
    version: String,
    romtype: String,
}

#[derive(serde::Deserialize)]
struct OtaResponse {
    response: Vec<OtaEntry>,
}

fn official_id(
    arch: &str,
    system_type: &str,
    vendor_type: &str,
    system: &OtaEntry,
    vendor: &OtaEntry,
) -> String {
    let short = |hash: &str| hash.chars().take(12).collect::<String>();
    format!(
        "official-{arch}-{system_type}-{vendor_type}-{}-{}",
        short(&system.id),
        short(&vendor.id)
    )
}

fn android_major(lineage: &str) -> Option<&'static str> {
    match lineage.split('.').next()? {
        "20" => Some("13"),
        "19" => Some("12"),
        "18" => Some("11"),
        _ => None,
    }
}

fn latest_ota(url: &str, android_version: Option<&str>) -> Result<OtaEntry, RpcError> {
    let text = curl_text(url)?;
    let response: OtaResponse = serde_json::from_str(&text)
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("invalid OTA JSON: {e}")))?;
    let entry = response
        .response
        .into_iter()
        .filter(|entry| {
            android_version.is_none_or(|wanted| android_major(&entry.version) == Some(wanted))
        })
        .max_by_key(|entry| entry.datetime)
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::NotFound,
                format!(
                    "no Android {} image at {url}",
                    android_version.unwrap_or("matching")
                ),
            )
        })?;
    if entry.filename.is_empty() || entry.url.is_empty() || entry.id.is_empty() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            "incomplete OTA entry",
        ));
    }
    Ok(entry)
}

fn download_to(url: &str, path: &Path, size: u64) -> Result<(), RpcError> {
    let mut args = vec![
        "-fL".to_owned(),
        "--silent".to_owned(),
        "--show-error".to_owned(),
        "--max-time".to_owned(),
        "3600".to_owned(),
        "--retry".to_owned(),
        "2".to_owned(),
        "--retry-delay".to_owned(),
        "2".to_owned(),
    ];
    if url.starts_with("https://") {
        args.push("-C".to_owned());
        args.push("-".to_owned());
    }
    if size != 0 {
        args.push("--max-filesize".to_owned());
        args.push(size.to_string());
    }
    args.push("-o".to_owned());
    args.push(path.display().to_string());
    args.push(url.to_owned());
    let output = Command::new("curl")
        .args(&args)
        .output()
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
    if !output.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "image download failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let actual = std::fs::metadata(path)
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
        .len();
    if size != 0 && actual != size {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!("downloaded size {actual}, expected {size}"),
        ));
    }
    Ok(())
}

fn curl_text(url: &str) -> Result<String, RpcError> {
    let output = Command::new("curl")
        .args([
            "-fL",
            "--silent",
            "--show-error",
            "--max-time",
            "60",
            "--max-filesize",
            "1048576",
        ])
        .arg(url)
        .output()
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
    if !output.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "image manifest download failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| {
        RpcError::new(
            ErrorKind::Precondition,
            format!("image manifest is not UTF-8: {e}"),
        )
    })
}

fn hash_file(path: &Path) -> Result<String, RpcError> {
    use sha2::Digest;
    let mut file =
        std::fs::File::open(path).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn rotate_log(path: &Path) {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() <= LIMIT {
        return;
    }
    let backup = path.with_extension("log.1");
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(path, backup);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> (Server, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(
            dir.path().join("home"),
            dir.path().join("run/bdroidd.sock"),
            dir.path().join("run/rootd.sock"),
        );
        (server, dir)
    }

    fn hello(server: &Server, seen: &mut bool) -> Response {
        let request = Request::new(
            1,
            "hello",
            Some(serde_json::json!({"client": "test", "protocol": PROTOCOL_VERSION})),
        );
        server.handle(&request, seen)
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
    }

    #[test]
    fn status_and_empty_list_work() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let status = server.handle(&Request::new(2, "daemon.status", None), &mut seen);
        let status: DaemonStatus = status.into_result().unwrap();
        assert_eq!(status.instances, 0);
        let list = server.handle(&Request::new(3, "instance.list", None), &mut seen);
        let list: InstanceList = list.into_result().unwrap();
        assert!(list.instances.is_empty());
    }

    #[test]
    fn adb_connect_install_uninstall_and_shell_use_the_instance_port() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let user_home = dir.path().join("user");
        let root_home = dir.path().join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.adb.port = 5555;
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
        let log = dir.path().join("adb.log");
        let adb = dir.path().join("adb");
        std::fs::write(
            &adb,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$*\" in *shell*) echo shell-ok;; esac\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        let connect = server.handle(
            &Request::new(
                2,
                "adb.connect",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        let connect: AdbResult = connect.into_result().unwrap();
        assert_eq!(connect.state, "connected 192.168.245.50:5555");
        let install = server.handle(
            &Request::new(
                3,
                "adb.install",
                Some(serde_json::json!({"name": "gaming", "apk": "/tmp/app.apk"})),
            ),
            &mut seen,
        );
        let install: AdbResult = install.into_result().unwrap();
        assert_eq!(install.state, "installed");
        let uninstall = server.handle(
            &Request::new(
                4,
                "adb.uninstall",
                Some(serde_json::json!({"name": "gaming", "package": "com.example"})),
            ),
            &mut seen,
        );
        let uninstall: AdbResult = uninstall.into_result().unwrap();
        assert_eq!(uninstall.state, "uninstalled");
        let shell = server.handle(
            &Request::new(
                5,
                "adb.shell",
                Some(serde_json::json!({"name": "gaming", "args": ["getprop", "sys.boot_completed"]})),
            ),
            &mut seen,
        );
        let shell: AdbOutput = shell.into_result().unwrap();
        assert_eq!(shell.output, "shell-ok");
        let text = std::fs::read_to_string(log).unwrap();
        assert!(text.contains("-P 5555 connect 192.168.245.50:5555"));
        assert!(text.contains("-P 5555 install -r /tmp/app.apk"));
        assert!(text.contains("-P 5555 uninstall com.example"));
        assert!(text.contains("-P 5555 shell getprop sys.boot_completed"));
    }

    #[test]
    fn downloads_an_image_bundle_and_verifies_hashes() {
        use sha2::Digest;
        let (server, dir) = server();
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("system.img"), b"system").unwrap();
        std::fs::write(source.join("vendor.img"), b"vendor").unwrap();
        let system = format!("{:x}", sha2::Sha256::digest(b"system"));
        let vendor = format!("{:x}", sha2::Sha256::digest(b"vendor"));
        std::fs::write(
            source.join("image.toml"),
            format!(
                r#"schema_version = 1
id = "official-a13"
android = "13"
variant = "VANILLA"
channel = "official"
system_sha256 = "{system}"
vendor_sha256 = "{vendor}"
system_size = 6
vendor_size = 6
"#
            ),
        )
        .unwrap();
        let result = server
            .download_image(ImageDownloadParams {
                url: format!("file://{}", source.display()),
            })
            .unwrap();
        assert_eq!(result.id, "official-a13");
        assert!(
            std::path::Path::new(&result.bundle)
                .join("system.img")
                .is_file()
        );
    }

    #[test]
    fn instance_registry_is_read_from_disk() {
        let (server, _dir) = server();
        let id = "gaming";
        let dir = bdroid_core::instance_dir(server.home(), id);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        std::fs::write(dir.join("instance.toml"), toml::to_string(&cfg).unwrap()).unwrap();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "instance.list", None), &mut seen);
        let list: InstanceList = response.into_result().unwrap();
        assert_eq!(list.instances.len(), 1);
        assert_eq!(list.instances[0].id, id);
    }
}
