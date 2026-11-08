# 0024 – Settings: a typed global registry, not a generic editor

- **Status:** accepted
- **Date:** 2026-11-08
- **Decisions:** D11 (files as the database), D12 (data layout)
- **Gate:** a desktop settings page that needs a wider surface, or a setting that cannot be
  expressed as a typed key

## Context

Global settings live in three places: the user file `~/.config/bdroid/config.toml`
(`runtime_default`), the host allowlist `/etc/bdroid/rootd.toml` (`access.uids`, the
bootstrap runtime), and the Waydroid base config `<root>/waydroid.cfg` (`io_budget`, GPU
keys, image path, suspend policy). Per-instance options live in `instance.toml` and are
already typed by `create`/`prepare`.

The immediate pain was `io_budget`: it could only be changed by editing a root-owned INI.
A generic `config edit` or a TOML/INI editor would remove that pain but bypass validation,
the apply point (live, next start, rootd restart) and the root boundary. It would also
duplicate the per-instance option surface, which already validates and applies through
`prepare`.

## Decision

Ship `bdroid config` as a **typed registry of global settings**, not an arbitrary file
editor.

- Every key has a scope (`user`, `host`), an owner file, a default, a validation rule and an
  apply point. `list`, `get`, `set`, `unset` and `describe` render those.
- Host keys write the root-owned file only as root; a non-root run prints the exact `sudo`
  command instead of escalating.
- Values are parsed and validated before the file is touched (`io_budget` is a non-negative
  MiB/s integer; `access_uids` is a non-empty uid list). The editor preserves comments and
  unrelated lines and writes atomically.
- `config instance <name>` is read-only: it shows the effective per-instance values and the
  `prepare` flags that change them. Per-instance writes stay in `create`/`prepare`, where
  the runtime applies them.
- The registry is data, not a per-command implementation: a new global setting is one entry
  plus its parser. `--json` exposes the same rows for the future desktop settings page.

The first registry is `user.runtime_default`, `waydroid.io_budget` and
`host.access_uids`; the framework is the deliverable, not a frozen list.

## Consequences

- Users get one discoverable place for global settings, with the scope and apply point
  visible before they change anything.
- No generic escape hatch: a key that is not in the registry cannot be edited through the
  CLI. That is intentional; it keeps validation and migration honest.
- Per-instance settings remain typed flags. The tool points at them instead of growing a
  second, weaker parser for `instance.toml`.
- Adding a setting later means a registry entry, a parser and a test; the desktop settings
  page can consume `bdroid config --json` without a second schema.
- Root-required changes are explicit (`sudo`) and never silently escalated.

## Alternatives

- **Generic `config edit` / raw TOML editor.** Rejected: no validation, no apply semantics,
  and it would let a user write keys the daemon never reads or cannot apply live.
- **A one-off `bdroid io-budget` command.** Rejected: solves today's symptom and creates a
  new command per setting.
- **Desktop-only settings page.** Rejected for now: headless hosts and `doctor`/scripts need
  the same surface; the JSON output keeps the desktop path open.
- **Move every per-instance option into the registry.** Rejected: `create`/`prepare` already
  validate and apply them through the runtime's `upgrade -o`; a second writer would drift.
