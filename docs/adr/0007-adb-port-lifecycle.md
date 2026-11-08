# 0007 – ADB: one host server per running instance

- **Status:** accepted
- **Date:** 2026-11-08
- **Decisions:** D7 (no SSH, ADB first-class)
- **Gate:** a shared-server decision, or the per-instance port range becoming a limit

## Context

Each instance has its own host ADB server so that `adb kill-server` for one guest cannot
take another down, and so a per-instance ADB binary/version stays possible. The earlier
scheme allocated the host port in `bdroid-rootd` at **create** time: it scanned
`5555..=5599` for a port absent from every `instance.toml`, stored it there, and kept it
reserved for the lifetime of the instance file. A created but never started instance
therefore blocked a port, and a port that was free at create could be taken by another
program later.

The guest's adbd always listens on `5555` inside the guest; the host port is the ADB
server's `-P` port, not the device port. With namespaces on the roadmap, the host port is
also the handle that survives when the guest IP stops being routable.

## Decision

A host ADB port belongs to a **running** instance.

- `instance.toml` stores `[adb] enabled` (default true) and `port = 0`; create reserves
  nothing.
- On instance start the daemon starts `adb -P <port> start-server` on the first free
  `127.0.0.1` port in `5555..=5599`, records it in
  `~/.local/share/bdroid/adb/<name>.port`, and keeps it until the instance stops. Stop and
  delete run `kill-server` and remove the record; a legacy fixed port is killed too.
- `--no-adb` at create/prepare sets `enabled = false`: the instance starts without a server
  or a port, and `bdroid adb …` refuses with `adb is disabled for this instance`.
- The per-instance server is kept (not a shared `5037` server). A start that finds no
  recorded port allocates one; `adb connect`/`shell` read the record and the guest IP from
  rootd, so the serial stays `IP:5555`.
- The user unit uses `KillMode=process`: a daemon update must not kill the delegated ADB
  servers while the guests keep running.

## Consequences

- Created or stopped instances no longer hold ports; the number of ports in use tracks the
  number of *running* guests, not the number of instances.
- The port is not stable across restarts. Scripts must ask the product (`bdroid adb
  start/connect`) instead of hard-coding `5555`.
- The state file is runtime state; a crash can leave one behind. Stop/delete clears it, and
  the next start reuses the recorded port when it is still free.
- `5555..=5599` remains a 45-server ceiling; host RAM is the practical limit for running
  guests. A shared server is the escape hatch if that changes.
- The host port is the right abstraction for a future netns: a proxy can bind it into a
  namespace without changing the caller.

## Alternatives

- **Shared ADB server on 5037.** Best single-instance UX (`adb devices` without `-P`), but
  `adb kill-server` hits every guest, and the product would share a server with the user's
  phone tooling and its version. Not adopted; revisit if per-instance isolation proves
  unnecessary.
- **Base the first instance on 5037.** Rejected for the same reason: starting a different
  adb version can restart the user's server under them.
- **Keep the fixed create-time port.** Rejected: it reserves ports for off instances and
  cannot react when the port is taken later.
