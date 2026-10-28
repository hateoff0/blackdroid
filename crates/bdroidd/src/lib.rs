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
    AdbOpParams, AdbResult, DaemonStatus, ErrorKind, HelloParams, HelloResult, InstanceList,
    InstanceOpParams, InstanceOpResult, InstanceState, InstanceStatus, JSONRPC_VERSION,
    MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PrepareInstanceParams, PrepareInstanceResult, Request,
    Response, RpcError,
};

pub const FEATURES: &[&str] = &[
    "daemon.status",
    "instance.create",
    "instance.list",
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
        Client::connect(&self.rootd_socket).map_err(|e| {
            RpcError::new(ErrorKind::RootdUnavailable, e.to_string())
                .with_hint("start bdroid-rootd and ensure this uid is in /etc/bdroid/rootd.toml")
        })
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
        let record = load_instance(self.root_home(), name.as_str())
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let runtime = record.config.runtime.ok_or_else(|| {
            RpcError::new(
                ErrorKind::Precondition,
                "instance has no runtime; prepare it through rootd with a [runtime] config",
            )
        })?;
        let log_dir = self.home.join("logs");
        ensure_private_dir(&log_dir)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let log = log_dir.join(format!("{}-session.log", name.as_str()));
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
                    return Err(RpcError::new(
                        ErrorKind::StartFailed,
                        format!("session {} is {}", name.as_str(), status.id),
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

    fn adb_op(&self, name: &str, start: bool) -> Result<AdbResult, RpcError> {
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::NotFound, e.to_string()))?;
        let port = record.config.adb.port;
        if port == 0 {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "instance has no adb port; recreate or re-prepare it",
            ));
        }
        let action = if start { "start-server" } else { "kill-server" };
        let output = Command::new("adb")
            .arg("-P")
            .arg(port.to_string())
            .arg(action)
            .output()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
        if !output.status.success() {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!(
                    "adb {action} failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            ));
        }
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: if start { "started" } else { "stopped" }.to_owned(),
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
