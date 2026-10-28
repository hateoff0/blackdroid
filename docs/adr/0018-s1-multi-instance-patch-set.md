# 0018 – Multi-instance via an instance-name patch set on the waydroid fork

- **Status:** accepted, amended 2026-10-23 (v2 re-exported: 15 patches, octet allocator; the network
  decision stays **reopened**, see "Not verified")
- **Date:** 2026-10-20 · **Amended:** 2026-10-23
- **Decisions:** D1 (runtime bundles and patch set), D2 (privilege model), D22 (proof rules)
- **Gate:** S1b (full namespace virtualization) reopens this only if the patch set stops
  rebase-rolling onto upstream tags. The product runtime/version policy is now ADR-0020.

> **Artifact note (2026-10-28):** the in-product `runtime/patches/` copies are removed;
> the current 27-patch set and its provenance live in `../blackdroid-harness/patches/current/`.
> Paths in the table below are historical experiment paths, not repository contents.

## Context

S1 (the pre-integration experiment and its report live outside this repo) ran on real hardware with
**Android 13** guests (LineageOS 20). Verified there: two patched containers boot simultaneously,
`/data` is isolated, per-instance binderfs mountpoints keep binder domains apart, cgroup2 budgets
apply, both guests render to one host Wayland compositor, 10 start/stop cycles with stable leak
counters. Stock single-instance waydroid cannot host a second tenant: singleton D-Bus names, shared
`/dev/binderfs`, one bridge, one global LXC config.

The sharpest finding was not in the plan: **one shared `/dev/binderfs` is unusable for
multi-instance** — allocating a node remounts a new superblock and hides the other instances'
nodes. Every instance gets its own binderfs mountpoint; stock single-instance behaviour is
unaffected.

## Decision

Multi-instance is a **patch set on a waydroid fork** (instance-name threading: config, work dirs,
D-Bus names, binder node names, bridge/subnet, LXC paths), not namespace virtualization (S1b) and
not one-instance-with-profiles.

The patch set is a repository artifact, not a branch in a scratch worktree:

| Set | Base | Size | Verified |
|---|---|---|---|
| `runtime/patches/s1/` | waydroid `1.6.3` | 13 commits, 10 files, +154/−52 | `git apply --check` and `git am --3way` on the clean tag: green |
| `runtime/patches/s1-on-wdn/` (v0) | waydroid `a33a5c0` + WDN's own `patches/waydroid` set | 16 commits, 11 files, +162/−53 | superseded: base not rebuildable (F-042) |
| `runtime/patches/s1-on-wdn-v1/` | `a33a5c0` + a WDN patch that is not shipped, local commit that no longer exists | 12 patches, 11 files, +139/−53 | superseded: gate fails 5 of 12 (F-053) |
| **`runtime/patches/s1-on-wdn-v2/`** | waydroid `a33a5c0` + WDN rc10's shipped `patches/waydroid/0001-nvidia-integration.patch`, committed as the precondition | 15 patches, 14 files, +201/−81, tip `7092702` | root-free gates green: `"$BDROID_TOOLS_DIR/evidence/S1/patchset-gate.sh"` 15 of 15, `"$BDROID_TOOLS_DIR/spikes/S2/s2-invariants.sh"` `INVARIANTS PASS`, net-octet self-check 9/9 (F-063, F-064); regenerate with `"$BDROID_TOOLS_DIR/evidence/S1/export-patchset.sh"` |

v2 carries three defect fixes found by reading the experiment tree (F-045, F-046; machine-checked
by the invariants gate): the lxc state probe follows `defaults["lxc"]/<container_name>` instead of the
literal `waydroid`; `bugreport` archives the selected instance, not the default one; nft tables are
named per bridge (`lxc-$vnic`) so a second guest's start no longer flushes the first one's NAT/forward
rules and one guest's stop no longer deletes the other's. v2 also drops the host-side static-IP applier
(ADR-0019: the cause was the host firewall, control experiment F-008) and the instance-aware venus
socket, whose target file exists only in the private merged S2 tree (F-043) — venus moves to S2 scope.
**Runtime behaviour of these fixes is not verified**: that is the S2.2 root run plus the S1 cycle gate.
The octet for the per-instance bridge subnet is no longer derived from the name: v2 allocates it once,
persists it in the instance's LXC config dir and frees it on `waydroid remove`, capped at 15 named
instances (F-063 — the `cksum(name) % 15` hash collided, dnsmasq binds its gateway with
`--bind-interfaces`, and the comment claiming a collision guard described code that never existed).
The runtime consequence for two live guests is an S2.2 measurement, not an established fact.

Role split stays as D2 defines it: **`rootd` performs the privileged operations** (bridge and netns
creation, mounts, binderfs node allocation, cgroup writes, container start) on validated specs;
**`bdroidd` owns the lifecycle API, instance state — including guest address allocation — and
teardown ordering**. The patch set stays mechanical (names, paths, prefixes); it never implements
policy. `adb` over TCP, with the host key in `/data/misc/adb/adb_keys`, is the guest debug channel.

## Consequences

Experiment v0 behaviour vs product shape — where v0 is allowed to be ugly and where it is not:

| Area | Experiment v0 (as exported) | Product requirement |
|---|---|---|
| D-Bus policy | per-instance `<allow own="id.waydro.Container-$n"/>` files written and reloaded at runtime | one static policy with `own_prefix="org.blackdroid.Container"`; never edit policy at runtime |
| Instance config | `sed` on generated waydroid text/config files | templated generation from instance state; no text surgery on upstream files |
| Images | copied per instance | shared read-only image store + per-instance overlay |
| Network | host assigns a static guest address; bridge octet from a persisted per-instance allocation (`data/scripts/waydroid-net-octet.sh`, cap 15, freed on `waydroid remove`) | guest address allocation lives in `bdroidd` daemon state, never in a name hash; **network design deferred to T-S1.1** |
| Teardown | none in stock; the experiment tooling ships `cleanup.sh` (dry-run by default) | teardown ordering (session → daemons → container → bridge → binderfs) is a first-class `bdroidd` requirement, with the leak counters as its regression test |
| Leak proof | counters printed, 10 cycles, one `adb connect` | counters **compared with a recorded baseline**, ≥ 20 cycles, ≥ 5 adb reconnects, boot time logged, second instance untouched while one stops |

Upstream drift: every upstream change touching net/binder/init needs a rebase check in CI (deps
lane), because the patch set is the compatibility surface.

## Not verified / follow-ups (D22: a cause needs a control experiment)

- **Guest network.** The experiment claim "mainline Ethernet DHCP is dead under LXC, so the host must
  assign addresses" is **falsified in the form stated**: the control run on the unpatched stock
  stack sees DHCP DISCOVER frames on the bridge, dnsmasq running with a matching `--dhcp-range`,
  and the guest ending with no address, no route and no lease. So the guest's Ethernet stack is
  present; the exchange fails somewhere (host firewall counters, mangle/`CHECKSUM` rule, bridge
  bring-up order, dnsmasq socket, or a fork edit). T-S1.1 decides; **until it names the cause, the
  static applier is a workaround and netctrl must not enter the architecture.**
- **AppArmor** profile handling is untested (the development host runs no AppArmor/SELinux), and
  only one host OS/kernel has been used. Reports of "SELinux blocked `lxc-attach`" from an experiment
  session do not apply to that host.
- **"Stopping one instance leaves the other running"** was asserted in the plan's criteria but not
  measured by the S1 experiment tooling.
- **NVIDIA (D18) is out of scope here.** The S2 experiment merged two forks by hand; S2.0 (stock stack,
  one instance, GPU really renders) must pass before any patch-set-on-NVIDIA claim is made.
- **Per-instance NVIDIA setup is product scope, not a fork patch.** Upstream `waydroid-nvidia-setup`
  writes the GPU props and `lxc.config_nodes` for the *default* container path only, so a named
  instance is not served by it and needs a product-side mechanism (D18's open branch; the ADR waits
  on the S2.2 measurement of F-023). The venus renderer is **one shared socket started with
  `--multi-clients`** (F-067), so the per-instance question there is guest-side identity and the
  one-per-user props file, not the socket path. Neither item may be smuggled into this patch set.
- Cycle evidence: 10 cycles, no baseline diffing, no loop/overlay-mount, cgroup-directory, nft-rule
  or netns counters. The current criteria demand them.

## Alternatives

- **S1b namespace virtualization** (per-tenant mount/pid namespace tricks) — more invasive, no
  proven gain over instance threading; kept as the gate.
- **v1.0 single instance + profiles** — fallback if the patch set becomes un-rebaseable; loses the
  headline feature.
- **gVisor/Firecracker per guest** — no Android mainline image story, no Wayland UI story; rejected
  by D1.
