# Changelog

Notable changes, newest first. The format follows Keep a Changelog; the versions follow
semver as [`docs/release.md`](docs/release.md) §1 defines it. `bdroid --version` is the ground
truth for what you run; [`docs/status.md`](docs/status.md) is the ground truth for what a
version actually does and what is still fixture-only.

## Unreleased

## 0.1.1 — 2026-12-04

### Added

- **Launcher tray (opt-in).** A Settings switch, off by default, adds a tray icon with
  "Open blackdroid" (left click or the menu) and "Quit" when a StatusNotifier host is present;
  closing the window then hides it, and "Start at login" starts it hidden. No AppIndicator
  library is loaded. Without a host, or with the switch off, close and login keep the
  window-only behaviour.
- **Remove cached ARM translators.** The Runtime page offers the same confirmed cache removal
  for libndk and libhoudini, and names the instances that already use the payload.

- **Live logs.** `logs.subscribe` sends the current tail plus the byte offset just past it,
  then follows the file on the same NDJSON connection and emits every new line as
  `log.line`; a closed reader or a shrinking (rotated) file ends or restarts the follower.
  The launcher's instance log card streams instead of loading a refresh-only tail, keeps the
  view pinned to the bottom, and treats a replaced stream's late lines as stale. The ack is
  the same `LogTailResult` as `logs.tail`, which remains for one-shot reads and `bdroid logs`.
- **Complete first run.** `bdroid setup` now installs missing distro packages by default
  (`--no-deps` opts out), `install.sh` asks once and passes `--yes` through to the AUR offer,
  and the runtime install reuses the running rootd instead of asking for the password again.
  Runtime, image and translator downloads show phase, bytes, speed and ETA in the CLI. The
  launcher Create dialog preselects the recommended GPU mode, stores it in the instance, and
  downloads and installs missing images itself with visible progress.
- **Network diagnosis in `bdroid health`.** The check now also reads the instance bridge,
  dnsmasq bound to it, and rootd's published per-bridge input/forward/mangle groups. A
  running guest with no DNS names the missing layer (bridge, dnsmasq, a firewall group, or
  unpublished status) and exits 1; a stopped guest is not judged on network. Read-only;
  `--json` gains a `network` object. Live: shell1 green with every check up; the
  unpublished-status path was forced with a socket override, the other failures are
  unit-tested.
- **Audio-wedge detection in `bdroid health`.** The check now counts
  `AudioFlinger not published` lines in the guest's recent `logcat`. One or two waits are
  normal at boot; five or more mean the audio HAL never published and every audio-using app
  blocks behind it. The output gains an `audio` line and object (`ok`, `wedged`, or
  `unknown` when ADB is unavailable); a wedge is a named failure, not an automatic repair.
  Live: shell1 reports `audio: ok` with zero lines; the threshold is unit-tested with the
  measured five-repeat log. No new protocol method: `health` uses the existing `adb.shell`.
- **Explicit firewall repair in `bdroid health --repair`.** After the read-only diagnosis,
  the flag asks rootd to re-add only blackdroid's missing per-bridge input/forward/mangle
  rules. `bridge_rules` checks each rule with `-C` before inserting, so a repeated repair
  cannot duplicate rules, and foreign firewall tables are never read or changed. The CLI
  refuses when the instance is not running, the bridge is down, or dnsmasq is not running
  (those need a real start, not a rule fix); a complete firewall is a no-op. A successful
  repair republishes the status file and the command re-reads it before printing. The
  privileged path is unit-tested with a fake firewall program; live: `health shell1 --repair`
  is a no-op on the already-complete rules.
- **Launcher update check.** Settings → Updates runs the same read-only catalog comparison
  as `bdroid update check`: newer runtimes and official images in use are listed with a
  warning when a catalog is unreachable, and nothing is installed. The check can run
  automatically when the launcher starts (on by default, toggle in the card); available
  updates are also counted next to Settings and announced once. Installation stays in the
  Runtime/Images screens or the printed CLI commands.
- **Editor auto-pause.** The foreground monitor now asks `dumpsys input_method` whether
  Android has a text editor focused and writes `<instance>.ime` next to the foreground
  marker. The shell pauses key bindings while it is set: synthesized touches are lifted,
  the pointer lock is released, held guest keys are released, and the physical keyboard
  passes through to the editor. Closing the editor restores FPS look and the bindings.
  The signal requires `mInputStarted`, a focused window and a non-null
  `mServedInputConnection`, because the home screen also reports `mInputStarted=true`.
- **Frame bench.** `bdroid bench NAME [--seconds]` finds the foreground app's SurfaceFlinger
  layer, probes candidates with `--latency` (a name match alone can return no frames) and
  samples at an interval derived from the refresh rate. It reports p50/p95/p99/p99.9/worst,
  mean, jank against the game's own median period (a 60 FPS game on a 120 Hz display is not
  jank), stalls over 1 s, capture coverage, the layer and the snapshot count. Intervals are
  deduplicated by start frame and never span two snapshots; `--json` is supported. Requires a
  running instance with a foreground app; `--package` covers `direct` mode, where no shell
  monitor names the foreground package.
- **Stutter diagnosis.** `bdroid trace NAME [--seconds]` measures frame timing like `bench`
  and pulls `logcat -v monotonic` on the same clock. It classifies ANRs, crashes, network
  timeouts, ad stacks, pauses, ARM translation, lock/binder/main-thread stalls, GC and
  input-path loss, then reports which evidence appears in which stutters. Log lines outside
  a ±100 ms window are ignored, and lines with no known pattern are dropped rather than
  presented as evidence. `--json` and `--package` work as in `bench`.
- **Crash report.** `bdroid crash NAME [--package]` reads the newest native tombstone from the
  instance's data root (no daemon needed, so it works when the guest is down) and prints the
  process, signal, cause and top frame; `--package` matches subprocesses too. When no
  tombstone matches, it falls back to the last block in the guest's `logcat -b crash` for Java
  crashes. `--json` is supported.
- **Session health.** `bdroid health NAME` is a read-only check of the session process, the
  container, the guest composer HAL (alive, and started after the session?), Android boot,
  guest IP and ADB. It exits 1 when a signal is missing and prints one line per failure.
  A composer that restarted more than a minute after the session is called out as a stale
  binder connection, because every process still looks alive while no window appears and app
  launches fail with "Sending reply failed". `--json` is supported.
- **Guest renderer verification.** `bdroid gpu verify NAME` asks Android what it actually
  loaded: the `GLES:` line from `dumpsys SurfaceFlinger` names the renderer (hardware vendor
  and path, SwiftShader/llvmpipe software fallback, or unknown with the raw line), and a
  filtered `logcat` sample reports display-path failures such as refused dmabufs or a
  crashed hwcomposer. The two verdicts are separate because a hardware renderer can still
  fail to present; the command exits 1 when either check fails and supports `--json`.
  Requires a running instance with an active ADB server.
- **Host clipboard.** The daemon writes a small `pyclip` shim into the user data root and
  puts it first on the Waydroid session's `PYTHONPATH`. The shim sends `wl-copy`/`wl-paste`
  to the display the daemon inherited, not to the per-instance shell socket, so Android's
  `waydroidclipboard` binder service exchanges text with the real host clipboard. It requires
  `wl-clipboard`; `bdroid setup --install-deps` installs it and `bdroid doctor` reports a
  missing one. Text only.
- **APK inspection.** `bdroid apk inspect FILE [--instance NAME]` reads the binary
  `AndroidManifest.xml` directly, without aapt: package, version, launcher activity (including
  an enabled `activity-alias`), native ABIs and whether the guest can run them. An ARM-only
  APK is reported as needing libhoudini/libndk, or as translated when the named instance
  already has a translator. Read-only; installation stays `bdroid adb install`.
- **Update check.** `bdroid update check [--refresh] [--base-url URL]` compares the newest
  installed runtime of each family and every official image an instance uses with the
  catalog. It prints the newer id and the exact download/install commands; nothing is
  installed. Bundle versions compare numerically (`0.10.0` > `0.9.0`), an older catalog does
  not count as an update, and an unreachable catalog is a warning with exit 1 rather than a
  false "up to date". `--json` is supported.
- **Display robustness.** Every instance start and prepare re-resolves `drm_device` for the
  runtime family (NVIDIA by driver, Mesa by exclusion) and writes both the cfg and the
  `gralloc.gbm.device` boot prop, so a driver reload or a GPU swap cannot leave the guest on
  a renumbered or foreign render node. The guest's `persist.waydroid.use_subsurface` is
  pinned to `false` on every start, because a host compositor that does not commit the parent
  when a subsurface commits freezes the frame until an input event.

### Changed

- **Runtime, Images and Doctor.** Section headings show an icon and item count, card actions
  stay aligned at the bottom of each card, the image catalog falls back to cached rows with a
  warning and retry instead of a generic error, renderer states are translated and colour-coded,
  and the Doctor refresh also reloads the daemon status. The daemon log opens with a chevron,
  copy and path, like the instance logs.
- **Instances list and page.** The whole row or grid card opens the instance page while
  Start/Stop and the menu stay clickable. The instance page has a sticky header with the
  window badge and metadata, jump links to its sections, icon-led group headings and a
  wider layout.
- **Settings layout.** Settings is split into General, Instances, Graphics, Updates, System
  and Maintenance tabs; update checks left System. The GPU card now shows the active host
  mode in a dedicated block and offers each renderer as a radio card with its status,
  description and recommendation; Native GL shows its current state next to the switch.
- **Instance settings.** Runtime & session groups bindings into runtime & image, display and
  compatibility. Display & performance groups resolution, density and refresh, then CPU and
  memory limits, then renderer and ADB access; a header badge tracks unsaved changes.
  Keyboard & mouse separates default and per-app imports and labels each profile.

### Fixed

- **Instance page spacing and advanced fields.** The Screen section no longer touches the
  Controls card, jump links stop clear of the sticky header when it wraps, and typing into a
  numeric advanced field no longer throws or blocks Apply.
- **New instances start without a keymap file.** A missing fallback keymap no longer makes
  `bdroid-shell` exit before binding its socket; the profile is picked up once the editor
  creates it. Existing invalid keymap files still fail with the parse error.

- **`bdroid gpu verify` no longer fails a quiet guest.** A successful logcat read with no
  display errors is a clean display path; an unreadable sample is still reported as unknown.
  Previously both were treated as missing and a healthy guest exited 1.
- **Re-running `install.sh` upgrades an existing install through setup.** The installer now
  reads the installed `bdroid --version`, prints old → new, and refuses an automatic
  `--from-release` downgrade (an explicit tag still allows one). After installing the
  package it runs a forced privileged setup pass in the installer's root process, then an
  unprivileged pass as the invoking user for AUR packages and the runtime. The second pass
  sees a configured host and does not spawn pkexec again; previously setup ran under
  `runuser`, where polkit has no logind session for the request and fails authentication
  with `No session for cookie`. `--check` reports the installed version, and a successful update
  ends with `bdroid update check` for the separate runtime/image builds. A no-terminal
  update prints the exact `--force` command and exits 1 instead of claiming a finished
  setup. An update without `--desktop`/`--no-desktop` keeps the component set already
  installed; `--desktop` re-adds the launcher to a daemon-only host.
- **Catalog downloads satisfy the runtime image requirement.** A runtime names its image
  roles (`official-a13`, `nvidia-a13|official-a13`), while an official catalog download is
  named after its build (`official-x86_64-GAPPS-MAINLINE-<hash>-<hash>`). The plan now
  resolves a role to a concrete installed, cached or catalog image by channel and Android
  major instead of demanding `official-a13`/`nvidia-a13` downloads the catalog cannot serve.
  The same check runs in rootd, so an explicitly selected catalog image is accepted. A role
  that nothing satisfies is a visible plan error, not a phantom download.
- **Setup's next steps no longer bind an image after creating the instance.** `bdroid create`
  resolves and installs the runtime's image itself; the printed sequence is download, create,
  start. Downloaded official images also store the Android major (`13`) instead of the
  LineageOS version (`20.0`) in `image.toml`, and old manifests are normalized when listed.
- **Setup no longer suggests starting an existing instance.** An existing instance means host
  setup is complete; starting a guest is a user action, not a remaining first-run step, so
  setup prints no `next:` line for it and a running guest is not told to start again.

## 0.1.0 — 2026-12-01

The first GitHub Release. Host requirements and honest limits are the README's
requirements section and [`docs/status.md`](docs/status.md); install steps are
[`docs/install.md`](docs/install.md).

### Added

- **Arch setup offers the AUR pieces.** `bdroid setup --install-deps` on Arch proposes
  installing `binder_linux-dkms` when the kernel has no binder and, on NVIDIA hosts,
  `waydroid-nvidia-bin` (which pulls in the NVIDIA driver as its dependency) — through
  yay/paru when one is installed, otherwise the official AUR snapshot with `makepkg -si`,
  always as the invoking user after a terminal consent. Secure Boot, `--json`, a missing
  terminal or `--no-wdn` skip the offer; declines and failures print the exact manual
  command and setup continues.
- **Runtime provenance.** `bdroid runtime patches ID` shows the base commit, patch-set name,
  tree hash, waydroid-nvidia version and feature versions recorded in an installed or cached
  bundle manifest, without applying or changing anything.
- **One-command install.** `install.sh --from-release [TAG]` resolves the newest packaged
  `v*` release, downloads the archive and its `SHA256SUMS`, verifies the checksum, and runs
  the packaged installer; `curl … | sh -s -- --from-release` is the documented path.
  `cargo xtask package` now writes `dist/SHA256SUMS` for the release asset.
- **Setup installs missing host tools.** `bdroid setup --install-deps` runs the required
  preflight, installs the missing tool packages with `pacman`, `apt-get` or `dnf`, then
  continues setup; kernel binder, Wayland, the GPU driver, disk and optional
  Waydroid/NVIDIA images stay manual. After a `/usr` install, `install.sh` now asks
  `Setup with dependencies? [Y/n]` and runs setup itself; `--no-desktop` installs only the
  daemon and CLI, and uninstall matches either component set.
- **Multi-instance Android.** `bdroid create/start/session/stop/delete/reset/prepare` drive
  any number of containers on one host through a parameterized Waydroid patch-set: separate
  `/data`, binder nodes, bridge, D-Bus name and ADB port per instance.
- **Runtime bundles.** Pinned Waydroid tree + patch set, hash-verified, installed under
  `/var/lib/bdroid` with `runtime install/remove/use/default/rollback` per instance. The
  default catalog is the public `blackdroid-runtimes` release; `runtime download` verifies one
  `.tar.gz` (`archive_sha256`), rejects traversal and symlinks, checks the inner `SHA256SUMS`,
  and extracts into the user cache. File-by-file mirrors and `file://` catalogs still work.
- **Setup provisions the runtime.** `bdroid setup` detects the GPU family and downloads the
  newest matching catalog bundle, installs it through rootd and makes it the default;
  `--no-runtime`, `--runtime-family mesa|nvidia` and `--runtime <id>` override. `install.sh`
  now requires `tar` and restarts the user daemon on upgrade; `bdroid uninstall --purge` also
  removes the user cache and config.
- **Official image catalog.** `image list/download/install/use/remove` against the upstream OTA
  channels, resumable downloads, sha256 checks, `--base-url` for a mirror or an offline tree,
  per-instance system/vendor binding, disk preflight.
- **Per-instance ADB.** Own server on an allocated host port (5555–5599) released on stop, DHCP
  guest address with a waited static fallback, automatic key staging, and
  `install/uninstall/shell/pull/push/screenshot/ui-dump` with structured exit codes.
- **ARM translators.** `libndk` and `libhoudini`, cached on demand, applied per instance,
  verified through the guest `abilist`; `--translator auto` resolves from the host CPU.
- **GPU renderers.** `mesa`, `nvidia-prolapse`, `glibc-shim` and `venus`, with `native_gl`
  selectable per mode and `--gpu-mode auto` resolving from the host renderer; `bdroid gpu`
  reports which host assets each mode needs. `bdroid gpu switch
  nvidia-prolapse|glibc-shim|venus` runs the installed waydroid-nvidia tools to switch the
  shared host assets, updates every NVIDIA instance, and leaves the guests stopped.
  `bdroid gpu` now reports `nvidia-prolapse` as missing until `vendor_image.py` has actually
  gated and installed the vendor image.
- **Resource limits.** Per-instance `--memory-limit`, `--memory-high`, `--cpu-limit`,
  `--pids-limit`, `--io-limit` plus a host-wide dynamic I/O budget; fixed guest
  `--width/--height/--density/--refresh` and a growable `--data-size` ext4 `/data`.
- **Running-instance limit.** `user.max_running_instances` (0 = off) with
  `user.instance_limit_mode = off|soft|hard`. Hard refuses a start above the limit with a
  precondition error and a remedy; soft allows it with a warning in the launcher and CLI;
  off disables the check. Only running, starting and frozen guests count, so `create`
  stays free; an already running target consumes no slot; lowering the limit blocks new
  starts but never stops a guest. Concurrent starts reserve a slot under a short lock, and
  the launcher Settings page exposes both keys.
- **Window shell.** `bdroid-shell`, a per-instance Smithay compositor: fixed guest output with
  `stretch`/`fit`/`native` scaling, fullscreen and sidebar hotkeys, an egui icon strip beside
  the guest, closing the window detaches (the instance keeps running) and reopens without
  restarting Android, plus a headless mode for ADB-only guests. The launcher can change the
  window scale of an existing shell instance; it applies on the next start.
- **Keymap editor and HUD.** The sidebar keymap button opens a 300 px modal editor over the
  dimmed guest: drag controllers from the palette or move existing markers, edit every
  implemented type, capture keyboard/mouse chords, switch/create/delete default and per-app
  profiles, tune per-profile HUD opacity, and save atomically. During play an
  input-transparent HUD draws bound controllers over the game; unknown scrcpy-mask JSON fields
  survive a save.
- **Shared UI language.** `user.language` (`system`/`en`/`ru`) in `config.toml` is written by
  the launcher or `bdroid config set` and followed live by open shell windows; one resolver in
  `bdroid-core` keeps the launcher and the shell on the same language.
- **Input engine.** scrcpy-mask keymap profiles (`bdroid keymap`) with tap/swipe/dpad/fire
  controllers injected as `wl_touch`, per-application profiles selected by the foreground
  package, mouse-as-touch, cast-spell mappings, FPS mouse-look through touch or the native
  relative-pointer FIFO, and gamepad input.
- **Launcher.** `bdroid-desktop`, a packaged Tauri 2 + Vue 3 window: instances, runtime,
  images, doctor and settings; live state and download progress over the daemon's event stream;
  English and Russian UI.
- **Launcher recovery and cleanup.** A stopped daemon is explained on the instances screen with
  copyable setup, start and log commands plus a Doctor link; installed runtimes and images can
  be removed from their pages through the CLI's pkexec path, with in-use and default entries
  blocked.
- **Command palette actions.** The launcher palette starts a stopped instance and stops a
  running one without leaving the keyboard, confirms the action with a toast, and hides those
  actions while the daemon is offline.
- **Start the launcher at login.** Settings writes an XDG autostart entry that runs the
  installed launcher on sign-in; `bdroid uninstall` removes it.
- **Setup and removal.** `bdroid setup --check` (read-only preflight), journaled
  `bdroid setup --dry-run` with rollback, per-bridge firewall rules with UFW/iptables backend
  selection, udmabuf udev rule, `bdroid doctor` with one remedy per failed check,
  `bdroid uninstall [--purge]`.
- **Agent surface.** `bdroid schema` (the whole command tree plus every error kind as JSON),
  `--json` everywhere with `message`/`hint`/`kind`/`exit_code`, `bdroid bugreport`,
  `bdroid logs`, `bdroid library`, and server-pushed `events.subscribe` / `op.progress`.

### Changed

- **Instance page reads top to bottom.** Status, configuration and diagnostics are grouped,
  the header and its actions stay visible while scrolling, Advanced saves from a footer, the
  status card shows a dash while stopped, disclosure cards share one chevron, logs use a
  segmented switch, GPU and Native GL are listed once, and the ADB controls have clearer
  labels and screen-reader text.
- **Launcher actions follow one hierarchy.** The instance page reuses the list's action menu,
  so Reset and Delete are no longer primary buttons; a broken instance shows Reset first;
  image and runtime removal moved to a card icon; Make default is the primary runtime action;
  Doctor's report tools sit in a menu; on/off settings use switches; and the instance view
  toggle moved to the page header.
- **`bdroid start` now launches the instance; `bdroid up` is gone.** `bdroid start` boots
  the container if needed, starts the desktop session and connects ADB; `bdroid stop` is
  its inverse. `bdroid container start` starts only the supervisor for debugging. There
  are no aliases: the old container-only `start` and the `up`/`ensure` spelling are gone.
- **New instances default to `fit`.** The shell preserves the guest aspect ratio with
  letterbox/pillarbox bars instead of stretching it; `stretch` and `native` remain per-instance
  choices, and existing files keep their stored value.

### Fixed

- **A configured host no longer pays a second pkexec prompt.** `bdroid setup --install-deps`
  skips the privileged setup pass when no package is missing and every required host check
  already passes, so the `Setup with dependencies? [Y/n]` pass of `install.sh` no longer
  asks for polkit a second time just to re-run a no-op.
- **A pending ADB authorization no longer fails the start.** `bdroid start` reports the
  booted guest with an `unauthorized` ADB state and the prompt remedy instead of waiting
  60 s and returning a timeout; a missing or unreachable ADB server is a warning, not a
  failed start.
- **Failed starts clear the cached `starting` state.** A refused container start, a failed
  shell or session spawn and a boot timeout refresh the launcher state from rootd (or
  stopped), so the list cannot stay on "starting" after the guest is gone.
- **A stale glibc-shim staging is reported.** `bdroid gpu` marks the mode `stale` when the
  staging was built for another driver than the loaded module, and a start refuses with the
  `waydroid-nvidia-setup --mode glibc-shim` and `bdroid prepare` remedy instead of booting
  a black guest.
- **Sidebar polish.** The overflow mini-bar now grows up from the ellipsis and closes
  after a hidden button is used; the strip shows a pressed state, and the keymap editor
  names the binding slot it is capturing.
- **Launcher retries a failed host load and backs off reconnects.** A load that fails while
  the daemon is starting is no longer cached as done, so the next page mount retries; event
  reconnects now wait 5 s instead of retrying every second.
- **Runtime removal ignores a stale rollback target.** `bdroid runtime remove` clears
  `previous_runtime_id` on instances that only kept the bundle for rollback; an active
  binding or a resolved runtime path still blocks removal.
- **Launcher UI states and recovery.** Route changes reset the page scroll; delete/reset show
  their own busy labels; starting/stopping instances stay in the running/stopped filters;
  cached images and runtimes can be removed; URL and translator downloads show
  progress; config, cache and host errors are per-card and retryable; shortcut recording stops
  on an outside click; and the palette, sidebar separator, toasts, logs and keymap app picker
  gained keyboard, screen-reader and failure states.
- **Launcher errors and validation.** Unhandled Vue errors now surface as a toast instead of only
  the console, toast dismiss buttons are labelled for screen readers, and the advanced display
  limits are checked by one tested helper shared with the form.
- **Launcher failures are visible and retryable.** Catalog and translator errors show a retry
  instead of an empty section, failed downloads and clipboard writes surface a toast, deleting
  an instance leaves the page only on success, a dead daemon clears the stale online badge, and
  the list, palette and instance header gained clearer empty, loading, keyboard and
  accessibility states.
- **Instance creation and detail stay on screen.** The create dialog validates the name before
  asking the daemon, shows the resolved runtime, image, GPU and translator with full plan errors
  and install hints, links to Runtime/Images when a catalog is empty, and refreshes the installed
  lists on open. The instance page validates display limits before Apply, shows a
  runtime/image/mode/ADB summary, retries screenshots and keymap loads, adds log copy and a
  loading state, and blocks double runtime switches.
- **Image and runtime ids cannot escape their store.** Every manifest load now refuses an
  id that is empty, hidden or contains a path separator, so `bdroid image use` and direct
  RPC calls cannot join a path outside `/var/lib/bdroid`; install and remove share the
  same check.
- **Runtime image requirements accept wildcards and alternatives.** A bundle that accepts
  any vendor image, which is the bundle builder's default, now binds the system image's
  vendor instead of trying to download an image literally named `any`; rootd accepts `any`
  and `a|b` alternatives on create and runtime switches. The create plan also refuses an
  explicit image the runtime does not accept before downloading it.
- **Re-prepare keeps instance options.** Changing the display mode or window scale no longer
  replaces the stored waydroid section with defaults: the launcher and `bdroid prepare` send
  the complete section, so resolution, density, refresh and resource caps survive. The
  Display & performance form shows the shell's effective 1280×720 at 60 Hz instead of an
  empty auto field.
- **Instance limits can return to auto.** The CPU, memory and soft-memory controls have an
  Auto button and explain what auto means; the memory floor is 2 GiB because a 1 GiB hard
  cap crashed `system_server` at boot.
- **Packaged upgrades restart rootd.** `install.sh` restarts an active `bdroid-rootd`, so the
  new privileged schema is live immediately and the launcher no longer reads a stale
  `display_scale` from the previous binary.

### Known limits in this release

The Android guest is a privileged container and not a security boundary; `bdroid-rootd` runs
with a 0666 socket, a uid allowlist and no mount namespace pending security review; Mesa on
AMD/Intel has no live hardware evidence yet; mixed renderer roots on one host are not
implemented. Full list: [`docs/status.md`](docs/status.md) ("Known limits").
