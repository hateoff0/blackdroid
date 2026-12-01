// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance ADB port, guest IP and adb command execution.

use bdroid_core::load_instance;
use bdroid_proto::{
    AdbOutput, AdbPullParams, AdbPullResult, AdbPushParams, AdbPushResult, AdbResult,
    AdbScreenshotParams, AdbScreenshotResult, AdbUiDumpParams, AdbUiDumpResult, ErrorKind,
    RpcError,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::server::Server;

/// One completed host-side `adb` invocation.
pub(crate) struct AdbRun {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub timed_out: bool,
    pub truncated: bool,
}

/// Keep a single response under the 1 MiB protocol cap even after JSON escaping.
const ADB_OUTPUT_MAX_BYTES: usize = 256 * 1024;

/// Size and digest of a host artifact after `adb pull`; streamed so a large APK
/// does not have to fit in memory just to be hashed.
fn file_sha256(path: &Path) -> Result<(u64, String), RpcError> {
    let file = fs::File::open(path)
        .map_err(|e| RpcError::new(ErrorKind::Internal, format!("{}: {e}", path.display())))?;
    let mut reader = std::io::BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        bytes += read as u64;
    }
    Ok((bytes, format!("{:x}", hasher.finalize())))
}

fn truncate_utf8(mut text: String, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

impl Server {
    fn adb_state_path(&self, name: &str) -> PathBuf {
        self.home.join("adb").join(format!("{name}.port"))
    }

    pub(crate) fn read_adb_port(&self, name: &str) -> Option<u16> {
        let text = fs::read_to_string(self.adb_state_path(name)).ok()?;
        text.trim().parse().ok().filter(|port| *port != 0)
    }

    fn write_adb_port(&self, name: &str, port: u16) -> Result<(), RpcError> {
        let path = self.adb_state_path(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        fs::write(&path, format!("{port}\n"))
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
    }

    fn clear_adb_port(&self, name: &str) {
        let _ = fs::remove_file(self.adb_state_path(name));
    }

    pub(crate) fn adb_enabled(&self, name: &str) -> bool {
        load_instance(self.root_home(), name)
            .map(|record| record.config.adb.enabled)
            .unwrap_or(true)
    }

    pub(crate) fn adb_port(&self, name: &str) -> Result<u16, RpcError> {
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::NotFound, e.to_string()))?;
        if !record.config.adb.enabled {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "adb is disabled for this instance",
            ));
        }
        self.read_adb_port(name).ok_or_else(|| {
            RpcError::new(
                ErrorKind::Precondition,
                "adb is not running for this instance; start the instance first",
            )
        })
    }

    /// Start this instance's ADB server, allocating a free port the first time.
    ///
    /// A port is held only while the instance runs: stop kills the server and removes the
    /// state file. The bind check skips a port another ADB server already listens on, so two
    /// instances (or two users) cannot share one server by accident.
    pub(crate) fn start_adb(&self, name: &str) -> Result<u16, RpcError> {
        let _guard = self
            .adb_lock
            .lock()
            .map_err(|_| RpcError::new(ErrorKind::Internal, "adb port lock poisoned"))?;
        if !self.adb_enabled(name) {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "adb is disabled for this instance",
            ));
        }
        if let Some(port) = self.read_adb_port(name) {
            if self.adb_output(port, &["start-server"], None, 30).is_ok() {
                self.start_foreground_monitor(name);
                return Ok(port);
            }
            // The recorded port was taken or its server cannot start; allocate a new one.
            self.clear_adb_port(name);
        }
        for port in 5555..=5599u16 {
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
                continue;
            }
            if self.adb_output(port, &["start-server"], None, 30).is_ok() {
                self.write_adb_port(name, port)?;
                self.start_foreground_monitor(name);
                return Ok(port);
            }
        }
        Err(RpcError::new(
            ErrorKind::StartFailed,
            "no free adb port in 5555..=5599",
        ))
    }

    /// Kill this instance's ADB server and release its port.
    pub(crate) fn stop_adb(&self, name: &str) -> u16 {
        self.stop_foreground_monitor(name);
        let port = self.read_adb_port(name).unwrap_or(0);
        if port != 0 {
            let _ = self.adb_output(port, &["kill-server"], None, 15);
        }
        // A file written by the old fixed-port scheme can still have a live server.
        if let Ok(record) = load_instance(self.root_home(), name) {
            let legacy = record.config.adb.port;
            if legacy != 0 && legacy != port {
                let _ = self.adb_output(legacy, &["kill-server"], None, 15);
            }
        }
        self.clear_adb_port(name);
        port
    }

    pub(crate) fn guest_ip(&self, name: &str) -> Result<String, RpcError> {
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

    /// Run one `adb` command and keep stdout, stderr and the real exit status.
    ///
    /// `timeout` returns 124 when it kills the call; a guest command that exits 124 is
    /// indistinguishable here, so `timed_out` also means "the host timeout fired".
    fn adb_process(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
        timeout_secs: u64,
    ) -> Result<(std::process::Output, bool), RpcError> {
        // `adb shell` can block forever on an offline device; bound every call.
        let mut command = Command::new("timeout");
        command
            .arg(timeout_secs.to_string())
            .arg(&self.adb_bin)
            .arg("-P")
            .arg(port.to_string())
            .args(args);
        if let Some(serial) = serial {
            command.env("ANDROID_SERIAL", serial);
        }
        let output = command
            .output()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))?;
        let timed_out = output.status.code() == Some(124);
        Ok((output, timed_out))
    }

    pub(crate) fn adb_run(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
        timeout_secs: u64,
    ) -> Result<AdbRun, RpcError> {
        let (output, timed_out) = self.adb_process(port, args, serial, timeout_secs)?;
        let exit_code = match output.status.code() {
            Some(code) => code,
            None => {
                use std::os::unix::process::ExitStatusExt;
                128 + output.status.signal().unwrap_or(0)
            }
        };
        let (stdout, stdout_cut) = truncate_utf8(
            String::from_utf8_lossy(&output.stdout).into_owned(),
            ADB_OUTPUT_MAX_BYTES,
        );
        let (stderr, stderr_cut) = truncate_utf8(
            String::from_utf8_lossy(&output.stderr).into_owned(),
            ADB_OUTPUT_MAX_BYTES,
        );
        Ok(AdbRun {
            stdout,
            stderr,
            exit_code,
            timed_out,
            truncated: stdout_cut || stderr_cut,
        })
    }

    /// Run a command whose stdout is binary (a screenshot) and keep raw bytes.
    fn adb_bytes(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
        timeout_secs: u64,
    ) -> Result<Vec<u8>, RpcError> {
        let (output, timed_out) = self.adb_process(port, args, serial, timeout_secs)?;
        if timed_out {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!("adb {} timed out after {timeout_secs}s", args.join(" ")),
            ));
        }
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
        Ok(output.stdout)
    }

    /// Run a control command where a non-zero status is a daemon-level failure.
    pub(crate) fn adb_output(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
        timeout_secs: u64,
    ) -> Result<String, RpcError> {
        let run = self.adb_run(port, args, serial, timeout_secs)?;
        if run.exit_code != 0 {
            let detail = if run.timed_out {
                format!("timed out after {timeout_secs}s")
            } else {
                run.stderr.trim().to_owned()
            };
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!("adb {} failed: {detail}", args.join(" ")),
            ));
        }
        Ok(run.stdout.trim().to_owned())
    }

    pub(crate) fn lease_ip(&self, name: &str) -> Option<String> {
        let path = self
            .lease_dir
            .join(format!("dnsmasq.waydroid-{name}.leases"));
        let text = std::fs::read_to_string(path).ok()?;
        text.lines()
            .rev()
            .find_map(|line| line.split_whitespace().nth(2).map(str::to_owned))
    }

    pub(crate) fn adb_op(&self, name: &str, start: bool) -> Result<AdbResult, RpcError> {
        if start {
            if !self.adb_enabled(name) {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    "adb is disabled for this instance",
                ));
            }
            // A port is a property of the running guest, not of the instance file. `start`
            // marks the instance as starting before the guest boots, so the daemon's own
            // state answers for a supervisor that is already up.
            // A recorded port proves the server was allocated for a started instance; it
            // also survives a daemon restart, when the in-memory state map is empty.
            let started = self.read_adb_port(name).is_some()
                || matches!(
                    self.state(name),
                    Some(
                        bdroid_proto::InstanceState::Starting
                            | bdroid_proto::InstanceState::Running
                    )
                );
            let stopped = !started
                && matches!(
                    self.container_status(name)?.state,
                    bdroid_proto::InstanceState::Stopped | bdroid_proto::InstanceState::Broken
                );
            if stopped {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    "start the instance before starting its adb server",
                ));
            }
            let port = self.start_adb(name)?;
            return Ok(AdbResult {
                id: name.to_owned(),
                port,
                state: "started".to_owned(),
                ip: None,
                serial: None,
                output: None,
                exit_code: 0,
                stderr: None,
                timed_out: false,
                truncated: false,
            });
        }
        let port = self.stop_adb(name);
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: "stopped".to_owned(),
            ip: None,
            serial: None,
            output: None,
            exit_code: 0,
            stderr: None,
            timed_out: false,
            truncated: false,
        })
    }

    pub(crate) fn adb_connect(&self, name: &str) -> Result<AdbResult, RpcError> {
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
        let serial = format!("{ip}:5555");
        self.adb_output(port, &["start-server"], None, 30)?;
        self.adb_output(port, &["connect", &serial], None, 60)?;
        // `wait-for-device` blocks until the key is authorized, so a pending
        // "Allow debugging?" dialog looked like a 60 s failure. Poll the transport
        // instead: unauthorized is a usable answer for the caller.
        let deadline = Instant::now() + Duration::from_secs(30);
        let state = loop {
            match self.device_state(port, &serial) {
                Some("device") => break format!("connected {serial}"),
                Some("unauthorized") => {
                    break format!(
                        "connected {serial} (unauthorized: approve the ADB debugging prompt in the guest)"
                    );
                }
                _ if Instant::now() >= deadline => {
                    return Err(RpcError::new(
                        ErrorKind::StartFailed,
                        format!("adb device {serial} did not come online within 30s"),
                    ));
                }
                _ => std::thread::sleep(Duration::from_millis(500)),
            }
        };
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state,
            ip: Some(ip),
            serial: Some(serial),
            output: None,
            exit_code: 0,
            stderr: None,
            timed_out: false,
            truncated: false,
        })
    }

    /// The state adb reports for this serial, e.g. `device`, `unauthorized` or `offline`.
    fn device_state(&self, port: u16, serial: &str) -> Option<&'static str> {
        let run = self.adb_run(port, &["devices"], None, 15).ok()?;
        run.stdout.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next() == Some(serial)).then(|| match fields.next() {
                Some("device") => "device",
                Some("unauthorized") => "unauthorized",
                _ => "other",
            })
        })
    }

    pub(crate) fn adb_package(
        &self,
        name: &str,
        action: &str,
        value: &str,
    ) -> Result<AdbResult, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let args: Vec<&str> = if action == "install" {
            vec!["install", "-r", value]
        } else {
            vec!["uninstall", value]
        };
        let serial = format!("{ip}:5555");
        let run = self.adb_run(port, &args, Some(&serial), 300)?;
        // adb can exit 0 with `Failure [INSTALL_PARSE_FAILED...]` on stdout:
        // only the `Success` line proves the package operation.
        let state = if run.timed_out {
            "timed_out".to_owned()
        } else if run.exit_code != 0 || !run.stdout.contains("Success") {
            "failed".to_owned()
        } else if action == "install" {
            "installed".to_owned()
        } else {
            "uninstalled".to_owned()
        };
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state,
            ip: Some(ip),
            serial: Some(serial),
            output: Some(run.stdout),
            exit_code: run.exit_code,
            stderr: Some(run.stderr),
            timed_out: run.timed_out,
            truncated: run.truncated,
        })
    }

    pub(crate) fn adb_shell(
        &self,
        name: &str,
        args: &[String],
        timeout_secs: u64,
    ) -> Result<AdbOutput, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let mut full = vec!["shell".to_owned()];
        full.extend(args.iter().cloned());
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        let serial = format!("{ip}:5555");
        let run = self.adb_run(port, &refs, Some(&serial), timeout_secs.clamp(1, 3600))?;
        Ok(AdbOutput {
            id: name.to_owned(),
            output: run.stdout,
            exit_code: run.exit_code,
            stderr: run.stderr,
            timed_out: run.timed_out,
            truncated: run.truncated,
        })
    }

    pub(crate) fn adb_pull(&self, params: AdbPullParams) -> Result<AdbPullResult, RpcError> {
        if !Path::new(&params.local).is_absolute() {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "adb pull needs an absolute host path",
            )
            .with_hint("the daemon's working directory is not the caller's"));
        }
        let port = self.adb_port(&params.name)?;
        let ip = self.guest_ip(&params.name)?;
        let serial = format!("{ip}:5555");
        self.adb_output(
            port,
            &["pull", &params.remote, &params.local],
            Some(&serial),
            600,
        )?;
        let (bytes, sha256) = file_sha256(Path::new(&params.local))?;
        Ok(AdbPullResult {
            id: params.name,
            remote: params.remote,
            local: params.local,
            bytes,
            sha256,
        })
    }

    pub(crate) fn adb_push(&self, params: AdbPushParams) -> Result<AdbPushResult, RpcError> {
        if !Path::new(&params.local).is_absolute() {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "adb push needs an absolute host path",
            )
            .with_hint("the daemon's working directory is not the caller's"));
        }
        let port = self.adb_port(&params.name)?;
        let ip = self.guest_ip(&params.name)?;
        let serial = format!("{ip}:5555");
        let (bytes, sha256) = file_sha256(Path::new(&params.local))?;
        self.adb_output(
            port,
            &["push", &params.local, &params.remote],
            Some(&serial),
            600,
        )?;
        Ok(AdbPushResult {
            id: params.name,
            local: params.local,
            remote: params.remote,
            bytes,
            sha256,
        })
    }

    /// Dump the UI hierarchy to a host XML file through a guest temporary file.
    pub(crate) fn adb_ui_dump(&self, params: AdbUiDumpParams) -> Result<AdbUiDumpResult, RpcError> {
        if !Path::new(&params.out).is_absolute() {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "ui dump needs an absolute host path",
            )
            .with_hint("the daemon's working directory is not the caller's"));
        }
        let port = self.adb_port(&params.name)?;
        let ip = self.guest_ip(&params.name)?;
        let serial = format!("{ip}:5555");
        let guest = "/sdcard/bdroid-ui.xml";
        let run = self.adb_run(
            port,
            &["shell", "uiautomator", "dump", guest],
            Some(&serial),
            60,
        )?;
        if run.timed_out {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                "uiautomator dump timed out after 60s",
            ));
        }
        if run.exit_code != 0 {
            let detail = if run.stderr.trim().is_empty() {
                run.stdout.trim()
            } else {
                run.stderr.trim()
            };
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!("uiautomator dump failed: {detail}"),
            )
            .with_hint("the image may lack uiautomator; use `bdroid adb shell <name> uiautomator dump` to inspect it"));
        }
        self.adb_output(port, &["pull", guest, &params.out], Some(&serial), 60)?;
        let _ = self.adb_output(port, &["shell", "rm", "-f", guest], Some(&serial), 10);
        let (bytes, sha256) = file_sha256(Path::new(&params.out))?;
        if bytes == 0 {
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                "uiautomator produced an empty UI dump",
            ));
        }
        Ok(AdbUiDumpResult {
            id: params.name,
            out: params.out,
            bytes,
            sha256,
        })
    }

    /// Capture the framebuffer as PNG on the host; binary never goes through JSON.
    pub(crate) fn adb_screenshot(
        &self,
        params: AdbScreenshotParams,
    ) -> Result<AdbScreenshotResult, RpcError> {
        if !Path::new(&params.out).is_absolute() {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "screenshot needs an absolute host path",
            )
            .with_hint("the daemon's working directory is not the caller's"));
        }
        let port = self.adb_port(&params.name)?;
        let ip = self.guest_ip(&params.name)?;
        let serial = format!("{ip}:5555");
        let bytes = self.adb_bytes(port, &["exec-out", "screencap", "-p"], Some(&serial), 120)?;
        if !bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            return Err(
                RpcError::new(ErrorKind::StartFailed, "screencap did not return a PNG")
                    .with_hint("run `bdroid adb shell <name> screencap -p` to see the guest error"),
            );
        }
        fs::write(&params.out, &bytes)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        Ok(AdbScreenshotResult {
            id: params.name,
            out: params.out,
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Server;
    use crate::test_support::*;
    use bdroid_proto::{
        AdbOutput, AdbPullResult, AdbPushResult, AdbResult, AdbScreenshotResult, AdbUiDumpResult,
        Request,
    };

    #[test]
    fn adb_connect_install_uninstall_and_shell_use_the_instance_port() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let user_home = dir.path().join("user");
        let root_home = dir.path().join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(user_home.join("adb")).unwrap();
        std::fs::write(user_home.join("adb/gaming.port"), "5555").unwrap();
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
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$*\" in *devices*) echo '192.168.245.50:5555 device';; *shell*) echo shell-ok;; *\"exec-out screencap\"*) printf '\\211PNG\\r\\n\\032\\nrest';; *\"install -r /tmp/fail.apk\"*) echo 'Failure [INSTALL_FAILED_TEST]'; echo 'reason' >&2; exit 1;; *\"install -r \"*) echo Success;; *\"uninstall com.example\"*) echo Success;; *\"pull \"*) printf pulled > \"$5\";; esac\n",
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
        assert_eq!(connect.ip.as_deref(), Some("192.168.245.50"));
        assert_eq!(connect.serial.as_deref(), Some("192.168.245.50:5555"));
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
        assert_eq!(install.output.as_deref(), Some("Success\n"));
        assert_eq!(install.exit_code, 0);
        assert_eq!(install.serial.as_deref(), Some("192.168.245.50:5555"));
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
        assert_eq!(uninstall.output.as_deref(), Some("Success\n"));
        let shell = server.handle(
            &Request::new(
                5,
                "adb.shell",
                Some(serde_json::json!({"name": "gaming", "args": ["getprop", "sys.boot_completed"]})),
            ),
            &mut seen,
        );
        let shell: AdbOutput = shell.into_result().unwrap();
        assert_eq!(shell.output, "shell-ok\n");
        assert_eq!(shell.exit_code, 0);
        assert!(shell.stderr.is_empty());
        assert!(!shell.timed_out);
        assert!(!shell.truncated);

        let pushed = dir.path().join("pushed.bin");
        std::fs::write(&pushed, b"push me").unwrap();
        let push = server.handle(
            &Request::new(
                9,
                "adb.push",
                Some(serde_json::json!({
                    "name": "gaming",
                    "local": pushed.to_str().unwrap(),
                    "remote": "/sdcard/in.bin",
                })),
            ),
            &mut seen,
        );
        let push: AdbPushResult = push.into_result().unwrap();
        assert_eq!(push.bytes, 7);
        assert_eq!(
            push.sha256,
            "8d30526ca0296470305267ca7aa4a79ecc289668e9364ae8e11583a4b5ceb18a"
        );

        let dump_path = dir.path().join("ui.xml");
        let dump = server.handle(
            &Request::new(
                10,
                "adb.ui_dump",
                Some(serde_json::json!({
                    "name": "gaming",
                    "out": dump_path.to_str().unwrap(),
                })),
            ),
            &mut seen,
        );
        let dump: AdbUiDumpResult = dump.into_result().unwrap();
        assert_eq!(dump.bytes, 6);
        assert_eq!(
            dump.sha256,
            "5ca8a34eac37884841c6925cc3ce17323a6ed90543d759706c97f2582af8fb03"
        );

        let failed = server.handle(
            &Request::new(
                8,
                "adb.install",
                Some(serde_json::json!({"name": "gaming", "apk": "/tmp/fail.apk"})),
            ),
            &mut seen,
        );
        let failed: AdbResult = failed.into_result().unwrap();
        assert_eq!(failed.state, "failed");
        assert_eq!(failed.exit_code, 1);
        assert_eq!(
            failed.output.as_deref(),
            Some("Failure [INSTALL_FAILED_TEST]\n")
        );
        assert_eq!(failed.stderr.as_deref(), Some("reason\n"));
        assert!(!failed.timed_out);

        let shot_path = dir.path().join("shot.png");
        let shot = server.handle(
            &Request::new(
                6,
                "adb.screenshot",
                Some(serde_json::json!({
                    "name": "gaming",
                    "out": shot_path.to_str().unwrap(),
                })),
            ),
            &mut seen,
        );
        let shot: AdbScreenshotResult = shot.into_result().unwrap();
        assert_eq!(shot.bytes, 12);
        assert_eq!(
            shot.sha256,
            "f02a830cf03a1cf756c0461481db682bc9254a5a399f847494d33850c3ff7156"
        );
        assert_eq!(std::fs::read(&shot_path).unwrap(), b"\x89PNG\r\n\x1a\nrest");

        let pulled = dir.path().join("pulled.bin");
        let pull = server.handle(
            &Request::new(
                7,
                "adb.pull",
                Some(serde_json::json!({
                    "name": "gaming",
                    "remote": "/sdcard/out.bin",
                    "local": pulled.to_str().unwrap(),
                })),
            ),
            &mut seen,
        );
        let pull: AdbPullResult = pull.into_result().unwrap();
        assert_eq!(pull.local, pulled.to_str().unwrap());
        assert_eq!(pull.bytes, 6);
        assert_eq!(
            pull.sha256,
            "5ca8a34eac37884841c6925cc3ce17323a6ed90543d759706c97f2582af8fb03"
        );

        let text = std::fs::read_to_string(log).unwrap();
        assert!(text.contains("-P 5555 connect 192.168.245.50:5555"));
        assert!(text.contains("-P 5555 install -r /tmp/app.apk"));
        assert!(text.contains("-P 5555 uninstall com.example"));
        assert!(text.contains("-P 5555 install -r /tmp/fail.apk"));
        assert!(text.contains("-P 5555 shell getprop sys.boot_completed"));
        assert!(text.contains("-P 5555 exec-out screencap -p"));
        assert!(text.contains("-P 5555 pull /sdcard/out.bin"));
        assert!(text.contains(&format!("-P 5555 push {} /sdcard/in.bin", pushed.display())));
        assert!(text.contains("-P 5555 shell uiautomator dump /sdcard/bdroid-ui.xml"));
        assert!(text.contains("-P 5555 shell rm -f /sdcard/bdroid-ui.xml"));
    }

    #[test]
    fn a_failing_guest_command_keeps_stdout_and_returns_its_exit_code() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let user_home = dir.path().join("user");
        let root_home = dir.path().join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(user_home.join("adb")).unwrap();
        std::fs::write(user_home.join("adb/gaming.port"), "5555").unwrap();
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
            "#!/bin/sh\ncase \"$*\" in *shell*) echo stdout-bit; echo stderr-bit >&2; exit 7;; esac\nexit 0\n",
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
        let shell = server.handle(
            &Request::new(
                2,
                "adb.shell",
                Some(serde_json::json!({"name": "gaming", "args": ["false"]})),
            ),
            &mut seen,
        );
        let shell: AdbOutput = shell.into_result().unwrap();
        assert_eq!(shell.output, "stdout-bit\n");
        assert_eq!(shell.stderr, "stderr-bit\n");
        assert_eq!(shell.exit_code, 7);
        assert!(!shell.timed_out);
        assert!(!shell.truncated);
    }

    fn fake_server(dir: &std::path::Path, enabled: bool) -> Server {
        use std::os::unix::fs::PermissionsExt;
        let root_home = dir.join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.adb.enabled = enabled;
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let adb = dir.join("adb-bin");
        std::fs::write(&adb, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        Server::with_root_home(
            dir.join("user"),
            root_home,
            dir.join("run/bd.sock"),
            dir.join("run/rootd.sock"),
        )
        .with_adb_bin(adb)
    }

    #[test]
    fn a_start_allocates_a_running_port_and_stop_releases_it() {
        let dir = tempfile::tempdir().unwrap();
        let server = fake_server(dir.path(), true);
        let port = server.start_adb("gaming").unwrap();
        assert!((5555..=5599).contains(&port), "{port}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("user/adb/gaming.port"))
                .unwrap()
                .trim(),
            port.to_string()
        );
        assert_eq!(server.adb_port("gaming").unwrap(), port);
        assert_eq!(server.stop_adb("gaming"), port);
        assert!(!dir.path().join("user/adb/gaming.port").exists());
        assert!(server.adb_port("gaming").is_err());
    }

    #[test]
    fn a_taken_recorded_port_is_reallocated() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root_home = dir.path().join("root");
        let instances = root_home.join("instances/gaming");
        std::fs::create_dir_all(&instances).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        std::fs::write(
            instances.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("user/adb")).unwrap();
        std::fs::write(dir.path().join("user/adb/gaming.port"), "5555").unwrap();
        // 5555 never starts; every other port succeeds.
        let adb = dir.path().join("adb-bin");
        std::fs::write(
            &adb,
            "#!/bin/sh\ncase \"$*\" in \"-P 5555 start-server\") exit 1;; esac\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let server = Server::with_root_home(
            dir.path().join("user"),
            root_home,
            dir.path().join("run/bd.sock"),
            dir.path().join("run/rootd.sock"),
        )
        .with_adb_bin(adb);

        // Host ports are not hermetic: a live adb server (or another test) may hold 5556,
        // so assert the invariant, not one exact port.
        let port = server.start_adb("gaming").unwrap();
        assert_ne!(port, 5555);
        assert!((5555..=5599).contains(&port), "{port}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("user/adb/gaming.port"))
                .unwrap()
                .trim(),
            port.to_string()
        );
    }

    #[test]
    fn a_pending_authorization_is_reported_instead_of_waited_on() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let server = fake_server(dir.path(), true);
        // fake_server writes the default adb shim first; replace it with one that reports
        // the guest as waiting for the authorization dialog.
        let adb = dir.path().join("adb-bin");
        std::fs::write(
            &adb,
            "#!/bin/sh\ncase \"$*\" in *devices*) echo '192.168.245.50:5555 unauthorized';; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(dir.path().join("user/adb")).unwrap();
        std::fs::write(dir.path().join("user/adb/gaming.port"), "5555").unwrap();
        let leases = dir.path().join("leases");
        std::fs::create_dir_all(&leases).unwrap();
        std::fs::write(
            leases.join("dnsmasq.waydroid-gaming.leases"),
            "0 02:00:00:00:00:01 192.168.245.50 gaming *\n",
        )
        .unwrap();
        let server = server.with_lease_dir(leases);

        let result = server.adb_connect("gaming").unwrap();

        assert_eq!(result.serial.as_deref(), Some("192.168.245.50:5555"));
        assert!(result.state.contains("unauthorized"), "{}", result.state);
    }

    #[test]
    fn a_disabled_instance_has_no_adb_server() {
        let dir = tempfile::tempdir().unwrap();
        let server = fake_server(dir.path(), false);
        let error = server.start_adb("gaming").unwrap_err();
        assert!(error.message.contains("disabled"), "{error:?}");
        let error = server.adb_port("gaming").unwrap_err();
        assert!(error.message.contains("disabled"), "{error:?}");
        // The enabled check runs before any rootd call, so this works without a daemon.
        let error = server.adb_op("gaming", true).unwrap_err();
        assert!(error.message.contains("disabled"), "{error:?}");
        assert!(!dir.path().join("user/adb/gaming.port").exists());
    }
}
