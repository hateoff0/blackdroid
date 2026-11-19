# 0038 – Raise the `bdroid-cli` LOC budget for log access

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0022, ADR-0036, ADR-0037
- **Gate:** moving the log reader into a separately shipped binary or library

## Context

ADR-0037 raised the `bdroid-cli` budget from 3200 to 5200 and left about 400 lines of
headroom for the remaining agent surface. That headroom is gone: `reset --data`, `input`,
`bdroid schema`, `--help --json`, the generated `docs/cli.md`, local error
classification and named daemon-unavailable failures took the crate to 5199 lines.

The last major agent gap is log access. Instance logs already exist as text files:
`$BDROID_HOME/logs/<name>-session.log` (guest/session output) and
`<name>-shell.log` (compositor output); rootd writes `/var/lib/bdroid/logs/rootd.log`
with mode 0644. A reader needs path resolution, tail bounds for multi-megabyte files,
instance-name validation, a human renderer and a JSON renderer — about 130 production
lines in the CLI.

Reading the files directly keeps the command useful precisely when the daemon is down.
Routing the same read through RPC would add code to `bdroidd` (5938/6000) and would fail
in the failure case the logs are meant to explain.

## Decision

Raise the `bdroid-cli` budget from **5200 to 5400** production lines. The 150 % failure
threshold (8100), the production-only metric and the ADR requirement for further raises
stay unchanged. Logs stay a local, read-only CLI concern.

## Consequences

- The crate measures about 5330 lines after the log reader, leaving roughly 70 lines
  before the next ADR.
- `bdroid logs` reads the last N lines, caps the read at 2 MiB and drops a partial first
  line, so an 8 MiB rotated log or a live file cannot stall an agent.
- Rootd logs are resolved under the default `/var/lib/bdroid`; a custom rootd `--home`
  is not discovered from the CLI and stays a documented limitation.
- Logs remain text, not structured JSON events; streaming and correlation IDs stay
  deferred with the `logs.subscribe` design in `architecture.md`.
- The soft 500-line warnings are unchanged; `main.rs`, `instance.rs` and `doctor.rs`
  remain candidates for a behaviour-preserving split.

## Alternatives

- **Read logs through the daemon** — grows a crate that is already near its ceiling and
  makes diagnosis depend on the component being diagnosed.
- **Shell out to `journalctl`** — misses the per-instance files and adds a systemd-only
  dependency to a host-level debugging command.
- **Raise to 6000 now** — loses the ceiling ADR-0037 chose deliberately; a measured
  5400 tracks this change instead.
