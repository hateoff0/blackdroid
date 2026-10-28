# Implementation status

> Snapshot: 2026-10-28 · `main`. This page is the honest map of what exists and what does
> not. The target contract is [`architecture.md`](architecture.md); the plan is
> [`roadmap.md`](roadmap.md). Decisions live in [`adr/`](adr/).

## Working today

| Area | What works | Where |
|---|---|---|
| CLI | `doctor`, `daemon status`, `create`, `start`, `session`, `stop`, `ls`, `adb …`, `translator …`, `runtime list` | `crates/bdroid-cli` |
| Daemon | JSON-RPC/NDJSON over UDS, hello-first, instance list, live state, runtime list, ADB, translator | `crates/bdroidd` |
| Root service | uid allowlist (`SO_PEERCRED`), `instance.prepare`, `container.start/stop/status`, `runtime.list`, translator apply/remove, ADB port allocation | `crates/bdroid-rootd` |
| Protocol | JSON-RPC envelope, stable error kinds, instance/runtime/translator/ADB DTOs | `crates/bdroid-proto` |
| Core | paths, instance name validation, `instance.toml`, registry, broken entries, runtime manifest validation | `crates/bdroid-core` |
| Client | sync NDJSON client for `bdroidd` and rootd | `crates/bdroid-client` |
| ADB | per-instance server port (5555–5599), lease-derived guest IP, connect/install/uninstall/shell | daemon + CLI |
| Translators | default `none`; on-demand libndk/libhoudini download or local source; apply/remove to overlay; props; `abilist` verify through ADB | rootd + daemon + CLI |
| Boot state | `sys.boot_completed=1` through `lxc-attach`, daemon state overlay, session waits up to 600 s | rootd + daemon |
| Runtime registry | read-only list; admin one-shot install/remove with `SHA256SUMS` and atomic staging | rootd + daemon + CLI |
| Image registry | read-only `image list`; manifest validation and broken entries; local admin install/remove with hash/size/atomicity/in-use refusal | rootd + daemon + CLI; no downloader/binding |

Verified by `cargo xtask ci` and fake-runtime CLI acceptance runs (rootd → daemon → CLI):
create, start, session, ADB connect/install/shell, translator install/verify/remove, runtime
list/use/rollback, stop. Fake `lxc-*`, `adb`, runtime and lease were used; this is not hardware
proof.

## Partial / development shape

| Area | Current state | Gap |
|---|---|---|
| Runtime manager | C1 registry/list; C2 rootd admin install/remove + CLI pkexec wrapper; C3 schema 2 `runtime_id` + CLI `runtime use/rollback`, per-instance rootd resolution, legacy previous derivation | default runtime selection, host preflight on install |
| Images | C4 registry/list, local bundle install/remove, manifest/hash validation, in-use refusal | network download, per-instance image binding, mixed A/B+C–G |
| Rootd runtime | global `[runtime]` in `/etc/bdroid/rootd.toml` | per-instance `runtime_id` and image set |
| Instances | schema 2 supports `runtime_id`/previous; schema 1 absolute-runtime data is development-only and still loads; rootd resolves per instance | no user migration is promised at 0.0.0; image binding/defaults are C4 |
| Images | one shared image path from runtime config | image catalog and per-instance vendor image (D) |
| Setup | none | units, allowlist/setup, UFW/LXC/binder checks, uninstall |
| Delete | no CLI/rootd delete | stop, release bridge/binder/data |
| State | in-memory map + rootd status | persistence and crash adoption |
| Translators | downloaded with MD5 via `curl`/`unzip`; local source; apply to overlay | sha256 pins, real guest validation, auto-verify after boot |
| Rootd security | socket 0666 + uid allowlist, path prefix checks | `openat2`/`RESOLVE_BENEATH`, 0660 group, size limits, admin flow |
| Product runtime | not installed; no real bundle/images on this host | C2/C3/E + release artifacts |

## Not implemented

- `bdroid image …`, image catalog, resumable downloads.
- C–G GPU modes on a product instance; mixed A/B + C–G with per-instance vendor images.
- `bdroid setup`, `install.sh`, `uninstall`, systemd units, unprivileged first-run.
- `bdroid-shell`, desktop UI, keymaps, F11 window, scaling modes in the shell.
- `bdroid delete`, ADB key management UI, `show-full-ui`, `gpu status/refresh`.
- Runtime install/remove, rollback, per-instance binding (C2–C3).
- Events/subscriptions, logs streaming, `bugreport`, generated protocol/CLI docs.

## Known limits

- The Android guest is privileged LXC, not a security boundary.
- Rootd startup requires a hand-written allowlist and `[runtime]` config; no setup flow.
- The session wait uses `lxc-attach`; `lxc-info`/`lxc-attach` must exist.
- ADB connect reads `/var/lib/misc/dnsmasq.waydroid-<name>.leases`; no lease means no connect.
- Translator install refuses running instances but overlay semantics are not live-tested.
- Runtime list does not count instance usage/default yet (C3).
- All live checks so far used fake processes; real Waydroid/GPU/ADB not yet run through the product.
