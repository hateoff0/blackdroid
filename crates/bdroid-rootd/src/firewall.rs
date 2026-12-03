// SPDX-License-Identifier: GPL-3.0-or-later
//! Firewall backend detection, per-bridge rule installation and the published status file.
//!
//! rootd is the only writer. The status file lives next to the socket and is world-readable
//! so unprivileged `doctor` can verify coverage without netfilter access.

use bdroid_core::{BridgeStatus, CoreError, FirewallStatus, Plan, PlanError};
use std::path::PathBuf;
use std::process::Command;

use crate::config::DEFAULT_SOCKET;
use crate::server::RootdServer;

/// Detect the host firewall without changing it. UFW wins when its before chains are visible
/// through a frontend; otherwise direct `INPUT`/`FORWARD` rules are used.
pub(crate) fn detect() -> Result<Plan, PlanError> {
    let ufw = Command::new("systemctl")
        .args(["is-active", "ufw"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "active")
        .unwrap_or(false);
    bdroid_core::firewall_plan(ufw, lists_chain)
}

fn lists_chain(program: &str, chain: &str) -> bool {
    Command::new(program)
        .args(["-S", chain])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn run(program: &str, args: &[String]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn rule_args(table: Option<&str>, verb: &str, chain: &str, spec: &[String]) -> Vec<String> {
    let mut args = Vec::with_capacity(spec.len() + 6);
    if let Some(table) = table {
        args.push("-t".to_owned());
        args.push(table.to_owned());
    }
    args.push(verb.to_owned());
    args.push(chain.to_owned());
    args.extend(spec.iter().cloned());
    args
}

/// Add or remove one rule idempotently. Removing drains duplicates left by older rootd runs.
fn sync(
    plan: &Plan,
    table: Option<&str>,
    chain: &str,
    spec: &[String],
    insert: bool,
    add: bool,
) -> bool {
    if !add {
        for _ in 0..8 {
            if !run(&plan.program, &rule_args(table, "-C", chain, spec)) {
                return true;
            }
            if !run(&plan.program, &rule_args(table, "-D", chain, spec)) {
                return false;
            }
        }
        return true;
    }
    if run(&plan.program, &rule_args(table, "-C", chain, spec)) {
        return true;
    }
    run(
        &plan.program,
        &rule_args(table, if insert { "-I" } else { "-A" }, chain, spec),
    )
}

impl RootdServer {
    fn detected_plan(&self) -> Result<Plan, PlanError> {
        #[cfg(test)]
        if let Some(plan) = &self.firewall_override {
            return Ok(plan.clone());
        }
        detect()
    }

    fn firewall_status_path(&self) -> PathBuf {
        match self.socket.parent() {
            Some(parent) => bdroid_core::firewall_status_path(parent),
            None => PathBuf::from(DEFAULT_SOCKET).with_file_name("firewall.json"),
        }
    }

    /// Serialize load-modify-save of the shared status file: rootd serves connections in
    /// parallel, so two concurrent starts could otherwise drop each other's bridge entry.
    fn firewall_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        match self.firewall_lock.lock() {
            Ok(guard) => guard,
            // The file is the durable state; a panic left nothing in memory to distrust.
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn recorded_plan(&self, bridge: &str) -> Option<Plan> {
        let status = bdroid_core::load_firewall_status(&self.firewall_status_path())
            .ok()
            .flatten()?;
        status
            .bridges
            .iter()
            .any(|entry| entry.bridge == bridge)
            .then(|| Plan::from_status(&status))
    }

    fn publish(&self, plan: &Plan, entry: BridgeStatus) -> Result<(), CoreError> {
        let _guard = self.firewall_guard();
        let path = self.firewall_status_path();
        // The file is derived state. A corrupt or older-schema copy must not block a start:
        // replace it from the rules this run just installed.
        let mut status = match bdroid_core::load_firewall_status(&path) {
            Ok(Some(status)) => status,
            Ok(None) => FirewallStatus::new(plan),
            Err(error) => {
                self.log(
                    "firewall.status",
                    &format!("replacing {}: {error}", path.display()),
                );
                FirewallStatus::new(plan)
            }
        };
        if status.backend != plan.backend
            || status.program != plan.program
            || status.input_chain != plan.input_chain
            || status.forward_chain != plan.forward_chain
        {
            status = FirewallStatus::new(plan);
        }
        status.record(entry);
        bdroid_core::save_firewall_status(&path, &status)
    }

    fn forget(&self, bridge: &str) {
        let _guard = self.firewall_guard();
        let path = self.firewall_status_path();
        let Ok(Some(mut status)) = bdroid_core::load_firewall_status(&path) else {
            return;
        };
        status.remove(bridge);
        if let Err(error) = bdroid_core::save_firewall_status(&path, &status) {
            self.log("firewall.status", &error.to_string());
        }
    }

    /// Install or remove one bridge's rule set. Start fails when detection or any rule fails;
    /// stop and delete remove best-effort so a broken host can still be cleaned up.
    pub(crate) fn bridge_rules(&self, name: &str, add: bool) -> Result<(), CoreError> {
        let Some(bridge) = bdroid_core::instance_bridge(&self.home, name) else {
            self.log("firewall.no_bridge", name);
            if add {
                return Err(CoreError::Config(format!(
                    "instance {name} has no bridge in its LXC config"
                )));
            }
            return Ok(());
        };
        let plan = match if add {
            self.detected_plan()
        } else {
            self.recorded_plan(&bridge)
                .ok_or(PlanError::NoFrontend)
                .or_else(|_| self.detected_plan())
        } {
            Ok(plan) => plan,
            Err(error) => {
                if add {
                    return Err(CoreError::Config(format!(
                        "cannot install firewall rules for {bridge}: {error}"
                    )));
                }
                self.log("firewall.skip", &format!("{bridge} ({error})"));
                return Ok(());
            }
        };
        let mut input = true;
        let mut forward = true;
        for spec in &bdroid_core::input_rules(&bridge) {
            input &= sync(&plan, None, &plan.input_chain, spec, true, add);
        }
        for spec in &bdroid_core::forward_rules(&bridge) {
            forward &= sync(&plan, None, &plan.forward_chain, spec, true, add);
        }
        let mangle = sync(
            &plan,
            Some("mangle"),
            "POSTROUTING",
            &bdroid_core::mangle_rule(&bridge),
            false,
            add,
        );
        let complete = input && forward && mangle;
        self.log(
            if add {
                "firewall.add"
            } else {
                "firewall.remove"
            },
            &format!(
                "{bridge} backend={} program={} ok={complete}",
                plan.backend.as_str(),
                plan.program
            ),
        );
        if add {
            self.publish(
                &plan,
                BridgeStatus {
                    instance: name.to_owned(),
                    bridge,
                    input,
                    forward,
                    mangle,
                },
            )?;
            if !complete {
                return Err(CoreError::Config(format!(
                    "firewall rules for {name} are incomplete; fix the host firewall and run bdroid start {name} again"
                )));
            }
        } else if complete {
            self.forget(&bridge);
        }
        Ok(())
    }

    /// Re-add only the per-bridge rules rootd owns. `bridge_rules` checks each
    /// rule before inserting, so a repeated repair cannot duplicate rules, and
    /// foreign tables are never read or changed.
    pub(crate) fn repair_network(&self, name: &str) -> Result<(), CoreError> {
        let name = bdroid_core::InstanceName::new(name)?;
        self.bridge_rules(name.as_str(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::rule_args;
    use crate::server::RootdServer;
    use bdroid_core::{Backend, BridgeStatus, Plan};

    #[test]
    fn table_flag_precedes_the_verb() {
        let spec = vec!["--dport".to_owned(), "68".to_owned()];
        assert_eq!(
            rule_args(None, "-C", "INPUT", &spec),
            ["-C", "INPUT", "--dport", "68"]
        );
        assert_eq!(
            rule_args(Some("mangle"), "-A", "POSTROUTING", &spec),
            ["-t", "mangle", "-A", "POSTROUTING", "--dport", "68"]
        );
    }

    #[test]
    fn publish_replaces_a_corrupt_status_file() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("run/rootd.sock");
        let server = RootdServer::with_runtime(dir.path().join("home"), socket, Vec::new(), None);
        let path = dir.path().join("run/firewall.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        server
            .publish(
                &Plan::direct("iptables"),
                BridgeStatus {
                    instance: "gaming".to_owned(),
                    bridge: "waydroid-gaming".to_owned(),
                    input: true,
                    forward: true,
                    mangle: true,
                },
            )
            .unwrap();
        let status = bdroid_core::load_firewall_status(&path).unwrap().unwrap();
        assert_eq!(status.backend, Backend::Direct);
        assert!(status.for_instance("gaming").unwrap().complete());
    }

    #[test]
    fn concurrent_publishes_keep_every_bridge() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("run/rootd.sock");
        let server = RootdServer::with_runtime(dir.path().join("home"), socket, Vec::new(), None);
        let plan = Plan::direct("iptables");
        std::thread::scope(|scope| {
            for index in 0..16 {
                let server = server.clone();
                let plan = plan.clone();
                scope.spawn(move || {
                    server
                        .publish(
                            &plan,
                            BridgeStatus {
                                instance: format!("guest{index}"),
                                bridge: format!("waydroid-guest{index}"),
                                input: true,
                                forward: true,
                                mangle: true,
                            },
                        )
                        .unwrap();
                });
            }
        });
        let status = bdroid_core::load_firewall_status(&dir.path().join("run/firewall.json"))
            .unwrap()
            .unwrap();
        assert_eq!(status.bridges.len(), 16);
    }

    #[test]
    fn repair_adds_missing_rules_and_publishes_a_complete_status() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let config = home.join("gaming/lxc/waydroid-gaming/config");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, "lxc.net.0.link = waydroid-gaming\n").unwrap();
        let log = dir.path().join("iptables.log");
        let script = dir.path().join("iptables");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \" $* \" in *\" -C \"*) exit 1 ;; esac\nexit 0\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let server = RootdServer::new(home, dir.path().join("run/rootd.sock"), Vec::new())
            .with_firewall(Plan::direct(script.display().to_string()));

        server.repair_network("gaming").unwrap();

        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("-I INPUT"), "{calls}");
        assert!(calls.contains("-I FORWARD"), "{calls}");
        assert!(calls.contains("-t mangle -A POSTROUTING"), "{calls}");
        let status = bdroid_core::load_firewall_status(&dir.path().join("run/firewall.json"))
            .unwrap()
            .unwrap();
        assert!(status.for_instance("gaming").unwrap().complete());
    }
}
