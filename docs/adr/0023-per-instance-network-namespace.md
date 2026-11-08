# 0023 – Per-instance network namespace is feasible but deferred

- **Status:** proposed (spike complete 2026-11-08; not adopted for v1)
- **Date:** 2026-11-08
- **Decisions:** D12 (data layout), D18 (GPU modes), D22 (proof rules)
- **Gate:** an ADB-over-namespace design plus a reviewed rootd veth/NAT policy, or the day
  the host-visible `/24` budget (not RAM or VRAM) becomes the instance limit

## Context

Each named instance currently takes one host-visible `/24` for its bridge and spends an
octet from a 4350-subnet pool (`192.168.241..255`, `10.213.*`, `10.16..31.*`). The pool
already makes the count hardware-bound, but it still puts every instance's subnet in the
host routing table, and ADB addresses are guest IPs from that pool.

A timeboxed spike put two real guests in separate network namespaces, each with its own
bridge, dnsmasq and nft rules, and reused `192.168.241.0/24` in both. Both booted, both
reached the internet, and the host held no address in that subnet. The measurements and
the manual procedure live with the harness experiment record; this ADR keeps the decision.

## Decision

Do not adopt network namespaces in v1. Keep the host-checked `/24` pool as the default and
the fallback. Treat namespaces as a validated candidate behind an opt-in
`[waydroid] network_namespace` key, to be designed as its own phase together with ADB
addressing and rootd's veth/NAT policy.

The spike fixed the shape of that phase:

- every LXC command (`status`, boot check, start, stop, attach) must run inside the
  instance namespace; the LXC command socket is an abstract Unix socket and is invisible
  from the host;
- ADB needs an explicit path into the namespace (an ns-local server, a proxy, or a
  per-instance host address); the guest IP is not routable from the host;
- the octet state must be per namespace or bypassed, because the allocator's host check is
  namespace-local and would otherwise hand out a different subnet in each namespace;
- dnsmasq must be given a resolver reachable inside the namespace; the host's
  `127.0.0.53` is the namespace's own loopback and does not answer;
- rootd creates the veth and the host NAT/forward rules, which widens its allowlist and
  requires a security review.

## Consequences

- No runtime or product change now; existing instances and bundles keep their `/24` and
  guest IP, and the 4350-subnet pool stays the scaling story.
- The spike result is reusable: a future phase starts from a working topology, not from a
  feasibility question.
- Mixed mode keeps the current bridge naming and the long-name alias (0031); inside a
  namespace every instance could share `waydroid0`, but that is only true in netns mode.
- The pool remains host-global state and must keep its host-address check; the per-instance
  nft table naming stays necessary outside namespaces.

## Alternatives

- **One shared host subnet with per-instance ports.** Rejected: bridges and dnsmasq still
  collide in one namespace, and ARP/route isolation is exactly what the namespace gives.
- **Unprivileged user namespaces.** Rejected for now: LXC, binderfs and the bridge need
  root, and the product already runs a narrow root daemon.
- **No networking change, only a larger pool.** This is the fallback and stays the v1
  choice; the pool is bounded by host RAM/VRAM long before 4350.
