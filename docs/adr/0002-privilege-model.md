# 0002 – Privilege model: user daemon + narrow root daemon + pkexec

- **Status:** accepted
- **Date:** 2026-10-20
- **Decisions:** D2, D20
- **Gate:** —

## Context

LXC containers, bridges, binderfs and root-owned image installs need privileges. The
predecessor project (andler) changed its privilege model three times in seven weeks —
the most expensive decision it made. We need one model, fixed early, small enough to audit.

## Decision

Two daemons: `bdroidd` runs as the user (all API, state, supervision); `bdroid-rootd`
runs as root with a **closed operation set** (`instance.prepare`, `container.*`,
`translator.apply`, `gpu.refresh`, `image.install`, `runtime.install/remove`,
`image.remove`, `setup`, `uninstall`, `shell.root`). Authorization: `SO_PEERCRED` uid
must be in `/etc/bdroid/rootd.toml`. Everything that introduces new external bytes
(OTA images, custom runtimes) goes through one-shot `pkexec bdroid-rootd admin <op>`.
No polkit. `rootd` has no network, no arbitrary exec; file operations use
`openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)` and owner checks.

## Consequences

- Root code stays ≤ 2.5k LOC with a machine-checkable boundary; every rootd PR needs
  human security review (lane B).
- Rule: without a password, rootd does only catalog-pinned bytes and lifecycle of the
  caller's own instances.
- Installs show an interactive admin prompt — visible, honest, no silent root.
- Distribution: `bdroid setup` writes the uid allowlist; uninstall removes it.

## Alternatives

- **setuid CLI helpers** — no central validation point, state sprawls in root.
- **polkit** — extra stack in root code; D20.
- **sudo rules file** — user-editable escape hatch, packaging pain.
- **single rootful daemon** — all state root-owned, per-user instances become hard.
