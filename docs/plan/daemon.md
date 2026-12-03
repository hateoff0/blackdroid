# Daemon plan

## Processes

| Process | uid | Starts | Owns |
|---|---|---|---|
| `bdroid` | user | CLI invocations | request formatting, prompts, exit codes |
| `bdroidd` | user | user session/systemd user unit | JSON-RPC API, state, ADB, translator downloads, runtime list/patches |
| `bdroid-rootd` | root | systemd system unit, and one-shot admin | allowlist, instance prepare/start/stop/status, runtime/image/translator privileged work |
| Waydroid session | user | `bdroidd` per instance | Android session/binder client |
| container manager | root | `rootd` per instance | LXC, mounts, network, binder |
| `adb` server | user | `bdroidd` per instance | ADB transport on a per-instance `-P` port |

No process imports another process's code. `bdroidd` is the only client of rootd; CLI is a
client of `bdroidd`; the desktop later is another client.

## Current API (implemented)

All messages are one NDJSON line, max 1 MiB, first command `hello`. `hello.features` returns
every method the peer dispatches except `hello` itself, so a client discovers the exact
implemented surface at connect time; a test pins that list to the dispatcher, and
[`../protocol.md`](../protocol.md) is generated from the same tables.

`bdroidd` serves `daemon.status`, `instance.*`, `container.*`, `session.start`, `adb.*`,
`translator.*`, `runtime.*`, `image.*`, `cache.*`, `gpu.status`, `logs.tail` and
`ui.detached`.
`instance.up` is the idempotent agent entry point: it starts a stopped guest, waits for a
booting one and never restarts a booted one (ADR-0035), then starts and connects ADB.
`instance.reset` erases only Android user data and refuses a non-stopped instance.
`gpu.status` is the same read-only renderer inventory as `bdroid gpu`, so a launcher does
not repeat the probe or shell out. `logs.tail` returns the newest 1–1000 lines of one
instance (session or shell) or rootd log; it validates the instance name and never takes a
path from the client. `ui.detached` is the shell's one-shot report that the user closed
the host window (ADR-0033, ADR-0045); it only moves a tracked window to `detached`.

`rootd` serves `hello`, `daemon.status`, `instance.list/prepare/network/repair_network/delete/reset`,
`container.start/stop/status`, `runtime.use/rollback`, `image.use`,
`translator.apply/remove`. Runtime/image listing and the per-instance binding view are read
from disk by `bdroidd`; rootd keeps the writes. `instance.repair_network` re-adds only the
per-bridge input/forward/mangle rules rootd owns; it is idempotent and never touches foreign
tables.

`events.subscribe` turns one connection into a server-push stream of `Event`s
(`instance.state`, `window.state`, `op.progress`, `op.done`, `daemon.lagged`). It is one-way after the ack;
a slow subscriber loses events and sees a lag marker instead of stalling the daemon.

`image.download`, `image.download_official`, `runtime.download` and
`translator.download` return `{op_id}` immediately and run on a daemon worker. The worker
publishes byte progress and exactly one terminal result; `op.cancel` sets a cooperative
flag, kills `curl` within 100 ms and keeps the partial file for the next resume. Events are
not replayed, so a client subscribes before starting.

Admin one-shot (`bdroid-rootd admin …`, no socket path): `runtime.install/remove`,
`image.install/remove`, `setup`, `uninstall`.

Not implemented: `op.list`, `instance.update`, `gpu.refresh`,
`translator.verify` (uses ADB directly), `runtime.status`.
Runtime/image install/remove are admin one-shot, not socket calls. Doctor also stays in the
CLI: its main job is to diagnose a host whose daemon is not reachable, so an RPC served by
the daemon cannot answer the case it exists for. Admin writes stay with `pkexec` in the
foreground client because a background daemon has no polkit agent to prompt.

## Planned API

| Namespace | Methods |
|---|---|
| `daemon` | `status`, `shutdown` (admin), `events.subscribe`, `logs.subscribe` |
| `instance` | `create`, `list`, `show`, `update`, `runtime.set`, `runtime.rollback` |
| `container` | `start`, `stop`, `status`, `freeze`, `unfreeze` |
| `session` | `start`, `stop` |
| `adb` | `start`, `stop`, `connect`, `install`, `uninstall`, `shell` |
| `translator` | `install`, `remove`, `verify` |
| `runtime` | `list`, `status`, `patches`, `default.set`, `install` (admin), `remove` (admin) |
| `image` | `list`, `install` (admin), `remove` (admin) |
| `gpu` | `status`, `refresh` |
| `op` | `list`, `cancel` |
| `events` / `logs` | bounded events; `logs.tail` now, `logs.subscribe` later |

Long operations return `{op_id}` immediately; progress is `op.progress`/`op.done`; admin
operations return `E_AUTH_DENIED`/`auth.required` instead of performing work. Downloads use
this now; `instance.up`/`session.start` stay synchronous until a supervisor can clean up a
cancelled boot.

## State

- Instance state: `Stopped → Starting → Running → Stopping → Stopped`, plus `Frozen` and
  `Broken(reason)`. Current implementation keeps the overlay in memory and computes container
  state through rootd `container.status`; live states, static IP, ADB serial, runtime/image
  binding and Broken entries are returned. Target persists last state and never guesses after
  a crash.
- One supervisor per instance owns state and serializes operations. Current implementation
  serializes only at the CLI/rootd call boundary; the supervisor is C3+.
- No per-step start state: the boot wait is a single `sys.boot_completed` poll with a 600 s
  deadline; a failed step is reported in the error, not in `instance.status`.
- No auto-restart, no adoption in v1.0. A daemon restart marks in-flight instances
  `Broken`/`Stopped` with a reason, never “running”.

## Errors

Stable `data.kind`: `E_INVALID_PARAMS`, `E_NOT_FOUND`, `E_EXISTS`, `E_STATE`,
`E_PRECONDITION`, `E_AUTH_DENIED`, `E_CANCELLED`, `E_ROOTD_UNAVAILABLE`,
`E_DAEMON_UNAVAILABLE`, `E_PROTO_MISMATCH`, `E_START_FAILED`, `E_INTERNAL`. Every error has
`message`, optional `hint`, optional `docs`; CLI maps kinds to exit codes.

Refusals must name the missing thing and the next command (`bdroid runtime list`,
`bdroid image install …`, `bdroid setup`, `bdroid stop <id>`). No traceback on the user surface.

## Configuration

- `/etc/bdroid/rootd.toml` (root): `[access] uids`, bootstrap `[runtime]` python/waydroid/images,
  future `[runtimes] dir`, `[images] dir`.
- `~/.config/bdroid/config.toml` (user): `runtime_default`, UI preferences, log level.
- `$BDROID_HOME/instances/<name>/instance.toml` (root): instance schema.
- Environment only for development/tests: `BDROID_HOME`, `BDROID_RUNTIME_DIR`, `BDROID_SOCKET`,
  `BDROID_LOG`, `BDROID_NO_COLOR`, `BDROID_CATALOG_DIR`. New env vars require a reason; tests
  use explicit flags.

## Reliability

- Per-command timeouts; process-group kill; no orphan supervisor. Current: session/ADB/start/
  stop are bounded (600/300 s, image download 2 h), image download curl phases bounded.
  ADB install/uninstall/shell inherits user command timeouts? process groups are partial;
  fix supervisor before 0.1.
- Writes: temp + fsync + rename; `flock` for registries; current instance writes are atomic
  in places but not uniformly fsynced.
- Logs: rootd phase log, per-instance `init.log`, daemon/session log rotation 8 MiB now;
  target JSONL, `bdroid logs`, correlation IDs, `tracing` ring buffer/redaction/`bugreport`.
- Health: `doctor` is static; target `doctor` + `daemon.status` + `gpu.status` + rootd
  reachability, with no root writes.

## Security

`rootd` is the only privileged boundary. Current dev shape: 0666 socket + uid allowlist,
canonical-prefix checks, and no private mount namespace (needed so Waydroid binderfs/LXC mounts
are visible). Admin one-shot owns setup/uninstall and runtime/image bytes. Target: 0660 socket
+ group, `openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)`, explicit mount helper, closed
operation set, no network, no arbitrary exec. Every rootd PR needs human review.
