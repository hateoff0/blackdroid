# Daemon plan

## Processes

| Process | uid | Starts | Owns |
|---|---|---|---|
| `bdroid` | user | CLI invocations | request formatting, prompts, exit codes |
| `bdroidd` | user | user session/systemd user unit | JSON-RPC API, state, ADB, translator downloads, runtime list |
| `bdroid-rootd` | root | systemd system unit, and one-shot admin | allowlist, instance prepare/start/stop/status, runtime/image/translator privileged work |
| Waydroid session | user | `bdroidd` per instance | Android session/binder client |
| container manager | root | `rootd` per instance | LXC, mounts, network, binder |
| `adb` server | user | `bdroidd` per instance | ADB transport on a per-instance `-P` port |

No process imports another process's code. `bdroidd` is the only client of rootd; CLI is a
client of `bdroidd`; the desktop later is another client.

## Current API (implemented)

All messages are one NDJSON line, max 1 MiB, first command `hello`.

`bdroidd`: `hello`, `daemon.status`, `instance.list`, `instance.create`, `container.start`,
`container.stop`, `session.start`, `adb.start/stop/connect/install/uninstall/shell`,
`translator.apply/remove`, `runtime.list`.

`rootd`: `hello`, `daemon.status`, `instance.list`, `instance.prepare`,
`container.start/stop/status`, `runtime.list`, `translator.apply/remove`.

Not implemented: events/subscriptions, operation progress, `instance.update`, `delete`,
`gpu.*`, `image.*`, `runtime.install/use/remove` socket calls (admin is one-shot).

## Planned API

| Namespace | Methods |
|---|---|
| `daemon` | `status`, `shutdown` (admin), `events.subscribe`, `logs.subscribe` |
| `instance` | `create`, `list`, `show`, `update`, `delete`, `runtime.set`, `runtime.rollback` |
| `container` | `start`, `stop`, `status`, `freeze`, `unfreeze` |
| `session` | `start`, `stop` |
| `adb` | `start`, `stop`, `connect`, `install`, `uninstall`, `shell` |
| `translator` | `install`, `remove`, `verify` |
| `runtime` | `list`, `status`, `patches`, `default.set`, `install` (admin), `remove` (admin) |
| `image` | `list`, `install` (admin), `remove` (admin) |
| `gpu` | `status`, `refresh` |
| `op` | `list`, `cancel` |
| `events` / `logs` | bounded subscriptions |

Long operations return `{op_id}` immediately; progress is `op.progress`/`op.done`; admin
operations return `E_AUTH_DENIED`/`auth.required` instead of performing work.

## State

- Instance state: `Stopped → Starting → Running → Stopping → Stopped`, plus `Frozen` and
  `Broken(reason)`. Current implementation keeps the overlay in memory and computes container
  state through rootd `container.status`; the target persists the last state with instances
  and never guesses after a crash.
- One supervisor per instance owns state and serializes operations. Current implementation
  serializes only at the CLI/rootd call boundary; the supervisor is C3+.
- `Starting` substates: `PreparingHost`, `ContainerUp`, `AndroidBooting`, `Ready`. Current
  boot wait is a single `sys.boot_completed` poll with a 600 s deadline.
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
- `~/.config/bdroid/config.toml` (user): `default_runtime_id`, UI preferences, log level.
- `$BDROID_HOME/instances/<name>/instance.toml` (root): instance schema.
- Environment only for development/tests: `BDROID_HOME`, `BDROID_RUNTIME_DIR`, `BDROID_SOCKET`,
  `BDROID_LOG`, `BDROID_NO_COLOR`, `BDROID_CATALOG_DIR`. New env vars require a reason; tests
  use explicit flags.

## Reliability

- Per-command timeouts; process-group kill; no orphan supervisor. Current: session waits and
  ADB calls are only partly bounded; fix before 0.1.
- Writes: temp + fsync + rename; `flock` for registries; current instance writes are atomic
  in places but not uniformly fsynced.
- Logs: per-instance files now; target `tracing` with rotation, ring buffer, redaction and
  `bugreport`.
- Health: `doctor` is static; target `doctor` + `daemon.status` + `gpu.status` + rootd
  reachability, with no root writes.

## Security

`rootd` is the only privileged boundary. Current dev shape: 0666 socket + uid allowlist and
canonical-prefix checks. Target: 0660 socket + group, `openat2(RESOLVE_NO_SYMLINKS|
RESOLVE_BENEATH)`, closed operation set, admin one-shot for new bytes, no network, no arbitrary
exec. Every rootd PR needs human review.
