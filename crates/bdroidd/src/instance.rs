// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance registry queries, prepare/start and container operations.

use bdroid_core::{InstanceName, ensure_private_dir, list_instances, load_instance};
use bdroid_proto::{
    ErrorKind, InstanceList, InstanceOpResult, InstanceState, InstanceStatus,
    PrepareInstanceParams, PrepareInstanceResult, RpcError,
};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::Server;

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

impl Server {
    pub(crate) fn instances(&self) -> Result<InstanceList, RpcError> {
        match self.rootd() {
            Ok(mut client) => client
                .list_instances()
                .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string())),
            Err(_) => list_instances(&self.home)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string())),
        }
    }

    pub(crate) fn prepare_instance(
        &self,
        params: PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .prepare_instance(&params.name, params.mode, params.scale)
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    pub(crate) fn start_session(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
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

    pub(crate) fn container_op(
        &self,
        name: &str,
        start: bool,
    ) -> Result<InstanceOpResult, RpcError> {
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

    pub(crate) fn container_status(&self, name: &str) -> Result<InstanceStatus, RpcError> {
        let mut client = self.rootd()?;
        client
            .container_status(name)
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;
    use bdroid_proto::{DaemonStatus, InstanceList, Request};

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
