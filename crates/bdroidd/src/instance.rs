// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance registry queries, prepare/start and container operations.

use bdroid_core::{InstanceName, ensure_private_dir, list_instances, load_instance};
use bdroid_proto::{
    DisplayMode, ErrorKind, InstanceList, InstanceOpResult, InstanceState, InstanceStatus,
    PrepareInstanceParams, PrepareInstanceResult, RpcError, RuntimeList, RuntimeSection,
};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::server::Server;

pub(crate) fn rotate_log(path: &Path) {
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

fn profile_uses_mouse(path: &Path) -> bool {
    bdroid_core::keymap::KeymapProfile::load(path).is_ok_and(|profile| profile.uses_mouse_fps())
}

fn default_from_list(list: &RuntimeList, id: &str) -> Result<Option<String>, RpcError> {
    match list.runtimes.iter().find(|runtime| runtime.id == id) {
        None => Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "default runtime {id} is not installed; set another with `bdroid runtime default <id>`"
            ),
        )),
        Some(runtime) => match &runtime.broken {
            Some(broken) => Err(RpcError::new(
                ErrorKind::Precondition,
                format!("default runtime {id} is broken: {broken}"),
            )),
            None => Ok(Some(id.to_owned())),
        },
    }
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
        let runtime_id = self.resolve_runtime_id(params.runtime_id)?;
        let mut client = self.rootd()?;
        client
            .prepare_instance(
                &params.name,
                params.mode,
                params.scale,
                runtime_id.as_deref(),
                &params.waydroid,
            )
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    /// Requested runtime wins; otherwise the user default, if it is still healthy.
    fn resolve_runtime_id(&self, requested: Option<String>) -> Result<Option<String>, RpcError> {
        if requested.is_some() {
            return Ok(requested);
        }
        let Some(id) = self.user_config()?.runtime_default else {
            return Ok(None);
        };
        let list = self.runtimes()?;
        default_from_list(&list, &id)
    }

    fn bindings(&self, name: &str) -> Result<bdroid_proto::RuntimeSection, RpcError> {
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let runtimes = self.root_home().join("runtimes");
        if let Some(id) = &record.config.runtime_id {
            let manifest = bdroid_core::load_runtime_manifest(&runtimes, id)
                .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
            return Ok(bdroid_proto::RuntimeSection {
                python: manifest.python,
                waydroid: runtimes
                    .join(id)
                    .join(&manifest.entry)
                    .display()
                    .to_string(),
            });
        }
        if let Some(runtime) = record.config.runtime {
            return Ok(runtime);
        }
        Err(RpcError::new(
            ErrorKind::Precondition,
            format!("instance {name} has no runtime binding"),
        ))
    }

    pub(crate) fn delete_instance(
        &self,
        params: bdroid_proto::InstanceDeleteParams,
    ) -> Result<InstanceOpResult, RpcError> {
        // The per-instance server outlives the guest; kill it before rootd removes the
        // instance file that still names a legacy fixed port.
        self.stop_adb(&params.name);
        let mut client = self.rootd()?;
        let result = client
            .delete_instance(&params.name, params.force)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        self.stop_shell(&params.name);
        Ok(result)
    }

    pub(crate) fn start_session(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
        let name = InstanceName::new(name)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))?;
        let record = load_instance(self.root_home(), name.as_str())
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let runtime = self.bindings(name.as_str())?;
        let log_dir = self.home.join("logs");
        ensure_private_dir(&log_dir)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let log = log_dir.join(format!("{}-session.log", name.as_str()));
        rotate_log(&log);

        // `session` boots Android, so it cannot run twice on one guest: the
        // running Waydroid session stays on the current shell's Wayland socket,
        // and replacing the shell leaves it on a dead socket (a black window).
        // Winit 0.30 refuses a second event loop in the same process, so the
        // shell cannot reattach; restart the guest like `stop` + `session`
        // (ADR-0035).
        if let InstanceStatus {
            state: InstanceState::Running | InstanceState::Starting | InstanceState::Frozen,
            ..
        } = self.container_status(name.as_str())?
        {
            eprintln!(
                "bdroidd: {} is already running; restarting the guest for the new session",
                name.as_str()
            );
            self.container_op(name.as_str(), false)?;
        }

        // The session is the operation that actually boots Android, so it must
        // also bring up the supervisor, the per-instance bridge rules and the
        // optional pointer helper. Without this, `bdroid session` alone boots a
        // guest whose DHCP is blocked by the host firewall.
        {
            let mut client = self.rootd()?;
            client
                .start_container_with_pointer(name.as_str(), self.pointer_requested(name.as_str()))
                .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
        }

        let shell = match record.config.display.mode {
            DisplayMode::Shell | DisplayMode::Headless => {
                Some(self.start_shell(name.as_str(), &record.config)?)
            }
            DisplayMode::Direct => {
                self.stop_shell(name.as_str());
                None
            }
        };

        let child = match self.spawn_session(name.as_str(), &runtime, shell.as_deref(), &log) {
            Ok(child) => child,
            Err(error) => {
                self.stop_shell(name.as_str());
                return Err(error);
            }
        };
        self.set_state(name.as_str(), InstanceState::Starting);
        let result = self.wait_for_boot(name.as_str(), child.id());
        if result.is_err() {
            self.stop_shell(name.as_str());
        }
        result
    }

    fn spawn_session(
        &self,
        name: &str,
        runtime: &RuntimeSection,
        shell: Option<&str>,
        log: &Path,
    ) -> Result<Child, RpcError> {
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        self.session_command(runtime, name, shell)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))
    }

    /// The guest session joins these variables and bind mounts the socket into the
    /// container. `Direct` keeps the inherited host display instead.
    pub(crate) fn session_command(
        &self,
        runtime: &RuntimeSection,
        name: &str,
        shell: Option<&str>,
    ) -> Command {
        let mut command = Command::new(&runtime.python);
        command
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name)
            .arg("session")
            .arg("start")
            .env("WAYDROID_ROOT", self.root_home());
        if let Some(socket) = shell {
            command
                .env("XDG_RUNTIME_DIR", &self.shell_runtime)
                .env("WAYLAND_DISPLAY", socket);
        }
        command
    }

    fn wait_for_boot(&self, name: &str, pid: u32) -> Result<InstanceOpResult, RpcError> {
        let deadline = Instant::now() + Duration::from_secs(600);
        let started = Instant::now();
        loop {
            let status = self.container_status(name)?;
            match status.state {
                InstanceState::Running if status.boot_completed => {
                    self.set_state(name, InstanceState::Running);
                    return Ok(InstanceOpResult {
                        id: name.to_owned(),
                        state: format!("running pid {pid}"),
                    });
                }
                InstanceState::Stopped | InstanceState::Frozen | InstanceState::Broken => {
                    if started.elapsed() < Duration::from_secs(15) {
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    return Err(RpcError::new(
                        ErrorKind::StartFailed,
                        format!("session {name} is {:?}", status.state),
                    ));
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("{name} did not boot within 600s"),
                ));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn pointer_requested(&self, name: &str) -> bool {
        if self
            .keymap_path(name)
            .is_some_and(|path| profile_uses_mouse(&path))
        {
            return true;
        }
        // A per-app profile may switch in at any time; start the helper if any of
        // them needs the native relative pointer.
        self.keymap_profiles_dir(name).is_some_and(|dir| {
            std::fs::read_dir(dir).is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let path = entry.path();
                    path.extension().and_then(|ext| ext.to_str()) == Some("json")
                        && profile_uses_mouse(&path)
                })
            })
        })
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
            let pointer = self.pointer_requested(name);
            let result = client
                .start_container_with_pointer(name, pointer)
                .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
            if self.adb_enabled(name)
                && let Err(e) = self.start_adb(name)
            {
                // ADB is auxiliary: a missing binary or a full port range must not fail the
                // guest start. The user can retry with `bdroid adb start`.
                eprintln!("bdroidd: adb for {name}: {e:?}");
            }
            Ok(result)
        } else {
            let result = client
                .stop_container(name)
                .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))?;
            self.stop_shell(name);
            self.stop_adb(name);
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

    /// The in-memory states are a cache, not the source of truth. After a daemon
    /// restart the cache is empty; ask rootd once per instance instead of
    /// reporting every running guest as stopped. In-flight transitions win, and a
    /// failed lookup stays uncached so the next list retries it.
    pub(crate) fn reconcile_states(&self, list: &mut InstanceList) {
        for instance in &mut list.instances {
            if instance.broken.is_some() {
                continue;
            }
            if let Some(state) = self.state(&instance.id) {
                instance.state = state;
                continue;
            }
            if let Ok(status) = self.container_status(&instance.id) {
                instance.state = status.state;
                self.set_state(&instance.id, status.state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::default_from_list;
    use crate::test_support::*;
    use bdroid_proto::{
        DaemonStatus, InstanceList, InstanceState, Request, RuntimeFamily, RuntimeInfo, RuntimeList,
    };
    use std::sync::atomic::Ordering;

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

    #[test]
    fn a_per_app_mouse_profile_starts_the_pointer_helper() {
        let (server, dir) = server();
        let profiles = dir.path().join("keymaps/gaming");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(
            profiles.join("com.example.game.json"),
            r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
                "mappings": [{"type": "Fps", "pointer_id": 9,
                    "position": {"x": 640, "y": 360},
                    "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                    "pointer": "mouse", "bind": ["KeyF"]}]}"#,
        )
        .unwrap();

        assert!(server.pointer_requested("gaming"));
    }

    #[test]
    fn list_adopts_a_running_container_after_a_restart() {
        let (server, _dir) = server();
        let id = "gaming";
        let dir = bdroid_core::instance_dir(server.root_home(), id);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        std::fs::write(
            dir.join(bdroid_core::INSTANCE_FILE),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();

        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());

        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "instance.list", None), &mut seen);
        let list: InstanceList = response.into_result().unwrap();

        assert_eq!(list.instances.len(), 1);
        assert_eq!(list.instances[0].state, InstanceState::Running);
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    fn runtime(id: &str, broken: Option<&str>) -> RuntimeInfo {
        RuntimeInfo {
            id: id.to_owned(),
            family: RuntimeFamily::Nvidia,
            waydroid_version: "1.6.3".to_owned(),
            patches: 27,
            tree: "cec29ae".to_owned(),
            wdn: None,
            modes: vec!["A".to_owned()],
            capabilities: vec![],
            default: false,
            instances: 0,
            broken: broken.map(str::to_owned),
        }
    }

    #[test]
    fn resolves_the_instance_runtime_from_disk() {
        let (server, _dir) = server();
        crate::test_support::write_runtime(server.root_home(), "runtime-a");
        let instance = bdroid_core::instance_dir(server.root_home(), "gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let runtime = server.bindings("gaming").unwrap();
        assert!(
            runtime
                .waydroid
                .ends_with("runtimes/runtime-a/waydroid/waydroid.py")
        );
        cfg.runtime_id = None;
        cfg.runtime = Some(bdroid_proto::RuntimeSection {
            python: "/usr/bin/python3".to_owned(),
            waydroid: "/legacy/waydroid.py".to_owned(),
        });
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        assert_eq!(
            server.bindings("gaming").unwrap().waydroid,
            "/legacy/waydroid.py"
        );
        cfg.runtime = None;
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let error = server.bindings("gaming").unwrap_err();
        assert!(error.message.contains("no runtime binding"));
    }

    #[test]
    fn default_runtime_must_exist_and_be_healthy() {
        let list = RuntimeList {
            runtimes: vec![runtime("a", None), runtime("b", Some("bad manifest"))],
        };
        assert_eq!(default_from_list(&list, "a").unwrap(), Some("a".to_owned()));
        let missing = default_from_list(&list, "gone").unwrap_err();
        assert!(missing.message.contains("not installed"));
        let broken = default_from_list(&list, "b").unwrap_err();
        assert!(broken.message.contains("broken"));
    }
}
