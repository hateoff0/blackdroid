// SPDX-License-Identifier: GPL-3.0-or-later
//! Firewall backend selection, per-bridge rule specs and the published rule status.
//!
//! Execution stays in rootd: this module only describes the plan. UFW keeps its rules in
//! nft tables while `waydroid-net.sh` writes iptables-legacy NAT; without the per-bridge
//! accepts the guest gets DHCP but every DNS query dies (browser: ERR_NAME_NOT_RESOLVED).
//! Hosts without UFW get direct `INPUT`/`FORWARD` rules instead of a warning-and-skip.

use std::fmt;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::error::CoreError;

pub const INPUT_CHAIN: &str = "ufw-before-input";
pub const FORWARD_CHAIN: &str = "ufw-before-forward";
pub const FIREWALL_STATUS_SCHEMA_VERSION: u32 = 1;

/// Frontends tried when UFW is active; the first one that can list its before-input chain
/// also sees the UFW rules during packet traversal.
pub const UFW_PROGRAMS: [&str; 3] = ["iptables", "iptables-nft", "iptables-legacy"];
/// `waydroid-net.sh` prefers legacy, so direct rules follow it when it is present.
pub const DIRECT_PROGRAMS: [&str; 2] = ["iptables-legacy", "iptables"];

/// Maximum size of `/run/bdroid/firewall.json`; it is world-readable and parsed by `doctor`.
const MAX_STATUS_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Ufw,
    Direct,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ufw => "ufw",
            Self::Direct => "direct",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    NoFrontend,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFrontend => write!(
                f,
                "no usable iptables frontend: install iptables (or iptables-legacy) and make sure it can list INPUT"
            ),
        }
    }
}

impl std::error::Error for PlanError {}

/// The chains and frontend selected for one platform. `program` is also used for the
/// mangle checksum rule so both filter and mangle state live in the same netfilter view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub backend: Backend,
    pub program: String,
    pub input_chain: String,
    pub forward_chain: String,
}

impl Plan {
    pub fn ufw(program: impl Into<String>) -> Self {
        Self {
            backend: Backend::Ufw,
            program: program.into(),
            input_chain: INPUT_CHAIN.to_owned(),
            forward_chain: FORWARD_CHAIN.to_owned(),
        }
    }

    pub fn direct(program: impl Into<String>) -> Self {
        Self {
            backend: Backend::Direct,
            program: program.into(),
            input_chain: "INPUT".to_owned(),
            forward_chain: "FORWARD".to_owned(),
        }
    }

    /// Rebuild the plan a running instance was started with, from the published status.
    pub fn from_status(status: &FirewallStatus) -> Self {
        Self {
            backend: status.backend,
            program: status.program.clone(),
            input_chain: status.input_chain.clone(),
            forward_chain: status.forward_chain.clone(),
        }
    }
}

/// Select UFW's before chains when the host runs UFW and a frontend can see them; otherwise
/// use direct `INPUT`/`FORWARD` rules, preferring the legacy frontend.
///
/// `lists(program, chain)` is the only outside boundary: rootd passes a `-S` probe, tests
/// pass a closure.
pub fn firewall_plan<F>(ufw_active: bool, mut lists: F) -> Result<Plan, PlanError>
where
    F: FnMut(&str, &str) -> bool,
{
    if ufw_active
        && let Some(program) = UFW_PROGRAMS
            .iter()
            .copied()
            .find(|program| lists(program, INPUT_CHAIN))
    {
        return Ok(Plan::ufw(program));
    }
    DIRECT_PROGRAMS
        .iter()
        .copied()
        .find(|program| lists(program, "INPUT"))
        .map(Plan::direct)
        .ok_or(PlanError::NoFrontend)
}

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

/// One bridge's verified rule groups, as published for unprivileged `doctor`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BridgeStatus {
    pub instance: String,
    pub bridge: String,
    pub input: bool,
    pub forward: bool,
    pub mangle: bool,
}

impl BridgeStatus {
    pub fn complete(&self) -> bool {
        self.input && self.forward && self.mangle
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FirewallStatus {
    pub schema_version: u32,
    pub backend: Backend,
    pub program: String,
    pub input_chain: String,
    pub forward_chain: String,
    pub bridges: Vec<BridgeStatus>,
}

impl FirewallStatus {
    pub fn new(plan: &Plan) -> Self {
        Self {
            schema_version: FIREWALL_STATUS_SCHEMA_VERSION,
            backend: plan.backend,
            program: plan.program.clone(),
            input_chain: plan.input_chain.clone(),
            forward_chain: plan.forward_chain.clone(),
            bridges: Vec::new(),
        }
    }

    pub fn record(&mut self, status: BridgeStatus) {
        self.bridges.retain(|bridge| bridge.bridge != status.bridge);
        self.bridges.push(status);
        self.bridges.sort_by(|a, b| a.bridge.cmp(&b.bridge));
    }

    pub fn remove(&mut self, bridge: &str) {
        self.bridges.retain(|entry| entry.bridge != bridge);
    }

    pub fn for_instance(&self, instance: &str) -> Option<&BridgeStatus> {
        self.bridges.iter().find(|entry| entry.instance == instance)
    }
}

/// A missing status file means "no bridge rules have been installed yet", not an error.
pub fn load_firewall_status(path: &Path) -> Result<Option<FirewallStatus>, CoreError> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if meta.len() > MAX_STATUS_BYTES {
        return Err(CoreError::Config(format!(
            "firewall status {} is larger than {MAX_STATUS_BYTES} bytes",
            path.display()
        )));
    }
    let text = fs::read_to_string(path)?;
    // Read the version before the full shape: an older schema may not match today's fields,
    // and the useful error names the schema, not a missing field.
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| CoreError::Json(e.to_string()))?;
    match value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    {
        Some(version) if version == u64::from(FIREWALL_STATUS_SCHEMA_VERSION) => {}
        Some(version) => {
            return Err(CoreError::Config(format!(
                "firewall status schema_version {version} is not {FIREWALL_STATUS_SCHEMA_VERSION}"
            )));
        }
        None => {
            return Err(CoreError::Config(
                "firewall status has no numeric schema_version".to_owned(),
            ));
        }
    }
    let status: FirewallStatus =
        serde_json::from_value(value).map_err(|e| CoreError::Json(e.to_string()))?;
    Ok(Some(status))
}

/// Publish rules for unprivileged `doctor`. The file is world-readable because rootd owns it
/// and the checks must run without netfilter access.
pub fn save_firewall_status(path: &Path, status: &FirewallStatus) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(status).map_err(|e| CoreError::Json(e.to_string()))?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_probe<'a>(seen: &'a [(&'a str, &'a str)]) -> impl FnMut(&str, &str) -> bool + 'a {
        move |program, chain| seen.contains(&(program, chain))
    }

    #[test]
    fn rule_specs_name_the_bridge_and_ports() {
        let input = input_rules("waydroid-gaming");
        assert_eq!(input.len(), 4);
        assert_eq!(input[0][1], "waydroid-gaming");
        assert!(input[2].contains(&"53".to_owned()));
        assert_eq!(forward_rules("waydroid-gaming").len(), 2);
        assert!(mangle_rule("waydroid-gaming").contains(&"CHECKSUM".to_owned()));
    }

    #[test]
    fn an_active_ufw_with_a_visible_chain_wins() {
        let program = "iptables";
        let plan = firewall_plan(true, make_probe(&[(program, INPUT_CHAIN)])).unwrap();
        assert_eq!(plan.backend, Backend::Ufw);
        assert_eq!(plan.program, program);
        assert_eq!(plan.input_chain, INPUT_CHAIN);
        assert_eq!(plan.forward_chain, FORWARD_CHAIN);
    }

    #[test]
    fn an_active_ufw_without_its_chain_falls_back_to_direct() {
        let program = "iptables-legacy";
        let plan = firewall_plan(true, make_probe(&[(program, "INPUT")])).unwrap();
        assert_eq!(plan.backend, Backend::Direct);
        assert_eq!(plan.program, program);
        assert_eq!(plan.input_chain, "INPUT");
        assert_eq!(plan.forward_chain, "FORWARD");
    }

    #[test]
    fn direct_mode_prefers_the_legacy_frontend() {
        let plan = firewall_plan(
            false,
            make_probe(&[("iptables-legacy", "INPUT"), ("iptables", "INPUT")]),
        )
        .unwrap();
        assert_eq!(plan.program, "iptables-legacy");

        let plan = firewall_plan(false, make_probe(&[("iptables", "INPUT")])).unwrap();
        assert_eq!(plan.program, "iptables");
    }

    #[test]
    fn no_usable_frontend_is_an_error() {
        assert_eq!(
            firewall_plan(false, |_, _| false),
            Err(PlanError::NoFrontend)
        );
    }

    #[test]
    fn status_roundtrips_and_replaces_a_bridge_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("firewall.json");
        assert_eq!(load_firewall_status(&path).unwrap(), None);
        let plan = Plan::ufw("iptables");
        let mut status = FirewallStatus::new(&plan);
        status.record(BridgeStatus {
            instance: "gaming".to_owned(),
            bridge: "waydroid-gaming".to_owned(),
            input: true,
            forward: false,
            mangle: true,
        });
        save_firewall_status(&path, &status).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        let loaded = load_firewall_status(&path).unwrap().unwrap();
        assert_eq!(loaded, status);
        assert!(!loaded.for_instance("gaming").unwrap().complete());

        status.record(BridgeStatus {
            instance: "gaming".to_owned(),
            bridge: "waydroid-gaming".to_owned(),
            input: true,
            forward: true,
            mangle: true,
        });
        assert_eq!(status.bridges.len(), 1);
        assert!(status.for_instance("gaming").unwrap().complete());
        status.remove("waydroid-gaming");
        assert!(status.bridges.is_empty());
    }

    #[test]
    fn status_refuses_another_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("firewall.json");
        fs::write(&path, r#"{"schema_version":99}"#).unwrap();
        let error = load_firewall_status(&path).unwrap_err();
        assert!(error.to_string().contains("schema_version 99"));
    }
}
