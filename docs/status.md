# Implementation status

> Snapshot: 2026-10-29 · `main`. This page is the only implementation-status claim. Target
> contract: [`architecture.md`](architecture.md); plan: [`roadmap.md`](roadmap.md); budgets:
> [`development.md`](development.md). Decisions: [`adr/`](adr/).

## Working today

| Area | What works | Where |
|---|---|---|
| CLI | `doctor`, `daemon status`, `create`, `start`, `session`, `stop`, `ls`, `adb …`, `translator …`, `runtime …`, `image list/download/install/remove/use`, `setup`, `uninstall` | `crates/bdroid-cli` |
| Daemon | JSON-RPC/NDJSON over UDS, hello-first, instance list, live state, runtime/image listing and selection, per-instance runtime resolution, ADB serial selection, translator | `crates/bdroidd` |
| Root service | uid allowlist (`SO_PEERCRED`), instance prepare, container start/stop/status, guest network (DHCP lease, static fallback, per-bridge DHCP/DNS/forward firewall rules), runtime/image binding and use, install preflight (tree version + 0021/0027 markers, duplicate-id policy), DBus policy, translator apply/remove, ADB key staging, stale-process cleanup | `crates/bdroid-rootd` |
| Protocol | JSON-RPC envelope, stable error kinds, instance/runtime/image/translator/ADB DTOs | `crates/bdroid-proto` |
| Core | paths, instance names, `instance.toml` schema 2, registry, runtime/image manifests | `crates/bdroid-core` |
| Client | sync NDJSON client with socket-startup retry | `crates/bdroid-client` |
| Setup | privileged allowlist/dirs/systemd units, udmabuf udev rule, rootd activation, `uninstall [--purge]`, expanded `doctor` (binderfs registration, Wayland socket, GPU render node) | rootd admin + CLI |
| ADB | per-instance server port 5555–5599, static guest IP via rootd, automatic key staging, `-s <ip>:5555`, install/uninstall/shell | rootd + daemon + CLI |
| Translators | default `none`; on-demand libndk/libhoudini or local source; props in `waydroid.cfg` **and** `waydroid_base.prop`; verify ABI; remove | rootd + daemon + CLI |
| Runtime registry | admin install/remove with hashes/atomic staging, list, per-instance `use`/`rollback` | rootd + daemon + CLI |
| Images | official OTA catalog/list/download, local/URL bundle install, remove, per-instance view/`images_path`, runtime-requirement checks | rootd + daemon + CLI |
| Logging | rootd phase log, per-instance `init.log`, daemon/session log rotation at 8 MiB | rootd + daemon |

## Live evidence

Host: 2026-11-04, NVIDIA example-gpu, LXC 7, WDN 0.2.0-1 (`nvidia-prolapse` vendor image
v0.2.0, kernel module <driver>), one Waydroid runtime bundle + image set.

### 2026-11-04

- `bdroid setup` re-ran from the current tree: binaries staged, udmabuf udev rule active
  (`/dev/udmabuf` ACL grants the seat user), user unit enabled; `doctor` all pass.
- `create → start → session` reached `running`; `stop` returned `stopped`.
- `adb install F-Droid.apk` → `pm list packages` shows it → `adb uninstall` → gone.
- `translator install libndk` while stopped → ABI `…,arm64-v8a,…`; `translator remove` → none.
- A/B matrix on the 27-patch runtime with the v0.2.0 host assets: A, B, A+A, B+B and A+B all
  `ok`; two guests on one GPU (1510–1517 MiB used), A renders ANGLE/NVK, B renders
  `waydroid-nvidia-prolapse (nvrm)`.
- 20-cycle soak on the 27-patch runtime (mode A, two guests, WDN 0.2.0): all counters flat at
  the baseline through cycle 20, independent stop passed (~60 s per cycle after the soak was
  parallelised).
- `bdroid delete` live: stopped instance and a running one with `--force`; the tree, D-Bus
  policy, binderfs mount, bridge and user data are gone and `ls` is empty.
- Concurrent-instance sweep on this host:
  - **3** (`k1..k3`): ADB ports 5555–5557, guest IPs in distinct /24s, `boot_completed=1`;
    stopping `k1` left `k2`/`k3` reachable; all deleted cleanly (~3 min total).
  - **4** (`m1..m4`): all four booted and answered ADB, but after stopping `m1` every
    `adb shell` to the remaining three timed out (>60 s).
  - **5** (`f1..f5`): the guests died during concurrent boot — bridges `NO-CARRIER`, routes
    `linkdown`, `lxc-attach` fails with `No such process (pidfd)` + `Cannot allocate memory
    (clone)` — while host RAM stayed free. Not an ADB bug: two instances and three instances
    work and render.
  ADB calls are now bounded (`timeout`), `connect` waits for the device, and `delete` kills the
  per-instance server. A killed server can linger briefly without its listening socket; the
  port is already free and a fresh instance reuses it.

### 2026-10-29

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
| Runtime defaults | per-instance binding; user default (`runtime default`); rootd bootstrap fallback; `runtime list` shows default/instances | live running-container switch not exercised |
| Images | official catalog, per-instance binding, disk preflight for install/downloads | older-build selection, mixed A/B + C–G, live vendor matrix |
| Translator | libndk live install/verify/remove | libhoudini live, auto-verify after boot, size/hash hardening |
| Setup | units/allowlist/dirs, udmabuf udev rule, user-unit activation, rootd activation | `install.sh`/packaged binaries, firewall/GPU setup |
| Lifecycle | start/session/stop, `delete [--force]` (container, bridge/firewall, binderfs, D-Bus policy, tree, user data), stale cleanup | no product soak runner; the harness soak is the executable spec |
| State | in-memory daemon map + rootd status/lxc | persistence and crash adoption |
| Logging | phase logs + 8 MiB rotation | JSONL, `bdroid logs`, correlation IDs, argv/exit/duration |
| Rootd security | allowlist + path checks; no private mount namespace | `openat2`, 0660 group, mount helper, sandbox restoration |
| Rootd size | 3359 LOC vs 2500 budget (134%) | modules split; keep each file under 500 lines |

## Not implemented

- C–G GPU modes, mixed A/B + C–G, GPU capability resolution.
- `bdroid-shell`, desktop UI, keymaps, F11, in-shell scaling.
- `show-full-ui`, GPU status.
- `install.sh`, packaged binaries, firewall/GPU setup.
- Events/subscriptions, `bugreport`, generated protocol docs.
- `uninstall --purge` live test.
- Product soak runner (the harness soak is the executable spec) and logging P1.

## Known limits

- Android guest is privileged LXC; it is not a security boundary.
- Rootd runs without `ProtectSystem`/`PrivateTmp` so Waydroid binderfs/LXC mounts are visible; this is a deliberate temporary regression.
- Rootd socket is 0666 + uid allowlist; target is 0660/group and tighter path confinement.
- ADB key staging assumes `~/.android/adbkey.pub` and `~/.local/share/waydroid-<name>`; custom XDG paths are not covered.
- Static IP uses bridge gateway + 1; multi-guest-per-bridge is not supported.
- Three concurrent instances are verified on the development host; four break ADB after one
  stops and five guests die during concurrent boot. Raise this only with host-side evidence.
- `waydroid`/LXC output is not fully structured; some failures still require `lxc-attach`.
- `cargo deny` may fail offline when the advisory DB cannot be fetched.
