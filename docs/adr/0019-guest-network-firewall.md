# 0019 – Guest network: DHCP on the bridge, host firewall integration is the product requirement

- **Status:** accepted (amended 2026-10-28: UFW on nft also needs per-bridge route in/out;
  see the host firewall notes; amended 2026-11-17: the static fallback waits for DHCP and
  installs the interface table routes, see ADR-0034)
- **Date:** 2026-10-22
- **Decisions:** D2 (privilege model), D22 (proof rules); replaces the provisional static
  address applier exported by the S1 experiment (ADR-0018)
- **Proof:** control run on the **unpatched stock stack** — its logs
  (`n1-counter-watch.txt`, `n1-control-reachability.txt`, `dhcp-pcap-summary.txt`,
  `host-dnsmasq-*.txt`, `guest-n1-*.txt`), the control report of the same run

## Context

The S1 experiment concluded "mainline Android's Ethernet DHCP is dead under LXC" and shipped a
workaround: host-assigned static addresses from `cksum(instance) % 15` plus an applier re-run every
5 s for 8 min. That conclusion became an architectural proposal (a `netctrl` component) without a
control experiment (D22 violation).

Control run on the stock stack, one instance, no patch set:

- the guest's `EthernetTracker`/`DhcpClient` work; 13 `DHCPDISCOVER` broadcasts are seen on the
  bridge; `dnsmasq` is running with a matching range;
- the host firewall's `udp dport 67 … ufw-skip-to-policy-input` **drop** counter increments in
  lockstep with the DISCOVER count; the lease file stays empty; the guest ends with no IPv4 and
  empty route tables;
- inserting two non-persistent ACCEPT rules for BOOTP on the bridge interface yields a lease, a
  `/24` address, and 0 % packet loss to the gateway, `1.1.1.1` and `8.8.8.8`;
- removing them makes the failure return in the same boot (no address, drop counter moves again).
- the same three rules on the **patch-set** install (S2.1 gate, 2026-10-22, example-gpu + driver
  <driver>, host with ufw) yield `1792690397 00:16:3e:f9:d3:03 192.168.240.112
  WayDroid-x86-64-Device` in `dnsmasq.waydroid0.leases`, guest `2: eth0 inet 192.168.240.112/24`,
  a default route via `192.168.240.1`, and `ping 1.1.1.1` 3/3 at 0 % loss:
  the S2.1 network log. So the per-instance bridge naming in the patch set is **not** a
  cause of the S1 "DHCP is dead" symptom — the missing firewall rules were, as predicted.

Mechanism: stock `waydroid-net.sh` on Debian adds `-A INPUT -i <bridge> -s <subnet> -j ACCEPT` and
the `mangle … --dport 68 -j CHECKSUM --checksum-fill` rule. On a ufw-managed host those rules are
absent, the broadcast request is classified not-local and killed by policy before reaching the
dnsmasq socket. Forwarding and masquerade were never the problem.

## Decision

The guest network is: **per-instance bridge + `dnsmasq` DHCP**, address assigned by the guest's own
DHCP client. The product's job is host integration, not guest surgery:

1. **Firewall integration is a first-class deliverable.** `rootd` installs, idempotently and
   reversibly, the rules a bridge needs on the running firewall backend — INPUT accept for BOOTP on
   the bridge interface (both directions), `mangle CHECKSUM --checksum-fill` for the DISCOVER path,
   FORWARD accept, masquerade/NAT for the subnet — for `nft`, `iptables-nft`, and detection of
   `ufw`/`firewalld` frontends (talk to the frontend where one owns the chains, so ordering is
   correct). Rules are created before `dnsmasq` starts and removed in teardown, in reverse order.
2. **Addresses come from leases, recorded in daemon state** (`leases` bookkeeping per bridge). No
   `cksum`-derived addresses, no periodic static applier. The instance record stores the lease.
3. **`bdroid doctor`** gets checks: firewall backend detected, the four rule classes present,
   `dnsmasq` running with the right range/interface, lease present, guest has an address and a
   default route. The control sequence above is the acceptance test for this ADR (`xtask integ`).
4. `netctrl` is **not** a component: the above is owned by `rootd` (privileged rule installation)
   and `bdroidd` (lease state, teardown ordering) per D2. The S1 exported applier stays an experiment
   artifact, marked as such.
5. IPv6 is out of scope for v1: Router Solicitation is subject to the same filtering; the
   behaviour is recorded by `doctor`, not promised as connectivity.

## Consequences

- The fork needs no network patch beyond per-instance bridge/subnet names (already in patch set v0).
- Guests boot to `sys.boot_completed` in ~2 min on a healthy host; network is up with it, so
  `adb connect <leased-ip>:5555` works without an applier.
- `adb` over TCP needs the host key **authorized inside the guest**: a headless guest shows no
  confirmation dialog, so instance provisioning writes the host's `~/.android/adbkey.pub` into
  `/data/misc/adb/adb_keys`. Verified as a failure mode: without the key, `adb connect
  192.168.240.112:5555` reports `unauthorized` and every `adb shell` call fails
  (the S2.1 network log); the S2.1 gate provisions it and `adb getprop` returns values.
- Readiness polls for the **default route**, not only the address: the route appears a moment
  after the lease, and a snapshot taken between the two shows an address with no route (the S2.1
  gate recorded exactly that race on its first run).
- File delivery into a guest before networking: `tar | lxc-attach -- sh -c 'tar -xf -'` is verified
  and is the documented debug channel (product: guest tools over the container, adb over TCP for
  debug).
- Teardown must remove exactly the rules it created; a host reboot must not leave residue
  (integration + cleanup script as the regression test).
- `lxc-attach` inherits the host `PATH`: guest invocations must set `PATH=/system/bin:/vendor/bin`.

## Not verified

firewalld and nftables-only hosts; ufw variants other than the one tested; IPv6 behaviour; DHCP on
per-instance bridges with two guests running (needs S2.2 / S1 acceptance); hosts with AppArmor;
AMD/Intel GPU hosts. `gl-gradient` in the NVIDIA gate suite fails by 1 LSB (upstream reference
tolerance) — re-check on a second machine. The adb-key provisioning step is verified only as a
requirement, not as product code.
