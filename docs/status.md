# Implementation status

> Snapshot: 2026-10-29 · `main`. This page is the only implementation-status claim. Target
> contract: [`architecture.md`](architecture.md); plan: [`roadmap.md`](roadmap.md); budgets:
> [`development.md`](development.md). Decisions: [`adr/`](adr/).

## Working today

| Area | What works | Where |
|---|---|---|
| CLI | `doctor`, `daemon status`, `create`, `start`, `session`, `stop`, `ls`, `adb …`, `translator …`, `runtime …`, `image list/download/install/remove/use`, `setup`, `uninstall` | `crates/bdroid-cli` |
| Daemon | JSON-RPC/NDJSON over UDS, hello-first, instance list, live state, runtime/image selection, ADB serial selection, translator | `crates/bdroidd` |
| Root service | uid allowlist (`SO_PEERCRED`), instance prepare, container start/stop/status, guest network (DHCP lease, static fallback, per-bridge DHCP/DNS/forward firewall rules), runtime/image selection, DBus policy, translator apply/remove, ADB key staging, stale-process cleanup | `crates/bdroid-rootd` |
| Protocol | JSON-RPC envelope, stable error kinds, instance/runtime/image/translator/ADB DTOs | `crates/bdroid-proto` |
| Core | paths, instance names, `instance.toml` schema 2, registry, runtime/image manifests | `crates/bdroid-core` |
| Client | sync NDJSON client with socket-startup retry | `crates/bdroid-client` |
| Setup | privileged allowlist/dirs/systemd units, rootd activation, `uninstall [--purge]`, expanded `doctor` | rootd admin + CLI |
| ADB | per-instance server port 5555–5599, static guest IP via rootd, automatic key staging, `-s <ip>:5555`, install/uninstall/shell | rootd + daemon + CLI |
| Translators | default `none`; on-demand libndk/libhoudini or local source; props in `waydroid.cfg` **and** `waydroid_base.prop`; verify ABI; remove | rootd + daemon + CLI |
| Runtime registry | admin install/remove with hashes/atomic staging, list, per-instance `use`/`rollback` | rootd + daemon + CLI |
| Images | official OTA catalog/list/download, local/URL bundle install, remove, per-instance view/`images_path`, runtime-requirement checks | rootd + daemon + CLI |
| Logging | rootd phase log, per-instance `init.log`, daemon/session log rotation at 8 MiB | rootd + daemon |

## Live evidence

Host: 2026-10-29, NVIDIA example-gpu, LXC 7, one Waydroid runtime bundle + image set.

- `setup`, units, allowlist, `doctor` — pass.
- `create → image use → runtime use → start → session` reached `running`; `stop` returned `stopped`.
- `192.168.241.2:5555`, `192.168.242.2:5555`, `192.168.243.2:5555` for three instances.
- `adb shell … sys.boot_completed` = `1`; no manual `adb connect` key copy for the third instance.
- Two instances ran together; stopping one left the other running and reachable by ADB.
- `translator install libndk` → ABI `x86_64,arm64-v8a,x86,armeabi-v7a,armeabi`, `translator verify` pass; `translator remove` → `x86_64,x86`.
- `uninstall` removed both units, allowlist and `/usr/libexec/bdroid` binaries; `/var/lib/bdroid` data remained. Setup then restored the stack.

Fake-boundary evidence still covers runtime/image hash failures, tamper refusal, atomic staging, broken entries, ADB command construction and rootd unit tests (`cargo xtask ci`).

## Partial / development shape

| Area | Current state | Gap |
|---|---|---|
| Runtime defaults | per-instance binding works; rootd has a global bootstrap runtime | no default runtime preference; host preflight on install |
| Images | official catalog and per-instance binding work | disk preflight, older-build selection, mixed A/B + C–G, live vendor matrix |
| Translator | libndk live install/verify/remove | libhoudini live, auto-verify after boot, size/hash hardening |
| Setup | units/allowlist/dirs and rootd activation | `install.sh`/packaged binaries, firewall/GPU/udev, automatic user-unit activation |
| Lifecycle | start/session/stop and stale cleanup | no `bdroid delete`; no bridge/binder/data release |
| State | in-memory daemon map + rootd status/lxc | persistence and crash adoption |
| Logging | phase logs + 8 MiB rotation | JSONL, `bdroid logs`, correlation IDs, argv/exit/duration |
| Rootd security | allowlist + path checks; no private mount namespace | `openat2`, 0660 group, mount helper, sandbox restoration |
| Rootd size | 3359 LOC vs 2500 budget (134%) | modules split; keep each file under 500 lines |

## Not implemented

- C–G GPU modes, mixed A/B + C–G, GPU capability resolution.
- `bdroid-shell`, desktop UI, keymaps, F11, in-shell scaling.
- `bdroid delete`, bridge/binder/data cleanup, `show-full-ui`, GPU status.
- `install.sh`, packaged binaries, firewall/udev setup, automatic user unit.
- Events/subscriptions, `bugreport`, generated protocol docs.
- `uninstall --purge` live test.
- Logging P1 and a full soak.

## Known limits

- Android guest is privileged LXC; it is not a security boundary.
- Rootd runs without `ProtectSystem`/`PrivateTmp` so Waydroid binderfs/LXC mounts are visible; this is a deliberate temporary regression.
- Rootd socket is 0666 + uid allowlist; target is 0660/group and tighter path confinement.
- ADB key staging assumes `~/.android/adbkey.pub` and `~/.local/share/waydroid-<name>`; custom XDG paths are not covered.
- Static IP uses bridge gateway + 1; multi-guest-per-bridge is not supported.
- `waydroid`/LXC output is not fully structured; some failures still require `lxc-attach`.
- `cargo deny` may fail offline when the advisory DB cannot be fetched.
