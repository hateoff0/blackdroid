// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: the narrow privileged service. Its first closed operation is
//! `instance.prepare`: validate an instance spec and write the root-owned `instance.toml`.
//! Container start/stop and image/runtime admin operations land on the same validated surface.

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

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use bdroid_core::{
    InstanceName, default_config, instance_dir, list_image_manifests, list_instances,
    list_runtime_manifests,
};
use bdroid_proto::{
    ArmTranslator, DaemonStatus, ErrorKind, HelloParams, HelloResult, ImageBindingResult,
    ImageInfo, ImageList, ImageUseParams, InstanceList, InstanceNetwork, InstanceOpParams,
    InstanceOpResult, InstanceState, InstanceStatus, JSONRPC_VERSION, MAX_MESSAGE_BYTES,
    PROTOCOL_VERSION, PrepareInstanceParams, PrepareInstanceResult, Request, Response, RpcError,
    RuntimeBindingResult, RuntimeFamily, RuntimeInfo, RuntimeList, RuntimeRollbackParams,
    RuntimeSection, RuntimeUseParams, TranslatorInstallParams, TranslatorRemoveParams,
    TranslatorResult,
};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Uid, User};
use serde::{Deserialize, Serialize};

pub const FEATURES: &[&str] = &[
    "container.start",
    "container.stop",
    "daemon.status",
    "instance.list",
    "instance.prepare",
    "image.list",
    "image.use",
    "instance.network",
    "instance.runtime",
    "runtime.list",
    "translator.apply",
    "translator.remove",
];

const MANAGED_PROPS: &[&str] = &[
    "ro.product.cpu.abilist",
    "ro.product.cpu.abilist32",
    "ro.product.cpu.abilist64",
    "ro.dalvik.vm.native.bridge",
    "ro.enable.native.bridge.exec",
    "ro.vendor.enable.native.bridge.exec",
    "ro.vendor.enable.native.bridge.exec64",
    "ro.ndk_translation.version",
    "ro.dalvik.vm.isa.arm",
    "ro.dalvik.vm.isa.arm64",
];

#[derive(Debug, Serialize, Deserialize)]
struct TranslatorMarker {
    translator: ArmTranslator,
    files: Vec<String>,
    props: Vec<String>,
}
pub const DEFAULT_HOME: &str = "/var/lib/bdroid";
pub const DEFAULT_RUNTIMES: &str = "/var/lib/bdroid/runtimes";
pub const DEFAULT_IMAGES: &str = "/var/lib/bdroid/images";
pub const DEFAULT_SOCKET: &str = "/run/bdroid/rootd.sock";
pub const ALLOWLIST: &str = "/etc/bdroid/rootd.toml";

#[derive(Debug, Clone, Deserialize, Default)]
struct RootdConfig {
    #[serde(default)]
    access: Access,
    #[serde(default)]
    runtime: Option<RuntimeConfig>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct Access {
    #[serde(default)]
    uids: Vec<u32>,
}

#[derive(Debug, Clone, Deserialize)]
struct RuntimeConfig {
    #[serde(default)]
    id: Option<String>,
    python: PathBuf,
    waydroid: PathBuf,
    images: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    pub id: Option<String>,
    pub python: PathBuf,
    pub waydroid: PathBuf,
    pub images: PathBuf,
}

fn read_config(path: &Path) -> Result<RootdConfig, Box<dyn std::error::Error>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RootdConfig::default()),
        Err(e) => return Err(e.into()),
    };
    Ok(toml::from_str(&text)?)
}

pub fn load_allowlist(path: &Path) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    Ok(read_config(path)?.access.uids)
}

pub fn load_runtime(path: &Path) -> Result<Option<Runtime>, Box<dyn std::error::Error>> {
    Ok(read_config(path)?.runtime.map(|runtime| Runtime {
        id: runtime.id,
        python: runtime.python,
        waydroid: runtime.waydroid,
        images: runtime.images,
    }))
}

pub fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    getsockopt(stream, PeerCredentials)
        .map(|credentials| credentials.uid())
        .map_err(std::io::Error::other)
}

#[derive(Debug, Clone)]
pub struct RootdServer {
    home: PathBuf,
    socket: PathBuf,
    allow: Vec<u32>,
    runtime: Option<Runtime>,
    runtimes_dir: PathBuf,
    images_dir: PathBuf,
    dbus_dir: Option<PathBuf>,
    port_lock: Arc<Mutex<()>>,
    version: String,
}

impl RootdServer {
    pub fn new(home: PathBuf, socket: PathBuf, allow: Vec<u32>) -> Self {
        Self::with_runtime(home, socket, allow, None)
    }

    pub fn with_runtime(
        home: PathBuf,
        socket: PathBuf,
        allow: Vec<u32>,
        runtime: Option<Runtime>,
    ) -> Self {
        Self {
            home,
            socket,
            allow,
            runtime,
            runtimes_dir: PathBuf::from(DEFAULT_RUNTIMES),
            images_dir: PathBuf::from(DEFAULT_IMAGES),
            dbus_dir: None,
            port_lock: Arc::new(Mutex::new(())),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::with_runtime(
            PathBuf::from(DEFAULT_HOME),
            PathBuf::from(DEFAULT_SOCKET),
            load_allowlist(Path::new(ALLOWLIST))?,
            load_runtime(Path::new(ALLOWLIST))?,
        ))
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn with_runtimes_dir(mut self, dir: PathBuf) -> Self {
        self.runtimes_dir = dir;
        self
    }

    pub fn with_images_dir(mut self, dir: PathBuf) -> Self {
        self.images_dir = dir;
        self
    }

    pub fn with_dbus_dir(mut self, dir: PathBuf) -> Self {
        self.dbus_dir = Some(dir);
        self
    }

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

    pub fn handle(&self, request: &Request, uid: u32, hello_seen: &mut bool) -> Response {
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
                match self.container(&params.name, true) {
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
            "image.list" => match self.images() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, RpcError::new(ErrorKind::Internal, e.to_string())),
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
            "instance.runtime" => {
                let params: InstanceOpParams = match request.params() {
                    Ok(params) => params,
                    Err(e) => return Response::error(id, e),
                };
                match self.instance_runtime(&params.name) {
                    Ok(runtime) => ok(id, runtime),
                    Err(e) => {
                        Response::error(id, RpcError::new(ErrorKind::Precondition, e.to_string()))
                    }
                }
            }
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
            "runtime.list" => match self.runtimes() {
                Ok(list) => ok(id, list),
                Err(e) => Response::error(id, RpcError::new(ErrorKind::Internal, e.to_string())),
            },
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
                match self.container(&params.name, false) {
                    Ok(result) => ok(id, result),
                    Err(e) => Response::error(id, RpcError::new(ErrorKind::State, e.to_string())),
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

    fn prepare(
        &self,
        params: &PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        self.log("instance.prepare.start", name.as_str());
        let dir = instance_dir(&self.home, name.as_str());
        if let Ok(meta) = fs::symlink_metadata(&dir)
            && meta.file_type().is_symlink()
        {
            return Err(bdroid_core::CoreError::Config(format!(
                "{} is a symlink; refusing",
                dir.display()
            )));
        }
        fs::create_dir_all(&dir)?;
        let _port_guard = self
            .port_lock
            .lock()
            .map_err(|_| bdroid_core::CoreError::Config("adb port lock poisoned".to_owned()))?;
        let mut config = default_config(&name);
        config.display.mode = params.mode;
        config.display.scale = params.scale;
        config.adb.port = self.allocate_adb_port(name.as_str())?;
        config.runtime_id = self.runtime.as_ref().and_then(|runtime| runtime.id.clone());
        config.runtime = if config.runtime_id.is_none() {
            self.runtime
                .as_ref()
                .map(|runtime| bdroid_proto::RuntimeSection {
                    python: runtime.python.display().to_string(),
                    waydroid: runtime.waydroid.display().to_string(),
                })
        } else {
            None
        };
        if let Some(dbus_dir) = &self.dbus_dir {
            write_dbus_policy(dbus_dir, name.as_str())?;
            let _ = Command::new("systemctl").args(["reload", "dbus"]).status();
        }
        let text =
            toml::to_string(&config).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let temporary = dir.join(".instance.toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, dir.join(bdroid_core::INSTANCE_FILE))?;
        match self.runtime_for_config(&config) {
            Ok(runtime) => {
                self.log("instance.prepare.init", name.as_str());
                self.init_runtime(&runtime, name.as_str())?;
            }
            Err(e) if config.runtime_id.is_none() && self.runtime.is_none() => {
                let _ = e;
            }
            Err(e) => return Err(e),
        }
        self.log("instance.prepare.ok", name.as_str());
        Ok(PrepareInstanceResult {
            id: name.as_str().to_owned(),
            name: name.as_str().to_owned(),
        })
    }

    fn allocate_adb_port(&self, name: &str) -> Result<u16, bdroid_core::CoreError> {
        let mut used = Vec::new();
        let instances = self.home.join("instances");
        if let Ok(entries) = fs::read_dir(&instances) {
            for entry in entries.flatten() {
                let id = entry.file_name();
                let Some(id) = id.to_str() else { continue };
                if id == name {
                    continue;
                }
                if let Ok(record) = bdroid_core::load_instance(&self.home, id) {
                    used.push(record.config.adb.port);
                }
            }
        }
        for port in 5555..=5599 {
            if used.contains(&port) {
                continue;
            }
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                return Ok(port);
            }
        }
        Err(bdroid_core::CoreError::Config(
            "no free adb port in 5555..=5599".to_owned(),
        ))
    }

    fn check_runtime_images(
        &self,
        runtime_id: Option<&str>,
        system: &str,
        vendor: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        let Some(id) = runtime_id else {
            return Ok(());
        };
        let manifest = bdroid_core::load_runtime_manifest(&self.runtimes_dir, id)?;
        for (kind, selected, wanted) in [
            ("system", system, manifest.images.get("system")),
            ("vendor", vendor, manifest.images.get("vendor")),
        ] {
            if let Some(wanted) = wanted
                && wanted != selected
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime {id} requires {kind} image {wanted}, not {selected}"
                )));
            }
        }
        Ok(())
    }

    fn validate_instance_images(
        &self,
        config: &bdroid_proto::InstanceConfig,
    ) -> Result<(), bdroid_core::CoreError> {
        let (Some(system), Some(vendor)) = (
            config.image_system.as_deref(),
            config.image_vendor.as_deref(),
        ) else {
            return Ok(());
        };
        for id in [system, vendor] {
            bdroid_core::load_image_manifest(&self.images_dir, id)?;
            for file in ["system.img", "vendor.img"] {
                let path = self.images_dir.join(id).join(file);
                let meta = fs::symlink_metadata(&path)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "image {id} has no regular {file}"
                    )));
                }
            }
        }
        for file in ["system.img", "vendor.img"] {
            let view = self
                .home
                .join("instances")
                .join(&config.instance.name)
                .join(".bdroid-images")
                .join(file);
            if !view.is_file() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "image view for {} is missing {file}; run bdroid image use again",
                    config.instance.name
                )));
            }
        }
        Ok(())
    }

    fn install_adb_key(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let Some(uid) = self.allow.iter().copied().find(|uid| *uid != 0) else {
            return Ok(());
        };
        let Some(user) = User::from_uid(Uid::from_raw(uid)).ok().flatten() else {
            return Ok(());
        };
        let key = fs::read_to_string(user.dir.join(".android/adbkey.pub"))?;
        let data = user
            .dir
            .join(".local/share")
            .join(format!("waydroid-{name}"))
            .join("data/misc/adb");
        fs::create_dir_all(&data)?;
        let path = data.join("adb_keys");
        fs::write(&path, key)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
        let _ = Command::new("chown")
            .arg(format!("{uid}:2000"))
            .arg(&path)
            .status();
        self.log("adb.key", &format!("{}", path.display()));
        Ok(())
    }

    fn kill_stale(&self, name: &str, include_session: bool) {
        let Ok(entries) = fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == std::process::id() {
                continue;
            }
            let Ok(raw) = fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let args: Vec<String> = raw
                .split(|b| *b == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect();
            if !args.iter().any(|arg| arg.contains("waydroid")) {
                continue;
            }
            let named = args
                .windows(2)
                .any(|pair| (pair[0] == "-n" || pair[0] == "--name") && pair[1] == name);
            if !named {
                continue;
            }
            let container = args.iter().any(|arg| arg == "container");
            let session = args.iter().any(|arg| arg == "session");
            if container || (include_session && session) {
                self.log("process.stale", &format!("pid={pid} args={args:?}"));
                let _ = Command::new("kill")
                    .arg("-TERM")
                    .arg(pid.to_string())
                    .status();
            }
        }
    }

    fn runtime_for_config(
        &self,
        config: &bdroid_proto::InstanceConfig,
    ) -> Result<Runtime, bdroid_core::CoreError> {
        if let Some(id) = &config.runtime_id {
            let manifest = bdroid_core::load_runtime_manifest(&self.runtimes_dir, id)?;
            let images = self
                .runtime
                .as_ref()
                .map(|runtime| runtime.images.clone())
                .unwrap_or_default();
            return Ok(Runtime {
                id: Some(id.clone()),
                python: PathBuf::from(manifest.python),
                waydroid: self.runtimes_dir.join(id).join(&manifest.entry),
                images,
            });
        }
        if let Some(legacy) = &config.runtime {
            return Ok(Runtime {
                id: None,
                python: PathBuf::from(&legacy.python),
                waydroid: PathBuf::from(&legacy.waydroid),
                images: self
                    .runtime
                    .as_ref()
                    .map(|runtime| runtime.images.clone())
                    .unwrap_or_default(),
            });
        }
        self.runtime.clone().ok_or_else(|| {
            bdroid_core::CoreError::Config("instance has no runtime binding".to_owned())
        })
    }

    fn init_runtime(&self, runtime: &Runtime, name: &str) -> Result<(), bdroid_core::CoreError> {
        for image in ["system.img", "vendor.img"] {
            if !runtime.images.join(image).is_file() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime image {} is missing",
                    runtime.images.join(image).display()
                )));
            }
        }
        let output = Command::new(&runtime.python)
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name)
            .arg("init")
            .env("WAYDROID_ROOT", &self.home)
            .output()
            .map_err(bdroid_core::CoreError::Io)?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let init_log = self.log_tail(name, "waydroid.log", 80);
        let dir = instance_dir(&self.home, name);
        let _ = fs::write(dir.join("init.log"), &init_log);
        self.log(
            "waydroid.init",
            &format!(
                "status={:?} stderr={stderr:?} stdout={stdout:?}",
                output.status.code()
            ),
        );
        if output.status.success() && runtime.id.is_some() {
            let binderfs = Path::new("/dev").join(format!("binderfs-{name}"));
            if !binderfs.join("binder-control").exists() {
                self.log("binderfs.missing", &format!("{}", binderfs.display()));
                return Err(bdroid_core::CoreError::Config(format!(
                    "binderfs {} is not mounted; see init.log",
                    binderfs.display()
                )));
            }
        }
        if !output.status.success() {
            let tail = self.log_tail(name, "waydroid.log", 20);
            self.log("waydroid.init.fail", &format!("{stderr}{stdout}"));
            return Err(bdroid_core::CoreError::Config(format!(
                "waydroid init failed: {stderr}{stdout}\nlog tail:\n{tail}"
            )));
        }
        Ok(())
    }

    fn log(&self, event: &str, message: &str) {
        let dir = self.home.join("logs");
        let _ = fs::create_dir_all(&dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let path = dir.join("rootd.log");
        if fs::metadata(&path).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
            let _ = fs::rename(&path, dir.join("rootd.log.1"));
        }
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{stamp} {event} {message}");
        }
    }

    fn log_tail(&self, name: &str, file: &str, lines: usize) -> String {
        let path = instance_dir(&self.home, name).join(file);
        let text = fs::read_to_string(path).unwrap_or_default();
        let mut tail: Vec<&str> = text.lines().rev().take(lines).collect();
        tail.reverse();
        tail.join("\n")
    }

    fn use_image(
        &self,
        params: &ImageUseParams,
    ) -> Result<ImageBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before an image change",
                name.as_str()
            )));
        }
        let vendor = params
            .vendor
            .clone()
            .unwrap_or_else(|| params.system.clone());
        for id in [&params.system, &vendor] {
            bdroid_core::load_image_manifest(&self.images_dir, id)?;
            for image in ["system.img", "vendor.img"] {
                let path = self.images_dir.join(id).join(image);
                let meta = fs::symlink_metadata(&path)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "image {id} has no regular {image}"
                    )));
                }
            }
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        self.check_runtime_images(record.config.runtime_id.as_deref(), &params.system, &vendor)?;
        self.apply_image_view(name.as_str(), &params.system, &vendor)?;
        record.config.image_system = Some(params.system.clone());
        record.config.image_vendor = Some(vendor.clone());
        let text = toml::to_string(&record.config)
            .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let path = bdroid_core::instance_file(&self.home, name.as_str());
        let temporary = path.with_extension("toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, &path)?;
        Ok(ImageBindingResult {
            name: name.as_str().to_owned(),
            image_system: params.system.clone(),
            image_vendor: vendor,
        })
    }

    fn apply_image_view(
        &self,
        name: &str,
        system: &str,
        vendor: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        let dir = instance_dir(&self.home, name);
        let cfg = dir.join("waydroid.cfg");
        if !cfg.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {name} has no waydroid.cfg; recreate it"
            )));
        }
        let view = dir.join(".bdroid-images");
        let staging = dir.join(".bdroid-images.tmp");
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging)?;
        for (file, id) in [("system.img", system), ("vendor.img", vendor)] {
            std::os::unix::fs::symlink(self.images_dir.join(id).join(file), staging.join(file))?;
        }
        let _ = fs::remove_dir_all(&view);
        fs::rename(&staging, &view)?;
        set_cfg_value(&cfg, "waydroid", "images_path", &view.display().to_string())
    }

    fn configure_guest_ip(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let lxc = instance_dir(&self.home, name).join("lxc");
        let container = format!("waydroid-{name}");
        let config = lxc.join(&container).join("config");
        for _ in 0..100 {
            let text = fs::read_to_string(&config).unwrap_or_default();
            let bridge = text
                .lines()
                .find_map(|line| line.trim().strip_prefix("lxc.net.0.link = "))
                .map(str::trim)
                .unwrap_or_default();
            if bridge.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
            let host = Command::new("timeout")
                .args(["3", "ip", "-4", "-o", "addr", "show", "dev", bridge])
                .output()?;
            let host_text = String::from_utf8_lossy(&host.stdout);
            let gateway = host_text.split_whitespace().find_map(|word| {
                word.split('/')
                    .next()
                    .and_then(|word| word.parse::<std::net::Ipv4Addr>().ok())
            });
            let Some(gateway) = gateway else {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            };
            let octets = gateway.octets();
            let guest_ip = std::net::Ipv4Addr::new(
                octets[0],
                octets[1],
                octets[2],
                octets[3].saturating_add(1),
            );
            let pid = Command::new("timeout")
                .args([
                    "2",
                    "lxc-info",
                    "-P",
                    &lxc.display().to_string(),
                    "-n",
                    &container,
                    "-pH",
                ])
                .output()?;
            let pid_text = String::from_utf8_lossy(&pid.stdout).trim().to_owned();
            let Ok(pid) = pid_text.parse::<u32>() else {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            };
            self.log("network.init", &format!("name={name} pid={pid}"));
            let add = Command::new("timeout")
                .args([
                    "5",
                    "nsenter",
                    "-t",
                    &pid.to_string(),
                    "-n",
                    "--",
                    "ip",
                    "addr",
                    "add",
                    &format!("{guest_ip}/24"),
                    "dev",
                    "eth0",
                ])
                .output()?;
            let route = Command::new("timeout")
                .args([
                    "5",
                    "nsenter",
                    "-t",
                    &pid.to_string(),
                    "-n",
                    "--",
                    "ip",
                    "route",
                    "replace",
                    "default",
                    "via",
                    &gateway.to_string(),
                ])
                .output()?;
            self.log(
                "network.static",
                &format!(
                    "guest={guest_ip} gateway={gateway} add={:?} route={:?}",
                    add.status.code(),
                    route.status.code()
                ),
            );
            return Ok(());
        }
        self.log("network.no_init", name);
        Ok(())
    }

    fn network(&self, name: &str) -> Result<InstanceNetwork, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_instance(&self.home, name.as_str())?;
        let _ = self.configure_guest_ip(name.as_str());
        let lxc = instance_dir(&self.home, name.as_str()).join("lxc");
        let container = format!("waydroid-{}", name.as_str());
        let output = Command::new("timeout")
            .args([
                "5",
                "lxc-info",
                "-P",
                &lxc.display().to_string(),
                "-n",
                &container,
                "-iH",
            ])
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut ip = text
            .split_whitespace()
            .find(|word| word.parse::<std::net::Ipv4Addr>().is_ok())
            .map(str::to_owned);
        if ip.is_none() {
            let attach = Command::new("timeout")
                .args([
                    "5",
                    "lxc-attach",
                    "-P",
                    &lxc.display().to_string(),
                    "-n",
                    &container,
                    "--clear-env",
                    "--",
                    "/system/bin/ip",
                    "-4",
                    "-o",
                    "addr",
                    "show",
                    "eth0",
                ])
                .output()?;
            let text = String::from_utf8_lossy(&attach.stdout);
            ip = text
                .split_whitespace()
                .skip_while(|word| *word != "inet")
                .nth(1)
                .and_then(|word| word.split('/').next())
                .and_then(|word| word.parse::<std::net::Ipv4Addr>().ok())
                .map(|ip| ip.to_string());
        }
        self.log("instance.network", &format!("{} ip={ip:?}", name.as_str()));
        Ok(InstanceNetwork {
            id: name.as_str().to_owned(),
            ip,
        })
    }

    fn images(&self) -> Result<ImageList, bdroid_core::CoreError> {
        let manifests = list_image_manifests(&self.images_dir)?;
        let mut images = Vec::new();
        for (id, result) in manifests {
            match result {
                Ok(manifest) => images.push(ImageInfo {
                    id: manifest.id,
                    android: manifest.android,
                    variant: manifest.variant,
                    channel: manifest.channel,
                    system_sha256: manifest.system_sha256,
                    vendor_sha256: manifest.vendor_sha256,
                    system_size: manifest.system_size,
                    vendor_size: manifest.vendor_size,
                    broken: None,
                }),
                Err(e) => images.push(ImageInfo {
                    id,
                    android: String::new(),
                    variant: String::new(),
                    channel: String::new(),
                    system_sha256: String::new(),
                    vendor_sha256: String::new(),
                    system_size: 0,
                    vendor_size: 0,
                    broken: Some(e),
                }),
            }
        }
        Ok(ImageList { images })
    }

    fn instance_runtime(&self, name: &str) -> Result<RuntimeSection, bdroid_core::CoreError> {
        let record = bdroid_core::load_instance(&self.home, name)?;
        let runtime = self.runtime_for_config(&record.config)?;
        Ok(RuntimeSection {
            python: runtime.python.display().to_string(),
            waydroid: runtime.waydroid.display().to_string(),
        })
    }

    fn use_runtime(
        &self,
        name: &str,
        runtime_id: &str,
    ) -> Result<RuntimeBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_runtime_manifest(&self.runtimes_dir, runtime_id)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before changing runtime",
                name.as_str()
            )));
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        if let (Some(system), Some(vendor)) = (
            record.config.image_system.as_deref(),
            record.config.image_vendor.as_deref(),
        ) {
            self.check_runtime_images(Some(runtime_id), system, vendor)?;
        }
        let previous = record
            .config
            .runtime_id
            .clone()
            .or_else(|| self.legacy_runtime_id(&record.config));
        record.config.schema_version = bdroid_core::SCHEMA_VERSION;
        record.config.previous_runtime_id = previous.clone();
        record.config.runtime_id = Some(runtime_id.to_owned());
        record.config.runtime = None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(RuntimeBindingResult {
            id: name.as_str().to_owned(),
            runtime_id: runtime_id.to_owned(),
            previous_runtime_id: previous,
        })
    }

    fn legacy_runtime_id(&self, config: &bdroid_proto::InstanceConfig) -> Option<String> {
        let runtime = config.runtime.as_ref()?;
        let path = Path::new(&runtime.waydroid);
        for entry in fs::read_dir(&self.runtimes_dir).ok()?.flatten() {
            let id = entry.file_name().to_str()?.to_owned();
            if path.starts_with(self.runtimes_dir.join(&id)) {
                return Some(id);
            }
        }
        None
    }

    fn rollback_runtime(&self, name: &str) -> Result<RuntimeBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before rollback",
                name.as_str()
            )));
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        let previous = record.config.previous_runtime_id.clone().ok_or_else(|| {
            bdroid_core::CoreError::Config("instance has no previous runtime".to_owned())
        })?;
        bdroid_core::load_runtime_manifest(&self.runtimes_dir, &previous)?;
        let current = record.config.runtime_id.clone();
        record.config.runtime_id = Some(previous.clone());
        record.config.previous_runtime_id = current;
        record.config.runtime = None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(RuntimeBindingResult {
            id: name.as_str().to_owned(),
            runtime_id: previous,
            previous_runtime_id: record.config.previous_runtime_id.clone(),
        })
    }

    fn runtimes(&self) -> Result<RuntimeList, bdroid_core::CoreError> {
        let manifests = list_runtime_manifests(&self.runtimes_dir)?;
        let mut usage: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let instances = self.home.join("instances");
        if let Ok(entries) = fs::read_dir(&instances) {
            for entry in entries.flatten() {
                let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let Ok(record) = bdroid_core::load_instance(&self.home, &id) else {
                    continue;
                };
                if let Some(runtime_id) = record.config.runtime_id {
                    *usage.entry(runtime_id).or_default() += 1;
                } else if let Some(runtime) = record.config.runtime {
                    for (_, result) in &manifests {
                        if let Ok(manifest) = result {
                            let prefix = self.runtimes_dir.join(&manifest.id);
                            if Path::new(&runtime.waydroid).starts_with(&prefix) {
                                *usage.entry(manifest.id.clone()).or_default() += 1;
                            }
                        }
                    }
                }
            }
        }
        let mut runtimes = Vec::new();
        for (id, result) in manifests {
            match result {
                Ok(manifest) => {
                    let instances = usage.get(&manifest.id).copied().unwrap_or(0);
                    runtimes.push(RuntimeInfo {
                        id: manifest.id,
                        family: manifest.family,
                        waydroid_version: manifest.waydroid_version,
                        patches: manifest.patch_set.patches,
                        tree: manifest.patch_set.tree,
                        wdn: manifest.wdn.map(|wdn| wdn.version),
                        modes: manifest.modes,
                        capabilities: manifest.capabilities,
                        default: false,
                        instances,
                        broken: None,
                    });
                }
                Err(e) => runtimes.push(RuntimeInfo {
                    id,
                    family: RuntimeFamily::Stock,
                    waydroid_version: String::new(),
                    patches: 0,
                    tree: String::new(),
                    wdn: None,
                    modes: Vec::new(),
                    capabilities: Vec::new(),
                    default: false,
                    instances: 0,
                    broken: Some(e),
                }),
            }
        }
        Ok(RuntimeList { runtimes })
    }

    fn apply_translator(
        &self,
        params: &TranslatorInstallParams,
    ) -> Result<TranslatorResult, bdroid_core::CoreError> {
        if params.translator == ArmTranslator::None {
            return self.remove_translator(&params.name);
        }
        let name = InstanceName::new(&params.name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before a translator change",
                name.as_str()
            )));
        }
        let Some(source_text) = params.source.as_deref() else {
            return Err(bdroid_core::CoreError::Config(
                "no translator source bundle; download is not implemented yet".to_owned(),
            ));
        };
        let source_home = fs::canonicalize(&params.source_home)?;
        let source = fs::canonicalize(source_text)?;
        if !source.starts_with(source_home.join("translators")) {
            return Err(bdroid_core::CoreError::Config(format!(
                "translator source {} is outside {}",
                source.display(),
                source_home.join("translators").display()
            )));
        }
        if !source.is_dir() {
            return Err(bdroid_core::CoreError::Config(
                "translator source is not a directory".to_owned(),
            ));
        }
        let payload = if source.join("system").is_dir() {
            source.join("system")
        } else {
            source.clone()
        };
        let instance = instance_dir(&self.home, name.as_str());
        let overlay = instance.join("overlay/system");
        fs::create_dir_all(&overlay)?;
        let mut files = Vec::new();
        for entry in fs::read_dir(&payload)? {
            let entry = entry?;
            let file_name = entry.file_name();
            if file_name == "translator.toml" {
                continue;
            }
            copy_tree(
                &entry.path(),
                &overlay.join(&file_name),
                &overlay,
                &mut files,
            )?;
        }
        let props = read_translator_props(&source)?;
        let cfg_path = instance.join("waydroid.cfg");
        update_cfg_properties(&cfg_path, &props, &[])?;
        update_prop_file(
            &instance.join("waydroid_base.prop"),
            &props
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect::<Vec<_>>(),
            &[],
        )?;
        let marker = TranslatorMarker {
            translator: params.translator,
            files,
            props: props.iter().map(|(k, _)| (*k).to_owned()).collect(),
        };
        fs::write(
            instance.join(".bdroid-translator.toml"),
            toml::to_string(&marker).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        record.config.translator = params.translator;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(TranslatorResult {
            id: name.as_str().to_owned(),
            translator: params.translator,
            state: "installed".to_owned(),
        })
    }

    fn remove_translator(&self, name: &str) -> Result<TranslatorResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let marker_path = instance_dir(&self.home, name.as_str()).join(".bdroid-translator.toml");
        let marker = match fs::read_to_string(&marker_path) {
            Ok(text) => toml::from_str::<TranslatorMarker>(&text)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(TranslatorResult {
                    id: name.as_str().to_owned(),
                    translator: ArmTranslator::None,
                    state: "not installed".to_owned(),
                });
            }
            Err(e) => return Err(e.into()),
        };
        let instance = instance_dir(&self.home, name.as_str());
        let overlay = instance.join("overlay/system");
        for relative in &marker.files {
            let path = overlay.join(relative);
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
        let cfg_path = instance.join("waydroid.cfg");
        update_cfg_properties(&cfg_path, &[], &marker.props)?;
        update_prop_file(
            &instance.join("waydroid_base.prop"),
            &[],
            &marker.props.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        )?;
        let _ = fs::remove_file(&marker_path);
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        record.config.translator = ArmTranslator::None;
        fs::write(
            bdroid_core::instance_file(&self.home, name.as_str()),
            toml::to_string(&record.config)
                .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
        )?;
        Ok(TranslatorResult {
            id: name.as_str().to_owned(),
            translator: ArmTranslator::None,
            state: "removed".to_owned(),
        })
    }

    fn status(&self, name: &str) -> Result<InstanceStatus, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_instance(&self.home, name.as_str())?;
        let lxc_dir = instance_dir(&self.home, name.as_str()).join("lxc");
        let container = format!("waydroid-{}", name.as_str());
        let info = Command::new("lxc-info")
            .arg("-P")
            .arg(&lxc_dir)
            .arg("-n")
            .arg(&container)
            .arg("-sH")
            .output()
            .map_err(bdroid_core::CoreError::Io)?;
        let state_text = String::from_utf8_lossy(&info.stdout).trim().to_owned();
        if state_text != "RUNNING" {
            let state = match state_text.as_str() {
                "FROZEN" => InstanceState::Frozen,
                "STARTING" => InstanceState::Starting,
                "STOPPING" | "ABORTING" => InstanceState::Stopping,
                _ => InstanceState::Stopped,
            };
            return Ok(InstanceStatus {
                id: name.as_str().to_owned(),
                state,
                boot_completed: false,
            });
        }
        let boot = Command::new("timeout")
            .arg("8")
            .arg("lxc-attach")
            .arg("-P")
            .arg(&lxc_dir)
            .arg("-n")
            .arg(&container)
            .arg("--")
            .arg("/system/bin/getprop")
            .arg("sys.boot_completed")
            .output();
        let boot_completed = boot
            .ok()
            .filter(|output| output.status.success())
            .is_some_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "1");
        Ok(InstanceStatus {
            id: name.as_str().to_owned(),
            state: if boot_completed {
                InstanceState::Running
            } else {
                InstanceState::Starting
            },
            boot_completed,
        })
    }

    fn container(
        &self,
        name: &str,
        start: bool,
    ) -> Result<InstanceOpResult, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        let record = bdroid_core::load_instance(&self.home, name.as_str())?;
        if start {
            self.validate_instance_images(&record.config)?;
        }
        let runtime = self.runtime_for_config(&record.config)?;
        let action = if start { "start" } else { "stop" };
        if start {
            self.kill_stale(name.as_str(), false);
            let _ = self.install_adb_key(name.as_str());
        }
        let log = instance_dir(&self.home, name.as_str()).join("container.log");
        self.log("container", &format!("{action} {}", name.as_str()));
        if let Some(parent) = log.parent() {
            fs::create_dir_all(parent)?;
        }
        if start {
            let out = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)?;
            let child = Command::new(&runtime.python)
                .arg(&runtime.waydroid)
                .arg("-n")
                .arg(name.as_str())
                .arg("container")
                .arg(action)
                .env("WAYDROID_ROOT", &self.home)
                .stdin(Stdio::null())
                .stdout(Stdio::from(out))
                .stderr(Stdio::null())
                .spawn()
                .map_err(bdroid_core::CoreError::Io)?;
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: format!("starting pid {}", child.id()),
            })
        } else {
            self.kill_stale(name.as_str(), true);
            let output = Command::new("timeout")
                .arg("35")
                .arg(&runtime.python)
                .arg(&runtime.waydroid)
                .arg("-n")
                .arg(name.as_str())
                .arg("container")
                .arg(action)
                .env("WAYDROID_ROOT", &self.home)
                .output()
                .map_err(bdroid_core::CoreError::Io)?;
            if !output.status.success() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "waydroid container stop failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
            Ok(InstanceOpResult {
                id: name.as_str().to_owned(),
                state: "stopped".to_owned(),
            })
        }
    }
}

fn copy_tree(
    source: &Path,
    destination: &Path,
    overlay: &Path,
    files: &mut Vec<String>,
) -> Result<(), bdroid_core::CoreError> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        return Err(bdroid_core::CoreError::Config(format!(
            "translator payload contains a symlink: {}",
            source.display()
        )));
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_tree(
                &entry.path(),
                &destination.join(entry.file_name()),
                overlay,
                files,
            )?;
        }
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
        if source
            .components()
            .any(|component| component.as_os_str() == "bin")
        {
            let mut permissions = fs::metadata(destination)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(destination, permissions)?;
        }
        let relative = destination.strip_prefix(overlay).map_err(|_| {
            bdroid_core::CoreError::Config("translator path escaped overlay".to_owned())
        })?;
        files.push(relative.display().to_string());
    }
    Ok(())
}

fn read_translator_props(
    source: &Path,
) -> Result<Vec<(&'static str, String)>, bdroid_core::CoreError> {
    let text = fs::read_to_string(source.join("translator.toml"))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    let table = value
        .get("properties")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            bdroid_core::CoreError::Config("translator.toml has no [properties]".to_owned())
        })?;
    let mut props = Vec::new();
    for (key, value) in table {
        let Some(key) = MANAGED_PROPS.iter().find(|known| **known == key) else {
            return Err(bdroid_core::CoreError::Config(format!(
                "translator property {key:?} is not managed"
            )));
        };
        let value = value.as_str().ok_or_else(|| {
            bdroid_core::CoreError::Config(format!("property {key} is not a string"))
        })?;
        props.push((*key, value.to_owned()));
    }
    Ok(props)
}

fn write_dbus_policy(dir: &Path, name: &str) -> Result<(), bdroid_core::CoreError> {
    fs::create_dir_all(dir)?;
    let policy = format!(
        r#"<!DOCTYPE busconfig PUBLIC
 "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
    <policy user="root">
        <allow own="id.waydro.Container-{name}"/>
    </policy>
    <policy context="default">
        <allow send_destination="id.waydro.Container-{name}"/>
        <allow receive_sender="id.waydro.Container-{name}"/>
    </policy>
</busconfig>
"#
    );
    fs::write(dir.join(format!("bdroid-{name}.conf")), policy)?;
    Ok(())
}

fn set_cfg_value(
    path: &Path,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    let mut lines: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut done = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_section && !done {
                lines.push(format!("{key} = {value}"));
                done = true;
            }
            in_section = trimmed == format!("[{section}]");
        }
        if in_section && !done && trimmed.starts_with(&format!("{key} =")) {
            lines.push(format!("{key} = {value}"));
            done = true;
            continue;
        }
        if in_section && !done && trimmed.starts_with(&format!("{key}=")) {
            lines.push(format!("{key} = {value}"));
            done = true;
            continue;
        }
        lines.push(line.to_owned());
    }
    if in_section && !done {
        lines.push(format!("{key} = {value}"));
    } else if !done {
        lines.push(format!("[{section}]"));
        lines.push(format!("{key} = {value}"));
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

fn update_prop_file(
    path: &Path,
    add: &[(&str, String)],
    remove: &[&str],
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| {
            let key = line.split('=').next().unwrap_or("").trim();
            !remove.contains(&key)
        })
        .map(str::to_owned)
        .collect();
    for (key, value) in add {
        lines.retain(|line| line.split('=').next().unwrap_or("").trim() != *key);
        lines.push(format!("{key}={value}"));
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

fn update_cfg_properties(
    path: &Path,
    add: &[(&str, String)],
    remove: &[String],
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    let mut lines = Vec::new();
    let mut in_properties = false;
    let mut inserted = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_properties && !inserted {
                for (key, value) in add {
                    lines.push(format!("{key} = {value}"));
                }
                inserted = true;
            }
            in_properties = trimmed == "[properties]";
        }
        if in_properties {
            let key = trimmed.split('=').next().unwrap_or("").trim();
            if remove.iter().any(|r| r == key) {
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    if in_properties && !inserted {
        for (key, value) in add {
            lines.push(format!("{key} = {value}"));
        }
    } else if !in_properties && !add.is_empty() {
        lines.push("[properties]".to_owned());
        for (key, value) in add {
            lines.push(format!("{key} = {value}"));
        }
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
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

pub fn install_runtime(bundle: &Path, runtimes: &Path) -> Result<(), bdroid_core::CoreError> {
    let source = fs::canonicalize(bundle)?;
    if !source.is_dir() {
        return Err(bdroid_core::CoreError::Config(
            "runtime bundle is not a directory".to_owned(),
        ));
    }
    let manifest_text = fs::read_to_string(source.join("runtime.toml"))?;
    let manifest: bdroid_core::RuntimeManifest =
        toml::from_str(&manifest_text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    bdroid_core::validate_runtime_manifest(&manifest, &manifest.id)?;
    validate_runtime_files(&source, &manifest)?;
    fs::create_dir_all(runtimes)?;
    let target = runtimes.join(&manifest.id);
    if target.exists() {
        return Err(bdroid_core::CoreError::Config(format!(
            "runtime {} is already installed",
            manifest.id
        )));
    }
    let staging_root = runtimes.join(".staging");
    fs::create_dir_all(&staging_root)?;
    let staging = staging_root.join(format!("{}-{}", manifest.id, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let result = (|| {
        copy_runtime_tree(&source, &staging)?;
        if !staging.join(&manifest.entry).is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "runtime entry {} is missing",
                manifest.entry
            )));
        }
        fs::rename(&staging, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn validate_runtime_files(
    source: &Path,
    manifest: &bdroid_core::RuntimeManifest,
) -> Result<(), bdroid_core::CoreError> {
    use sha2::Digest;
    let sums_path = source.join("SHA256SUMS");
    let sums = fs::read(&sums_path)?;
    let actual_bundle = format!("{:x}", sha2::Sha256::digest(&sums));
    if actual_bundle != manifest.bundle_sha256 {
        return Err(bdroid_core::CoreError::Config(format!(
            "bundle hash mismatch: expected {}, got {actual_bundle}",
            manifest.bundle_sha256
        )));
    }
    let text = String::from_utf8(sums)
        .map_err(|e| bdroid_core::CoreError::Config(format!("SHA256SUMS is not UTF-8: {e}")))?;
    let mut listed = std::collections::BTreeSet::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let expected = parts
            .next()
            .ok_or_else(|| bdroid_core::CoreError::Config("malformed SHA256SUMS".to_owned()))?;
        let relative = parts
            .next()
            .ok_or_else(|| bdroid_core::CoreError::Config("malformed SHA256SUMS".to_owned()))?;
        let path = Path::new(relative);
        if path.is_absolute() || path.components().any(|c| c.as_os_str() == "..") {
            return Err(bdroid_core::CoreError::Config(format!(
                "SHA256SUMS path {relative:?} escapes the bundle"
            )));
        }
        let file = source.join(path);
        let meta = fs::symlink_metadata(&file)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "runtime file {relative:?} is missing or not a regular file"
            )));
        }
        let actual = format!("{:x}", sha2::Sha256::digest(fs::read(&file)?));
        if actual != expected {
            return Err(bdroid_core::CoreError::Config(format!(
                "hash mismatch for {relative}: expected {expected}, got {actual}"
            )));
        }
        listed.insert(relative.to_owned());
    }
    for entry in walk_files(source)? {
        let relative = entry
            .strip_prefix(source)
            .map_err(|_| bdroid_core::CoreError::Config("bundle path escaped".to_owned()))?
            .display()
            .to_string();
        if relative == "SHA256SUMS" || relative == "runtime.toml" {
            continue;
        }
        if !listed.contains(&relative) {
            return Err(bdroid_core::CoreError::Config(format!(
                "SHA256SUMS does not cover {relative}"
            )));
        }
    }
    Ok(())
}

fn walk_files(root: &Path) -> Result<Vec<PathBuf>, bdroid_core::CoreError> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.file_type().is_symlink() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime bundle contains a symlink: {}",
                    entry.path().display()
                )));
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

fn copy_runtime_tree(source: &Path, destination: &Path) -> Result<(), bdroid_core::CoreError> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        let target = destination.join(entry.file_name());
        if meta.file_type().is_symlink() {
            return Err(bdroid_core::CoreError::Config(
                "runtime bundle contains a symlink".to_owned(),
            ));
        }
        if meta.is_dir() {
            copy_runtime_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn install_image(bundle: &Path, images: &Path) -> Result<(), bdroid_core::CoreError> {
    let source = fs::canonicalize(bundle)?;
    if !source.is_dir() {
        return Err(bdroid_core::CoreError::Config(
            "image bundle is not a directory".to_owned(),
        ));
    }
    let text = fs::read_to_string(source.join("image.toml"))?;
    let manifest: bdroid_core::ImageManifest =
        toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    if manifest.schema_version != bdroid_core::IMAGE_SCHEMA_VERSION {
        return Err(bdroid_core::CoreError::Config(format!(
            "image schema_version {} is not {}",
            manifest.schema_version,
            bdroid_core::IMAGE_SCHEMA_VERSION
        )));
    }
    if manifest.id.is_empty()
        || manifest.id == "."
        || manifest.id == ".."
        || manifest.id.contains('/')
        || manifest.id.contains('\\')
    {
        return Err(bdroid_core::CoreError::Config(
            "invalid image id".to_owned(),
        ));
    }
    if image_manifest_for(&source.join("image.toml"))?.id != manifest.id {
        return Err(bdroid_core::CoreError::Config(
            "image manifest id does not match".to_owned(),
        ));
    }
    for (name, expected, size) in [
        ("system.img", &manifest.system_sha256, manifest.system_size),
        ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
    ] {
        let path = source.join(name);
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "image file {name} is missing or not a regular file"
            )));
        }
        if size != 0 && meta.len() != size {
            return Err(bdroid_core::CoreError::Config(format!(
                "image file {name} has size {}, expected {size}",
                meta.len()
            )));
        }
        let actual = sha256_file(&path)?;
        if actual != *expected {
            return Err(bdroid_core::CoreError::Config(format!(
                "hash mismatch for {name}: expected {expected}, got {actual}"
            )));
        }
    }
    fs::create_dir_all(images)?;
    let target = images.join(&manifest.id);
    if target.exists() {
        return Err(bdroid_core::CoreError::Config(format!(
            "image {} is already installed",
            manifest.id
        )));
    }
    let staging_root = images.join(".staging");
    fs::create_dir_all(&staging_root)?;
    let staging = staging_root.join(format!("{}-{}", manifest.id, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let result = (|| {
        copy_runtime_tree(&source, &staging)?;
        fs::rename(&staging, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn sha256_file(path: &Path) -> Result<String, bdroid_core::CoreError> {
    use sha2::Digest;
    let mut file = fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn image_manifest_for(path: &Path) -> Result<bdroid_core::ImageManifest, bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))
}

pub fn remove_image(id: &str, images: &Path, home: &Path) -> Result<(), bdroid_core::CoreError> {
    if id.is_empty() || id == "." || id == ".." || id.contains('/') || id.contains('\\') {
        return Err(bdroid_core::CoreError::Config(format!(
            "invalid image id {id:?}"
        )));
    }
    let target = images.join(id);
    if !target.is_dir() {
        return Err(bdroid_core::CoreError::NotFound(format!(
            "image {id} is not installed"
        )));
    }
    let instances = home.join("instances");
    if let Ok(entries) = fs::read_dir(&instances) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(record) = bdroid_core::load_instance(home, &name) else {
                continue;
            };
            if record.config.image_system.as_deref() == Some(id)
                || record.config.image_vendor.as_deref() == Some(id)
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "image {id} is in use by {name}"
                )));
            }
        }
    }
    fs::remove_dir_all(target)?;
    Ok(())
}

pub fn remove_runtime(
    id: &str,
    runtimes: &Path,
    home: &Path,
) -> Result<(), bdroid_core::CoreError> {
    if id.is_empty() || id == "." || id == ".." || id.contains('/') || id.contains('\\') {
        return Err(bdroid_core::CoreError::Config(format!(
            "invalid runtime id {id:?}"
        )));
    }
    let target = runtimes.join(id);
    if !target.is_dir() {
        return Err(bdroid_core::CoreError::NotFound(format!(
            "runtime {id} is not installed"
        )));
    }
    let target = fs::canonicalize(&target)?;
    let instances = home.join("instances");
    if let Ok(entries) = fs::read_dir(&instances) {
        for entry in entries.flatten() {
            let Some(instance_id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(record) = bdroid_core::load_instance(home, &instance_id) else {
                continue;
            };
            if record.config.runtime_id.as_deref() == Some(id)
                || record.config.previous_runtime_id.as_deref() == Some(id)
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime {id} is in use by {instance_id}"
                )));
            }
            if let Some(runtime) = record.config.runtime {
                let path = fs::canonicalize(&runtime.waydroid)
                    .unwrap_or_else(|_| PathBuf::from(runtime.waydroid));
                if path.starts_with(&target) {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "runtime {id} is in use by {instance_id}"
                    )));
                }
            }
        }
    }
    fs::remove_dir_all(&target)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SetupPaths {
    pub etc: PathBuf,
    pub data: PathBuf,
    pub run: PathBuf,
    pub system_unit: PathBuf,
    pub user_unit: PathBuf,
    pub rootd_binary: PathBuf,
    pub daemon_binary: PathBuf,
    pub install_dir: PathBuf,
}

impl Default for SetupPaths {
    fn default() -> Self {
        Self {
            etc: PathBuf::from("/etc/bdroid"),
            data: PathBuf::from(DEFAULT_HOME),
            run: PathBuf::from("/run/bdroid"),
            system_unit: PathBuf::from("/etc/systemd/system/bdroid-rootd.service"),
            user_unit: PathBuf::from("/etc/systemd/user/bdroidd.service"),
            rootd_binary: PathBuf::from("/usr/bin/bdroid-rootd"),
            daemon_binary: PathBuf::from("/usr/bin/bdroidd"),
            install_dir: PathBuf::from("/usr/libexec/bdroid"),
        }
    }
}

pub fn setup(uid: u32, paths: &SetupPaths) -> Result<Vec<String>, bdroid_core::CoreError> {
    let mut actions = Vec::new();
    for dir in [&paths.etc, &paths.data, &paths.run] {
        fs::create_dir_all(dir)?;
    }
    for name in ["runtimes", "images", "instances"] {
        fs::create_dir_all(paths.data.join(name))?;
    }
    let config = paths.etc.join("rootd.toml");
    let mut value: toml::Value = if config.is_file() {
        toml::from_str(&fs::read_to_string(&config)?)
            .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let table = value
        .as_table_mut()
        .ok_or_else(|| bdroid_core::CoreError::Config("rootd.toml is not a table".to_owned()))?;
    let access = table
        .entry("access".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let access = access
        .as_table_mut()
        .ok_or_else(|| bdroid_core::CoreError::Config("[access] is not a table".to_owned()))?;
    let uids = access
        .entry("uids".to_owned())
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    let uids = uids.as_array_mut().ok_or_else(|| {
        bdroid_core::CoreError::Config("[access].uids is not an array".to_owned())
    })?;
    if !uids
        .iter()
        .any(|value| value.as_integer() == Some(i64::from(uid)))
    {
        uids.push(toml::Value::Integer(i64::from(uid)));
    }
    fs::write(
        &config,
        toml::to_string_pretty(&value).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?,
    )?;
    actions.push(format!("allowlist: {}", config.display()));

    fs::create_dir_all(&paths.install_dir)?;
    let rootd_binary = paths.install_dir.join("bdroid-rootd");
    let daemon_binary = paths.install_dir.join("bdroidd");
    for (source, target) in [
        (&paths.rootd_binary, &rootd_binary),
        (&paths.daemon_binary, &daemon_binary),
    ] {
        if source != target {
            let temporary = target.with_extension("new");
            let _ = fs::remove_file(&temporary);
            fs::copy(source, &temporary)?;
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&temporary)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&temporary, permissions)?;
            fs::rename(&temporary, target)?;
        } else {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(target)?.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(target, permissions)?;
        }
    }
    actions.push(format!("binaries: {}", paths.install_dir.display()));
    let rootd_unit = include_str!("../../../packaging/systemd/bdroid-rootd.service")
        .replace("/usr/bin/bdroid-rootd", &rootd_binary.display().to_string());
    let user_unit = include_str!("../../../packaging/systemd/bdroidd.service")
        .replace("/usr/bin/bdroidd", &daemon_binary.display().to_string());
    if let Some(parent) = paths.system_unit.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(parent) = paths.user_unit.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&paths.system_unit, rootd_unit)?;
    fs::write(&paths.user_unit, user_unit)?;
    actions.push(format!("unit: {}", paths.system_unit.display()));
    actions.push(format!("unit: {}", paths.user_unit.display()));
    Ok(actions)
}

pub fn uninstall(paths: &SetupPaths, purge: bool) -> Result<Vec<String>, bdroid_core::CoreError> {
    let mut actions = Vec::new();
    for unit in [&paths.system_unit, &paths.user_unit] {
        if unit.exists() {
            fs::remove_file(unit)?;
            actions.push(format!("removed {}", unit.display()));
        }
    }
    let config = paths.etc.join("rootd.toml");
    if config.exists() {
        fs::remove_file(&config)?;
        actions.push(format!("removed {}", config.display()));
    }
    let _ = fs::remove_file(paths.run.join("rootd.sock"));
    for name in ["bdroid-rootd", "bdroidd"] {
        let binary = paths.install_dir.join(name);
        if binary.exists() {
            fs::remove_file(&binary)?;
            actions.push(format!("removed {}", binary.display()));
        }
    }
    let _ = fs::remove_dir(&paths.install_dir);
    if purge && paths.data.exists() {
        fs::remove_dir_all(&paths.data)?;
        actions.push(format!("purged {}", paths.data.display()));
    }
    Ok(actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bdroid_proto::{DisplayMode, WindowScale};

    fn server() -> (RootdServer, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        );
        (server, dir)
    }

    fn hello(server: &RootdServer, seen: &mut bool) -> Response {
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

    #[test]
    fn rejects_uid_outside_allowlist() {
        let (server, _dir) = server();
        let response = server.handle(&Request::new(1, "instance.list", None), 1001, &mut false);
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::AuthDenied);
    }

    #[test]
    fn prepare_writes_a_validated_instance_file() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "fit"
                })),
            ),
            1000,
            &mut seen,
        );
        let prepared: PrepareInstanceResult = response.into_result().unwrap();
        assert_eq!(prepared.id, "gaming");
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(record.config.display.mode, DisplayMode::Shell);
        assert_eq!(record.config.display.scale, WindowScale::Fit);
        let list = bdroid_core::list_instances(server.home()).unwrap();
        assert_eq!(list.instances.len(), 1);
    }

    #[test]
    fn runtime_init_start_and_stop_use_the_private_root() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("images")).unwrap();
        std::fs::write(home.join("images/system.img"), b"s").unwrap();
        std::fs::write(home.join("images/vendor.img"), b"v").unwrap();
        let log = dir.path().join("runtime.log");
        let script = dir.path().join("waydroid.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\n", log.display()),
        )
        .unwrap();
        let runtime = Runtime {
            id: None,
            python: PathBuf::from("/bin/sh"),
            waydroid: script,
            images: home.join("images"),
        };
        let server = RootdServer::with_runtime(
            home.clone(),
            dir.path().join("run/rootd.sock"),
            vec![1000],
            Some(runtime),
        );
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "gaming", "mode": "shell", "scale": "fit"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let response = server.handle(
            &Request::new(
                3,
                "container.start",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let response = server.handle(
            &Request::new(
                4,
                "container.stop",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        std::thread::sleep(std::time::Duration::from_millis(100));
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("-n gaming init"));
        assert!(text.contains("-n gaming container start"));
        assert!(text.contains("-n gaming container stop"));
    }

    #[test]
    fn applies_and_removes_a_local_translator_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.adb.port = 5555;
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::write(
            instance.join("waydroid.cfg"),
            "[waydroid]\nmount_overlays = True\n\n[properties]\nold = 1\n",
        )
        .unwrap();
        let source = home.join("translators/ndk");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::create_dir_all(source.join("lib")).unwrap();
        std::fs::write(source.join("bin/ndk_translation"), b"bin").unwrap();
        std::fs::write(source.join("lib/libndk_translation.so"), b"lib").unwrap();
        std::fs::write(
            source.join("translator.toml"),
            "[properties]\n\"ro.product.cpu.abilist\" = \"x86_64,x86,arm64-v8a\"\n\"ro.dalvik.vm.native.bridge\" = \"libndk_translation.so\"\n",
        )
        .unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000]);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "translator.apply",
                Some(serde_json::json!({
                    "name": "gaming",
                    "translator": "libndk",
                    "source": source.display().to_string(),
                    "source_home": home.display().to_string(),
                })),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let result: bdroid_proto::TranslatorResult = response.into_result().unwrap();
        assert_eq!(result.translator, bdroid_proto::ArmTranslator::Libndk);
        assert!(
            instance
                .join("overlay/system/bin/ndk_translation")
                .is_file()
        );
        let cfg_text = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(cfg_text.contains("ro.product.cpu.abilist = x86_64,x86,arm64-v8a"));
        let prop_text = std::fs::read_to_string(instance.join("waydroid_base.prop")).unwrap();
        assert!(prop_text.contains("ro.product.cpu.abilist=x86_64,x86,arm64-v8a"));
        let response = server.handle(
            &Request::new(
                3,
                "translator.remove",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        assert!(
            !home
                .join("gaming/overlay/system/bin/ndk_translation")
                .exists()
        );
        let cfg_text = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(!cfg_text.contains("ro.product.cpu.abilist"));
    }

    fn write_bundle(root: &Path, id: &str, tamper: bool) -> PathBuf {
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

    #[test]
    fn writes_a_dbus_policy_for_each_instance() {
        let dir = tempfile::tempdir().unwrap();
        write_dbus_policy(dir.path(), "live").unwrap();
        let policy = std::fs::read_to_string(dir.path().join("bdroid-live.conf")).unwrap();
        assert!(policy.contains("id.waydro.Container-live"));
        assert!(policy.contains("user=\"root\""));
    }

    #[test]
    fn setup_is_idempotent_and_uninstall_preserves_data_unless_purged() {
        let dir = tempfile::tempdir().unwrap();
        let paths = SetupPaths {
            etc: dir.path().join("etc/bdroid"),
            data: dir.path().join("var/lib/bdroid"),
            run: dir.path().join("run/bdroid"),
            system_unit: dir.path().join("etc/systemd/system/bdroid-rootd.service"),
            user_unit: dir.path().join("etc/systemd/user/bdroidd.service"),
            rootd_binary: dir.path().join("source/bdroid-rootd"),
            daemon_binary: dir.path().join("source/bdroidd"),
            install_dir: dir.path().join("usr/libexec/bdroid"),
        };
        std::fs::create_dir_all(dir.path().join("source")).unwrap();
        std::fs::write(&paths.rootd_binary, b"rootd").unwrap();
        std::fs::write(&paths.daemon_binary, b"daemon").unwrap();
        setup(1000, &paths).unwrap();
        setup(1001, &paths).unwrap();
        let config = std::fs::read_to_string(paths.etc.join("rootd.toml")).unwrap();
        assert_eq!(config.matches("1000").count(), 1);
        assert!(config.contains("1001"));
        assert!(paths.data.join("images").is_dir());
        std::fs::write(paths.data.join("images/keep"), b"x").unwrap();
        uninstall(&paths, false).unwrap();
        assert!(!paths.system_unit.exists());
        assert!(!paths.etc.join("rootd.toml").exists());
        assert!(paths.data.join("images/keep").is_file());
        uninstall(&paths, true).unwrap();
        assert!(!paths.data.exists());
    }

    #[test]
    fn installs_and_removes_an_unreferenced_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        assert!(runtimes.join("test-runtime/waydroid/waydroid.py").is_file());
        assert!(
            !runtimes
                .join(".staging")
                .read_dir()
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
        );
        remove_runtime("test-runtime", &runtimes, &home).unwrap();
        assert!(!runtimes.join("test-runtime").exists());
    }

    #[test]
    fn refuses_a_tampered_runtime_and_leaves_no_partial_install() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", true);
        let runtimes = dir.path().join("runtimes");
        let error = install_runtime(&bundle, &runtimes).unwrap_err();
        assert!(error.to_string().contains("hash mismatch"));
        assert!(!runtimes.join("test-runtime").exists());
    }

    #[test]
    fn switches_runtime_and_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        for id in ["runtime-a", "runtime-b"] {
            let bundle = write_bundle(dir.path(), id, false);
            install_runtime(&bundle, &runtimes).unwrap();
        }
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_runtimes_dir(runtimes);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "runtime.use",
                Some(serde_json::json!({"name": "gaming", "runtime_id": "runtime-b"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-b"));
        assert_eq!(
            record.config.previous_runtime_id.as_deref(),
            Some("runtime-a")
        );
        let response = server.handle(
            &Request::new(
                3,
                "runtime.rollback",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none(), "{response:?}");
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-a"));
    }

    #[test]
    fn refuses_to_remove_a_referenced_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("instances/gaming")).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime = Some(bdroid_proto::RuntimeSection {
            python: "/usr/bin/python3".to_owned(),
            waydroid: runtimes
                .join("test-runtime/waydroid/waydroid.py")
                .display()
                .to_string(),
        });
        std::fs::write(
            home.join("instances/gaming/instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let error = remove_runtime("test-runtime", &runtimes, &home).unwrap_err();
        assert!(error.to_string().contains("in use"));
        assert!(runtimes.join("test-runtime").exists());
    }

    #[test]
    fn rejects_an_image_that_the_runtime_does_not_require() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        install_runtime(&write_bundle(dir.path(), "test-runtime", false), &runtimes).unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes);
        server
            .check_runtime_images(Some("test-runtime"), "official-a13", "nvidia-a13")
            .unwrap();
        let error = server
            .check_runtime_images(Some("test-runtime"), "official-a13", "official-a13")
            .unwrap_err();
        assert!(error.to_string().contains("requires vendor image"));
    }

    #[test]
    fn image_view_links_the_bound_images_and_updates_the_cfg() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let images = dir.path().join("images");
        for (id, system, vendor) in [
            ("system-a", b"s".as_slice(), b"v".as_slice()),
            ("vendor-b", b"v2".as_slice(), b"v2".as_slice()),
        ] {
            let image = images.join(id);
            std::fs::create_dir_all(&image).unwrap();
            std::fs::write(image.join("system.img"), system).unwrap();
            std::fs::write(image.join("vendor.img"), vendor).unwrap();
        }
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::write(instance.join("waydroid.cfg"), "[waydroid]\narch = x86_64\n").unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_images_dir(images);
        server
            .apply_image_view("gaming", "system-a", "vendor-b")
            .unwrap();
        let view = instance.join(".bdroid-images");
        assert_eq!(
            std::fs::read_link(view.join("system.img")).unwrap(),
            dir.path().join("images/system-a/system.img")
        );
        assert_eq!(
            std::fs::read_link(view.join("vendor.img")).unwrap(),
            dir.path().join("images/vendor-b/vendor.img")
        );
        let cfg = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(cfg.contains(&format!("images_path = {}", view.display())));
    }

    #[test]
    fn installs_and_removes_an_image_bundle() {
        use sha2::Digest;
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("bundle");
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
        let images = dir.path().join("images");
        install_image(&source, &images).unwrap();
        assert!(images.join("official-a13/system.img").is_file());
        remove_image("official-a13", &images, &dir.path().join("home")).unwrap();
        assert!(!images.join("official-a13").exists());
    }

    #[test]
    fn refuses_to_remove_an_image_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let images = dir.path().join("images");
        std::fs::create_dir_all(images.join("official-a13")).unwrap();
        std::fs::write(images.join("official-a13/system.img"), b"s").unwrap();
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut config =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        config.image_system = Some("official-a13".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();
        let error = remove_image("official-a13", &images, &home).unwrap_err();
        assert!(error.to_string().contains("in use"));
    }

    #[test]
    fn lists_image_manifests_and_broken_entries() {
        let dir = tempfile::tempdir().unwrap();
        let images = dir.path().join("images");
        let good = images.join("official-a13");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::write(
            good.join("image.toml"),
            r#"schema_version = 1
id = "official-a13"
android = "13"
variant = "VANILLA"
channel = "official"
system_sha256 = "aaa"
vendor_sha256 = "bbb"
system_size = 100
vendor_size = 200
"#,
        )
        .unwrap();
        std::fs::create_dir_all(images.join("broken")).unwrap();
        std::fs::write(images.join("broken/image.toml"), "schema_version = 1\n").unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_images_dir(images);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "image.list", None), 1000, &mut seen);
        let list: ImageList = response.into_result().unwrap();
        assert_eq!(list.images.len(), 2);
        let good = list
            .images
            .iter()
            .find(|image| image.id == "official-a13")
            .unwrap();
        assert_eq!(good.android, "13");
        assert!(good.broken.is_none());
        let broken = list
            .images
            .iter()
            .find(|image| image.id == "broken")
            .unwrap();
        assert!(broken.broken.is_some());
    }

    #[test]
    fn lists_installed_runtime_manifests() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let bundle = runtimes.join("nvidia-multi-test");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("runtime.toml"),
            r#"schema_version = 1
id = "nvidia-multi-test"
family = "nvidia"
waydroid_version = "1.6.3"
base = "a33a5c0"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "deadbeef"
capabilities = ["multi-instance", "nvidia-prolapse"]
modes = ["A", "B"]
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
"#,
        )
        .unwrap();
        std::fs::create_dir_all(runtimes.join("broken")).unwrap();
        std::fs::write(runtimes.join("broken/runtime.toml"), "schema_version = 1\n").unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "runtime.list", None), 1000, &mut seen);
        let list: RuntimeList = response.into_result().unwrap();
        assert_eq!(list.runtimes.len(), 2);
        let good = list
            .runtimes
            .iter()
            .find(|runtime| runtime.id == "nvidia-multi-test")
            .unwrap();
        assert_eq!(good.family, RuntimeFamily::Nvidia);
        assert_eq!(good.patches, 27);
        assert!(good.broken.is_none());
        let broken = list
            .runtimes
            .iter()
            .find(|runtime| runtime.id == "broken")
            .unwrap();
        assert!(broken.broken.is_some());
    }

    #[test]
    fn prepares_distinct_adb_ports() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let mut ports = Vec::new();
        for (id, name) in [(2, "gaming"), (3, "work")] {
            let response = server.handle(
                &Request::new(
                    id,
                    "instance.prepare",
                    Some(serde_json::json!({"name": name, "mode": "shell", "scale": "stretch"})),
                ),
                1000,
                &mut seen,
            );
            assert!(response.error.is_none());
            let record = bdroid_core::load_instance(server.home(), name).unwrap();
            ports.push(record.config.adb.port);
        }
        assert!(ports.iter().all(|p| (5555..=5599).contains(p)));
        assert_ne!(ports[0], ports[1]);
    }

    #[test]
    fn prepare_rejects_path_like_names() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "../escape", "mode": "shell", "scale": "stretch"})),
            ),
            1000,
            &mut seen,
        );
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::Precondition);
        assert!(!server.home().join("escape").exists());
    }
}
