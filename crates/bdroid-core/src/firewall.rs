// SPDX-License-Identifier: GPL-3.0-or-later
//! ufw/nft rule specs for one guest bridge. Execution stays in rootd.
//!
//! ufw keeps its rules in nft tables; `waydroid-net.sh` writes iptables-legacy NAT.
//! Without these per-bridge accepts the guest gets DHCP but every DNS query dies
//! (browser: ERR_NAME_NOT_RESOLVED). Recipe from `bdh instance rules`.

pub const INPUT_CHAIN: &str = "ufw-before-input";
pub const FORWARD_CHAIN: &str = "ufw-before-forward";

pub fn input_rules(iface: &str) -> Vec<Vec<String>> {
    [
        vec![
            "-i", iface, "-p", "udp", "--sport", "68", "--dport", "67", "-j", "ACCEPT",
        ],
        vec![
            "-i", iface, "-p", "udp", "--sport", "67", "--dport", "68", "-j", "ACCEPT",
        ],
        vec!["-i", iface, "-p", "udp", "--dport", "53", "-j", "ACCEPT"],
        vec!["-i", iface, "-p", "tcp", "--dport", "53", "-j", "ACCEPT"],
    ]
    .into_iter()
    .map(|spec| spec.into_iter().map(str::to_owned).collect())
    .collect()
}

pub fn forward_rules(iface: &str) -> Vec<Vec<String>> {
    [
        vec!["-i", iface, "-j", "ACCEPT"],
        vec!["-o", iface, "-j", "ACCEPT"],
    ]
    .into_iter()
    .map(|spec| spec.into_iter().map(str::to_owned).collect())
    .collect()
}

pub fn mangle_rule(iface: &str) -> Vec<String> {
    [
        "-o",
        iface,
        "-p",
        "udp",
        "--dport",
        "68",
        "-j",
        "CHECKSUM",
        "--checksum-fill",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::{forward_rules, input_rules, mangle_rule};

    #[test]
    fn rule_specs_name_the_bridge_and_ports() {
        let input = input_rules("waydroid-gaming");
        assert_eq!(input.len(), 4);
        assert_eq!(input[0][1], "waydroid-gaming");
        assert!(input[2].contains(&"53".to_owned()));
        assert_eq!(forward_rules("waydroid-gaming").len(), 2);
        assert!(mangle_rule("waydroid-gaming").contains(&"CHECKSUM".to_owned()));
    }
}
