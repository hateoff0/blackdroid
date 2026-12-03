# Roadmap and acceptance

> Ordered by dependency. Current state: [`status.md`](status.md). Detailed designs:
> [`plan/`](plan/README.md). Target contract: [`architecture.md`](architecture.md). Runtime
> decisions: [ADR-0021](adr/0021-runtime-and-patch-manager.md).

## 1. Scope and order

The product becomes useful in this order:

1. a validated runtime and image set;
2. a real instance that boots;
3. ADB and ARM translation on that instance;
4. a clean-machine setup;
5. a shell/desktop over a working instance.

Shell/desktop, non-mesa renderers and mixed renderer roots never block the NVIDIA path in
the daemon and CLI. `nvidia-prolapse` is the first end-to-end product path; stock/Mesa is the
second.

```
C1 runtime registry ─ done
C2 runtime install/remove ─ done
C3 instance runtime binding/use/rollback ─ live for A/B
C4 images/binding ─ live; mixed renderer roots pending
D  nvidia-prolapse/glibc-shim/venus live; C/D harness-only; mixed open
E  setup, install, uninstall ─ core live; preflight+firewall+packaging landed
F  real CLI acceptance ─ core lifecycle/ADB/translator live; 20-cycle soak passed, product soak runner open
G  shell v0 live; keymaps, FPS mouse-look and launcher live; default mode, shortcut recorder, egui sidebar and keymap HUD/editor built, live check open
```

## 1.1 Current gaps

This is the short list of what is actually open. Completed phase text below is design and
evidence history, not a backlog.

| Gap | Why it is still open |
|---|---|
| 0.1.1 install and tag | the installer's pkexec handoff needs the user's terminal; clean-host cells need a second host |
| Shell v1 controls | the sidebar has no start/stop, ADB or profile buttons yet; start/stop and ADB already have daemon RPCs and launcher cards, the sidebar wiring is missing |
| Clean-host matrix | no-Waydroid, no-NVIDIA and iptables-legacy first-install cells need hosts with those shapes |
| Product soak runner | the harness soak is the executable spec; no product-owned runner |
| Rootd hardening | `openat2`, 0660 group socket, mount helper and sandbox restoration are the 1.0 gate |
| Audio HAL restart | detection only; the repair waits for a real wedge to reproduce |
| MultiUser profiles, in-guest IME APK, link forwarding | deferred or dropped by decision; not planned work |

Do not add an item here without a live gate or an explicit decision.

## 2. Done

| Phase | Output | Evidence |
|---|---|---|
| A | daemon/rootd/CLI lifecycle, boot wait, live state, lease IP, ADB start/connect/install/uninstall/shell | fake runtime/LXC/ADB CLI acceptance; `cargo xtask ci` |
| B | default `none`; on-demand libndk/libhoudini download or local bundle; rootd apply/remove; props in cfg + base props; `abilist` verify | live libndk and libhoudini install/verify/remove; arm64-only APK installed and ran under libhoudini, then rejected without it |
| C1 | runtime manifest + registry + `runtime list` | rootd manifest tests, CLI smoke |
| C2 admin | rootd one-shot `runtime.install/remove`; SHA256SUMS, tamper/staging/reference tests; install preflight (version + required feature IDs, legacy markers for older bundles); duplicate-id policy; CLI pkexec wrapper | rootd tests; CLI wrapper compiles |
| C3 binding | schema 2 `runtime_id`/previous; rootd runtime use/rollback; per-instance runtime; CLI use/rollback; user default runtime; legacy previous derivation | live A/B lifecycle; default preference against a fake rootd |
| C4 images | official catalog/download, local/URL install, per-instance view, static IP | live image use and three instances; mixed A/B + C–G pending |
| E setup | allowlist/dirs/units, rootd activation, uninstall | live setup, doctor and plain uninstall |
| F live | create/start/session, three instances, ADB authorized, translator | 20-cycle soak passed; product-owned runner and full matrix pending |

“Evidence” here is repository-local; live hardware evidence is an explicit gate in F.

## 3. Phases

### C2 — runtime install and remove

**Status:** implemented end to end: rootd admin, manifest/`SHA256SUMS`, tamper refusal, atomic
staging, referenced removal, CLI install/remove, install preflight (tree version must match the
manifest; the `instance-images` and `private-root` features are required, with legacy marker
checks for bundles that predate the feature list), duplicate-id policy
(same id + same hash → exists, other hash → refused) and last/default removal policy (rootd
refuses the last runtime; the CLI refuses the user default before pkexec). Remaining: release
asset wrapper, CLI progress.

**Goal.** Turn a release asset into an immutable installed bundle, or refuse it without
leaving a partial directory.

Work remaining:

- release asset wrapper (directory is supported; tar.zst optional);
- admin `pkexec`/CLI surface and progress;
- mode prerequisites in preflight (GPU/render node, staged roots).

Acceptance as before: valid install listed; one tampered byte refused with no staging debt;
referenced removal refused; unreferenced removal gone.

Depends on: C1. Risks: bundle format churn, Python entry resolution, rootd security review.

### C3 — per-instance runtime binding, use, rollback

**Status:** implemented and live-tested through create/start/session; schema 2 carries
`runtime_id`/`previous_runtime_id`; rootd resolves the bundle. Default preference landed:
`bdroid runtime default <id>` writes `~/.config/bdroid/config.toml`, creation resolves
requested → default → rootd bootstrap, and `runtime list` shows the default and instance
counts. The stopped-only guard for `runtime use/rollback` is unit-tested for every non-stopped
state; a live running-container switch is not exercised. No released-user migration: the
pre-release line has no
users; schema 1 is development bootstrap.

**Goal.** A runtime is a property of an instance, not of the daemon process.

Work:

- `instance.toml` schema 2: `runtime_id`, `image_system`, `image_vendor`; remove absolute
  `[runtime]` from the happy path;
- development bootstrap: schema 1 path that resolves under `runtimes/<id>` can be converted
  by `runtime use`; no released-user migration is promised in the pre-release line;
- resolver in `bdroid-core`: requested → default → host recommendation; family/mode/image
  validation before rootd;
- `instance.prepare` and `container.start` read the binding, set `WAYDOID_ROOT`, and never use
  a global development runtime when a bundle exists;
- `runtime use <instance> <id>` and `runtime rollback <instance>` only while stopped; record
  previous binding; running refusal is `E_STATE`;
- `runtime.default.set` in user config (no root); `runtime list` shows default/usage — done.

Acceptance:

- new instance with runtime A; stop → switch to B → start; rollback A;
- running switch refused, state unchanged;
- unknown runtime/image → Broken, not repaired;
- dev-bootstrap conversion and rollback evidence (not a released-user migration).

Depends on: C2. Risks: rootd/daemon ownership of instance state. Remaining acceptance:
live image-binding validation.

### C4 — image sets and capability resolution

**Status:** official OTA catalog/download, local/URL install, remove, per-instance binding,
runtime-requirement and start-time checks implemented and live-tested with three instances.
Static guest IP is rootd-owned. Disk preflight is implemented for local `image.install`
(actual file sizes on the images filesystem) and for daemon downloads (manifest/archive sizes
on the cache filesystem). Downloads resume from a stable partial cache and accept an
`https://` mirror or `file://` OTA tree with `--base-url`; a local bundle installs offline.
Still pending: older-build selection, full capability resolution, mixed renderer roots.

**Goal.** Pick the right system/vendor pair per instance, so modes stop sharing one vendor
image.

Work:

- `image.toml`: id, channel, android version, variant, system/vendor hashes, size, source,
  provenance; image store under `/var/lib/bdroid/images/<id>/`;
- official and NVIDIA vendor channels; `system` may be shared, `vendor` per mode;
- per-instance `image_system`/`image_vendor`; `runtime.toml.images` requirements checked
  before binding and before start;
- `nvidia-prolapse` → NVIDIA vendor; `glibc-shim`/`venus` → official; `mesa` → official;
  mixed per-instance path for renderers;
- official OTA metadata (`https://ota.waydro.id`), system/vendor zip verification and assembly;
- downloader in `bdroidd` (HTTPS/file, stable partial cache with resume, size limit, sha256,
  `--base-url` mirror/offline tree), admin `image.install`;
- disk-space preflight (landed); remove unused image; broken image binding in `ls`.

Acceptance:

- A/B and G on one farm with distinct vendor images;
- missing/wrong image → `E_PRECONDITION` + remedy; no substitution;
- tampered image refused; disk checks; unused remove.

Depends on: C3. Risks: image size/download, live `images_path` integration, NVIDIA
vendor image provenance.

### D — GPU renderers

**Status:** the product renderers are live: `mesa` on AMD/Intel, `nvidia-prolapse` with and
without native GL, `glibc-shim` with and without native GL, and `venus`; `--gpu-mode auto`
resolves from the host renderer. C/D (source NVK + Rust RM) are harness-only experiments and
are not product modes. Mixed renderer roots across one farm remain open.

**Goal.** Make every product renderer first-class where the host has the assets.

Work:

- `mesa`: mesa runtime on the host render node;
- `nvidia-prolapse`: NVIDIA vendor image, ANGLE or the driver's native GL;
- `glibc-shim`: glibc-shim root, ANGLE or its native GL front;
- `venus`: official vendor + `wd-venus` socket;
- product capability checks for each root/image/service; renderer names in the runtime manifest;
- matrix same-renderer pairs and mixed renderers; do not add renderer branches to the
  multi-instance patch.

Acceptance: one instance per renderer (both GL fronts where available); mixed renderers on
the official image; vendor-image variants not mixed until C4; every refusal names the missing
asset.

Depends on: C4/D host assets. Risks: proprietary staging, builds, venus socket sharing.

### E — setup, install, uninstall

**Status:** live-verified on one host shape (stock Waydroid, UFW-nft, NVIDIA): setup (first
install, repeat, injected failure with journal and rollback), allowlist, units, doctor, plain
uninstall (units/allowlist/binaries removed, data preserved) and `--purge` (data removed,
services inactive). The udmabuf udev rule is written by setup and removed by uninstall (rule
syntax checked with `udevadm verify`; activation now observed after real setup runs; and
`bdroidd` is enabled for user sessions through an `/etc/systemd/user/default.target.wants`
symlink). Packaged install landed: `cargo xtask package` writes a checksummed artifact and
`install.sh` installs `/usr/bin/{bdroid,bdroidd,bdroid-rootd}` plus the manifest/docs without
a Rust toolchain; the workspace version is now `0.1.0` and `bdroid --version` reports it.
Live: artifact check/install, setup/doctor `ok`, repeat no-ops, ADB key regeneration before
boot with an authorized shell, guest DNS/HTTP/HTTPS 200 behind UFW-nft, and plain uninstall
removing the package files while keeping data. Pending: the no-Waydroid, no-NVIDIA and
iptables-legacy-first-install cells. The
prerequisite/package guide landed (S2), the setup result now fails on an inactive rootd and
prints the remaining first-run commands (S5/S6), setup writes are journaled with `--dry-run`
and reverse-order rollback (S4), and `bdroid setup` is the single documented pkexec entry
point (S8). A development-host guest run verified DNS/HTTP/HTTPS behind UFW-nft and direct
`iptables-legacy`; the product rootd start path is live on the development host
(runtime-bound create → start/session → DNS and HTTP/HTTPS 200 behind UFW-nft). The no-write
preflight (`setup --check` / `doctor --preflight`) and the firewall backend
selection/per-bridge rules landed; the live-bench findings and the S1–S9 hardening list are in
[`plan/setup-testing.md`](plan/setup-testing.md).

**Goal.** Clean machine → `bdroid setup` → runtime/image → create/start/session/ADB, and a
removal that leaves no units/socket/policy.

Work:

- `bdroid setup` → `pkexec bdroid-rootd admin setup`: uid allowlist, `/etc/bdroid/rootd.toml`,
  systemd units `bdroidd` (user) and `bdroid-rootd` (system), runtime dir, image seeds, udev
  for udmabuf (landed), and rootd/user activation (landed: inactive rootd fails setup);
- no-write preflight (`setup --check` / `doctor --preflight`) — landed; checks kernel/binderfs,
  LXC, Wayland, GPU/render node, disk, firewall backend, Waydroid/WDN assets and the existing
  install;
- GPU prerequisite reporting: render node, udmabuf, WDN staged roots and vendor image, with
  the exact upstream setup command when one is missing;
- network (landed and live-checked): detect UFW-nft vs iptables-legacy, install input
  `53/udp+tcp`, `67/68` and route in/out per bridge at container start, publish the rule
  status for `doctor`, and refuse a start whose rules are incomplete; no warning-and-skip.
  Guest DNS/HTTP/HTTPS passed behind UFW-nft and direct `iptables-legacy`; the product rootd
  start path is live too (runtime-bound create → start/session → DNS and HTTP/HTTPS 200);
- first-run output (landed): print the exact `runtime install`, `image download|install`,
  `image use`, `create`, `start` and `session` commands, omitting satisfied steps; non-zero
  exit when activation failed;
- `install.sh`/package layout (landed: checksummed artifact, `/usr/bin` binaries,
  `/usr/lib/bdroid` manifest, no Rust on the target), `bdroid uninstall` (plain and `--purge`
  live), `bdroid doctor` per prerequisite;
- idempotent setup (landed); journaled changes, `--dry-run`, rollback on partial failure
  (S4, landed); no silent root;
- remove only owned rules/units/files; preserve user data unless asked.

Acceptance: clean host with the documented prerequisites → `setup --check` → setup → doctor →
runtime/image → create/start/ADB; every missing prerequisite is named before writes; guest DNS
and HTTP work behind both UFW-nft and iptables-legacy; repeat setup safe; failed setup rolls
back; uninstall leaves no units/socket/policy.

Depends on: C2–C4. Risks: distro-specific packaging, firewall backends, security review.

### F — real CLI acceptance

**Status:** live subset passed: setup/doctor, runtime/image install, create/start/session,
static IP, authorized ADB shell, libndk and libhoudini install/verify/remove with an
arm64-only APK, three instances with three concurrent, independent stop, 20-cycle soak
(27-patch runtime, flat counters), ADB install/uninstall of a real APK (F-Droid), GPU/VRAM
counters from the matrix (four and five exceed this host's guest concurrency), plain uninstall
and `--purge`. Outstanding: a product-owned soak runner.

Run the product, not fixtures:

1. `cargo xtask ci`;
2. `bdroid doctor`, `setup`, runtime/image install;
3. create/start/session on a real Waydroid runtime;
4. ADB connect/install/uninstall/shell;
5. translator install/verify with an ARM-only APK; remove;
6. two instances: ports/IPs, GPU/VRAM, stop-one;
7. 20-cycle soak with counters; evidence directory;
8. uninstall cleanup.

Acceptance: every command exits 0; negative cases return stable kinds/remedies; evidence is
real hardware, not fake.

### G — shell and desktop

**Status:** shell v0 live: per-instance Smithay compositor, fixed Android output,
`stretch|fit|native`, resize, F11, pointer/keyboard input, daemon handoff; two concurrent
instances presented frames. Keymap engine and `bdroid keymap` CLI landed; S5 passed
live on 2026-11-15 (a bound key opened Android's notification shade). FPS mouse-look passed live
the same day on the scoped Smithay fork (ADR-0025): pointer lock, relative motion and recenter.
Dual-touch recentering landed and is unit-tested. Per-mapping touch `acceleration`/`knee` and
a one-recenter frame cap landed and are unit-tested; the live feel in a touch-only game is
still untuned. Relative FPS look is an opt-in path through Waydroid's native pointer FIFO
(ADR-0026); app-level delivery and a real pointer-capture game are proven. Touch remains the
default. The Tauri launcher is live and packaged (`bdroid-desktop` with desktop entries and
icons); its Settings screen picks the default display mode for new instances, the sidebar
default and records all four shortcuts, and the instance card changes that instance's mode.
Open live evidence (not unimplemented features): the live check of the sidebar, the mode
selector/default and the key recorder, the keymap editor/HUD live check, and the Mesa and
`angle`/`native` cells. The input live gates are closed; remaining touch-feel tuning is a
polish item, not a panel gate.

- `bdroid-shell`: Smithay, fixed Android resolution, `stretch|fit|native`, configurable
  fullscreen/sidebar keys (F11/F10 defaults), scrcpy-mask controllers injected as `wl_touch`,
  in-process egui sidebar/overlay (ADR-0004, ADR-0005, ADR-0006);
- `bdroid-core`: shared scrcpy-mask JSON parser and binding names (ADR-0017);
- Tauri launcher: runtime manager cards, wizard, instance details, error remedies; applies
  `webkit2gtk-nvidia-quirk` before WebKit init (ADR-0005) — **live and packaged**;
- egui in-shell sidebar/editor/HUD: quick navigation, a full keymap editor and an
  input-transparent controller overlay in the shell frame, not separate webview windows
  (ADR-0005, ADR-0050); `user.language` is shared with the launcher through `config.toml`;
- shell/desktop consume the API; they do not own state.

Acceptance: the guest presents real frames in the host window; pointer and keyboard input
reach Android; F11 and resize work in all three scale modes; a bound key produces a visible
touch in a real app (S5); FPS mouse-look rotates the camera with the pointer locked, recenters
at the screen edge and releases on Escape/focus loss; focus loss leaves no stuck touch; the
keymap editor saves a profile that the running game reloads, and the HUD draws over the guest
without taking a click; the launcher runs as a separate Tauri process; the sidebar/editor/HUD
render over the guest, consume their own clicks, and do not regress frame pacing; S4a/S4b are
measured live; `direct` remains a fallback.

## 4. Release milestones

The plan moved ahead of itself: the shell and the packaged launcher shipped earlier than this
table once assumed. It now records what a tag may claim, not the old build order. Publishing a
tag is mechanical; [`release.md`](release.md) is the procedure.

| Milestone | Must have | Explicitly not required |
|---|---|---|
| 0.1 (first GitHub Release) | setup/`doctor`/uninstall, runtime install/use/rollback, official image catalog and per-instance binding, `create`/`start`/`stop`, per-instance ADB, libndk and libhoudini, `nvidia-prolapse`/`glibc-shim`/`venus`, shell window with keymaps, the HUD/editor and the sidebar strip, packaged `bdroid-desktop`, checksummed artifact + `install.sh` | mesa on AMD/Intel (no hardware evidence yet), mixed renderer roots, product soak runner, rootd sandbox restoration |
| 0.2 mesa | mesa runtime on AMD/Intel, live on real hardware | non-mesa renderers |
| 0.3 mixed | per-instance vendor images and mixed renderer roots on one farm | shell polish |
| 1.0 | rootd security review closed (`openat2`, 0660 group socket, mount helper), product soak runner, `troubleshooting.md` and `gpu.md` generated | out-of-scope features |

Before any tag: `cargo xtask ci` green, a `CHANGELOG.md` entry under the version, an artifact
staged by `cargo xtask package`, and `status.md` updated so the release notes cannot claim more
than the evidence does.

## 5. Cross-cutting gates

Every phase:

- schema changes carry `schema_version`; released-version migrations are required only once a
  released version exists; pre-release development data may be recreated;
- no new source of truth; protocol DTOs in `bdroid-proto`, schemas documented;
- `cargo xtask ci` green; budgets respected; one runnable check per non-trivial branch;
- rootd changes need explicit security review: allowlist, path confinement, no network,
  closed operation set;
- docs updated: `status.md` (live/fake), `roadmap.md`, plan doc, ADR if contract changes;
- no personal data in commits.

## 6. Risks

| Risk | Mitigation |
|---|---|
| rootd security drift while growing lifecycle | closed operations, admin only for new bytes, review each PR |
| two runtime families diverge | manifests/capabilities; CI builds both; no mode branches in the patch |
| image downloads/provenance | pinned hashes, size limits, admin install; no silent source |
| fake tests become the only proof | F gate: real hardware acceptance and evidence |
| per-instance vendor image complexity | C4 first; no mixed claim before it |
| shell scope creep | G after F; shell consumes API only |
