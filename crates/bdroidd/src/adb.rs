// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance ADB port, guest IP and adb command execution.

use bdroid_core::load_instance;
use bdroid_proto::{AdbOutput, AdbResult, ErrorKind, RpcError};
use std::process::Command;

use crate::server::Server;

impl Server {
    pub(crate) fn adb_port(&self, name: &str) -> Result<u16, RpcError> {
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

    pub(crate) fn adb_output(
        &self,
        port: u16,
        args: &[&str],
        serial: Option<&str>,
        timeout_secs: u64,
    ) -> Result<String, RpcError> {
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
        if !output.status.success() {
            let detail = if output.status.code() == Some(124) {
                format!("timed out after {timeout_secs}s")
            } else {
                String::from_utf8_lossy(&output.stderr).trim().to_owned()
            };
            return Err(RpcError::new(
                ErrorKind::StartFailed,
                format!("adb {} failed: {detail}", args.join(" ")),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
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
        let port = self.adb_port(name)?;
        let action = if start { "start-server" } else { "kill-server" };
        self.adb_output(port, &[action], None, 30)?;
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: if start { "started" } else { "stopped" }.to_owned(),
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
        self.adb_output(port, &["start-server"], None, 30)?;
        self.adb_output(port, &["connect", &format!("{ip}:5555")], None, 60)?;
        self.adb_output(port, &["wait-for-device"], Some(&format!("{ip}:5555")), 60)?;
        Ok(AdbResult {
            id: name.to_owned(),
            port,
            state: format!("connected {ip}:5555"),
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
        self.adb_output(port, &args, Some(&serial), 300)?;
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

    pub(crate) fn adb_shell(&self, name: &str, args: &[String]) -> Result<AdbOutput, RpcError> {
        let port = self.adb_port(name)?;
        let ip = self.guest_ip(name)?;
        let mut full = vec!["shell".to_owned()];
        full.extend(args.iter().cloned());
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        let serial = format!("{ip}:5555");
        let output = self.adb_output(port, &refs, Some(&serial), 60)?;
        Ok(AdbOutput {
            id: name.to_owned(),
            output,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Server;
    use crate::test_support::*;
    use bdroid_proto::{AdbOutput, AdbResult, Request};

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
}
