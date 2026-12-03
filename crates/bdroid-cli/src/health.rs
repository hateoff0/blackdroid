// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid health`: session health for one instance. Read-only unless `--repair`
//! re-adds rootd's missing per-bridge firewall rules.

use bdroid_client::Client;
use bdroid_core::health::{self, Health};
use bdroid_core::{
    InstanceName, ROOT_HOME, firewall_status_path, load_firewall_status, load_instance,
    waydroid_lease_file,
};
use bdroid_proto::InstanceState;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const ADB_TIMEOUT_SECS: u64 = 5;
/// Five repeats mean AudioFlinger never published; one or two are normal at boot.
const AUDIO_MARKER: &str = "AudioFlinger not published";
const AUDIO_WEDGE_LINES: usize = 5;
const AUDIO_LOGCAT_LINES: &str = "500";
const AUDIO_TIMEOUT_SECS: u64 = 10;

pub(crate) fn run(
    socket: &Path,
    name: &str,
    json: bool,
    repair: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let name = InstanceName::new(name).map_err(|e| crate::refused(e.to_string()))?;
    let mut client = Client::connect(socket)?;
    let status = client.instance_status(name.as_str())?;
    let adb_enabled = load_instance(Path::new(ROOT_HOME), name.as_str())
        .map(|record| record.config.adb.enabled)
        .unwrap_or(true);
    let running = status.state == InstanceState::Running;

    let session = proc_start(name.as_str(), Proc::Session);
    let composer = proc_start(name.as_str(), Proc::Composer);
    let composer_alive = composer.is_some();
    let composer_stale = match (session, composer) {
        (Some(session), Some(composer)) => health::composer_is_stale(session, composer),
        _ => false,
    };

    let mut ip = status.adb_ip.clone();
    if ip.is_none() && running {
        ip = fs::read_to_string(waydroid_lease_file(name.as_str()))
            .ok()
            .and_then(|text| health::lease_ip(&text, now_secs()));
    }
    let adb_running = adb_enabled.then(|| adb_ok(&mut client, name.as_str()));
    let audio = match adb_running {
        Some(true) => audio_state(&mut client, name.as_str()),
        _ => Audio::Unknown,
    };

    let health = Health {
        session_running: session.is_some(),
        container_running: running,
        has_ip: ip.is_some(),
        boot_completed: status.boot_completed,
        composer_alive,
        composer_stale,
        adb_running,
    };

    let bridge = format!("waydroid-{}", name.as_str());
    let rootd_socket = std::env::var("BDROID_ROOTD_SOCKET")
        .unwrap_or_else(|_| "/run/bdroid/rootd.sock".to_owned());
    let firewall_path = Path::new(&rootd_socket).parent().map(firewall_status_path);
    let firewall = firewall_path
        .as_deref()
        .map(|path| firewall_state(path, name.as_str()))
        .unwrap_or_else(|| Firewall::Unreadable(format!("{rootd_socket} has no parent directory")));
    let mut network = Network {
        bridge_up: Path::new("/sys/class/net").join(&bridge).exists(),
        bridge,
        dnsmasq: proc_start(name.as_str(), Proc::Dnsmasq).is_some(),
        firewall,
    };
    if repair {
        match repair_gate(running, &network) {
            RepairGate::Refused(reason) => return Err(crate::refused(reason)),
            RepairGate::Nothing => {}
            RepairGate::Allowed => {
                client
                    .repair_network(name.as_str())
                    .map_err(|e| crate::refused(format!("network repair failed: {e}")))?;
                if let Some(path) = firewall_path {
                    network.firewall = firewall_state(&path, name.as_str());
                }
            }
        }
    }
    let mut failures: Vec<String> = health
        .failures()
        .into_iter()
        .map(str::to_owned)
        .chain(network_issues(&network, running))
        .collect();
    if let Audio::Wedged { lines } = audio {
        failures.push(format!(
            "audio stack is wedged ({lines} \"{AUDIO_MARKER}\" lines); restart the instance"
        ));
    }
    let healthy = health.is_healthy() && failures.is_empty();

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": name.as_str(),
                "healthy": healthy,
                "session_running": health.session_running,
                "container_running": health.container_running,
                "composer_alive": health.composer_alive,
                "composer_stale": health.composer_stale,
                "boot_completed": health.boot_completed,
                "has_ip": health.has_ip,
                "ip": ip,
                "adb_running": health.adb_running,
                "audio": match audio {
                    Audio::Ok { lines } => json!({"state": "ok", "not_published": lines}),
                    Audio::Wedged { lines } => json!({"state": "wedged", "not_published": lines}),
                    Audio::Unknown => json!({"state": "unknown"}),
                },
                "network": {
                    "bridge": &network.bridge,
                    "bridge_up": network.bridge_up,
                    "dnsmasq_running": network.dnsmasq,
                    "firewall": firewall_label(&network.firewall),
                },
                "failures": failures,
            }))?
        );
    } else {
        println!("instance:  {}", name.as_str());
        println!(
            "session:   {}",
            if health.session_running { "up" } else { "down" }
        );
        println!(
            "container: {}",
            if health.container_running {
                "running"
            } else {
                "not running"
            }
        );
        println!(
            "composer:  {}",
            match (health.composer_alive, health.composer_stale) {
                (false, _) => "dead",
                (true, true) => "up, restarted after the session (stale binder)",
                (true, false) => "up",
            }
        );
        println!(
            "boot:      {}",
            if health.boot_completed {
                "completed"
            } else {
                "not completed"
            }
        );
        println!("ip:        {}", ip.as_deref().unwrap_or("none"));
        println!(
            "adb:       {}",
            match health.adb_running {
                Some(true) => "ok",
                Some(false) => "not responding",
                None => "disabled",
            }
        );
        println!("audio:     {}", audio_line(audio));
        println!("network:   {}", network_line(&network, running));
        if !healthy {
            println!();
            for failure in &failures {
                println!("- {failure}");
            }
        }
    }

    Ok(if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// AudioFlinger publishes once at boot. One or two waits are normal; repeated
/// waits mean the HAL is wedged and every audio-using app blocks behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Audio {
    Ok { lines: usize },
    Wedged { lines: usize },
    Unknown,
}

fn audio_not_published(logcat: &str) -> usize {
    logcat
        .lines()
        .filter(|line| line.contains(AUDIO_MARKER))
        .count()
}

fn audio_state(client: &mut Client, name: &str) -> Audio {
    let args = vec![
        "logcat".to_owned(),
        "-d".to_owned(),
        "-b".to_owned(),
        "main".to_owned(),
        "-b".to_owned(),
        "system".to_owned(),
        "-t".to_owned(),
        AUDIO_LOGCAT_LINES.to_owned(),
    ];
    match client.adb_shell_with_timeout(name, args, AUDIO_TIMEOUT_SECS) {
        Ok(output) if !output.timed_out && output.exit_code == 0 => {
            audio_verdict(audio_not_published(&output.output), output.truncated)
        }
        _ => Audio::Unknown,
    }
}

fn audio_verdict(lines: usize, truncated: bool) -> Audio {
    if lines >= AUDIO_WEDGE_LINES {
        Audio::Wedged { lines }
    } else if truncated {
        // The newest lines may be missing; do not claim the stack is healthy.
        Audio::Unknown
    } else {
        Audio::Ok { lines }
    }
}

fn audio_line(audio: Audio) -> String {
    match audio {
        Audio::Ok { .. } => "ok".to_owned(),
        Audio::Wedged { lines } => {
            format!("wedged ({lines} \"{AUDIO_MARKER}\" lines; restart the instance)")
        }
        Audio::Unknown => "not checked (ADB unavailable)".to_owned(),
    }
}

/// Whether `--repair` may touch the firewall. Only the layer rootd owns is
/// repairable; a missing bridge or dnsmasq needs a real instance start.
#[derive(Debug, PartialEq, Eq)]
enum RepairGate {
    Allowed,
    Nothing,
    Refused(&'static str),
}

fn repair_gate(running: bool, network: &Network) -> RepairGate {
    if !running {
        return RepairGate::Refused("the instance is not running");
    }
    if !network.bridge_up {
        return RepairGate::Refused("the network bridge is down; start the instance");
    }
    if !network.dnsmasq {
        return RepairGate::Refused("dnsmasq is not running; start the instance");
    }
    match network.firewall {
        Firewall::Complete => RepairGate::Nothing,
        _ => RepairGate::Allowed,
    }
}

#[derive(Clone, Copy)]
enum Proc {
    Session,
    Composer,
    Dnsmasq,
}

/// Host-side network state for one instance, all read without root.
struct Network {
    bridge: String,
    bridge_up: bool,
    dnsmasq: bool,
    firewall: Firewall,
}

/// The per-bridge rules rootd published for this instance.
enum Firewall {
    Complete,
    Incomplete { missing: Vec<&'static str> },
    Missing,
    Unpublished,
    Unreadable(String),
}

fn firewall_state(path: &Path, name: &str) -> Firewall {
    match load_firewall_status(path) {
        Err(error) => Firewall::Unreadable(format!("{}: {error}", path.display())),
        Ok(None) => Firewall::Unpublished,
        Ok(Some(status)) => match status.for_instance(name) {
            Some(entry) if entry.complete() => Firewall::Complete,
            Some(entry) => {
                let mut missing = Vec::new();
                if !entry.input {
                    missing.push("input");
                }
                if !entry.forward {
                    missing.push("forward");
                }
                if !entry.mangle {
                    missing.push("mangle");
                }
                Firewall::Incomplete { missing }
            }
            None => Firewall::Missing,
        },
    }
}

/// What to fix. A stopped instance is expected to lack the bridge and dnsmasq, so it is
/// judged only on the signals `Health` already carries.
fn network_issues(network: &Network, running: bool) -> Vec<String> {
    if !running {
        return Vec::new();
    }
    let mut issues = Vec::new();
    if !network.bridge_up {
        issues.push(format!("network bridge {} is missing", network.bridge));
    }
    if !network.dnsmasq {
        issues.push(format!(
            "dnsmasq is not running for {} (DHCP and DNS are unavailable)",
            network.bridge
        ));
    }
    match &network.firewall {
        Firewall::Complete => {}
        Firewall::Incomplete { missing } => issues.push(format!(
            "firewall rules are missing {} (DNS 53 and DHCP 67 may be blocked)",
            missing.join(", ")
        )),
        Firewall::Missing => issues.push(
            "firewall has no rules for this instance (DNS 53 and DHCP 67 may be blocked)"
                .to_owned(),
        ),
        Firewall::Unpublished => {
            issues.push("no firewall status is published; restart bdroid-rootd".to_owned());
        }
        Firewall::Unreadable(error) => {
            issues.push(format!("firewall status is unreadable: {error}"));
        }
    }
    issues
}

fn firewall_label(firewall: &Firewall) -> String {
    match firewall {
        Firewall::Complete => "complete".to_owned(),
        Firewall::Incomplete { missing } => format!("incomplete ({})", missing.join(", ")),
        Firewall::Missing => "missing for this instance".to_owned(),
        Firewall::Unpublished => "not published".to_owned(),
        Firewall::Unreadable(_) => "unreadable".to_owned(),
    }
}

fn network_line(network: &Network, running: bool) -> String {
    if !running {
        return "not checked (container not running)".to_owned();
    }
    format!(
        "bridge {}, dnsmasq {}, firewall {}",
        if network.bridge_up { "up" } else { "down" },
        if network.dnsmasq { "up" } else { "down" },
        firewall_label(&network.firewall)
    )
}

/// Newest start time in clock ticks of a process belonging to this instance.
fn proc_start(name: &str, want: Proc) -> Option<u64> {
    let mut newest = None;
    for entry in fs::read_dir("/proc").ok()? {
        let Ok(entry) = entry else {
            continue;
        };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let args: Vec<String> = raw
            .split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        let matched = match want {
            Proc::Session => health::session_args(&args, name),
            Proc::Composer => {
                health::composer_args(&args)
                    && fs::read_to_string(format!("/proc/{pid}/cgroup"))
                        .is_ok_and(|cgroup| health::cgroup_is_instance(&cgroup, name))
            }
            Proc::Dnsmasq => health::dnsmasq_args(&args, name),
        };
        if !matched {
            continue;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        if let Some(ticks) = health::start_ticks(&stat) {
            newest = Some(newest.map_or(ticks, |newest: u64| newest.max(ticks)));
        }
    }
    newest
}

fn adb_ok(client: &mut Client, name: &str) -> bool {
    let args = vec!["echo".to_owned(), "health".to_owned()];
    match client.adb_shell_with_timeout(name, args, ADB_TIMEOUT_SECS) {
        Ok(output) => {
            !output.timed_out && output.exit_code == 0 && output.output.trim() == "health"
        }
        Err(_) => false,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network() -> Network {
        Network {
            bridge: "waydroid-gaming".to_owned(),
            bridge_up: true,
            dnsmasq: true,
            firewall: Firewall::Complete,
        }
    }

    #[test]
    fn a_complete_network_has_no_issues() {
        assert!(network_issues(&network(), true).is_empty());
        assert_eq!(
            network_line(&network(), true),
            "bridge up, dnsmasq up, firewall complete"
        );
    }

    #[test]
    fn an_incomplete_firewall_names_the_missing_rule() {
        let mut network = network();
        network.firewall = Firewall::Incomplete {
            missing: vec!["input"],
        };
        assert_eq!(
            network_issues(&network, true),
            vec!["firewall rules are missing input (DNS 53 and DHCP 67 may be blocked)"]
        );
        assert_eq!(
            network_line(&network, true),
            "bridge up, dnsmasq up, firewall incomplete (input)"
        );
    }

    #[test]
    fn a_stopped_guest_is_not_judged_on_network() {
        let network = Network {
            bridge_up: false,
            dnsmasq: false,
            firewall: Firewall::Missing,
            ..network()
        };
        assert!(network_issues(&network, false).is_empty());
        assert_eq!(
            network_line(&network, false),
            "not checked (container not running)"
        );
    }

    #[test]
    fn four_audio_waits_are_normal_and_five_are_a_wedge() {
        let line = "12-03 08:00:00.000  1086 20805 W AudioSystem: AudioFlinger not published, waiting...\n";
        assert_eq!(audio_not_published(&line.repeat(4)), 4);
        assert_eq!(audio_not_published(&line.repeat(5)), 5);
        assert_eq!(audio_not_published("I ActivityManager: all is well"), 0);
        assert_eq!(audio_not_published(""), 0);
        assert_eq!(audio_verdict(4, false), Audio::Ok { lines: 4 });
        assert_eq!(audio_verdict(5, false), Audio::Wedged { lines: 5 });
        assert_eq!(audio_verdict(5, true), Audio::Wedged { lines: 5 });
        assert_eq!(audio_verdict(0, true), Audio::Unknown);
    }

    #[test]
    fn repair_only_touches_a_running_bridge_with_a_firewall_gap() {
        assert_eq!(
            repair_gate(false, &network()),
            RepairGate::Refused("the instance is not running")
        );
        let mut down = network();
        down.bridge_up = false;
        assert_eq!(
            repair_gate(true, &down),
            RepairGate::Refused("the network bridge is down; start the instance")
        );
        let mut no_dns = network();
        no_dns.dnsmasq = false;
        assert_eq!(
            repair_gate(true, &no_dns),
            RepairGate::Refused("dnsmasq is not running; start the instance")
        );
        assert_eq!(repair_gate(true, &network()), RepairGate::Nothing);
        let mut missing = network();
        missing.firewall = Firewall::Incomplete {
            missing: vec!["input"],
        };
        assert_eq!(repair_gate(true, &missing), RepairGate::Allowed);
    }
}
