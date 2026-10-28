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
use std::thread;

use bdroid_core::{InstanceName, default_config, instance_dir, list_instances};
use bdroid_proto::{
    DaemonStatus, ErrorKind, HelloParams, HelloResult, InstanceList, JSONRPC_VERSION,
    MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PrepareInstanceParams, PrepareInstanceResult, Request,
    Response, RpcError,
};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use serde::Deserialize;

pub const FEATURES: &[&str] = &["daemon.status", "instance.list", "instance.prepare"];
pub const DEFAULT_HOME: &str = "/var/lib/bdroid";
pub const DEFAULT_SOCKET: &str = "/run/bdroid/rootd.sock";
pub const ALLOWLIST: &str = "/etc/bdroid/rootd.toml";

#[derive(Debug, Clone, Deserialize, Default)]
struct RootdConfig {
    #[serde(default)]
    access: Access,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct Access {
    #[serde(default)]
    uids: Vec<u32>,
}

pub fn load_allowlist(path: &Path) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let config: RootdConfig = toml::from_str(&text)?;
    Ok(config.access.uids)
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
    version: String,
}

impl RootdServer {
    pub fn new(home: PathBuf, socket: PathBuf, allow: Vec<u32>) -> Self {
        Self {
            home,
            socket,
            allow,
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::new(
            PathBuf::from(DEFAULT_HOME),
            PathBuf::from(DEFAULT_SOCKET),
            load_allowlist(Path::new(ALLOWLIST))?,
        ))
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn socket(&self) -> &Path {
        &self.socket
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
        let mut config = default_config(&name);
        config.display.mode = params.mode;
        config.display.scale = params.scale;
        let text =
            toml::to_string(&config).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let temporary = dir.join(".instance.toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, dir.join(bdroid_core::INSTANCE_FILE))?;
        Ok(PrepareInstanceResult {
            id: name.as_str().to_owned(),
            name: name.as_str().to_owned(),
        })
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
