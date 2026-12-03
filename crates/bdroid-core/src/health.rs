// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only session health for `bdroid health`.
//!
//! The failure this catches: the guest's graphics composer HAL dies and is
//! respawned after the session started. Every process still looks alive, the
//! guest has an IP and boot completed, but the session's binder connection is
//! stale: no window appears and app launches fail with "Sending reply failed".
//! A plain "running" check would call that healthy.

/// `/proc/PID/stat` start times are in `USER_HZ`, fixed at 100 by the kernel ABI.
const USER_HZ: u64 = 100;
/// Composer starts a few seconds after the session on a normal boot. A minute
/// is far above that delay and far below a real respawn.
pub const STALE_AFTER_SECS: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub session_running: bool,
    pub container_running: bool,
    pub has_ip: bool,
    pub boot_completed: bool,
    pub composer_alive: bool,
    /// The composer is alive but started after the session, so the session's
    /// binder connection points at a dead instance.
    pub composer_stale: bool,
    /// `None` when ADB is disabled for this instance, so it is not a fault.
    pub adb_running: Option<bool>,
}

impl Health {
    /// Is the game playable? Every applicable signal is required.
    pub fn is_healthy(&self) -> bool {
        self.session_running
            && self.container_running
            && self.has_ip
            && self.boot_completed
            && self.composer_alive
            && !self.composer_stale
            && self.adb_running != Some(false)
    }

    /// One line per missing signal, in the order a user should read them.
    pub fn failures(&self) -> Vec<&'static str> {
        let mut failures = Vec::new();
        if !self.session_running {
            failures.push("session not running");
        }
        if !self.container_running {
            failures.push("container not running");
        }
        if !self.composer_alive {
            failures.push("composer HAL dead (crash-chain risk)");
        }
        if self.composer_stale {
            failures.push(
                "composer restarted after the session — stale binder connection \
                 (no window appears, app launch says 'Sending reply failed')",
            );
        }
        if !self.boot_completed {
            failures.push("Android boot did not complete");
        }
        if !self.has_ip {
            failures.push("no IP assigned");
        }
        if self.adb_running == Some(false) {
            failures.push("ADB is not responding");
        }
        failures
    }
}

/// Whether argv belongs to this instance's Waydroid session process:
/// `waydroid.py -n NAME session start`.
pub fn session_args(args: &[String], name: &str) -> bool {
    let Some(at) = args.iter().position(|arg| arg.ends_with("waydroid.py")) else {
        return false;
    };
    matches!(
        args.get(at + 1..at + 5),
        Some([flag, instance, action, verb])
            if flag == "-n" && instance == name && action == "session" && verb == "start"
    )
}

/// Whether argv[0] is Android's graphics composer HAL.
pub fn composer_args(args: &[String]) -> bool {
    args.first()
        .is_some_and(|arg| arg.starts_with("/vendor/bin/hw/android.hardware.graphics.composer"))
}

/// Whether argv is a dnsmasq serving this instance's bridge.
///
/// The bridge name is the contract: dnsmasq is started with
/// `--interface=waydroid-<name>`, so `gaming` cannot match `gaming-2`.
pub fn dnsmasq_args(args: &[String], name: &str) -> bool {
    let program = args.first().and_then(|arg| arg.rsplit('/').next());
    program == Some("dnsmasq")
        && args
            .iter()
            .any(|arg| arg == &format!("--interface=waydroid-{name}"))
}

/// Whether a `/proc/PID/cgroup` file names this instance's LXC payload.
///
/// The container name is `waydroid-<instance>`, so an exact suffix match keeps
/// `gaming` from matching `gaming-2`.
pub fn cgroup_is_instance(cgroup: &str, name: &str) -> bool {
    let suffix = format!("/lxc.payload.waydroid-{name}");
    cgroup.lines().any(|line| {
        line.rsplit_once(':')
            .map(|(_, path)| path.trim())
            .is_some_and(|path| {
                path == suffix
                    || path
                        .strip_prefix(&suffix)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
    })
}

/// Field 22 of `/proc/PID/stat`: the process start time in clock ticks.
///
/// The comm field is parenthesised and may contain spaces, so parse from the
/// last `)`.
pub fn start_ticks(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// Did the composer start more than [`STALE_AFTER_SECS`] after the session?
pub fn composer_is_stale(session_ticks: u64, composer_ticks: u64) -> bool {
    composer_ticks.saturating_sub(session_ticks) > STALE_AFTER_SECS * USER_HZ
}

/// The guest IP from a dnsmasq lease file, or `None` when the last lease is
/// expired or malformed.
///
/// `now_secs` is passed in so the parser stays testable. Expiry `0` means the
/// lease never expires.
pub fn lease_ip(text: &str, now_secs: u64) -> Option<String> {
    text.lines().rev().find_map(|line| {
        let mut fields = line.split_whitespace();
        let expiry: u64 = fields.next()?.parse().ok()?;
        fields.next()?;
        let ip: std::net::Ipv4Addr = fields.next()?.parse().ok()?;
        (expiry == 0 || expiry > now_secs).then(|| ip.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health() -> Health {
        Health {
            session_running: true,
            container_running: true,
            has_ip: true,
            boot_completed: true,
            composer_alive: true,
            composer_stale: false,
            adb_running: Some(true),
        }
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn a_healthy_session_needs_every_signal() {
        assert!(health().is_healthy());
        assert!(health().failures().is_empty());
    }

    #[test]
    fn each_missing_signal_is_named() {
        type Break = fn(&mut Health);
        let cases: [(Break, &str); 6] = [
            (|h| h.session_running = false, "session not running"),
            (|h| h.container_running = false, "container not running"),
            (
                |h| h.composer_alive = false,
                "composer HAL dead (crash-chain risk)",
            ),
            (
                |h| h.boot_completed = false,
                "Android boot did not complete",
            ),
            (|h| h.has_ip = false, "no IP assigned"),
            (|h| h.adb_running = Some(false), "ADB is not responding"),
        ];
        for (break_signal, expected) in cases {
            let mut health = health();
            break_signal(&mut health);
            assert!(!health.is_healthy());
            assert_eq!(health.failures(), vec![expected]);
        }
    }

    #[test]
    fn a_stale_composer_is_degraded_even_when_alive() {
        let mut health = health();
        health.composer_stale = true;
        assert!(!health.is_healthy());
        assert!(health.failures()[0].contains("stale binder connection"));
    }

    #[test]
    fn disabled_adb_is_not_a_failure() {
        let mut health = health();
        health.adb_running = None;
        assert!(health.is_healthy());
        assert!(health.failures().is_empty());
    }

    #[test]
    fn session_argv_matches_the_exact_instance() {
        let argv = args(&[
            "/usr/bin/python3",
            "/var/lib/bdroid/runtimes/x/waydroid/waydroid.py",
            "-n",
            "shell1",
            "session",
            "start",
        ]);
        assert!(session_args(&argv, "shell1"));
        assert!(!session_args(&argv, "shell"));
        assert!(!session_args(&argv, "shell1-2"));
    }

    #[test]
    fn a_container_or_shell_line_is_not_a_session() {
        assert!(!session_args(
            &args(&[
                "python3",
                "waydroid.py",
                "-n",
                "shell1",
                "container",
                "start"
            ]),
            "shell1"
        ));
        assert!(!session_args(
            &args(&["bash", "-c", "waydroid.py -n shell1 session start",]),
            "shell1"
        ));
    }

    #[test]
    fn composer_argv_uses_the_binary_not_a_mention() {
        assert!(composer_args(&args(&[
            "/vendor/bin/hw/android.hardware.graphics.composer@2.1-service",
            "--desktop_file_hint=Waydroid.desktop",
        ])));
        assert!(!composer_args(&args(&[
            "bash",
            "-c",
            "grep android.hardware.graphics.composer",
        ])));
    }

    #[test]
    fn dnsmasq_argv_matches_only_its_bridge() {
        let argv = args(&[
            "dnsmasq",
            "--pid-file=/run/waydroid-lxc-waydroid-shell1/dnsmasq.pid",
            "--interface=waydroid-shell1",
            "--dhcp-leasefile=/var/lib/misc/dnsmasq.waydroid-shell1.leases",
        ]);
        assert!(dnsmasq_args(&argv, "shell1"));
        assert!(!dnsmasq_args(&argv, "shell"));
        assert!(!dnsmasq_args(
            &args(&["bash", "-c", "grep --interface=waydroid-shell1"]),
            "shell1"
        ));
    }

    #[test]
    fn cgroup_match_is_per_instance() {
        assert!(cgroup_is_instance(
            "0::/lxc.payload.waydroid-shell1\n",
            "shell1"
        ));
        assert!(cgroup_is_instance(
            "1:name=systemd:/lxc.payload.waydroid-shell1/init.scope\n",
            "shell1"
        ));
        assert!(!cgroup_is_instance(
            "0::/lxc.payload.waydroid-shell1-2\n",
            "shell1"
        ));
        assert!(!cgroup_is_instance(
            "0::/lxc.payload/waydroid-shell\n",
            "shell1"
        ));
        assert!(!cgroup_is_instance("0::/user.slice\n", "shell1"));
    }

    #[test]
    fn start_time_parses_after_a_parenthesised_comm() {
        let stat = "4242 (Render Thread (x)) S 1 4242 4242 0 -1 4194304 100 0 0 0 10 20 0 0 20 0 1 0 123456 0 0";
        assert_eq!(start_ticks(stat), Some(123456));
        assert_eq!(start_ticks("not a stat line"), None);
    }

    #[test]
    fn stale_needs_more_than_a_minute() {
        let session = 1_000_000;
        assert!(!composer_is_stale(session, session));
        assert!(!composer_is_stale(
            session,
            session + STALE_AFTER_SECS * USER_HZ
        ));
        assert!(composer_is_stale(
            session,
            session + STALE_AFTER_SECS * USER_HZ + 1
        ));
        // A composer from before the session is not stale (clock wrap or reuse).
        assert!(!composer_is_stale(session, session - 500));
    }

    #[test]
    fn lease_ip_takes_the_last_live_lease() {
        let text = "\
1796215000 02:16:3e:cf:d7:5b 192.168.242.50 WayDroid-x86-64-Device 01:02:16:3e:cf:d7:5b\n\
1796215155 02:16:3e:cf:d7:5b 192.168.242.105 WayDroid-x86-64-Device 01:02:16:3e:cf:d7:5b\n";
        assert_eq!(
            lease_ip(text, 1_796_215_000).as_deref(),
            Some("192.168.242.105")
        );
    }

    #[test]
    fn expired_or_broken_leases_have_no_ip() {
        let expired = "1796215000 02:16:3e:cf:d7:5b 192.168.242.50 host 01:02:16:3e:cf:d7:5b\n";
        assert_eq!(lease_ip(expired, 1_796_216_000), None);
        assert_eq!(lease_ip("", 0), None);
        assert_eq!(lease_ip("garbage\n", 0), None);
        let infinite = "0 02:16:3e:cf:d7:5b 192.168.242.50 host 01:02:16:3e:cf:d7:5b\n";
        assert_eq!(
            lease_ip(infinite, u64::MAX).as_deref(),
            Some("192.168.242.50")
        );
    }
}
