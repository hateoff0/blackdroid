// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest network setup and the per-instance network view.

use bdroid_core::InstanceName;
use bdroid_proto::InstanceNetwork;
use std::{fs, net::Ipv4Addr, path::Path, process::Command, time::Duration};

use crate::server::RootdServer;

/// How long the guest's own DHCP client gets to configure `eth0` before the
/// static fallback runs. netd drops addresses it did not add and then skips the
/// interface routes, so the fallback must wait until netd is done (ADR-0034).
const DHCP_GRACE: Duration = Duration::from_secs(15);
const DHCP_POLL: Duration = Duration::from_millis(200);

fn parse_ipv4(text: &str) -> Option<Ipv4Addr> {
    text.split_whitespace()
        .skip_while(|word| *word != "inet")
        .nth(1)
        .and_then(|word| word.split('/').next())
        .and_then(|word| word.parse().ok())
}

fn guest_ipv4(pid: u32) -> Option<Ipv4Addr> {
    let output = Command::new("timeout")
        .args([
            "2",
            "nsenter",
            "-t",
            &pid.to_string(),
            "-n",
            "--",
            "ip",
            "-4",
            "-o",
            "addr",
            "show",
            "dev",
            "eth0",
        ])
        .output()
        .ok()?;
    parse_ipv4(&String::from_utf8_lossy(&output.stdout))
}

fn guest_route(lxc: &Path, container: &str, args: &[&str]) -> bool {
    Command::new("timeout")
        .args([
            "5",
            "lxc-attach",
            "-P",
            &lxc.display().to_string(),
            "-n",
            container,
            "--clear-env",
            "--",
            "/system/bin/ip",
        ])
        .args(args)
        .status()
        .is_ok_and(|status| status.success())
}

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
            // Android's DHCP client owns `eth0`: netd deletes addresses it did
            // not add and then cannot install the default route in the
            // interface table. Give DHCP the first say (ADR-0034).
            let deadline = std::time::Instant::now() + DHCP_GRACE;
            while std::time::Instant::now() < deadline {
                if let Some(ip) = guest_ipv4(pid) {
                    self.log("network.dhcp", &format!("name={name} guest={ip}"));
                    return Ok(());
                }
                std::thread::sleep(DHCP_POLL);
            }
            let subnet = std::net::Ipv4Addr::new(octets[0], octets[1], octets[2], 0);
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
                    "replace",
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
            // Android policy routing ignores `main`, so the guest also needs
            // the connected and default routes in its interface table.
            let connected = guest_route(
                &lxc,
                &container,
                &[
                    "route",
                    "replace",
                    &format!("{subnet}/24"),
                    "dev",
                    "eth0",
                    "table",
                    "eth0",
                ],
            );
            let default = guest_route(
                &lxc,
                &container,
                &[
                    "route",
                    "replace",
                    "default",
                    "via",
                    &gateway.to_string(),
                    "dev",
                    "eth0",
                    "table",
                    "eth0",
                ],
            );
            self.log(
                "network.static",
                &format!(
                    "guest={guest_ip} gateway={gateway} add={:?} route={:?} \
                     connected={connected} default={default}",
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

#[cfg(test)]
mod tests {
    use super::parse_ipv4;
    use std::net::Ipv4Addr;

    #[test]
    fn parses_the_inet_line_of_ip_output() {
        let output = "2: eth0    inet 192.168.242.105/24 brd 192.168.242.255 scope global eth0\n";
        assert_eq!(parse_ipv4(output), Some(Ipv4Addr::new(192, 168, 242, 105)));
        assert_eq!(parse_ipv4("2: eth0    inet6 fe80::1/64 scope link\n"), None);
        assert_eq!(parse_ipv4(""), None);
    }
}
