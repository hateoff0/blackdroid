# 0001 – Pinned runtime bundles with our patch-set

- **Status:** accepted (conditional on gate S1)
- **Date:** 2026-10-20
- **Decisions:** D1
- **Gate:** S1 — two patched containers side by side

## Context

Waydroid 1.6.3 hardcodes single-instance assumptions: 169 singleton occurrences
(D-Bus name, work dir, binder nodes, network bridge) across 32 files. The system
`waydroid` package therefore cannot host parallel instances. `multidroid` hardcodes
`-n waydroid` on one branch — not a solution. The waydroid-nvidia project already runs
the same pattern (pinned version + patches + packaging), proving the approach.

## Decision

Runtimes are **pinned bundles**: an upstream Waydroid tag plus our patch-set
(instance parameterization, cgroup limits, upstream NVIDIA patch), installed into a
private prefix per bundle. No dependency on a system `waydroid`. The container
manager and session scripts run from the active bundle; `runtime install/use` manages
versions; a nightly CI "drift watch" rebases the patch-set onto upstream master and
the newest tag and opens an issue on failure.

## Consequences

- Multi-instance becomes architecturally possible (D1 prerequisite for the headline feature).
- We own a patch-set forever: every rebase is verified by drift-watch, patches stay small.
- Version switching/rollback is a first-class product feature (`runtime.*`).
- LOC of patch-set ≈ 0.4k, mechanical; pins change only via maintainer commits.

## Alternatives

- **Fork system waydroid** — permanent distro coupling, no version management.
- **Namespace virtualization without patches (S1b)** — fallback if S1 fails; more magic,
  less explicit.
- **Own Rust runtime (rsbinder-based)** — post-v1 evolution, not v1.
- **multidroid** — solves one hardcode of one hardcodes.
