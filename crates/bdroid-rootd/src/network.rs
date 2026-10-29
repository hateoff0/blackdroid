// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest network setup and the per-instance network view.

use bdroid_core::{InstanceName, instance_dir};
use bdroid_proto::InstanceNetwork;
use std::fs;
use std::process::Command;

use crate::server::RootdServer;

/// ufw keeps its rules in nft tables; waydroid-net.sh writes iptables-legacy NAT.
/// Without these per-bridge accepts the guest gets DHCP but every DNS query dies
/// (browser: ERR_NAME_NOT_RESOLVED). Recipe from `bdh instance rules`.
const INPUT_CHAIN: &str = "ufw-before-input";
const FORWARD_CHAIN: &str = "ufw-before-forward";

impl RootdServer {
    fn bridge_of(&self, name: &str) -> Option<String> {
        let config = instance_dir(&self.home, name)
            .join("lxc")
            .join(format!("waydroid-{name}"))
            .join("config");
        let text = fs::read_to_string(config).ok()?;
        text.lines()
            .find_map(|line| line.trim().strip_prefix("lxc.net.0.link = "))
            .map(|bridge| bridge.trim().to_owned())
            .filter(|bridge| !bridge.is_empty())
    }

    fn iptables(&self, args: &[&str]) -> bool {
        Command::new("iptables")
            .args(args)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn sync_rule(&self, chain: &str, spec: &[&str], insert: bool, add: bool) -> bool {
        let mut check = vec!["-C", chain];
        check.extend_from_slice(spec);
        if !add {
            for _ in 0..8 {
                if !self.iptables(&check) {
                    return true;
                }
                let mut args = vec!["-D", chain];
                args.extend_from_slice(spec);
                if !self.iptables(&args) {
                    return false;
                }
            }
            return true;
        }
        if self.iptables(&check) {
            return true;
        }
        let mut args = vec![if insert { "-I" } else { "-A" }, chain];
        args.extend_from_slice(spec);
        self.iptables(&args)
    }

    fn sync_mangle_rule(&self, spec: &[&str], add: bool) -> bool {
        let mut check = vec!["-t", "mangle", "-C", "POSTROUTING"];
        check.extend_from_slice(spec);
        if !add {
            for _ in 0..8 {
                if !self.iptables(&check) {
                    return true;
                }
                let mut args = vec!["-t", "mangle", "-D", "POSTROUTING"];
                args.extend_from_slice(spec);
                if !self.iptables(&args) {
                    return false;
                }
            }
            return true;
        }
        if self.iptables(&check) {
            return true;
        }
        let mut args = vec!["-t", "mangle", "-A", "POSTROUTING"];
        args.extend_from_slice(spec);
        self.iptables(&args)
    }

    pub(crate) fn bridge_rules(&self, name: &str, add: bool) {
        let Some(bridge) = self.bridge_of(name) else {
            self.log("firewall.no_bridge", name);
            return;
        };
        if !self.iptables(&["-S", INPUT_CHAIN]) {
            self.log("firewall.skip", &format!("{bridge} (no ufw chain)"));
            return;
        }
        let iface = bridge.as_str();
        let input = [
            vec![
                "-i", iface, "-p", "udp", "--sport", "68", "--dport", "67", "-j", "ACCEPT",
            ],
            vec![
                "-i", iface, "-p", "udp", "--sport", "67", "--dport", "68", "-j", "ACCEPT",
            ],
            vec!["-i", iface, "-p", "udp", "--dport", "53", "-j", "ACCEPT"],
            vec!["-i", iface, "-p", "tcp", "--dport", "53", "-j", "ACCEPT"],
        ];
        let forward = [
            vec!["-i", iface, "-j", "ACCEPT"],
            vec!["-o", iface, "-j", "ACCEPT"],
        ];
        let mangle = [
            "-o",
            iface,
            "-p",
            "udp",
            "--dport",
            "68",
            "-j",
            "CHECKSUM",
            "--checksum-fill",
        ];
        let mut failed = 0;
        for spec in &input {
            if !self.sync_rule(INPUT_CHAIN, spec, true, add) {
                failed += 1;
            }
        }
        for spec in &forward {
            if !self.sync_rule(FORWARD_CHAIN, spec, true, add) {
                failed += 1;
            }
        }
        if !self.sync_mangle_rule(&mangle, add) {
            failed += 1;
        }
        self.log(
            if add {
                "firewall.add"
            } else {
                "firewall.remove"
            },
            &format!("{bridge} failed={failed}"),
        );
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

    pub(crate) fn network(&self, name: &str) -> Result<InstanceNetwork, bdroid_core::CoreError> {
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
}
