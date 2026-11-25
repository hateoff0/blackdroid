# Architecture

Target contract: changes here require an ADR. Decisions referenced as D-nn; ADRs in `docs/adr/`.
What is actually implemented — and with which fixtures — is tracked in
[`status.md`](status.md). The desktop launcher (Tauri window, generic RPC bridge and
packaged desktop entry), the shell and its egui sidebar strip are live; the HUD/keymap
overlay, the C–D renderers and mixed renderer roots below are target
architecture, not shipped code.

## 1. Shape

```
 ┌────────────────────────── user session ───────────────────────────────────────┐
 │  bdroid (CLI) ──┐                                                              │
 │  bdroid-desktop ┼──► bdroidd ── spawn ──► bdroid-shell (per instance) ◄─ Wayland
 │  (Tauri)        │    (user)        ▲ commands/events  │  window + egui panels  │
 │                 │       │          └──── JSON-RPC ────┘                        │
 │                 └───────┼ spawn: session, adb                                  │
 └─────────────────────────┼──────────────────────────────────────────────────────┘
                           │ JSON-RPC over UDS, SO_PEERCRED
 ┌─────────────────────────▼──────────────────── system (root) ──────────────────┐
 │  bdroid-rootd ── spawn ──► patched container manager ──► LXC container Android │
 │     │  closed operation set; validated specs                                   │
 │     └─► /var/lib/bdroid/{runtimes,images,instances}, overlay, cgroup2,         │
 │         binderfs, bridge bdroid0 + dnsmasq + nft                               │
 └────────────────────────────────────────────────────────────────────────────────┘
```

Hub-and-spoke: every client (CLI, launcher, shell with its in-process sidebar/overlay panels)
is a client of `bdroidd`; `bdroidd` is the only client of `rootd`. Topology is a deliberate
single API surface (D10).

## 2. Design principles

1. **Ponytail ladder** first: reuse → delete → simplest thing; every complication carries a written reason.
2. **One source of truth per fact**: protocol types in `bdroid-proto`; catalogs as `data/*.toml`;
   CLI help and protocol schema are generated, never hand-written.
3. **`trait` only with ≥2 real implementations**; fixed sets are enums (`InputBackend`, `Executor`).
4. **Files are the database**: TOML/JSON with `schema_version` + migrations (D11).
5. **Never crash**: no panics on external input; lint-enforced.
6. **Least privilege**: `rootd` executes a closed set of operations on validated specs; new
   external bytes enter only through admin authorization (D2, D19, D20; ADR-0002).
7. **Network is hostile**: HTTPS, pinned hashes, size limits, timeouts, `User-Agent: bdroid/<version>`.
8. **Experiments before commitments**: S1 (multi-instance), S2 (NVIDIA), S3 (shell),
   S4a (Tauri launcher on NVIDIA/Wayland), S4b (egui in-shell panels), S5 (`wl_touch`) each
   have success criteria + a fallback; each ends in an ADR.
9. **Honest UX**: the user is told what changes and when ("applies next start"); no silent magic.

## 3. Processes

| Process | User | Lifetime | Responsible for |
|---|---|---|---|
| `bdroidd` | user (systemd user unit) | while session lives | API, instance state, downloads, supervision of shell/session, ADB, logs |
| `bdroid-rootd` | root (system unit) | always | narrow privileged operations (§7) |
| `bdroid-rootd admin …` | root, one-shot via `pkexec` | per command | image/runtime install, setup/uninstall |
| `bdroid-shell` | user, child of bdroidd | while instance session lives | Wayland server for Waydroid, window, scale, input, keymapper, in-process egui sidebar/overlay (ADR-0004, ADR-0005) |
| `bdroid-desktop` | user | live (G) | Tauri 2 + Vue 3 launcher; Tauri commands over `bdroid-client`, `bdroid-core` and the CLI (ADR-0005) |
| `bdroid-pointer` | root, child of rootd | while a `pointer: "mouse"` instance runs | native relative-pointer FIFO broker: writes the guest's `/dev/input/wl_pointer_events` on the shell's behalf (ADR-0026) |
| container manager (patched Waydroid, python) | root, child of rootd | while instance lives | LXC, mounts, network, binder per instance (ADR-0001) |
| session (patched Waydroid, python) | user, child of bdroidd | while instance lives | Waydroid session + binder services to Android |
| `adb server` | user | per instance | dedicated `-P` port per instance |

Instances live and die with the daemon (`KillMode=process`); adoption after daemon crash
is deliberately v1.1+, not v1.0.

## 4. Crates and dependency rules

```
bdroid-proto ─ types, error kinds, instance schema (serde, ts-rs); no I/O      ≤1.7k LOC
bdroid-core  ─ pure logic: Draft/resolver, validation, migrations, catalogs,
                compat, keymap schema, paths                                   ≤4.8k
bdroid-client─ sync JSON-RPC over UDS (CLI + launcher)                          ≤1k
bdroidd      ─ daemon                                                           ≤7.6k
bdroid-rootd ─ root service + admin                                            ≤5.5k
bdroid-pointer ─ root-side native pointer-FIFO broker (opt-in)                    ≤1.2k
bdroid-cli   ─ clap, wizard, formatting                                         ≤6.6k
bdroid-panel ─ egui keymap editor, HUD and sidebar over the guest (ADR-0005)     ≤3.6k
bdroid-shell ─ smithay compositor + keymap engine; hosts the panel                ≤6.6k
xtask        ─ dev tasks (zero deps)                                            ≤1.5k
apps/desktop ─ Vue launcher + src-tauri command bridge (rpc, events, files)  ≤0.6k Rust
```

Arrows point down only: `proto ← core ← everything else`. `core` does no network and spawns no
processes. HTTP lives only in `bdroidd`; `rootd` has no network. Budgets are machine-checked
(`cargo xtask loc/deps`); raising them needs an ADR (ADR-0049 rebased them on the shipped tree).

## 5. Protocol: `bdroidd`

JSON-RPC 2.0, NDJSON over `$XDG_RUNTIME_DIR/bdroid/bdroidd.sock` (dir 0700, socket 0600).
One JSON line = one message; line limit 1 MiB (above → disconnect). No batches; parallel
requests by `id`. First command must be `hello` (protocol negotiation and the full method
list); mismatch → `E_PROTO_MISMATCH` + hint. Long operations return `{op_id}` immediately,
progress arrives as `op.progress` / `op.done` notifications; admin ops raise `auth.required`.
Subscriptions: `events.*`, `logs.*` with bounded queues (drop-oldest + `daemon.lagged`);
responses are never dropped.
Method namespaces: `daemon instance image runtime translator gpu keymap ui op events logs`.
[`protocol.md`](protocol.md) is generated from the dispatch tables; parameter and result
types live only in `bdroid-proto`.
Current implementation: sync client that waits on `op.done`; the daemon serves
`events.subscribe`, `op.progress`/`op.done`/`op.cancel` and `logs.tail`; `hello`,
`daemon.status`, `instance.*`, `container.*`, `session.start`, `adb.*`, `translator.*`,
`runtime.*`, `image.*`, `gpu.status`, `logs.tail`, `ui.detached` and `cache.*` are what the
daemon and rootd serve today, and `hello.features` is the exact method list an agent can discover at runtime.
Runtime/image install/remove are admin one-shot (`pkexec`), not socket calls. See
[`status.md`](status.md) and the API in [`plan/daemon.md`](plan/daemon.md).

Error model: JSON-RPC `error.code` from `-32000…-32099` (category), stable string in
`data.kind`: `E_INVALID_PARAMS E_NOT_FOUND E_EXISTS E_STATE E_PRECONDITION E_NETWORK E_VERIFY
E_DISK_SPACE E_AUTH_DENIED E_CANCELLED E_ROOTD_UNAVAILABLE E_DAEMON_UNAVAILABLE E_PROTO_MISMATCH
E_START_FAILED E_INTERNAL`; every error carries `message`, `hint`, optional `docs`; CLI exit
codes map per kind.

## 6. Instance lifecycle

States: `Stopped → Starting → Running → Stopping → Stopped`, plus `Frozen` (from Running) and
`Broken(reason)` — computed at load (bad TOML, dangling image/runtime refs): broken instances
list, never crash the daemon. `Running` follows the LXC container; `boot_completed` reports
Android's boot phase independently, because a direct-mode window is live long before boot ends.

Start target: validate `instance.toml` + installed runtime/images + doctor-lite
(`E_PRECONDITION`) → allocate ADB port, Wayland socket `bdroid-<id>`, runtime dir → start
shell if `display.mode=shell|headless` → `rootd: instance.prepare` + `container.start`
(patched container manager; wait D-Bus name) → session start with shell's `WAYLAND_DISPLAY`
→ `Running` when the container runs → wait `sys.boot_completed=1` (120 s default) →
ADB connect if enabled.

Current implementation: `session.start` starts `bdroid-shell` for `display.mode=shell` and
`display.mode=headless`, waits for `$XDG_RUNTIME_DIR/bdroid-<id>`, and passes that directory
and socket name to the runtime session; `container.stop` and `instance.delete` stop the
shell. The daemon also supervises the shell child: if it exits without an intentional stop
(crash or SIGKILL), the daemon stops the container and ADB and records `Stopped` (ADR-0031).
Closing the window does not exit: the shell destroys the host window, keeps rendering into
an offscreen texture and leaves the instance reachable over ADB until `bdroid stop`
(ADR-0033). The daemon tracks the host window per instance (`open`, `detached`, `headless`)
and publishes `window.state`; the shell reports the close with `ui.detached` (ADR-0045) and
reopens a detached window on its live winit loop through `window.open` (ADR-0046).
`instance.prepare` also writes `waydroid.active_apps=Waydroid` into the instance
`[properties]` so hwcomposer's full-ui mode presents the whole Android display; `Direct`
keeps it and lets that window appear on the inherited host display. A headless shell has no
winit window: it renders the guest into an offscreen EGL texture, starts no host input and
is controlled through ADB (ADR-0032). No `show-full-ui`; `instance.prepare` invokes the resolved runtime's
`init`, `container.start/stop` invoke the per-instance runtime, `session.start` spawns the
runtime session and polls rootd `container.status` for boot (600 s). ADB start/connect is
explicit after session; rootd stages the user ADB key and allocates a static guest IP. See
[`status.md`](status.md).

Failure at step N: roll back N-1…1 in reverse, report `E_START_FAILED{step}`. No auto-restart.
Operations on one instance are serialized by a single supervisor task (mpsc commands,
broadcast events). Config layers: built-in → `config.toml` → preset → CLI flags → wizard answers;
`resolve(layers) → Draft` is a pure function; resolved values land in `instance.toml` (`auto`
lives only in layers). CLI, wizard and launcher build the same `Draft` and call `instance.create`.

## 7. `rootd` and trust model (ADR-0002)

Socket `/run/bdroid/rootd.sock`, same JSON-RPC framing; `SO_PEERCRED` uid must be in
`/etc/bdroid/rootd.toml`. Admin operations bypass the socket: one-shot
`pkexec bdroid-rootd admin <op>`. Closed operation set (§ table in D2/ADR-0002):
`instance.prepare`, `container.*`, `translator.apply` (sha256 vs release catalog), `gpu.refresh`,
`image.install` (copy+hash simultaneously, atomic rename), `runtime.install/remove`,
`image.remove`, `setup`, `uninstall`, `shell.root`.

Target: forbidden in `rootd`: network, arbitrary exec, client-supplied paths outside
`/var/lib/bdroid` and `$HOME/.local/share/bdroid`; all file ops via
`openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)`. Principle: without a password, only
(a) catalog-pinned bytes, (b) lifecycle of the caller's own instances. All new external bytes
(OTA images, custom runtimes) require admin authorization.

Current: rootd binds a 0666 socket and authorizes the peer uid through
`/etc/bdroid/rootd.toml`; path checks are canonical-prefix checks, not yet `openat2`. Admin
one-shot covers setup/uninstall, runtime/image install/remove. It resolves a per-instance
`runtime_id`/image binding and keeps a global `[runtime]` block only as the bootstrap/default.
Rootd currently has no private mount namespace, so Waydroid binderfs/LXC mounts are visible to
the user session. Treat the current rootd as development code pending security review; see
[`status.md`](status.md).

The patched Waydroid reads `WAYDROID_ROOT`; `rootd` sets it to `/var/lib/bdroid` for every
runtime child. The patch moves the root-owned work tree (config, images, per-instance dirs,
WDN roots, octet state); host-level assets and the D-Bus policy stay where the package put
them for now.

## 8. Reliability, logs, security posture

Target: external commands timeouts (30 s default, 120 s start), own process group,
`kill_on_drop`; writes tmp+fsync+rename, `flock` on `instance.toml.lock`; size limits at
every input boundary; `tracing` logs with rotation and `logs.subscribe`; secret redaction and
sanitized `bugreport`.

Current: command timeouts are partial; session/ADB/start/stop are bounded (start/stop 300 s,
session 600 s, image download 2 h), writes are not uniformly fsynced. Rootd phase logs,
per-instance init log, daemon/session log rotation at 8 MiB; `events.subscribe` and bounded
`logs.tail` are live, `logs.subscribe` is not. See [`status.md`](status.md).
Android guest is **not** a security boundary (privileged LXC) — stated in README and SECURITY.md.

## 9. Deliberately absent

gRPC/protobuf; databases; apply-loop reconciliation; instance adoption; auto-restart; remote
catalog; polkit inside rootd; self-updater; traits "for the future"; background "smart"
optimizations.
