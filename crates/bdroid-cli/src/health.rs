// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid health`: read-only session health for one instance.

use bdroid_client::Client;
use bdroid_core::health::{self, Health};
use bdroid_core::{InstanceName, ROOT_HOME, load_instance, waydroid_lease_file};
use bdroid_proto::InstanceState;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const ADB_TIMEOUT_SECS: u64 = 5;

pub(crate) fn run(
    socket: &Path,
    name: &str,
    json: bool,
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

    let health = Health {
        session_running: session.is_some(),
        container_running: running,
        has_ip: ip.is_some(),
        boot_completed: status.boot_completed,
        composer_alive,
        composer_stale,
        adb_running,
    };

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": name.as_str(),
                "healthy": health.is_healthy(),
                "session_running": health.session_running,
                "container_running": health.container_running,
                "composer_alive": health.composer_alive,
                "composer_stale": health.composer_stale,
                "boot_completed": health.boot_completed,
                "has_ip": health.has_ip,
                "ip": ip,
                "adb_running": health.adb_running,
                "failures": health.failures(),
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
        if !health.is_healthy() {
            println!();
            for failure in health.failures() {
                println!("- {failure}");
            }
        }
    }

    Ok(if health.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[derive(Clone, Copy)]
enum Proc {
    Session,
    Composer,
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
