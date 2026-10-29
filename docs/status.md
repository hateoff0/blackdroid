# Implementation status

> Snapshot: 2026-10-28 · `main`. This page is the honest map of what exists and what does
> not. The target contract is [`architecture.md`](architecture.md); the plan is
> [`roadmap.md`](roadmap.md). Decisions live in [`adr/`](adr/).

## Working today

| Area | What works | Where |
|---|---|---|
| CLI | `doctor`, `daemon status`, `create`, `start`, `session`, `stop`, `ls`, `adb …`, `translator …`, `runtime …`, `image list/download/install/use` | `crates/bdroid-cli` |
| Daemon | JSON-RPC/NDJSON over UDS, hello-first, instance list, live state, runtime/image selection, ADB, translator | `crates/bdroidd` |
| Root service | uid allowlist (`SO_PEERCRED`), `instance.prepare`, `container.start/stop/status`, runtime/image selection, translator apply/remove, ADB port allocation | `crates/bdroid-rootd` |
| Protocol | JSON-RPC envelope, stable error kinds, instance/runtime/translator/ADB DTOs | `crates/bdroid-proto` |
| Core | paths, instance name validation, `instance.toml`, registry, broken entries, runtime manifest validation | `crates/bdroid-core` |
| Client | sync NDJSON client for `bdroidd` and rootd | `crates/bdroid-client` |
| ADB | per-instance server port (5555–5599), lease-derived guest IP, connect/install/uninstall/shell | daemon + CLI |
| Translators | default `none`; on-demand libndk/libhoudini download or local source; apply/remove to overlay; props; `abilist` verify through ADB | rootd + daemon + CLI |
| Boot state | `sys.boot_completed=1` through `lxc-attach`, daemon state overlay, session waits up to 600 s | rootd + daemon |
| Runtime registry | read-only list; admin one-shot install/remove with `SHA256SUMS` and atomic staging | rootd + daemon + CLI |
| Image registry | official OTA catalog (`image list`), official system+vendor download (`image download --android-version --variant`), local/URL bundle install, admin remove; manifest/hash/size/atomicity/in-use refusal; `image use` view + `images_path` | rootd + daemon + CLI; live validation pending |

Verified by `cargo xtask ci` and fake-runtime CLI acceptance runs (rootd → daemon → CLI):
create, start, session, ADB connect/install/shell, translator install/verify/remove, runtime
list/use/rollback, image list/use, URL image download, stop. Fake `lxc-*`, `adb`, runtime and
lease were used.

Live host (2026-10-29, NVIDIA, LXC 7): setup/units/doctor passed; a local runtime and image
installed. One instance and then two concurrent instances reached `running` with distinct
bridges, static guest IPs (192.168.241.2 / 192.168.242.2), ADB ports 5555/5556 and authorized
`adb shell` (`sys.boot_completed=1`); stopping one left the other running. rootd stages the user
ADB key automatically. `translator install libndk` now propagates props into
`waydroid_base.prop`, and `translator verify` reports `x86_64,arm64-v8a,x86,armeabi-v7a,armeabi`;
`translator remove` restores `x86_64,x86`; a third fresh instance (`live3`) got its ADB key
installed automatically and booted authorized on port 5557. `uninstall` removed both units,
the allowlist and `/usr/libexec/bdroid` binaries while preserving `/var/lib/bdroid` data.

## Partial / development shape

| Area | Current state | Gap |
|---|---|---|
| Runtime manager | C1 registry/list; C2 rootd admin install/remove + CLI pkexec wrapper; C3 schema 2 `runtime_id` + CLI `runtime use/rollback`, per-instance rootd resolution, legacy previous derivation | default runtime selection, host preflight on install |
| Images | C4 official catalog/list/download, local/URL install, remove, manifest/hash validation, in-use refusal; per-instance images, symlink view, cfg `images_path`, runtime-requirement and start-time validation | live Waydroid validation, mixed A/B+C–G, disk preflight, older-build selection |
| Rootd runtime | per-instance `runtime_id` with global `[runtime]` fallback; per-instance image view when bound | default runtime and live image validation |
| Instances | schema 2 supports `runtime_id`/previous and image IDs; schema 1 absolute-runtime data is development-only and still loads | no user migration is promised at 0.0.0; defaults are C4 |
| Setup | `bdroid setup/uninstall` through pkexec: allowlist merge, data dirs, rootd+user units, rootd unit activation; `uninstall --purge`; expanded doctor | firewall/GPU/udev, packaged binaries, automatic user-unit activation |
| Delete | no CLI/rootd delete | stop, release bridge/binder/data |
| State | in-memory map + rootd status | persistence and crash adoption |
| Translators | downloaded with MD5 via `curl`/`unzip`; local source; apply to overlay | sha256 pins, real guest validation, auto-verify after boot |
| Rootd security | socket 0666 + uid allowlist, path prefix checks | `openat2`/`RESOLVE_BENEATH`, 0660 group, size limits, admin flow |
| Product runtime | not installed; no real bundle/images on this host | E + release artifacts |

## Not implemented

- Capability resolution and mixed A/B + C–G.
- C–G GPU modes on a product instance; mixed A/B + C–G with per-instance vendor images.
- `install.sh`, packaged binaries, firewall/GPU/udev setup, automatic user-unit activation.
- `bdroid-shell`, desktop UI, keymaps, F11 window, scaling modes in the shell.
- `bdroid delete`, ADB key management UI, `show-full-ui`, `gpu status/refresh`.
- Default runtime selection, host preflight on runtime install.
- Events/subscriptions, logs streaming, `bugreport`, generated protocol/CLI docs.

## Known limits

- The Android guest is privileged LXC, not a security boundary.
- Setup writes an allowlist and units; the user daemon unit is enabled manually until setup can reach the user manager.
- The session wait uses `lxc-attach`; `lxc-info`/`lxc-attach` must exist.
- ADB connect reads `/var/lib/misc/dnsmasq.waydroid-<name>.leases`; no lease means no connect.
- Translator install refuses running instances but overlay semantics are not live-tested.
- `image use` requires an existing `waydroid.cfg` and an installed runtime with compatible `[images]`.
- Rootd currently runs without a private mount namespace so binderfs/LXC mounts are visible to the user session; this is a security regression until a mount helper lands.
- The live session log reached 168 MB from repeated gbinder errors; rotation is not implemented.
- `uninstall --purge` has not been exercised on the live host; plain uninstall is verified.
- Translator remove/rollback of guest ABI is not yet live-verified.
- Runtime list does not count instance usage/default yet (C3).
- All live checks so far used fake processes; real Waydroid/GPU/ADB not yet run through the product.
