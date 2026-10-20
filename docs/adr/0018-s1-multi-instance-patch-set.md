# 0018 – Multi-instance via instance-name patch set on the waydroid fork

- **Status:** accepted
- **Date:** 2026-10-20
- **Decisions:** D1 (runtime bundles and patch set), D2 (privilege model)
- **Gate:** S1b (full namespace virtualization) reopens this only if the patch
  set stops rebase-rolling onto upstream tags

## Context

S1 (../spikes/S1/README.md, harness outside repo) proved on real hardware: two patched
containers boot simultaneously, `/data` is isolated, per-instance binderfs
mounts keep binder domains separate, per-instance bridges with host-assigned
static IPs work, both render to one host Wayland compositor, cgroup2 budgets
apply, 10 start/stop cycles leak nothing. Mainline Android Ethernet DHCP is
dead under LXC, so the host must assign guest addresses (netctrl). Stock
single-instance waydroid cannot host the second tenant: singleton D-Bus names,
shared `/dev/binderfs`, single bridge, global LXC config.

## Decision

Multi-instance is a **patch set on a waydroid fork** (instance-name threading:
config, work dirs, D-Bus names, binder node suffixes, bridge subnets — the
5 commits on `spike/s1` in the fork), not namespace virtualization (S1b) and
not one-instance-with-profiles. bdroidd (P1) implements lifecycle, netctrl,
budgets and cleanup natively; it reuses the patch-set outcome (LXC config
shape, per-instance binderfs probe, static IP assignment) rather than
embedding the Python harness. `adb` over TCP with host key in
`/data/misc/adb/adb_keys` is the standard debug channel for the guest.

## Consequences

- Patch set stays small (singleton renames + path prefixes) and rebase-rolls
  onto upstream waydroid tags; every upstream change touching net/binder/init
  needs a rebase check in CI (deps lane).
- Per-instance network is host-controlled (bridge + dnsmasq + static applier
  + SNAT); the guest never runs its own DHCP client.
- Teardown ordering (session → daemons → container → bridge → binderfs) is a
  first-class bdroidd requirement; S1 leak counters (bridges, dnsmasq,
  daemons, sessions, lxcinit, binderfs, veth) become its regression test.
- cgroup budgets land in the LXC config (`lxc.cgroup2 cpu.max/memory.max`).

## Alternatives

- **S1b namespace virtualization** (one guest namespace per tenant via
  mount/ pid tricks) — more invasive, no proven gain over instance threading;
  unexplored, kept as gate.
- **v1.0 single instance + profiles** — fallback if the patch set becomes
  un-rebaseable; loses the headline feature.
- **gVisor/Firecracker per guest** — no Android mainline image story, no
  Wayland UI story; rejected by plan D1.
