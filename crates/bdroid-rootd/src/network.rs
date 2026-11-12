// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest network setup and the per-instance network view.

use bdroid_core::InstanceName;
use bdroid_proto::InstanceNetwork;
use std::fs;
use std::process::Command;

use crate::server::RootdServer;

impl RootdServer {
    fn configure_guest_ip(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let lxc = bdroid_core::runtime_instance_dir(&self.home, name).join("lxc");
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

    pub(crate) fn network(&self, name: &str) -> Result<InstanceNetwork, bdroid_core::CoreError> {
        let name = InstanceName::new(name)?;
        bdroid_core::load_instance(&self.home, name.as_str())?;
        let _ = self.configure_guest_ip(name.as_str());
        let lxc = bdroid_core::runtime_instance_dir(&self.home, name.as_str()).join("lxc");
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
}
