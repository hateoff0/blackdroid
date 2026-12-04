# Implementation status

> Snapshot: 2026-12-04 · `main`. This page is the only implementation-status claim. Target
> contract: [`architecture.md`](architecture.md); plan: [`roadmap.md`](roadmap.md); budgets:
> [`development.md`](development.md). Decisions: [`adr/`](adr/).

## Working today

| Area | What works | Where |
|---|---|---|
| CLI | `doctor`, `gpu` (host mode, modes, recommendation), `gpu verify NAME` (guest renderer and display path), `bench NAME [--seconds] [--package PKG]` (frame timing, jank, stalls, coverage), `trace NAME [--seconds] [--package PKG]` (stutters correlated with `logcat -v monotonic`), `crash NAME [--package PKG]` (newest tombstone or Java crash), `apk inspect FILE [--instance NAME]` (package, version, launcher, ABIs, translation verdict), `update check [--refresh] [--base-url URL]` (newer runtime/image builds and the install commands), `health NAME [--repair]` (session, composer, boot, IP, ADB, guest audio and network; `--repair` re-adds missing own firewall rules), `library`, `daemon status`, `config`, `create [--dry-run|--yes|--offline]`, `container start`, `start`, `stop`, `session`, `ls [--wide]`, `info`, `logs [--shell|--rootd]`, `adb …` (including `pull`/`screenshot`), `translator list/download/use/remove/verify`, `runtime list/patches/download/install/remove/use/default/rollback`, `image list/download/install/remove/use`, `cache list/clean`, `keymap path/show/validate/init`, `setup`, `uninstall [--launcher|--keep-data|--purge] [--yes]`; `--json` failures carry `message`/`hint`/`kind`/`exit_code`, and exit codes follow plan/ux.md (0/1/2/3/130) | `crates/bdroid-cli` |
| Daemon | JSON-RPC/NDJSON over UDS, hello-first, instance list/plan/create/status/up, live state and live ADB port, server-pushed state and window events (`events.subscribe`, bounded queues + `daemon.lagged`, `instance.state`/`window.state`), `ui.detached` window-state reporting, downloads as cancelable operations (`op.progress`/`op.done`/`op.cancel`), `gpu.status` inventory, bounded `logs.tail` plus `logs.subscribe` (the tail, then followed lines on one connection), runtime catalog/provenance and image/translator listing and selection, unprivileged artifact cache, per-instance runtime resolution, ADB serial selection, structured ADB shell results | `crates/bdroidd` |
| Root service | uid allowlist (`SO_PEERCRED`), instance prepare/reset, container start/stop/status, guest network (DHCP first, a waited static fallback that also fills the guest interface table, per-bridge DHCP/DNS/forward firewall rules with UFW/direct backend selection, and an explicit idempotent repair of those own rules), runtime/image binding and use, install preflight (tree version + `patches.json` feature versions, duplicate-id policy), DBus policy, translator apply/remove, ADB key staging, relative-pointer helper lifecycle, stale-process cleanup | `crates/bdroid-rootd` + `bdroid-pointer` |
| Protocol | JSON-RPC envelope, stable error kinds, instance/runtime/image/translator/ADB/cache DTOs, create-time plan, `AdbOutput` with `exit_code`/`stderr`/`timed_out`/`truncated` | `crates/bdroid-proto` |
| Core | paths, instance names, `instance.toml` schema 3, registry, runtime/image manifests, scrcpy-mask keymap profiles and bindings | `crates/bdroid-core` |
| GPU | product renderer names (`mesa`, `nvidia-prolapse`, `glibc-shim`, `venus`) with `native_gl` split out, host-wide switch through waydroid-nvidia, `--gpu-mode auto`, legacy letter-name migration, host asset report with the active base-cfg mode, per-instance Mesa, guest renderer/display verification from SurfaceFlinger and logcat | proto + core + rootd + CLI |
| Client | sync NDJSON client with socket-startup retry and a 900 s read timeout (overridable per call); `subscribe()` turns one connection into a push stream; blocking `download_*` waits on `op.done`, `start_*_download` + `Subscription` expose progress | `crates/bdroid-client` |
| Setup | privileged allowlist/dirs/systemd units, udmabuf udev rule, rootd activation with a non-zero exit when inactive, journaled `setup` with `--dry-run` and rollback, GPU-matched runtime provisioning (newest catalog bundle of the detected family, `--no-runtime`/`--runtime-family`/`--runtime` overrides, automatic failures keep host setup), first-run `next:` commands after provisioning, `uninstall [--launcher|--keep-data|--purge] [--yes]` (launcher-only keeps daemon/CLI/data; keep-data removes components but not data; purge also drops the user cache, logs and config), expanded `doctor` (binderfs registration, Wayland socket, GPU render node) | rootd admin + CLI |
| ADB | per-instance server on a port allocated while the instance runs (5555–5599) and released on stop, `--no-adb`, DHCP guest IP via rootd with a waited static fallback, automatic key staging, `-s <ip>:5555`, install/uninstall/shell/pull/push/screenshot/ui-dump; a guest non-zero exit is a result with stdout+stderr+`exit_code`, not an RPC error; binary and XML artifacts go to host files with `bytes` + `sha256` | rootd + daemon + CLI |
| Translators | create-time default `auto` (Intel x86_64 → libhoudini, other x86_64 → libndk, ARM → none) stored as a concrete value; `list` shows the compiled pin table, SHA-256/size, cache state, instance bindings and the host `auto` reason; `download` caches libndk/libhoudini without touching an instance; `use auto|none|…` applies a cached payload or a local source; props in `waydroid.cfg` **and** `waydroid_base.prop`; verify ABI; remove | rootd + daemon + CLI |
| Runtime registry | static `runtimes.toml` catalog (public `blackdroid-runtimes` default, `--base-url` mirror or `file://`, `BDROID_CATALOG_DIR`), cached index, `runtime download` of a verified archive or file-by-file tree into the user cache (archive hash, traversal/symlink checks, bounded unpack), admin install/remove with hashes/atomic staging, local-first list with installed/cached/available states, per-instance `use`/`rollback` | rootd + daemon + CLI |
| Images | official OTA catalog, one `image.view` inventory (installed/cached/available + `used_by`), download split from install, `--base-url` mirror or `file://` offline tree, local/URL bundle install, remove, per-instance view/`images_path`, runtime-requirement checks | rootd + daemon + CLI |
| Shell | per-instance Smithay compositor (`display.mode=shell`), fixed guest output, `stretch|fit|native`, resize, configurable fullscreen/sidebar keys (F11/F10 defaults), pointer/keyboard input, scrcpy-mask controllers injected as `wl_touch`, per-app profiles selected by the foreground package, editor auto-pause (an Android text editor suspends bindings, lifts touches and passes the physical keyboard through), opt-in mouse-as-touch, mouse and pad cast spells, FPS mouse-look with pointer lock (touch with per-mapping acceleration and a per-frame delta cap, or opt-in native relative pointer), gamepad input through evdev (`G-*`, `JoyStick`, hotplug, no grab), in-window egui sidebar v1 (a 56 px icon strip on the left or right from `user.panel_position`, lucide icons shared with the launcher, shown by default, configurable key toggles; back/home tap the guest seat, recents taps `KEYCODE_APP_SWITCH` through adb, and the keymap button opens the modal editor; buttons that do not fit the strip height collapse into an ellipsis opening a transient mini-bar beside it; the strip takes window space so the guest is rescaled beside it, its clicks and wheel are consumed while the keyboard stays with Android, no close button), keymap HUD and editor (ADR-0050): the HUD draws every bound controller over the guest at the profile's `overlay_opacity` and never takes input; the 300 px editor replaces the strip on the same side, reflows the guest, edits all implemented controller types, drags markers, manages default/per-app profiles, preserves unknown JSON fields, saves atomically, and pauses/releases the keymap and cancels touches while open; the UI language follows `user.language` in `config.toml` every 500 ms, socket handoff and daemon supervision (an unrequested shell exit stops the instance), window close detaches and keeps rendering offscreen (ADR-0033); title `blackdroid (<name>)`; `display.mode=headless` runs the same compositor without a window, renders to an offscreen EGL target and exposes no host input (ADB-only, ADR-0032) | `bdroid-shell` + `bdroid-panel` + `bdroidd` |
| Clipboard | host↔guest text through Waydroid's `waydroidclipboard` binder service; the daemon writes a `pyclip` shim that keeps the host display when the session's `WAYLAND_DISPLAY` is the per-instance shell socket, and `bdroid setup` installs `wl-clipboard` | `bdroidd` + runtime |
| Launcher | Tauri 2 + Vue 3 window with Instances, Runtime, Images, Doctor and Settings screens; one generic RPC bridge over `bdroid-client`, live event subscription and streamed instance logs, window state and optional start at login; Settings switches the host-wide GPU mode and native GL, checks runtimes and images against the catalog on demand or at launch, and removes only the launcher, all software with data kept, or everything; packaged as `bdroid-desktop` with desktop entries and hicolor icons | `apps/desktop` |
| Logging | rootd phase log, per-instance `init.log`, daemon/session log rotation at 8 MiB | rootd + daemon |

## Live evidence

Host: 2026-12-01, example-gpu, LXC 7, WDN 0.2.0-1 (`nvidia-prolapse` vendor image
v0.2.0), one Waydroid runtime bundle + image set.

### 2026-12-04

- Launcher polish landed: an opt-in tray with close-to-tray and hidden autostart, the Settings
  tab rework, the instance list/page layout, and the Runtime/Images/Doctor inventory screens
  including cached ARM translator removal. `cargo xtask ci` is green; unit tests cover the
  tray plan and preference, the autostart entry and the keymap startup path. Translator removal
  was exercised against a mocked launcher. The live tray click-through, a real translator
  cache removal and the three inventory pages in a launcher window were not exercised on the
  host; the clean-host smoke remains pending.

### 2026-12-03

- `bdroid health` now also reports the guest audio stack and can repair the one network
  layer rootd owns. It counts `AudioFlinger not published` lines in the recent logcat
  (five or more is a wedge; one or two are normal at boot) and labels the signal `unknown`
  when ADB is off. `--repair` re-adds only blackdroid's missing per-bridge input/forward/
  mangle rules; it refuses when the instance is stopped, the bridge is down, or dnsmasq is
  not running. Live: shell1 reported `audio: ok` with zero marker lines and `--repair` was
  a no-op on the already-complete rules; the insert/publish path is unit-tested with a fake
  firewall program.
- First-run defaults changed: `bdroid setup` installs missing distro packages unless
  `--no-deps` is passed, and `install.sh` asks once, passes `--yes` through to the AUR offer
  and hands setup the terminal. A no-TTY fresh install exits 1 unless `--no-setup`. The CLI
  parser tests and `sh -n install.sh` pass. Live: the rebuilt installer ran the privileged
  setup in its root process and completed the whole run with one password prompt. The root
  pass wrote the units, udev rule and allowlist, installed the missing `wl-clipboard`, and
  printed `setup: ok` and `activation: bdroid-rootd.service active`; the user pass did not
  raise a second pkexec. `bdroid --version`, `bdroid setup --check` and `bdroid doctor` were
  green afterwards. The earlier failure was a second pkexec under `runuser` ending in
  `polkit-agent-helper-1: ... No session for cookie`; the installer now keeps that pass in
  the root process and leaves only the AUR/user steps to the second one. The `curl | sh`
  AUR prompt was not re-run.
- Setup and create install cached artifacts through the daemon's running rootd socket, so a
  fresh install does not raise a second pkexec prompt. The client path is unit-tested; the
  real GPU-swap path stays unreproducible on this host's single render node.
- CLI downloads now print phase, bytes, speed and ETA; `create` and `setup` show runtime,
  image and translator progress. The launcher Create dialog preselects the recommended GPU
  mode, stores `waydroid.gpu_mode`, and downloads and installs missing images with progress.
  Covered by `cargo xtask ci`; no large live download or desktop run in this slice.

### 2026-12-02

- Launcher Settings has an Updates card. It calls `bdroid --json update check` through a
  Tauri bridge, lists runtime and image deltas, keeps catalog warnings visible, and can run
  the read-only check at launcher startup (on by default, toggle in the card); the sidebar
  counts available updates. The CLI report shape was verified live against the daemon
  (`update check --json` returned `up_to_date` with empty arrays), and the store is
  unit-tested for manual refresh, the once-per-session automatic check and error recovery.
  The desktop window itself was not launched in this slice.
- `install.sh` is update-aware. A staged 0.0.9 install followed by a 0.1.0 artifact printed
  `updating bdroid 0.0.9 -> 0.1.0`; `--check` printed the installed version beside the
  artifact; a newer installed build made an automatic `--from-release` to an older release
  exit 1, while an explicit `--from-release v0.0.9` still downgraded. A staged
  `--no-desktop` install stayed launcher-free through a plain update, and `--desktop`
  re-added the binary and entries. An upgrade calls
  `bdroid setup --force`, because units, the udev rule and the allowlist are
  setup-owned and a configured host otherwise skips the privileged pass. The forced pass is
  unit-tested (`setup_needs_admin`) and the shell is `sh -n` clean; the real `/usr` admin pass
  was not live-run because restarting the host's rootd needs a password. A no-terminal
  upgrade prints `bdroid setup --force` and exits 1 instead of claiming
  success. Runtime and image builds stay explicit and are named by `bdroid update check`.
- Catalog image downloads now satisfy the runtime requirement. `runtime.toml` names image
  roles (`official-a13`, `nvidia-a13|official-a13`), but the official catalog names a set
  after its build (`official-x86_64-GAPPS-MAINLINE-<hash>-<hash>`), so `create` used to plan
  `official-a13`/`nvidia-a13` downloads that the catalog cannot serve. The plan resolves a
  role to the first installed, cached or catalog image whose channel and Android major match,
  and rootd applies the same rule when it validates an explicit binding. A requirement that
  matches nothing is a plan error with the `image list --refresh` remedy. Live: a dev daemon
  with the host's cached catalog resolved the NVIDIA runtime to
  `official-x86_64-VANILLA-MAINLINE-053552725bf4-91663c337013` instead of
  `official-a13`/`nvidia-a13`; explicitly passing the GAPPS build was accepted. The fixture
  covers installed, cached, catalog-only, explicit, and foreign-channel cases. Also fixed:
  `bdroid setup` no longer prints `image use` after `create` (create binds the image itself),
  and official downloads store Android `13` rather than the Lineage version `20.0`, with old
  manifests normalized on listing.
- Editor auto-pause landed. The foreground monitor asks `dumpsys input_method` for
  `mInputStarted`, a focused window and a non-null `mServedInputConnection`, and writes
  `<instance>.ime` next to the foreground marker. The shell suspends bindings, lifts
  synthesized touches, releases the pointer lock and held guest keys, and restores FPS look
  when the editor closes. Live check on the host with a dev daemon and shell from
  `target/release`: focusing the Settings search field wrote `1` to `<instance>.ime` and the
  shell logged `key bindings paused`; Home cleared the marker and the shell logged
  `key bindings resumed`. The home screen reports `mInputStarted=true` with
  `mServedInputConnection=null`, so it does not pause. The live run caught a real difference
  from the fixture: Android 13 prints `mInputStarted=true mInputViewStarted=…
  mCandidatesViewStarted=…` on one line, so the parser reads only the first token and a test
  uses the real line. Tests cover the parser, marker publication and the keymap
  suspend/resume path. Not yet exercised in a game chat.
- `bdroid bench NAME [--seconds]` landed. It reads the foreground package from
  `instance.status` (or `--package` in `direct` mode, where no shell monitor runs), lists
  SurfaceFlinger layers, probes candidates with `--latency` (a name match is not enough: window
  records and some app layers return no frames) and samples at an interval derived from the
  refresh (`128 × refresh × 0.45`, clamped to 80–1000 ms). Intervals come only from
  consecutive frames inside one snapshot and are deduplicated by start frame;
  jank is measured against the game's median period, not the display, stalls over 1 s stay out
  of the percentiles, and capture coverage is reported. Live: the Settings UI on a running
  guest, 35 snapshots, 1826 intervals, coverage 82%; `--json` returned the same fields. Not
  yet run against a game.
- `bdroid trace NAME [--seconds]` landed. It reuses the bench layer selection and sampling,
  then pulls `logcat -v monotonic` (same `CLOCK_MONOTONIC` as the frame timestamps) before,
  during a detected stall, and after the run. Lines are deduplicated across pulls, classified
  by a fixed set of signatures (ANR, crash, network, ad stack, pause, ARM translation,
  lock/binder/main-thread, composer, GC, input path) and matched to each stutter with a
  ±100 ms window; unmatched lines are dropped, and a stutter with no evidence is reported as
  unexplained. Live: the launcher on a running guest, 4 s, 1055 intervals; the log path was
  checked with an injected `art` line. Not yet exercised on a real game stutter.
- `bdroid crash NAME [--package]` landed. It scans the user-owned tombstone directory of the
  instance (readable while the daemon is down), takes the newest tombstone whose `>>> ... <<<`
  process or `Cmdline:` matches the package (subprocesses included), and prints the header,
  cause, signal and top frame. Java crashes have no native tombstone, so an empty scan falls
  back to the last matching block in `logcat -b crash`. Live: a running guest with 100
  tombstones, newest `system_server`, package filter to `com.android.settings`, and `--json`.
- `bdroid health NAME` landed. It combines rootd's container state with `/proc` scans for the
  per-instance `waydroid.py -n NAME session start` process and the guest composer, matched by
  its LXC cgroup so two instances cannot be confused. Composer start time is compared with
  the session: more than a minute later is a stale binder connection, not "healthy". IP comes
  from ADB status or the dnsmasq lease; ADB is proved with a guest `echo`, and a disabled ADB
  is not counted as a fault. The network line reads the instance bridge, the dnsmasq bound to
  it and rootd's published per-bridge input/forward/mangle groups, so a running guest with no
  DNS names the broken layer; a stopped guest is not judged on network. Read-only by
  default (`--repair` is the explicit exception), exits 1
  when unhealthy, `--json`. Live: shell1 green; the dead/stale paths are unit-tested and were
  not forced on the running guest. The unpublished-status path was forced with a socket
  override; the incomplete-rule path is unit-tested.
- `bdroid gpu verify NAME` landed. It reads the guest's `GLES:` line from
  `dumpsys SurfaceFlinger` and a filtered `logcat` sample, reports the renderer and the
  display path as separate verdicts, and exits 1 when either is not usable. Nine parser
  tests cover SwiftShader, ANGLE-on-SwiftShader, Venus/NVIDIA, AMD/Intel/virgl, an
  unrecognised renderer, a missing line and the hybrid dmabuf/composer failure. Live on
  `shell1`: NVIDIA ANGLE hardware and a clean display path. The first run found a false
  unknown: a successful but empty `logcat` sample was classified as missing, so a healthy
  guest exited 1; a successful read with no error lines is now a clean path and only a
  failed read is unknown.
- Host clipboard landed. `bdroidd` writes `~/.local/share/bdroid/python/pyclip.py` and puts
  that directory first on the Waydroid session's `PYTHONPATH`; the shim reads
  `BDROID_HOST_WAYLAND_DISPLAY`/`BDROID_HOST_XDG_RUNTIME_DIR` and runs `wl-copy`/`wl-paste`
  against the host display. `wl-clipboard` is now a required host check and setup package.
  Live on the host: a standalone service using the shim registered `waydroidclipboard`,
  `getClipboardData` returned the host clipboard over binder, and `sendClipboardData`
  replaced it; the guest's private selection stayed unchanged. The first session predated
  the daemon change; after a live `stop`/`start`, the session carried the shim on
  `PYTHONPATH` and the host display variables, and the guest's `waydroidclipboard` service
  returned the host clipboard and replaced it in both directions. Text only; images are not
  bridged.
- `bdroid apk inspect FILE [--instance NAME]` landed. It reads the APK's ZIP directory and
  the binary AXML manifest itself, without aapt: package, version, launcher activity, native
  ABIs and the translation verdict. Only the root `<manifest>` is trusted, an enabled
  `activity-alias` is reported as the launcher, and a disabled alias falls back to its
  target. `--instance` reads that guest's translator. Live on the host: a multi-ABI game was
  `native`; the ARM-only Godot APK was `needs_translation`, and with `--instance shell1` it
  was `translated by libndk`; HTMLViewer and Settings were `universal`; a text file exited 1
  with a clean "not a valid APK archive". Tests cover UTF-8 and UTF-16 string pools, a nested
  manifest spoof, disabled aliases, ABI verdicts and a deflated test APK.
- `bdroid update check [--refresh] [--base-url URL]` landed. It compares the newest installed
  runtime per family and every official image bound to an instance with the runtime/OTA
  catalogs, and prints the newer id plus the exact download/install commands. Read-only;
  nothing is downloaded or installed. Bundle versions compare numerically (`0.10.0` >
  `0.9.0`), a catalog older than the installed build is not an update, and an unused image is
  not reported. Live on the host: the public catalog said `up to date`; a local `file://`
  catalog with `blackdroid-nvidia-0.2.0` reported `blackdroid-nvidia-0.1.0 -> 0.2.0 (default,
  used by 1)` with the two commands, in human and `--json` form. The public catalog indexes
  were refreshed afterwards. Tests cover numeric versions, family separation, an older
  catalog, a different image build, an installed current image, and unused/custom images.
- Guest display robustness landed. `container.start` and `prepare` re-resolve `drm_device`
  for the runtime family (NVIDIA by driver, Mesa by exclusion, keeping a current node that
  still matches) and write both the cfg and the `gralloc.gbm.device` boot prop;
  `apply_waydroid_options` pins `persist.waydroid.use_subsurface=false` in the cfg and the
  boot prop on every start. Live: the resolver read the real `/dev/dri` and matched the
  running `shell1` node (`renderD128`); a copy of its cfg with `renderD199` was rewritten in
  both the cfg and `waydroid_base.prop`, and a synthetic two-GPU inventory replaced a stale
  node with the NVIDIA one. The running guest already used the same effective subsurface
  value: `getprop` was empty and the hwcomposer's `property_get_bool` default is false
  (disassembled); the host compositor is Smithay's `CompositorState`, which provides
  `wl_subcompositor`. The running daemon predates the change, so the first real start through
  the new path is the next daemon restart. Tests cover family selection, a renumbered node,
  an unknown driver, a current node left alone, and the cfg/prop rewrite.
- `0.1.1` release pass. `cargo xtask ci` is green; `cargo xtask package` produced
  `bdroid-0.1.1-x86_64-unknown-linux-gnu.tar.gz`, and `install.sh --check` reports the
  installed 0.1.0 beside the 0.1.1 artifact. A staged 0.1.0 install upgraded to 0.1.1 with
  `updating bdroid 0.1.0 -> 0.1.1`; a fresh staged install wrote all six binaries, both
  desktop entries and a 0.1.1 manifest. A live `crash | head` exposed a panic on the closed
  stdout; SIGPIPE now has its default disposition, so a closed reader exits 141 quietly.
  The clean-host smoke on a second host (`docs/release.md` §3.6–7) is still pending.
- Live instance logs landed. `logs.subscribe` answers with the current tail and the byte
  offset just past it, then follows the file on the same NDJSON connection; a blocked reader
  thread ends the follower, and a shrinking file is treated as rotation. The daemon test
  opens a real socket pair, reads the tail, appends a line and receives it as `log.line`.
  Live: a fresh `bdroidd` 0.1.1 on a temporary socket advertised `logs.subscribe`, acked the
  `first` tail and delivered an appended `second` as `log.line`. The launcher card uses a
  channel instead of `logs.tail` and ignores messages from a replaced stream; the window
  itself was not run.

### 2026-12-01

- `gpu.status` now carries the host's active renderer from the base `waydroid.cfg`.
  Live: a fresh daemon answered `host_mode: glibc-shim` from the real
  `/var/lib/bdroid/waydroid.cfg`, and `bdroid gpu --json` printed the same value beside the
  four product modes.
- `uninstall --launcher` removes only `bdroid-desktop` and its entry/icons; a fixture test
  proves `bdroidd`, `bdroid-pointer` and the `bdroid-shell` entry stay. The Settings card
  wires it and the full `--purge --yes` form through `host_action`. A live `/usr` run still
  needs an interactive pkexec prompt.
- Staging install: a full `install.sh --prefix` then `--no-desktop` removed the launcher
  binary/entry/icons, kept the shell entry/icons, and wrote a five-binary manifest.
- `blackdroid-runtimes` now carries the full `blackdroid-patches-0.1.0` source set in
  `patches/0.1.0/`, a `rebuild.sh` that checks both the series and the squashed patch, a
  source-asset build script and a CI workflow. A fresh GitHub clone rebuilt tree
  `3e15dde6…`, the extracted source archive rebuilt the same tree, and two source builds
  were byte-identical.
- `blackdroid-runtimes/docs/bundle-format.md` and `scripts/build-bundle.py` rebuild both
  families from a verified tree. The 0.1.0 run reproduced both `runtime.toml` files, the
  shared payload `SHA256SUMS` and `bundle_sha256` `b9cfa6ca…`; two deterministic archive
  builds were byte-identical. The source assets and the moved `runtime-0.1.0` tag are
  published. A fresh download of the six release assets passed `sha256sum -c`, the extracted
  source archive rebuilt tree `3e15dde6…`, the published Mesa bundle reproduced
  `bundle_sha256` `b9cfa6ca…`, and the `verify` CI run passed.
- `blackdroid-runtimes/CONTRIBUTING.md`, the patch proposal issue form and the pull request
  template encode the immutable-set rule and the required base, precondition, feature ID,
  tree hash and test evidence; `docs/patch-policy.md` links them.
- `bdroid runtime patches ID` reports the manifest base, patch-set name, tree, waydroid-nvidia
  version and feature versions for an installed or cached runtime. The daemon answers the
  read-only `runtime.patches` call from the bundle manifest; a missing or broken manifest is
  an error with the next command, not a partial row. Unit tests cover installed, cached and
  unknown ids.
- `bdroid setup` on the configured host printed
  `setup: host is already configured; no privileged step needed` and exited 0 without a
  pkexec prompt (live, `--no-runtime`); the second prompt the `install.sh` yes-path used to
  raise is gone when the host is already configured.
- Arch AUR offers: `bdroid setup` proposes `binder_linux-dkms` (kernel
  binder missing) and `waydroid-nvidia-bin` (NVIDIA family, no staged root) via yay/paru or
  the AUR snapshot + `makepkg -si`, user-side after terminal consent, with Secure Boot,
  `--json`, no-TTY and `--no-wdn` gates and a manual command on every decline. `install.sh`
  asks once and passes `--yes`, which covers the offer. Unit tests cover candidate selection;
  live on this host the offer is correctly silent (binder present, WDN staged) and
  `bdroid setup --no-deps --no-wdn` parses cleanly.
  The install path itself was not exercised end-to-end: this host already has both packages.
- The headless live check from the 2026-11-16 note ran: a temporary
  `bdroid create head1 --mode headless --offline` + `bdroid start head1` booted Android to
  `sys.boot_completed=1` and connected ADB at `192.168.241.66:5555` (~26 s), and
  `bdroid adb shell head1` answered `getprop` and `wm size`; the instance was deleted after.
- Release decision: `v0.1.0` ships without the clean-host smoke of `docs/release.md` §3.6–7
  (maintainer decision; staging, artifact checks and this host's live path are covered). The
  first clean installs are the live test — triage issues from fresh hosts with that in mind.

### 2026-11-27

- `runtime-0.1.0` is published in the public `blackdroid-runtimes` repo with Mesa and NVIDIA
  archives, `runtimes.toml` and `SHA256SUMS`; the HTTPS catalog and both archive hashes were
  checked against the release. `bdroid runtime list --available`, `runtime download` and
  `runtime install` were exercised against it, and the installed bundle landed under
  `/var/lib/bdroid/runtimes`.
- `bdroid setup` now provisions the matching runtime after host setup: it maps the detected
  GPU family with the `--gpu-mode auto` policy, downloads the newest catalog bundle through
  the user daemon, installs it via rootd and makes it the default. `--no-runtime`,
  `--runtime-family mesa|nvidia` and `--runtime <id>` override; an automatic catalog/network
  failure leaves host setup intact and prints the retry command, while an explicit id fails.
  `--check` reports the family, installed bundles and default without using the network;
  `--dry-run` prints the runtime plan. `next_steps` moved to bdroid-core so the CLI prints
  first-run steps after provisioning. Live: `setup --check` and `--dry-run` on the host
  report the NVIDIA family and the installed default; the end-to-end first-run provisioning
  still needs a fresh-host check.
- `bdroid uninstall` stops the user daemon before its binary disappears and reloads the
  removed unit; `--purge` also removes `~/.local/share/bdroid/cache`, instance logs and
  `~/.config/bdroid`. `install.sh` now requires `tar` and restarts the invoking user's
  `bdroidd` after an upgrade.

### 2026-11-25

- The keymap button opens a real editor, and playing shows a HUD (ADR-0050). The editor is a
  300 px modal inspector that replaces the strip on the same side, reflows the guest and draws
  markers over a dimmed preview; it covers all eleven implemented controller types, keeps
  `Unsupported` entries read-only but deletable, captures chords and mouse buttons, manages
  default/per-app profiles, preserves unknown JSON, and saves atomically with conflict
  detection. Dragging a palette item onto the guest creates a mapping on the first free touch
  slot. The keymap engine is released and paused while the editor is open; physical touches
  are cancelled so no finger stays down in the guest.
- The HUD is always drawn during play, consumes no input, follows the letterboxed guest area,
  and reads `overlay_opacity` from the active profile (default `0.5`, `0` hides).
- `user.language` (`system|en|ru`) is now a shared config key: the launcher reads and writes it
  through the typed config commands and refreshes on window focus, the shell follows the file
  every 500 ms, so a CLI change reaches open windows and a launcher change reaches the CLI's
  next run. `system` is resolved once by `bdroid-core`, not by the webview.
- `cargo xtask loc` no longer counts a test module that lives in its own file: `production_lines`
  skipped `#[cfg(test)]` items, but `tests.rs` reached only through `#[cfg(test)] mod tests;`
  carried no attribute and was counted as product. Five such files held 3136 counted lines.
  Unit tests pin the declaration scan.
- LOC budgets are rebased on the shipped tree (ADR-0049): every crate lands between 81 % and
  87 % of its budget, so a normal feature no longer trips the 150 % gate. The gate, the
  production-only metric and the ADR requirement are unchanged; `docs/development.md` and
  `docs/architecture.md` §4 carry the new numbers. 21 files still exceed the 500-line soft
  warning, which stays a warning.
- `bdroidd::shell::tests::session_start_creates_the_socket_before_the_guest_session` was racy
  inside the harness, not in the product. `executable()` runs each fake script once with
  `--warm-up` to get past ETXTBSY, and the scripts did not know that flag: the warm-up run
  wrote the capture file with the test process's own environment (the developer's
  `WAYLAND_DISPLAY`), and the fake compositor would have bound a socket and slept. The scripts
  now exit on `--warm-up`. The test also waits up to 5 s for the capture, because
  `start_session` returns once the container reports `Running` while the session command stays
  a background child. No product change: `start_shell` already waits for the compositor socket
  to accept before the guest session spawns.

### 2026-11-24

- The shell sidebar is now a BlueStacks-style icon strip. It occupies 56 px on the
  configured side (`user.panel_position`, launcher settings, default right) instead of
  covering Android: the guest viewport is the remaining rectangle and is rescaled when the
  strip toggles with F10. The strip has no margins or close button; back and home send the
  Android `Generic.kl` key codes to the focused guest seat, recents taps `KEYCODE_APP_SWITCH`
  through adb (`Generic.kl` 580 is outside the xkb keycode range the guest keyboard bridge
  can carry), the keymap button is a placeholder for the later overlay, and the keyboard is
  no longer captured while it is open.
- The strip's icons are the launcher's lucide set, drawn from the `@lucide/vue` path data
  by a small stroked path renderer. Buttons that no longer fit the strip height collapse
  into an ellipsis; the hidden buttons open in a transient mini-bar on the strip's inner
  side, drawn over Android, closed by any click outside it and by growing the window back.
- Direct mode now shows the guest. `instance.prepare` and a plain `container.start` write
  `waydroid.active_apps=Waydroid` to both `waydroid.cfg` and `waydroid_base.prop`, so
  hwcomposer runs in full-ui mode on the host compositor too; previously direct removed the
  property, hwcomposer destroyed its calibration window and the screen stayed empty while
  the instance reported Running. The now-unused display-mode argument was removed from
  `container.start` and the client method.
- `bdroid setup` now prints a `next:` image command that runs: the printed
  `bdroid image download --android-version 13` lacked the required `--official` source and
  failed with `E_INVALID_PARAMS`. The fixture pins the corrected sequence.

### 2026-11-23

- ADR-0026 and ADR-0030 real-game gates closed by a live user check: a real pointer-capture
  game read the native relative deltas, and a real directional ability's aim and cancel
  followed the mouse/stick.

### 2026-11-22

- The launcher is packaged. `cargo xtask package` builds `bdroid-desktop` from its separate
  Cargo workspace and stages the binary, two desktop entries and hicolor icons;
  `install.sh` installs them under `/usr/bin` and `/usr/share`; `setup` reports a missing
  launcher without failing and refreshes the desktop/icon caches; `uninstall` removes the
  package-owned entries, icons and binary. The window sets the GTK app id
  `dev.bdroid.desktop`, and the shell sets the Wayland app id `bdroid-shell`, so the desktop
  matches the entries and shows the icons. `setup` and `uninstall` also rebuild the invoking
  user's menu cache, so the entry appears without a relogin. Fixture tests cover the setup note
  and uninstall; the artifact passed `install.sh --check`, a live `/usr` install succeeded,
  the menu lists the packaged entry under System, and launching it starts the embedded Vue UI on
  Wayland (Instances showed `shell1` running with ADB 5555). A second launch focuses the
  running window instead of opening another copy. The first packaged build loaded the Vite
  dev URL and showed
  `Could not connect to localhost`; `cargo xtask package` now builds with
  `custom-protocol` and drops the launcher before rebuilding so `../dist` is embedded.
- Live packaged boot on the NVIDIA host: runtime `blackdroid-nvidia-0.0.0` (tree
  `3e15dde6`, 31 features) installed from the harness bundle, `shell1` booted Android 13,
  `bdroid up` connected ADB at 192.168.242.105:5555, and a 1280x720 screenshot showed the
  home screen. Rebinding from the old schema-1 bundle records no `previous_runtime_id`
  because a bundle the current code cannot load is not a rollback target.
- The `src-tauri` LOC budget is 600 (ADR-0047) for the launcher command bridge; the
  production metric and the 150 % gate are unchanged.

### 2026-11-21

- Patch sets are schema 3 and named `blackdroid-patches-<release>`; the git tree is the
  only content identity. `patches.json` (set, tree, Waydroid version, feature versions) is
  installed with the runtime and covered by `SHA256SUMS`; the patch count, patch-set hash,
  `BASE`, `SERIES` and schema 1/2 support are gone.
- Runtime bundles are schema 2 and named `blackdroid-<family>-<release>`; family `stock` is
  now `mesa`, and `[patch_set] features` is a map of feature ID to version. Install
  preflight reads `patches.json`, requires it to match the manifest, and requires
  `instance-images >= 1`, `private-root >= 1`, `data-image >= 2`; the source-needle checks
  are gone.
- `bdh bundle build` writes `runtime.toml` + `SHA256SUMS` from an installed harness runtime.
  The curated set has 31 patches: `suspend-policy` is dropped (the harness and product set
  `suspend_action` directly), `bus_suffix` is `instance_suffix`, the guest MAC uses 40 bits,
  and data-image v2 records a clean-stop marker (size, mtime, filesystem bytes) so the next
  start skips `e2fsck`/`dumpe2fs`; the product creates only a missing image and leaves
  fsck/grow/mount of an existing one to the runtime.
- `uv run pytest`, `uv run bdh patch check --apply`, `cargo test --workspace` pass. No GPU
  matrix cell was rerun at the time; the live boot on the new tree followed on 2026-11-22
  (above).

### 2026-11-20

- The launcher window is live. `apps/desktop` now has a Tauri 2 shell and a Vue 3 screen
  that loads `daemon.status` and `instance.list` through one generic `rpc` bridge over
  `bdroid-client` (the typed methods remain the preferred path). The WebKitGTK NVIDIA quirk
  runs before Tauri starts (ADR-0005). Live on the NVIDIA host: the window opened directly
  on Wayland, showed `daemon 0.1.0 · protocol 1 · 1 instances` and the stopped `shell1`
  row with its runtime, with no blank window; the first-run, runtime, image and instance
  flows are next. CI installs Bun and runs `typecheck`/`bun test` once `package.json`
  exists. A debug-only `mcp` feature adds the localhost `tauri-plugin-mcp-bridge` so an
  agent can screenshot, inspect and click the webview; release builds do not enable it.
- A launcher can see the host window. `instance.list` and `instance.status` carry an
  optional `window` (`open`, `detached`, `headless`), and the daemon publishes
  `window.state` on `events.subscribe`; the shell reports a close through the new
  `ui.detached(name)` call before it keeps rendering offscreen (ADR-0045). The daemon
  tracks `open`/`headless` on shell start and drops the field on shell stop. `window.open`
  reopens a detached window on the shell's live winit loop; the guest session is not
  restarted (ADR-0046). Live check: close then open kept the same boot id and foreground
  app.

### 2026-11-19

- The agent surface gained structured `adb install`/`uninstall` results (`output`,
  `exit_code`, `stderr`, `ip`, `serial`, `--exit-code`), user-data integrity metadata
  (`bytes` + `sha256` on pull/screenshot/push), `adb push`, `adb ui-dump --out`, typed
  ADB identity and `display_mode`/`foreground` in `status`/`info`, `bdroid wait
  --foreground`, `bdroid reset --data`, `bdroid input tap|swipe|text|key` (validated,
  shell-quoted wrappers over `adb.shell`), `bdroid schema` and `bdroid --help --json`
  (the command tree, flags, defaults, possible values, aliases and exit-code contract as
  JSON, with no daemon call). Reset refuses a non-stopped instance at both the daemon and
  rootd layers, removes `data.img` and the user session data dir, and keeps the instance
  file, overlay and shared images. `delete` now asks for confirmation unless `--yes` is
  set (and refuses `--json` or non-interactive use without it); `--force` only stops a
  running container. `uninstall --purge` confirms before stopping instances and needs
  `--yes` in `--json` or non-interactive use. Local failures now carry the same kinds: argument
  validation returns 2 (`E_INVALID_PARAMS`), a refused precondition or a missing `--yes`
  returns 3 (`E_PRECONDITION`), and a declined prompt returns 130 (`E_CANCELLED`). An
  unreachable daemon socket returns `E_DAEMON_UNAVAILABLE` with a doctor/start hint, and
  unexpected local failures return `E_INTERNAL`, so no CLI failure carries a null kind.
  `bdroid logs NAME [--shell]` tails the per-instance session or compositor log and
  `--rootd` the service log, locally without the daemon, from at most the last 2 MiB; a
  missing file is a precondition failure rather than an empty success. `bdroid schema`
  now also lists every stable error kind with the exit code it maps to. `bdroid bugreport`
  writes a local evidence directory — schema, registry, config, bounded log tails and a
  SHA-256 manifest — without the daemon, and refuses to reuse an existing path.
  `hello.features` now lists every method each socket dispatches, excluding `hello`, so an
  agent discovers the implemented surface at connect time; a source test pins the list to
  the dispatcher on both peers, and `daemon status --json` republishes the same list
  without a second call. Admin passthrough now honors `--json`: privileged output
  streams on stderr, a successful call prints one `{command, exit_code}` object, and a
  non-zero rootd exit becomes the usual error object with a mapped kind (2 usage,
  3 refused, 130 cancelled, otherwise 1), so an install embedded in `create` can no
  longer fail with an empty stdout; `translator verify --json` returns
  `{name, abilist, ok}`. `cargo xtask docs` now also generates `docs/protocol.md` from the
  daemon and rootd dispatch tables and `docs/data-formats.md` from JSON Schema published
  under `bdroid schema` for `instance.toml`, `config.toml`, `runtime.toml` and `image.toml`;
  CI fails when any generated reference drifts.
  Fixture evidence: fake-ADB tests cover package failure stdout/stderr, artifact digests,
  push, UI dump and the response cap; a rootd IPC test covers data-image removal; input
  tests pin quoting, key normalization and pre-connect validation; the CLI parser covers
  the reset, input and log scopes, the tail test pins line selection and the truncation
  flag, the bundle test pins log selection, manifest entries and the truncation flag, the
  feature tests pin `hello` to the daemon and rootd dispatchers, the admin test pins the
  JSON result shape and the exit-kind mapping, the translator test pins the ARM ABI check,
  the core schema test pins the four on-disk formats, and a schema test pins reset's
  required `--data`, nested `adb push`/`ui-dump` and create's value enum. The CLI
  LOC budget was raised by ADR-0037 after the surface reached 4793 lines, by ADR-0038 to
  5400 for the log reader, and by ADR-0039 to 5700 for the bundle.
- The RPC DTOs now publish generated TypeScript bindings. `bdroid-proto` derives
  `ts_rs::TS` behind the optional `ts` feature; `cargo xtask types` writes 84 types plus an
  `index.ts` barrel to `apps/desktop/src/api/generated/`, and `cargo xtask types --check`
  (part of CI) fails on drift. Request/response `params`/`result` are typed `unknown`,
  large integers stay JSON `number`, and a test scans `lib.rs` for a public DTO missing
  from the export list. The proto LOC budget was raised to 1400 by ADR-0041; the wire
  protocol is unchanged.
- Image inventory is one daemon call. `image.view` merges installed, cached and OTA
  catalog rows with `installed`/`cached`/`available` flags and `used_by` instance ids;
  an unreachable catalog is returned as `catalog_error` while the local rows survive.
  `image.catalog`, `image.list` and `image.cached.list` are gone, so the desktop imports
  one read contract instead of repeating the CLI merge. Fixture evidence: the view test
  merges an installed image, a cached image and a `file://` catalog; the daemon budget was
  raised to 6200 by ADR-0042 and the CLI dropped to 5576 lines.
- The daemon can push state instead of being polled. `events.subscribe` turns one
  connection into a stream of `Event`s (`instance.state`, `daemon.lagged`); every
  subscriber has a 256-event queue, and a slow client loses events without stalling the
  daemon. `Client::subscribe()` exposes the stream; the CLI stays synchronous. The client
  and daemon budgets were raised to 750/6600 by ADR-0043.
- Downloads no longer block the request. `image.download`, `image.download_official`,
  `runtime.download` and `translator.download` return `{op_id}` and publish
  `op.progress`/`op.done`; `op.cancel` stops the transfer within 100 ms and keeps the
  partial file, so the next run resumes. `Client::download_*` still blocks for the CLI by
  waiting on `op.done`, while `start_*_download` and `Subscription` expose progress to the
  launcher (ADR-0044). The client budget was raised to 800.
- The daemon now answers two read-only CLI surfaces a launcher needs. `gpu.status` returns
  the same renderer inventory as `bdroid gpu` (`GpuReport`: the four product modes and the
  recommendation), and `logs.tail` returns the newest 1–1000 lines of one instance
  session/shell or rootd log, validating the instance name instead of accepting a path.
  Doctor and admin writes stay CLI one-shot: a broken daemon cannot answer the diagnostics
  it exists for, and `pkexec` needs a foreground polkit agent. The log tail and its path
  helpers moved into core so the CLI, `bugreport` and the daemon share one reader.
- The lifecycle docs now match `instance.status`: states are listed without
  `Preparing host`/`Container`/`Android boot` substeps or per-instance disk use, which the
  daemon does not report. `show-full-ui` is removed from the product plan because
  `instance.prepare` already selects the guest's full UI with `waydroid.active_apps`; F11 is
  only the host window action. `Running` follows the LXC container and `boot_completed`
  reports the Android boot phase, so a live direct-mode window no longer reads `Starting`;
  `instance.up` still waits for the boot flag before connecting ADB (ADR-0048).

### 2026-11-18

- Agent-facing control surface tightened without touching rootd. `AdbOutput` now carries
  `exit_code`, `stderr`, `timed_out` and `truncated`; a guest non-zero exit is returned with
  its stdout instead of becoming an RPC error. `bdroid adb shell` gained `--json`,
  `--timeout` and opt-in `--exit-code`; `bdroid adb pull` and `bdroid adb screenshot --out`
  write host files directly. `bdroid up`/`ensure` boots if needed, waits for a booting
  guest, never restarts a booted one, then starts and connects ADB. `instance.status` and
  `info --json` report the live ADB port from `$BDROID_HOME/adb/<name>.port` instead of the
  stale `port = 0` in `instance.toml`; `instance.list` now falls back to rootd's home when
  rootd is unreachable. CLI failures gained a JSON shape
  (`message`/`hint`/`kind`/`exit_code`) and the documented 0/1/2/3/130 codes. Fixture
  evidence: fake-ADB tests cover stdout preservation, structured exit codes, pull,
  screenshot bytes, the `up` path, live port reconciliation and JSON failure rendering.
- `bdroid gpu` ran on the live host and reported `renderD128 (nvidia)`,
  `nvidia-prolapse` ready, `glibc-shim` ready with its native GL front, `mesa` ready for a
  stock runtime, `venus` missing its socket, and a default of `nvidia-prolapse`. The
  renderer names replace the harness letters in `--gpu-mode`; `instance.toml` is schema 3
  with `gpu_mode` + `native_gl`, and `angle`/`native`/`glibc_shim_native` load as legacy
  aliases.
- FPS look through the native relative pointer passed live on `shell1` with a per-app
  profile that bound `KeyL` to an `Fps` mapping with `pointer: "mouse"`. The extended
  `dev.bdroid.pointertest` app received `source=0x20004` (`SOURCE_MOUSE_RELATIVE`) deltas
  (`total -87.0 -35.0`) and three left clicks, each as `action=0 buttons=0x1` →
  `action=11` → `action=12` → `action=1 buttons=0x0`. The shell locked the pointer at
  06:13:44 and released it at 06:13:53. The real-game pointer-capture gate in ADR-0026 was
  still open at that point; it closed on 2026-11-23.
- Mouse-as-touch passed live on `shell1` with the same app and a per-app profile with
  `"mouse_as_touch": true`. A physical mouse produced one absolute finger (`id 0`), no
  pointer events (`events: 0`), and four gestures that each ended in `UP`. Controlled
  Escape and focus-loss runs lifted the finger while the left button stayed held: Escape
  produced `UP` at (612.5,308.6) with no touch events afterwards, and Alt+Tab produced
  `UP` at (621.5,427.4) at 08:51:24.591 with no events after the return. ADR-0029's live
  gate is closed.
- Cast spells passed the app-level live check on `shell1`. `MouseCastSpell` on `KeyQ`
  (`OnRelease`) opened a touch at (639.5,499.3), followed the cursor with the offset
  clamped at `drag_radius` 250 px, and lifted on key-up; `OnSecondPress` on `KeyE` ended
  on the second press. `CancelCast` on `KeyX` swiped to its (100,650) position with the
  ten 5 px nudges and lifted at (149.9,649.1). Each run locked and released the pointer.
  ADR-0030's real-game gate was still open at that point; it closed on 2026-11-23.
- Per-app profile switching passed live on `shell1`. With `com.android.settings` in the
  foreground the daemon published the package and the shell reloaded the fallback
  (`mappings=1`, `shell1.json`); `KeyL` toggled the fallback FPS pointer lock and `KeyQ`
  did nothing. Returning to `dev.bdroid.pointertest` reloaded the per-app profile
  (`mappings=3`) and `KeyQ` started and released a cast. ADR-0028's live gate is closed.
- `bdroid session` on a running instance now restarts the guest instead of replacing the
  shell under a live Waydroid session (ADR-0035). Winit 0.30 can create only one event loop
  per process, so the shell cannot reattach a window; `start_session` reads the container
  state from rootd and, for a running, starting or frozen guest, stops it first (container,
  shell, ADB, foreground monitor) and then runs the normal start. Live on 2026-11-18:
  `bdroid session shell1` on a running guest logged `shell1 is already running; restarting
  the guest for the new session`, replaced the old shell (pid 2943724) with a new one
  (pid 3147175), booted the guest (`sys.boot_completed=1`), focused the launcher and
  returned the launcher in a `screencap`; the window showed Android, not black. ADB had to
  be started and connected again, as documented.
- Gamepad input was not live-tested on 2026-11-18: the host had no controller (`/dev/input/js*`
  is absent). The ignored uinput test
  (`cargo test -p bdroid-shell virtual_gamepad_edges_reach_the_source -- --ignored`) passed
  and delivered normalized button, stick and hat edges from a virtual device, but that
  proves the plumbing, not a physical pad in a touch game. ADR-0027's live gate stays open.

### 2026-11-17

- Closing the instance window now detaches it instead of stopping the instance (ADR-0033).
  `WinitEvent::CloseRequested` keeps the shell, the Wayland socket and the guest display
  alive: the shell creates a surfaceless `Xrgb8888` target at the window size, drops the
  winit backend and removes its event loop, which destroys the toplevel, then releases
  synthesized touches and pointer lock and ignores host input. Every frame still goes through
  the damage tracker into the offscreen target and is dropped; render elements import the
  guest buffer with the current renderer each frame, so the new context keeps dmabufs and
  buffer release working. A real shell exit (crash, SIGKILL) and an intentional `stop_shell`
  still run the stop path from ADR-0031. Reopening the window is not implemented; `bdroid stop`
  is the way to stop a detached instance. Live on 2026-11-17: `shell1` was closed through
  the compositor's scripting API; the window list went from one to zero (no task entry), the shell
  stayed alive, `bdroid ls` reported `running`, the Wayland socket stayed, ADB connected and
  `screencap` returned a 1280×720 PNG, with no render errors in the log. `bdroid stop shell1`
  then removed the shell, the socket and the container.
- Guest networking no longer races Android's `netd` (ADR-0034). The static fallback used to
  add `<gateway + 1>/24` as soon as the container had a pid; on a live instance that address
  landed before the DHCP ACK, `netd` removed it as unknown, and the guest's interface table
  `eth0` (1002) stayed empty, so every reply died at the policy-routing `unreachable` rule.
  `rootd` now waits up to 15 s for a DHCP address and leaves `eth0` to `netd`; only a guest
  without an address gets the static fallback, which also installs the connected and default
  routes in table `eth0`. A unit test covers the address parser. Live: with the lease removed,
  `instance.network` was called while the container was stopped; it waited 5 s, logged
  `network.dhcp` at `192.168.242.105`, and never ran the fallback. The guest's table `eth0`
  held both routes, host ping was 0 % loss, ADB connected, and `logcat -s netd` had no route
  errors.

### 2026-11-16

- Headless instances are implemented as `display.mode=headless` (ADR-0032). `bdroid-shell
  --headless` uses the same Wayland socket, seat and dmabuf global as the window shell but
  no winit window: EGL surfaceless plus a persistent offscreen texture, no host input, ADB
  only. The daemon passes no keymap, pointer socket or foreground marker and starts no
  foreground monitor; rootd keeps `waydroid.active_apps=Waydroid` for headless. A host
  smoke test started the compositor on the surfaceless platform, created a GLES 3.2
  renderer and bound the offscreen texture; the live guest and ADB run closed on
  2026-12-01 (see that entry).
- Closing the instance window stopped the instance (ADR-0031; the close behavior was
  superseded by the 2026-11-17 detach entry, the supervision below still applies to real
  exits). `bdroidd` watches every shell child it spawns; an exit it did not request stops the
  container and the per-instance ADB server, removes the pid/socket/foreground files and
  records `Stopped`. An intentional `stop_shell` removes the child from the registry first, so
  `bdroid stop`, `delete` and a shell restart do not trigger the exit path. A failed stop
  clears the cached state instead of claiming `Stopped`. Unit tests cover a self-exiting fake
  shell and an intentional stop.
- Relative FPS look is an opt-in product path through Waydroid's native pointer FIFO
  (ADR-0026), not UHID. UHID devices were rejected: before boot they block `init` on
  `/dev/input/wl_pointer_events`, and after hotplug the new device gets its own pointer
  controller at (0,0), so `REL_X/Y` does not move the system pointer and every click opens
  the notification shade. `bdroid-rootd` starts one `bdroid-pointer` helper per
  mouse-profile instance; on the first report it opens the guest's
  `/proc/<init>/root/dev/input/wl_pointer_events` FIFO and writes `ABS_X/Y` at the guest
  centre plus `REL_X/Y` and button events. `bdroid-shell` sends deltas and buttons through
  the user-owned socket. Touch-only games keep `pointer: touch`.
- App-level proof: a native test app requested pointer capture and received the exact
  square `200/0 → 0/200 → -200/0 → 0/-200` with `source=0x20004`
  (`SOURCE_MOUSE_RELATIVE`); a physical host mouse produced the same relative motion and a
  left click through the shell's `PointerClient`; left, right and middle button datagrams
  arrived with masks `1`, `2` and `4`. Stopping and restarting the instance removed and
  recreated the helper pid/socket, and the square still arrived after boot. Restarting rootd
  alone kept the helper pid/socket; a following stop removed the process and files.
  A real game that requests pointer capture has not been tested yet; the feature is opt-in
  and does not replace touch.
- Touch FPS gained per-mapping `acceleration`/`knee` and a per-frame delta cap. The default
  `acceleration: 0` keeps the linear path; `pointer: mouse` stays linear. Unit tests cover
  the curve, frame-rate independence, the cap and one-recenter behavior. The feel in a real
  touch-only game is still untuned; `max_offset`/`recenter: false` remain the other knobs.
- Gamepad input is implemented through evdev (ADR-0027). A profile with `G-*` bindings or a
  `JoyStick` direction pad starts a source that scans `/dev/input/event*` every two seconds,
  opens gamepad-like devices without grabbing them, and feeds button, stick, trigger and hat
  edges to the keymap engine. Unit tests cover names, normalization, hat edges, the `0.15`
  deadzone and the Y sign. The ignored uinput test
  (`cargo test -p bdroid-shell virtual_gamepad_edges_reach_the_source -- --ignored`) proves
  that the monitor, reader thread and normalized channel deliver button, stick and hat
  edges. A real controller in a touch game with visible movement is still the live
  acceptance check.
- `bdroid session` now starts the container supervisor, per-bridge firewall rules and the
  optional pointer helper before the guest session. Running the session alone no longer
  boots an Android whose DHCP is blocked by the host firewall; `bdroid start` remains
  available as the supervisor-only step.
- Per-app keymap profiles are implemented (ADR-0028). The instance file remains the fallback;
  `keymaps/<instance>/<package>.json` overrides it while that Android package is in the
  foreground. The daemon polls `dumpsys` every 2 s and publishes a validated package name in
  `$XDG_RUNTIME_DIR/bdroid-shells/<instance>.foreground`; the shell resolves the marker and
  the profile directory every 500 ms, falls back on a missing/invalid marker or a package
  without a profile, keeps the old keymap on a parse error, and unloads when no profile
  applies. A per-app `pointer: "mouse"` profile connects to the relative-pointer helper
  lazily, and the daemon scans the per-app directory at instance start so the helper is
  already running. Unit tests cover the package-name rules, the `dumpsys` parser, shell args,
  selection, fallback, reload and unload. A live package switch is still the acceptance gate.
- Mouse-as-touch is implemented as an opt-in top-level profile field (ADR-0029):
  `"mouse_as_touch": true` makes the host cursor one absolute touch, the left button sends
  `Down`/`Up`, dragging sends touch motion, and pointer motion, buttons and scroll are not
  forwarded. The engine reserves the first free slot in `0..=9`; a profile that owns every
  slot keeps the mode off and gets a `validate` warning. Escape lifts an active drag, while
  focus loss, a reload and an unload lift it through `release_all`. FPS look takes precedence
  while active. Unit tests cover the parser, slot choice, diagnostics, press/drag/release,
  release/reset and the plain-profile case. A live touch-only app is still the acceptance
  gate.
- Cast spells are implemented as the three scrcpy-mask types (ADR-0030). `MouseCastSpell`
  opens a touch at `position`, swipes to a target derived from the cursor offset around
  `center` (`horizontal_scale_factor`/`vertical_scale_factor`, `cast_radius`, `drag_radius`)
  and follows relative mouse motion while held; `OnPress` releases after the initial swipe,
  `OnRelease` on key-up, `OnSecondPress` on the next press. `PadCastSpell` aims the same touch
  with four buttons or a `JoyStick` and can block direction pads for the duration.
  `CancelCast` swipes to its position, nudges ten times and lifts. One cast is active at a
  time; the pointer is captured outside FPS and released on cancel or Escape; focus loss and
  reload lift it. Randomization and script hooks are parsed but not executed. Unit tests
  cover parsing and diagnostics, mouse aim and radius clamping, the initial swipe, all
  release modes, pad axes, blocking pads, cancel timing, Escape/abort, replacement and
  `release_all`. A real directional ability with visible aim is still the acceptance gate.

### 2026-11-15

- Phase G shell v0 is live on the NVIDIA glibc-shim cell. `session start` spawns
  `bdroid-shell` for `display.mode=shell`, waits for `$XDG_RUNTIME_DIR/bdroid-<id>`, and the
  Waydroid session joins that socket; `container.stop` and `instance.delete` stop the shell.
  A 1280×720 guest presented real frames in the host window (`AB24`, NVIDIA
  block-linear dmabuf imported by GLES), with the title `blackdroid (<id>)`.
- Shell mode now prepares the guest with `waydroid.active_apps=Waydroid` in
  `waydroid.cfg [properties]` (and therefore `waydroid_base.prop`). Without it hwcomposer
  starts in closed mode (`active_apps=none`), destroys its only xdg toplevel and the shell
  stays black; with it hwcomposer uses full-ui and presents the whole Android display.
  `display.mode=direct` removes the property. Unit tests cover both directions.
- Live: pointer clicks and swipes reached Android, F11 toggled fullscreen, and window resize
  rescaled the fixed guest output (`fit` letterboxes when the window aspect differs). Two
  instances ran concurrently at 1280×720, each with its own compositor socket and
  window, and both presented frames. The remaining shell work is the egui in-shell
  sidebar/overlay and the Mesa/`angle`/`native` cells.
- Keymap engine (`SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`,
  `Observation`) and the `bdroid keymap` CLI are implemented and unit-tested. Profiles are
  scrcpy-mask JSON at `~/.config/bdroid/keymaps/<id>.json`; the daemon parses the file before
  spawning and the shell injects `wl_touch` on captured keys. The shell polls the file and
  swaps a changed profile at runtime; a parse error keeps the old profile and logs a warning.
- S5 passed live on `shell1` (1280×720): a profile bound `KeyW` to a swipe from the
  status bar to mid-screen. With the `blackdroid (shell1)` host window focused, a KEY_W
  press/release from a test uinput device moved Android's input focus from the launcher to
  `NotificationShade`; `dumpsys window` reported `isVisible=true`, `mHasSurface=true` and
  `mCurrentFocus=Window{… NotificationShade}`. The shell log recorded `keymap loaded
  mappings=1`. The two live instances stayed up across the daemon restart.
- FPS mouse-look passed live on `shell1`: an `Fps` profile bound `KeyF` to a touch at
  (232,600) with sensitivity 2. After focusing the shell window, KEY_F locked the host
  pointer (`pointer locked for fps mode`) and relative uinput motion dragged Android
  Settings from `Network & internet` at the top to `Storage`/`Display`; Escape released the
  pointer (`pointer released`). This runs through the scoped Smithay fork in ADR-0025.
- A host-side relative-mouse spike was still experimental: UHID before boot blocked Android
  `init`, a hotplugged UHID kept its pointer controller at (0,0), and the native FIFO moved
  the system cursor but no app-level `AXIS_RELATIVE` consumer was demonstrated. The shipped
  path remained `pointer: touch` with opt-in dual-touch. See 2026-11-16.

### 2026-11-13

- S7 download/offline path landed. Downloads now write to a stable `.partial/<id>` cache,
  resume with `curl -C -`, and are size-checked and hashed before they replace a cached image;
  a failed transfer keeps the partial and the old cache, while a hash/size mismatch removes
  the partial. `--base-url` accepts an `https://` mirror or a `file://` OTA tree for
  `image list/download` and `image install --official`; a local bundle remains the offline
  path. DNS/HTTP/timeout/resume failures carry a remedy and the CLI prints the daemon hint.
  Live on a disposable daemon: a `file://` mirror listed both A13 variants, a 6-byte partial
  resumed to the source hash, and a missing file kept its partial with the resume hint.
- S9 clean-host matrix is partially live-verified on a stock Waydroid + UFW-nft + NVIDIA host:
  a real first install (journal `ok`, both services active, doctor `ok`), repeat setup (only the
  rebuilt CLI binary and the firewall note), an injected missing daemon source (exit 1, journal
  `failed`, previous install restored, services stayed active), plain uninstall (both services
  disabled/stopped; units, allowlist, binaries, CLI, udev rule and both enable symlinks removed;
  data preserved) and `--purge` (data removed, services inactive), followed by a recovery
  setup/doctor. The product start path is now live on the same host: a runtime-bound instance
  was created, `start` spawned the supervisor, `session` brought up `waydroid-live1`, and the
  booted guest resolved DNS and fetched HTTP/HTTPS 200 behind UFW-nft (`doctor` reported one
  verified bridge). That run also found and fixed a create blocker: without an optional
  `[runtime]` bootstrap, the rootd image check used an empty path instead of the setup image
  base. Open: no-Waydroid, no-NVIDIA and iptables-legacy-first-install cells. The first install
  also exposed that doctor failed an absent `local-a13` set, which setup never creates; an
  absent set is now optional and a present but broken one still fails.
- B libhoudini is live-verified on the same host. `bdroid translator install live1
  --translator libhoudini` downloaded the pinned archive, passed its MD5 check, wrote the
  overlay (`bin/houdini*`, `lib{,64}/libhoudini.so`, `etc/init/houdini.rc`) and the managed
  props to `waydroid.cfg` **and** `waydroid_base.prop`. After `start`/`session`, the guest
  reported `x86_64,arm64-v8a,x86,armeabi-v7a,armeabi`,
  `ro.dalvik.vm.native.bridge=libhoudini.so`, and `translator verify` exited 0. An
  arm64-v8a-only Termux APK installed (`primaryCpuAbi=arm64-v8a`), launched as the top
  activity, and Houdini executed 44 ARM binaries (bootstrap `dpkg`/`bash`/`rm`/`mkdir`/`cp`);
  one bootstrap subshell logged a Houdini illegal-address trace while the app and later ARM
  binaries continued. `translator remove` deleted the marker, overlay files and props; after
  restart the guest reported `x86_64,x86`, `translator verify` failed as expected, and the
  same APK was rejected with `INSTALL_FAILED_NO_MATCHING_ABIS`.
- E packaging landed. `cargo xtask package` builds a release artifact with
  `bin/{bdroid,bdroidd,bdroid-rootd}`, `install.sh`, `VERSION`, `TARGET`, docs and
  `SHA256SUMS`; `install.sh` verifies the checksums and binary version, then installs
  `/usr/bin/{bdroid,bdroidd,bdroid-rootd}`, `/usr/lib/bdroid/manifest.toml` and
  `/usr/share/doc/bdroid`. The workspace version is `0.1.0` and `bdroid --version` reports it.
  Live: old `0.0.0` uninstall, artifact `--check`/install, `setup --check` (now names `adb` and
  `busctl`), setup and doctor `ok`, repeat setup/install no-ops, a deleted host ADB key was
  regenerated before guest boot and `adb connect`/`shell` were authorized, guest DNS and
  HTTP/HTTPS returned 200 behind UFW-nft, plain uninstall removed the `/usr/bin` binaries,
  manifest/docs, units and allowlist while keeping data, and reinstall/setup/doctor recovered.
- S8 root-helper consistency landed. `bdroid setup` is the documented entry point: the CLI
  re-execs through `pkexec` when not root, and `sudo bdroid setup` is still supported through
  `SUDO_UID`. `invoking_uid` is unit-tested for both sources (pkexec first, an invalid value
  falls through), and README, the install guide and the `doctor` setup remedies use the plain
  command. Live: from a non-TTY shell, `bdroid setup --dry-run` re-execed through pkexec,
  printed the plan and exited 0 without writing.
- S4 setup transaction landed. Every setup write records its undo before it is applied; a
  fatal error rolls back in reverse order, restoring replaced config/binaries and removing
  created units/udev rules. The stock/image deployment steps are savepoint-isolated, so a
  cross-filesystem hardlink is reported once without partial files.
  `/var/lib/bdroid/setup-journal.json` (`schema_version = 1`) records `status: ok|failed`,
  the changed files and the failure error. `bdroid setup --dry-run` prints each planned
  change with a `dry-run:` prefix and writes neither files nor the journal; repeat setup
  reports no change actions. Temp-home tests cover dry-run, restore-on-failure, repeat no-op
  and journal status. A live dry-run on the development host printed every planned
  seed/link/unit change, reported the UFW backend and created no files. Live runs now cover a
  real first install, a repeat setup, a failed run with journal and rollback, and uninstall.
- S5/S6 setup result landed. After writing the unit, rootd runs `daemon-reload`,
  `enable --now` and `restart`, then polls `systemctl is-active` for up to 5 s; an inactive,
  not-enabled or failed-restart rootd exits non-zero and prints `systemctl status` and
  `journalctl` commands. A failed user daemon prints the exact `systemctl --user` and
  `loginctl enable-linger` commands. A successful setup prints the remaining first-run
  commands (`runtime install`, `image download`, `create`, `image use`, `start`, `session`),
  using installed ids and omitting steps an existing instance already satisfies.
  Fake-`systemctl` and temp-home tests cover activation and command selection. Live setup
  printed the activation result and the remaining commands.
- The per-instance refresh rate now has a product surface. `create`/`prepare --refresh N`
  (1–1000 Hz) reaches `bdroid_proto::WaydroidOptions::refresh_hz`, rootd range-checks it and
  writes `[waydroid] refresh`, and `bdroid config instance` prints `refresh`. Live: a
  disposable `refreshcheck` prepared with `--width 1280 --height 720 --density 240 --refresh 75`
  wrote `refresh = 75`, booted with `persist.waydroid.refresh_rate=75`, and `dumpsys display`
  advertised 1280×720 at `fps=75.0` with density 240; the instance was stopped and deleted.
- S3 shell probe passed for the NVIDIA glibc-shim cell. Upstream Smithay `anvil --winit`
  served a 1280×720@75, 240 dpi guest on its own Wayland socket; the guest rendered in the
  anvil window and received pointer input. Its display dmabuf was `AB24` (`ABGR8888`) with
  modifier `0` (`LINEAR`), imported and presented even though the host advertised NVIDIA
  block-linear modifiers. The probe confirmed the gap the product shell must close: anvil
  does not scale the fixed guest surface on resize, and the guest cursor follows the host
  fractional scale. Mesa and `angle`/`native` cells remain open; evidence is in the
  gitignored harness logs/screenshot.

### 2026-11-12

- Runtime bundle `bdroid-nvidia-1.6.3-v1` records patch set `bdroid-v1`: 32 patches, tree
  `81e7582fc376`, and the 32 stable feature IDs in `[patch_set] features`. The set is a pure
  fold of `s1-on-wdn-v12`; the applied tree is unchanged and no GPU matrix was rerun.
- `bdroid-rootd admin runtime.install` accepted the bundle into a disposable runtimes
  directory. A copy whose `features` omitted `instance-images` was refused
  (`runtime patch set does not declare the instance-images feature`), and a copy with no
  `features` list was accepted through the legacy tree-marker checks. Install preflight now
  requires `instance-images` and `private-root` by ID when the list is present.
- Live mode E guest: the running tree is byte-identical to `bdroid-v1`. The guest booted
  with `refresh=75` and the glibc-shim/ANGLE mode, took DHCP name `e1` and a unique MAC on
  `192.168.241.0/24`, answered ICMP, exposed its ADB port, and ran SurfaceFlinger. A fresh
  stop/start was not repeated because the tree is unchanged; no GPU matrix cell was rerun.
- `bdroid setup --check` / `bdroid doctor --preflight` is the read-only host preflight
  (S1): binder/binderfs, LXC tools, python3/curl/unzip, Wayland, GPU render node, runtime
  directory, user systemd, root helper, disk, firewall backend, optional stock Waydroid and
  WDN assets, and the existing install state. Text and `--json` output; only a required miss
  exits non-zero. Live on the development host: all 14 required checks passed, stock Waydroid
  and the glibc-shim root were reported as info, no files were written.
- S2 clean-host guide: `docs/install.md` now has distro package examples and a remedy index
  covering every preflight/doctor check; this is documentation only.
- S3 firewall backends landed and live-checked.
  `bdroid-core` selects UFW's `ufw-before-input`/`ufw-before-forward` when UFW is active and a
  frontend can list them, otherwise direct `INPUT`/`FORWARD` with `iptables-legacy` preferred.
  `bdroid-rootd` installs the per-bridge DHCP (`67/68`), DNS (`53/udp,tcp`), forward in/out
  and mangle CHECKSUM rules idempotently, publishes `/run/bdroid/firewall.json` (schema 1,
  0644) for unprivileged `doctor`, and refuses a container start whose detection, rule or
  status write fails. `doctor` names the missing input/forward/mangle group per running
  instance; `setup` reports the detected backend. Tests cover both backend plans, legacy
  preference, status roundtrip/schema/permissions, corrupt-status replacement and the
  lifecycle refusal path. A development-host run installed the same rule set in the UFW
  before-chains (UFW active on nft) and in direct `iptables-legacy`; the guest resolved DNS
  and fetched HTTP/HTTPS in both modes, and the final live check reported 27/27. The product
  rootd start path is live too: a runtime-bound guest booted through `bdroid start` /
  `bdroid session` and returned DNS, HTTP 200 and HTTPS 200 behind UFW-nft, with the firewall
  status naming the verified bridge.

### 2026-11-06

- The harness now knows the NVIDIA mode assets: readiness validates the official vendor image,
  the source-root shape (`source-rm.json`), the glibc-shim root (`vendor_extra`), the F
  native-EGL files, and the Venus guest payload plus `/run/waydroid-venus/venus.sock`; GPU
  attribution finds graphics-only surfaceflinger PIDs through `fuser /dev/nvidiactl /dev/nvidia0`
  (nvidia-smi omits them), and the config-node check accepts `dev/venus`/`vulkan.virtio.so` and
  the NVIDIA nodes. `uv run pytest` is green (65 tests).
- Live harness matrix, one instance per mode, all `ok`: E `glibc-shim`, F
  `glibc-shim-native` and G `venus` — 19 checks each, GPU counters 3/3/2. Evidence:
  `blackdroid-harness/evidence/2026-11-06-231246/matrix.md`.
- Product `--gpu-mode` gained `glibc-shim` (E), `glibc-shim-native` (F) and `venus` (G). Rootd
  writes `nvidia_driver_mode`/`nvidia_native_gl`, clears `nvidia_prolapse_install`, sets
  `nvidia_guest_layout = 2`, seeds `nvidia-glibc-shim` and `nv` from `/var/lib/waydroid` into
  the private root, and refuses a mode before touching the instance when its root, guest
  payload, native-GL front or Venus socket is missing. A/B keep using `nvidia-prolapse`.
  Live `pg-e`/`pg-f`/`pg-g` booted: E `ANGLE (NVIDIA … Vulkan …)`, F
  `… OpenGL ES 3.2 NVIDIA <driver>`, G `ANGLE (NVIDIA … Virtio-GPU Venus …)`; all three were
  deleted after the check and the host returned to `nvidia-prolapse`.

### 2026-11-05

- Runtime bundle `nvidia-multi-1.6.3-mi28` (28 patches) installed and made the default: the
  per-instance subnet allocator skips a `/24` that already has an address on the host,
  whichever Waydroid root created it, and falls back to `10.213.1..255` after
  `192.168.241..255`. Two roots sharing one address pool used to make dnsmasq fail with
  `Address already in use` and abort the session before the container started.
- Seven instances stayed running together (`q1..q7`): `q1..q4` on `192.168.250..253.0/24`,
  `q5..q7` on `10.213.2..4.0/24`; `boot_completed=1` and ICMP on `q5`; `q2..q4` answered ADB
  and stopping `q1` left them reachable.
- `container.start` now waits for `id.waydro.Container-<name>` before returning. Without the
  wait, starting several guests back to back let the session race the supervisor and report
  `is Stopped`. With the wait installed, seven `start → session` pairs in sequence all reached
  `running` on the first attempt.
- Runtime bundle `nvidia-multi-1.6.3-mi29` (29 patches) adds per-instance application
  shortcuts: `waydroid-<name>.<pkg>.desktop` with `Exec=waydroid -n <name> ...`, the instance
  in `Name`, and per-instance icons; the default instance keeps the stock names. Before it,
  every session wrote one `waydroid.<pkg>.desktop` without `-n` and the menu started the
  default guest. mi29 is the default for new instances.
- Runtime bundle `nvidia-multi-1.6.3-mi30` (30 patches) adds per-instance cgroup budgets:
  `[waydroid] memory_limit` (MiB), `cpu_limit` (cores), `pids_limit` (threads) become
  `lxc.cgroup2.*` in the instance's LXC config. `create`/`prepare` expose
  `--memory-limit`/`--cpu-limit`/`--pids-limit` plus `--width/--height/--density` and
  `--gpu-mode angle|native`; rootd writes the cfg keys and runs `waydroid upgrade -o`
  (offline, container stopped) so `init`'s base prop and LXC config are regenerated for
  the first boot. Live: `memory.max=2147483648`, `cpu.max=200000 100000`, `pids.max=4096`,
  `persist.waydroid.width/height=1280/720`, `ro.sf.lcd_density=240`, boot=1. A 1 GiB cap
  crashed `system_server` (lmkd), so the cap must cover a booting guest. The guest starts
  on `bdroid session`; `start` alone only starts the container service.
- Runtime bundle `nvidia-multi-1.6.3-mi31` (31 patches) decouples the bridge name from the
  instance name: `waydroid-<name>` when it fits IFNAMSIZ, otherwise a stable
  `waydroid-<6 hex>` alias; the long name stays for the container, D-Bus and state paths.
  Instance names up to 32 now work without breaking networking. mi31 is the default for new
  instances.
- Runtime bundle `nvidia-multi-1.6.3-mi32` (32 patches) expands the host-checked subnet pool:
  `192.168.241..255`, `10.213.*`, `10.16..31.*` — 4350 /24s. The instance count is bounded by
  RAM/VRAM, not the pool; netns remains the way to stop spending a host-visible /24 per
  instance. mi32 is the default for new instances.
- Runtime bundle `nvidia-multi-1.6.3-mi33` (33 patches): a named start removes that
  instance's stale binderfs mount and dangling `/dev/*-<name>` links before probing the
  drivers (unless the container is RUNNING/FROZEN), so a recreate no longer fails with
  `gbinder: Can't open /dev/binder-<name>: Permission denied`. mi33 is the default for new
  instances.
- Runtime bundle `nvidia-multi-1.6.3-mi34` (34 patches): a named guest reports its own
  `ro.product.waydroid.name` and `ro.waydroid.instance`; the default keeps the host-derived
  name. Every guest used to show `WayDroid-x86-64-Device`. mi34 is the default for new
  instances.
- Runtime bundle `nvidia-multi-1.6.3-mi35` (35 patches): the session honors
  `[waydroid] user_data` (the subdir bound as `/data`), so a create through sudo and a desktop
  session with a different `XDG_DATA_HOME` use the recorded path; an absent key keeps the
  XDG-derived path. Rootd does not write the key yet. mi35 is the default for new instances.
- Runtime bundle `nvidia-multi-1.6.3-mi36` (36 patches): image writes are serialised
  host-wide by a flock under `/run/waydroid-images.lock` around `images.get`/`replace`, so a
  base init/upgrade writer and a named reader cannot rewrite the shared `system.img`/`vendor.img`
  under each other. mi36 is the default for new instances.
- Runtime bundle `nvidia-multi-1.6.3-mi37` (37 patches): `[waydroid] width/height` become
  `persist.waydroid.width/height` and `lcd_density` becomes `ro.sf.lcd_density`, so a guest
  can keep a fixed display instead of following the host window. mi37 is the default for new
  instances.
- Runtime bundle `nvidia-multi-1.6.3-mi38` (38 patches): `[waydroid] data_size` (MiB) mounts a
  per-instance ext4 `data.img` over the session data dir; stop/delete unmount it and Android
  gets ENOSPC at the cap. mi38 is the default for new instances.
- Runtime bundle `nvidia-multi-1.6.3-mi39` (39 patches): `waydroid-container@.service`
  (system) and `waydroid-session@.service` (user) autostart a named instance; the default
  keeps the stock container service. mi39 is the default for new instances.
- Runtime bundles `nvidia-multi-1.6.3-mi40`/`mi41` (40/41 patches): shared-image init now
  inherits the host NVIDIA deployment (0040), and the gated vendor image is accepted through a
  symlink under a private root (0041). With the product base cfg seeded from the host
  deployment and `/var/lib/bdroid/images/vendor.img` pointing at the host-gated image, q10
  booted with GLES `ANGLE (NVIDIA … NVK)` and ADB `shell` returned 1.
- `bdroid prepare <name> [--memory-limit N] [--memory-high N] [--cpu-limit N] [--pids-limit N] [--io-limit N]
  [--width N]
  [--height N] [--density N] [--refresh N] [--data-size MiB] [--user-data PATH]` (CLI + daemon
  `instance.prepare`) re-runs rootd prepare, writes `[waydroid]` into the instance cfg and
  runs `waydroid upgrade -o`; rootd seeds a private root's base cfg from
  `/var/lib/waydroid/waydroid.cfg` when it is absent. All
  q1..q10 were rebound to mi41 and prepared: all ten run, q1 and q10 render ANGLE/NVK, and
  ADB `shell` for q1 returned 1. The rebuilt CLI also exposes the existing `delete`
  (`delete gaming-long-name` removed the tree).
- Runtime bundle `nvidia-multi-1.6.3-mi43` (43 patches, set `s1-on-wdn-v5`) adds the
  per-instance block I/O cap: `[waydroid] io_limit` (MiB/s) becomes `io.max` on the disk that
  owns the work dir's request queue (v2) or `blkio.throttle` read/write bps (v1).
  `create`/`prepare` expose `--io-limit`; an absent key keeps I/O unlimited and a non-block
  work dir logs a warning instead of refusing the instance. Live: a product instance created
  with `--runtime nvidia-multi-1.6.3-mi43 --io-limit 10` had `io_limit = 10` in the cfg and
  `io.max = 259:0 rbps=10485760 wbps=10485760` in its live cgroup; a 32 MiB random write
  inside the guest took 3.32 s against 0.13 s with `io.max` temporarily set to `max`, and
  `io.stat` charged the writes to the whole disk. mi43 is installed but not the default;
  existing instances keep their `runtime_id`.
- Runtime bundle `nvidia-multi-1.6.3-mi45` (45 patches, set `s1-on-wdn-v7`) adds the
  `data.img` lifecycle: every start clears a crash-time loop mount found by its backing file,
  runs `e2fsck -p` on the image, and a raised `data_size` grows the file and forces
  `e2fsck -f` plus `resize2fs` (resize2fs refuses a filesystem mounted after its last check).
  A lower `data_size` only logs a warning, and the filesystem size is read with `dumpe2fs` so
  a failed resize is retried when the file already has the new size. Live on an angle
  instance: 64→128 MiB grew `/data` from 54 to 117 MiB with a marker file intact after a
  mount later than the last check (the case that failed on mi44); truncating the file alone
  to 192 MiB was detected and resized to 178 MiB on the next prepare; `--data-size 32` kept
  the 192 MiB image and logged the warning. A killed supervisor and session plus
  `lxc-stop -k` left the loop mount behind; the next start cleared it and booted with one
  mount and the data intact. mi45 is installed but not the default; existing instances keep
  their `runtime_id`.
- Runtime bundle `nvidia-multi-1.6.3-mi46` (46 patches, set `s1-on-wdn-v8`) adds supervisor
  ownership to the start/stop/delete path. A start never signals a process that still owns
  `id.waydro.Container-NAME` (0046 gives the runtime the same rule through its `.supervisor`
  marker); it returns `running` without spawning a duplicate. `stop` stops the guest and
  leaves the long-lived supervisor; `delete` retires it, waits up to 10 s for the bus name
  and only then removes the tree and binderfs. An unreadable bus counts as owned, and a
  waiter thread reaps the supervisor when it exits. Live on mi46: a repeated start left the
  supervisor pid and marker unchanged; stop left the name owned; a live process whose name
  was unowned was reaped by the start (`process.stale`, new marker), the guest booted, and
  delete left no name, tree, mount or bridge. mi46 is installed but not the default;
  existing instances keep their `runtime_id`.
- `bdroid delete` also removes the instance's application shortcuts: the runtime writes one
  `waydroid-<name>.<pkg>.desktop` per package into the shared applications directory, so a
  deleted guest used to leave menu entries behind. Rootd resolves the owner's
  `~/.local/share/applications`, removes only files whose name and `Exec` line belong to
  this instance, and skips symlinks. Live: a session wrote 12 entries, delete removed all
  12 and left no tree, bus name or bridge.
- Runtime bundle `nvidia-multi-1.6.3-mi47` (47 patches, set `s1-on-wdn-v9`) adds a dynamic
  I/O budget. `[waydroid] io_budget` (MiB/s) in the base cfg is split between the running
  guests that have no `io_limit`: one guest stays unlimited, two or more get `budget / N`
  through `lxc-cgroup … io.max` on every container start and stop, and a stop lifts the
  survivor back to `max`. An instance with its own `io_limit` keeps that cap and is
  excluded. The live update needs cgroup v2; `io_limit` still works on v1. Live on mode A
  with a 100 MiB/s budget: `io2a` alone had no cap; with a third uncapped guest the three
  showed 33 MiB/s each; a manual `io_limit = 20` instance kept 20 and did not change the
  split; stopping one lifted the survivor to `max`; restarting it returned both to 50. An
  instance still bound to mi46 does not recompute on its own stop (it lacks 0047); rebind
  or re-prepare it to mi47. mi47 is installed but not the default; existing instances keep
  their `runtime_id`.
- Runtime bundle `nvidia-multi-1.6.3-mi48` (48 patches, set `s1-on-wdn-v10`) adds a soft
  memory cap. `[waydroid] memory_high` (MiB) becomes `memory.high` (v1:
  `memory.soft_limit_in_bytes`): above it the kernel reclaims and throttles without an OOM
  kill, while `memory_limit` stays the hard cap, so a guest can use idle host RAM and still
  yield under pressure. `create`/`prepare` expose `--memory-high`, and `config instance`
  shows it. Live on mode A: `mhp` with 4096 hard / 2048 soft had `memory.max=4294967296`,
  `memory.high=2147483648`, `memory.current` ~1992 MiB and `memory.events high 5485,
  oom_kill 0` after boot; stop/delete left no tree, cgroup, mount or bridge. mi48 is
  installed but not the default; existing instances keep their `runtime_id`.
- The per-user running-instance limit is a daemon guardrail, not a kernel controller.
  `user.max_running_instances` (0 = off) and `user.instance_limit_mode = off|soft|hard`
  are checked by `bdroidd` before `instance.up`, `session.start` and `container.start`.
  Only `running`, `starting` and `frozen` guests count, so `create` works at the limit;
  an already running target consumes no slot; lowering the limit below the current
  count blocks new starts but never stops a guest. Hard returns `E_PRECONDITION` with a
  remedy; soft returns a `warning` in `EnsureResult`/`InstanceOpResult` (launcher toast,
  CLI stderr); off disables the check. A short mutex plus a reservation closes the
  two-starts race, and the lock is not held during boot. ADB ports `5555..=5599` still
  cap the host at 45 concurrent guests. The check is per daemon user; a direct rootd
  client can bypass it. The launcher Settings page exposes both keys, and
  `bdroid config get/set/unset` validates them.
- `bdroid config` is the typed settings surface (ADR-0024). It lists `user.runtime_default`,
  `user.default_mode`, `user.sidebar`, `user.key_fullscreen`, `user.key_sidebar`,
  `user.key_palette`, `user.key_new_instance`, `user.language`,
  `user.max_running_instances`, `user.instance_limit_mode`, `waydroid.io_budget` and
  `host.access_uids`
  with value, default, scope, apply point and
  source; `get`/`set`/`unset`/`describe` validate before writing, and host keys need root
  and print the exact `sudo` command otherwise. `user.default_mode` picks shell, direct or
  headless for new instances; each instance keeps its own mode, and the launcher exposes
  the default plus a per-instance selector. `config instance <name>` shows the
  effective per-instance values read-only and points at `prepare` for changes.
  `config --json` exposes the same rows. Live: the user default was switched to mi46 and
  back to mi41; `io_budget` was set to 100 for root and removed; `access_uids` was rewritten
  as `[1000]` and an empty/unset list was refused; `config instance q1` printed the runtime,
  display, ADB and limits. The editor keeps comments and unrelated lines, writes atomically
  and refuses a non-root host write.
- ADB ports are now a property of a running guest (ADR-0007). Create writes
  `[adb] port = 0` and `enabled = true` (or false with `--no-adb`); starting an instance
  allocates the first free `5555..=5599`, runs `adb -P <port> start-server` and records the
  port in `~/.local/share/bdroid/adb/<name>.port`; stop/delete kill the server and remove
  the record. The user unit sets `KillMode=process` so a daemon update does not kill the
  delegated servers. Live: create bound nothing; two running instances held 5555 and 5556;
  a daemon restart kept both; stopping one released only its port and the next start reused
  it; `--no-adb` allocated nothing and refused an explicit start; `adb connect` + `adb shell
  getprop sys.boot_completed` returned 1 through the allocated port; delete left no state
  file, listener, bus name or tree.
- The vendor image path is owned by `bdroid setup`/`doctor`: the setup seeds the private base
  cfg from the stock and links `images/vendor.img` to the host-gated stock (the runtime's
  `check_vendor_image` compares by inode) and `images/system.img` to the local image set; the
  doctor's `image-base` check flags a missing/dangling link. Live: removing the link fails the
  doctor, `bdroid-rootd admin setup` recreates it, the doctor passes.
- The image set's own vendor is repaired too: `local-a13/vendor.img` was a copy of the host
  stock, so the samefile gate would refuse an `image use`; the setup now hardlinks it to the
  stock (same inode, `use_image` still sees a regular file) and rewrites `image.toml` to the
  actual size/sha256. The doctor's `image-set` check verifies size+hash. Live: `image-set`
  failed before setup, passed after; the set and `/var/lib/waydroid/images/vendor.img` share
  inode 17586001.
- The runtime's required system set is installed by setup: `official-a13` links the stock
  system and the host-gated vendor (hardlinks, no 1.8 GiB copy) and carries a manifest; the
  doctor's `image-official` check verifies the system size and vendor size/hash. Live:
  `image list --installed` shows `local-a13` (VANILLA) and `official-a13` (GAPPS); setup
  created it, the doctor passed.
- `bdroid image use <name> official-a13 --vendor local-a13` now works end-to-end: the view
  links the official system and the local vendor, `validate_instance_images` checks the view
  at the runtime dir (it previously looked under `instances/<name>/` and rejected a valid
  view), and the instance boots with ANGLE/NVK (boot=1). Two instances (img2/img3) bound
  concurrently also boot; the q's continue on the base links.
- `data_size` mounts a fixed ext4 over the guest data dir and the product stages the ADB key
  inside it. Live: a fresh 2 GiB create boots (boot=1, `/data` = the loop image, ANGLE
  NVIDIA/NVK, ADB key inside). Earlier "does not start" runs were missing `bdroid session`:
  `container start` only starts the service; the session's D-Bus `Start` boots the guest.
- Per-instance GPU mode: `--gpu-mode angle` (A, `nvidia_native_gl=off`) and `native` (B,
  `nvidia_native_gl=on`) with `nvidia-prolapse` + vendor-image; `upgrade -o` regenerates the
  base prop (`ro.hardware.egl=nvrm` for native), so a fresh instance can boot in either
  mode. `glibc-shim` (E) and `glibc-shim-native` (F) use the host glibc-shim root and the
  official vendor image; `venus` (G) uses the same guest payload with the host
  `/run/waydroid-venus/venus.sock` render server. Rootd links `nvidia-glibc-shim` and `nv`
  from `/var/lib/waydroid` into the private root and refuses a mode whose root, guest payload,
  native-GL front or Venus socket is missing, naming that asset. Many instances can share a
  mode; angle and native coexist because they use the same `nvidia-prolapse` root. C/D
  (source NVK + Rust RM) and mixed A/B + C–G remain open in #6.
- Restarting `bdroid-rootd` keeps running guests: the unit uses `KillMode=process`, so
  supervisors and containers survive, and the new rootd re-adopts the on-disk state. Live:
  all 10 q's stayed running across a restart.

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
| Images | official catalog and `--base-url` mirror/offline tree, resumable downloads, per-instance binding, disk preflight for install/downloads | older-build selection, mixed A/B + C–G, live vendor matrix |
| Translator | libndk and libhoudini live install/verify/remove; arm64-only APK installed, launched and ran ARM binaries under libhoudini, then was rejected without it | auto-verify after boot, sha256/size hardening, Termux bootstrap hit one Houdini illegal-address log while other ARM binaries continued |
| Setup | units/allowlist/dirs, udmabuf udev rule, user-unit activation, rootd activation with a non-zero exit, first-run `next:` commands, read-only `setup --check` preflight, journaled `setup --dry-run` and rollback, firewall backend report, clean-host prerequisite/remedy guide, checksummed `install.sh` artifact under `/usr/bin`, ADB key generation before boot; live first install, repeat, failed run, plain/`--purge` uninstall and packaged reinstall on one host shape | no-Waydroid, no-NVIDIA and iptables-legacy-first-install cells |
| Launcher tray | opt-in Settings switch (off by default); when on and a StatusNotifier host is present: localized "Open blackdroid"/"Quit", left-click open, close hides the window, autostart passes `--hidden`; no AppIndicator library loaded | live tray interaction and hidden autostart not exercised on the host; GNOME without the AppIndicator extension has no tray and falls back to window-and-quit |
| Lifecycle | start/session/stop, `delete [--force] [--yes]` (container, bridge/firewall, binderfs, D-Bus policy, tree, user data; confirmation unless `--yes`), `reset --data` on a stopped instance, stale cleanup | no product soak runner; the harness soak is the executable spec |
| State | in-memory daemon map + rootd status/lxc | persistence and crash adoption |
| Logging | phase logs + 8 MiB rotation; `bdroid logs` reads the daemon, shell and rootd tails | JSONL, correlation IDs, argv/exit/duration |
| Rootd security | allowlist + path checks; no private mount namespace | `openat2`, 0660 group, mount helper, sandbox restoration |
| Rootd size | 5626 LOC vs 5500 budget (102%); files over 500 lines warn | budget raised by ADR-0026; split by area when a file crosses 500 lines |
| CLI size | 9763 LOC vs 6600 budget (147%) | ~135 production lines remain before the 150% CI gate; new CLI work needs a budget ADR or a move into a library |

## Not implemented

- C/D GPU modes, mixed A/B + C–G, GPU capability resolution.
- Shell v1 controls: the shell window and its sidebar exist, but the sidebar has no
  start/stop, ADB or per-app profile buttons yet. The daemon RPCs (`instance.up`,
  `container.stop`, `adb.start/connect/stop`) and the launcher cards exist; the missing
  piece is sidebar wiring, and profile switching is an in-shell action. The sidebar is a
  56 px strip with back/home/recents and the keymap button; the editor and HUD are in-window
  (ADR-0050). The launcher is a separate live `bdroid-desktop` process (Tauri 2 + Vue 3,
  ADR-0005).
- Remaining clean-host matrix cells: no Waydroid, no NVIDIA, iptables-legacy first install.
- Product soak runner (the harness soak is the executable spec).

## Deferred by decision

- **MultiUser profiles** (one Android, several users). Not the same as per-instance
  isolation; useful for account-heavy games, not core.
- **In-guest IME APK fallback.** The host-side `<instance>.ime` signal is the default; the
  APK is only a fallback and has not been started.
- **Link forwarding.** Dropped permanently; the shared text clipboard covers the need.
- **Audio HAL restart.** Detection is in `health`; the repair (`pkill` of a fixed HAL name)
  waits for a real wedge to reproduce and is not automated.

## Known limits

- Android guest is privileged LXC; it is not a security boundary.
- Rootd runs without `ProtectSystem`/`PrivateTmp` so Waydroid binderfs/LXC mounts are visible; this is a deliberate temporary regression.
- Rootd socket is 0666 + uid allowlist; target is 0660/group and tighter path confinement.
- ADB key staging assumes `~/.android/adbkey.pub` and `~/.local/share/waydroid-<name>`; custom XDG paths are not covered.
- Static IP uses bridge gateway + 1; multi-guest-per-bridge is not supported.
- Ten product instances (q1..q10) ran together on the development host, plus a harness set;
  the product instances span the legacy `/24`s and `10.213.x`. The count is bounded by
  RAM/VRAM and the `/24` pools, not by 15;
  per-instance netns is still the way to stop spending a host-visible `/24` per instance.
- `bdroid prepare` re-applies the prepared display mode/scale (defaults `shell`/`fit`);
  pass `--mode`/`--scale` for a non-default instance.
- FPS dual-touch is opt-in and not game-safe yet: the live check froze the camera on
  the second-pointer handoff while `single` stayed smooth. `single` remains the default.
- FPS touch-look is bounded by the guest screen: from the centre the look touch has roughly
  335 px of vertical travel against 975 px horizontally, so fast vertical flicks reach the
  recenter margin more often. Dual-touch recentering or `pointer: mouse` (ADR-0026) removes
  the limit for apps that request pointer capture; touch-only games still use `pointer:
  touch`. Per-mapping `acceleration`/`knee` tune the response and the per-frame cap keeps a
  stalled frame to one recenter, but neither removes the screen bound.
- `pointer: mouse` delivers `AXIS_RELATIVE_X/Y` only to apps that request pointer capture.
  The helper is a privileged FIFO writer; its broker protocol needs a security review before
  broad use.
- Shell `fit` (the default for new instances) keeps the guest's fixed aspect ratio, so a
  window dragged to another aspect gets letterbox/pillarbox bars; `stretch` fills it with
  distortion. Android resolution does not follow the window.
- Shell supervision lives in the daemon's process table. After a daemon restart the pid file
  still lets an explicit stop kill the shell, but a spontaneous shell exit is observed only
  by the next lifecycle command.
- Relative pointer motion and window reattach need the scoped Smithay fork
  (`hateoff0/smithay`, branch `v0.7-relative`; ADR-0025, ADR-0046). The pinned rev is public,
  so CI needs no deploy key. Both patches drop once an upstream Smithay release carries them.
- `waydroid`/LXC output is not fully structured; some failures still require `lxc-attach`.
- `health --repair` restores only rootd's own firewall rules. It does not recreate a missing
  bridge or dnsmasq (restart the instance), and it cannot see a foreign table that hijacks
  port 53; the read-only output says when the own layers are complete.
- Audio-wedge detection reads the last 500 lines of the main/system logcat. With ADB
  disabled, a timeout, or a truncated sample it reports `unknown`, not "healthy".
- `cargo deny` may fail offline when the advisory DB cannot be fetched.
