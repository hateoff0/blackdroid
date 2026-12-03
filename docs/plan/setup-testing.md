# Setup, packaging and testing plan

## First-run contract

`bdroid setup` is the only product-owned first-run path. It is a **host setup**, not a package
manager and not a bootstrap: the host packages and the Waydroid/waydroid-nvidia deployment
must already exist. The split matters because a clean-machine failure reported as "setup is
broken" is usually a missing host prerequisite, not a missing `setup` action.

| Step | Owner | What it provides |
|---|---|---|
| Host packages | user / distro | kernel `binder`/`binderfs`, LXC, Wayland, `python3`, `curl`, `unzip`, `adb`, `busctl`, GPU driver, a firewall backend |
| Waydroid + waydroid-nvidia | user / upstream installer | shared `system.img`/`vendor.img`, the gated vendor image, staged NVIDIA roots for C–F and the Venus socket for G |
| Build or package | developer / package | `cargo xtask package` produces `dist/bdroid-<version>-<target>.tar.gz`; `install.sh` verifies the checksums and installs the three binaries under `/usr/bin` without a Rust toolchain |
| `bdroid setup` | product, root via `pkexec` | allowlist, directories, systemd units, udmabuf udev rule, rootd activation, image seeds; journaled and dry-runnable |
| `bdroid doctor` | product, unprivileged | read-only preflight, PASS/FAIL, one remedy per failed check |
| Runtime + images | product admin | versioned runtime bundle and image set; download or local bundle |
| Instance | product + daemon | create, start, session, ADB, translators, per-bridge firewall |

### What `setup` does today

- runs `bdroid setup --check` / `bdroid doctor --preflight` as a read-only prerequisite
  report before any write;
- `bdroid setup --dry-run` reports the same changes with a `dry-run:` prefix and writes nothing;
- merges the invoking uid into `/etc/bdroid/rootd.toml` (`pkexec`/`sudo` uid is preserved);
- creates `/etc/bdroid`, `/var/lib/bdroid` and `/run/bdroid`, plus the runtime/image/instance
  subdirectories;
- seeds the private base cfg and the local/official image sets when the stock Waydroid
  deployment is present (hardlinks where possible);
- stages `bdroid-rootd`, `bdroidd` and the CLI under `/usr/bin` when it can see them (a
  packaged install already placed them there), writes both systemd units and the udmabuf udev
  rule, reloads udev;
- journals every changed file to `/var/lib/bdroid/setup-journal.json` and rolls a failed run
  back in reverse order, restoring replaced files and removing created ones;
- activates `bdroid-rootd.service`, enables `bdroidd.service` for the invoking user, and exits
  non-zero with `systemctl status`/`journalctl` when rootd never becomes active; a failed user
  manager prints the exact `systemctl --user` and `loginctl enable-linger` commands;
- `bdroid setup --force` runs the privileged pass even when preflight reports a configured
  host; `install.sh` always uses it for its privileged pass, so a package upgrade or a
  reinstall applies the current units, the udev rule and the allowlist instead of skipping
  them;
- prints the remaining first-run commands (`runtime install`, `image download|install`,
  `create`, `image use`, `start`, `session`) and omits the steps already satisfied;
- reports the detected firewall backend (`ufw` before-chains or direct `INPUT`/`FORWARD`); the
  per-bridge rules are installed by rootd at container start.

### What it does not do

- install distro packages, kernel modules or LXC;
- install or initialize Waydroid, waydroid-nvidia, the vendor image or NVIDIA staged roots;
- download a runtime bundle or an image set, or choose a default runtime;
- replug a running guest's firewall rules or prove guest DNS/forwarding without the guest.

## Bootstrap gap (live-bench findings)

Bringing the bench up for the 2026-11-11 patch work exposed the same order every time: host
packages and WDN assets first, then runtime/image staging, then per-bridge network rules, then
the instance. The product-side setup commands did not replace any of those steps. The expensive
parts were:

1. **No single prerequisite report.** `doctor` runs after setup and checks some host tools,
   but setup itself writes first. The read-only `bdroid setup --check` / `doctor --preflight`
   now names the missing kernel feature, LXC binary, Waydroid image or WDN root before the
   first write; setup still writes after the report, so a user who skips it can still hit the
   old order.
2. **The firewall split is the top first-boot support cost.** `waydroid-net.sh` prefers
   `iptables-legacy`; UFW on current Arch uses nft. A guest can get a DHCP lease and
   ping `1.1.1.1`, then fail every page with `ERR_NAME_NOT_RESOLVED` until input `53` rules
   exist; with DNS fixed it still cannot reach the web until forward rules exist. S3 now makes
   rootd select UFW's before-chains when UFW is active and visible, otherwise install direct
   `INPUT`/`FORWARD` rules (legacy frontend preferred), and refuse a start whose rule set is
   incomplete. A failure that still looks like an Android DNS bug is a rule-status bug, not a
   reason to disable UFW.
3. **Setup could "succeed" without a usable stack.** Unit activation failure and a missing user
   daemon were warnings; a host without stock images continued without a runtime or image. The
   user got `setup: ok` and no next command. S5 makes an inactive rootd a failed setup and
   prints the `systemctl`/`journalctl` next step; S6 prints the remaining first-run commands.
   A missing user daemon still prints its exact `systemctl --user`/`loginctl` commands.
4. **Root access is inconsistent in the docs.** The CLI re-execs through `pkexec`; the README
   and several remedies still said `sudo`, and a plain `sudo` flow fails before the product is
   reached on a host without a TTY. S8 makes `bdroid setup` the single documented entry point
   (pkexec by default), keeps `sudo bdroid setup` supported through `SUDO_UID`, and covers both
   uid sources with a unit test.
5. **A runtime switch leaves existing instances stale.** The base prop is regenerated by
   `prepare`/`upgrade -o`; after the bench runtime changed, `net.hostname` stayed empty until
   `prepare --force`. The product already has `bdroid prepare NAME`, but `runtime use` and
   `doctor` do not point at it when an instance's generated props predate the selected runtime.
   The missing piece is stale detection and a remedy, not another refresh operation.

## Hardening backlog

Ordered by value for a clean-machine first run. Each item is accepted only with a runnable
check and, where it touches the host, live evidence.

| # | Change | Why it matters | Acceptance |
|---|---|---|---|
| S1 | **Landed 2026-11-12:** `bdroid setup --check` / `doctor --preflight`, no writes, `--json` | fail before touching the host; one machine-readable contract for setup, doctor and tests | missing package, kernel feature, Waydroid image, WDN root, disk or socket is named before any file is written |
| S2 | **Landed 2026-11-13:** a clean-host install guide and package remedies | setup is not a package manager; users need the exact prerequisite list and distro examples | `docs/install.md` walks a neutral host from packages to first guest, gives distro package examples and a remedy index for every setup/doctor check; remedies name the missing package, session or rule |
| S3 | **Landed 2026-11-12:** firewall backend abstraction and per-bridge rules | DHCP+ICMP without DNS/web is the most misleading first-run failure | rootd detects UFW-nft or direct `iptables` (legacy preferred), installs input `53/udp+tcp`, `67/68`, forward in/out and the mangle checksum rule, publishes `/run/bdroid/firewall.json`, and refuses a start whose set is incomplete; `doctor` names a missing group per running instance. Fake-boundary tests cover both backends, legacy preference, status roundtrip and a corrupt status replacement. Live: removing the UFW rules left a guest with DHCP/ICMP but no DNS or HTTP; installing them fixed DNS and HTTP/HTTPS behind UFW-nft, and the same passed behind direct `iptables-legacy`; the final live check was 27/27. The product rootd start path is live too: a runtime-bound guest created with `bdroid create`, started with `bdroid start`/`bdroid session`, resolved DNS and fetched HTTP/HTTPS 200 behind UFW-nft (`doctor` reported one verified bridge) |
| S4 | **Landed 2026-11-13:** setup journal, `--dry-run`, rollback on failure | partial units/allowlist are hard to diagnose and re-run | every write goes through a transaction that records its undo before applying it; `/var/lib/bdroid/setup-journal.json` (`schema_version = 1`, `status = ok|failed`, changed files, failure error) is rewritten on success and after a rollback; a fatal write restores replaced config/binaries and removes created units/udev rules; the optional stock/image deployment steps are savepoint-isolated and reported without partial files; `bdroid setup --dry-run` writes nothing (including the journal) and prefixes each change with `dry-run:`. Tests cover dry-run, failed-run restore, repeat no-op and journal status; a live dry-run printed every planned change and created no files |
| S5 | **Landed 2026-11-13:** activation is part of the result | "setup: ok" with an inactive rootd is a false success | after the unit write, rootd runs `daemon-reload`, `enable --now` and `restart`, then polls `systemctl is-active` for up to 5 s; inactive, not-enabled or a failed restart exits non-zero and prints `systemctl status`/`journalctl`; a failed user daemon prints the exact `systemctl --user enable --now bdroidd.service` and `loginctl enable-linger <user>` commands. Fake-`systemctl` tests cover active, inactive, failed enable and failed restart. `--json` still has no admin-result shape |
| S6 | **Landed 2026-11-13:** print the exact first-run next commands | setup cannot install a runtime/image, so the user must be handed the path | after successful setup, rootd reads the runtime/image manifests and instances: no instance prints `runtime install` (when no runtime), `image download` (when no image), `create --runtime <id>`, `image use <id>`, `start` and `session`; an existing instance prints no next step, because starting a guest is not host setup. Installed ids are substituted; user-chosen bundle/image paths and unseen ids stay placeholders. Tests cover the empty, installed and existing-instance cases |
| S7 | **Landed 2026-11-13:** resumable downloads, mirror/offline override, network remedies | image/runtime downloads are the other network-dependent step | downloads write to a stable `.partial/<id>` cache and resume with `curl -C -`; a completed file is size-checked and hashed before it replaces the cached image, so a failed run keeps the old set and an interrupted transfer keeps its bytes. `--base-url` accepts an `https://` mirror or a local `file://` OTA tree for `image list/download` and `image install --official`; a local bundle stays the fully offline path and there is no silent fallback to the public OTA. Transfer, HTTP, DNS, timeout and resume errors carry a remedy; `bdroid` prints the daemon hint. Tests cover base validation, hint mapping, resume, a failed transfer keeping the partial, a failed hash preserving the cache and a file-mirror catalog. Live: a `file://` mirror listed both A13 variants, a partial bundle resumed and matched the source hashes, a missing file kept its partial and returned the resume hint |
| S8 | **Landed 2026-11-13:** root-helper consistency | `pkexec` works without a TTY; docs and remedies say `sudo` | `bdroid setup` is the one documented entry point; the CLI re-execs rootd through `pkexec` when not root, and `sudo bdroid setup` passes `SUDO_UID`. `invoking_uid` is unit-tested for both sources, with `PKEXEC_UID` first and an unparseable value falling through; README, the install guide and the `doctor` setup remedies use the plain command. Live: `bdroid setup --dry-run` from a non-TTY shell re-execed through pkexec and exited 0 without writing |
| S9 | **Partial 2026-11-13:** clean-host matrix | setup is live-tested only on one host shape | live cells on the development host (stock Waydroid, UFW-nft, NVIDIA): real first install (setup exit 0, journal `ok`, both services active, doctor `ok` after the optional-local-set fix), repeat setup (only the CLI binary and the firewall note), injected missing daemon source (exit 1, journal `failed`, install restored, services stayed active), plain uninstall (services disabled/stopped, units/allowlist/binaries/CLI/udev and both enable symlinks removed, data preserved) and `--purge` (data removed, services inactive), then setup/doctor recovered to `ok`. The product start path is live on the same host: runtime-bound create, `start`/`session`, guest DNS and HTTP/HTTPS 200 behind UFW-nft; that run found and fixed a create blocker where a host without the optional `[runtime]` bootstrap checked an empty image path. The packaged-install cell is live too: `cargo xtask package` produced a checksummed `0.1.0` artifact, `install.sh --check` and `install.sh` installed `/usr/bin/{bdroid,bdroidd,bdroid-rootd}` plus `/usr/lib/bdroid` and docs, `setup --check` reported `adb`/`busctl` PASS, setup/doctor returned `ok`, repeat setup and install were no-ops, deleting `~/.android/adbkey` then `start` regenerated it before boot and `adb connect`/`shell` were authorized (`sys.boot_completed=1`), and plain uninstall removed the `/usr/bin` binaries, manifest/docs, units and allowlist while keeping data; reinstall/setup/doctor recovered. Still open: no-Waydroid, no-NVIDIA and iptables-legacy-first-install cells; only `systemd-nspawn` without a prepared rootfs is available locally |

S1–S8 have landed; S9 is partial. A first-run failure behind them should be treated as a
prerequisite bug, not as an instance bug, and the raw logs belong in the evidence directory.

## Setup steps

1. **Preflight** (S1, landed): distro/kernel, binder/binderfs, LXC, Wayland, GPU/render node,
   disk, firewall backend, existing install, Waydroid/WDN assets; no writes on failure.
2. **Allowlist**: write `/etc/bdroid/rootd.toml` with `[access] uids = [<invoking uid>]`;
   preserve existing entries; explicit `--user` override. Live setup/doctor/allowlist passed.
3. **Root files**: `/var/lib/bdroid/{runtimes,images,instances}`, `/run/bdroid`, systemd units,
   installed rootd/daemon binaries; ownership/modes.
4. **Units**: `bdroid-rootd.service` (system), `bdroidd.service` (user). The user unit is
   enabled for all sessions through a `default.target.wants` symlink; `KillMode` keeps running
   guests across a rootd restart. Activation result is part of setup (S5, landed).
5. **Network/firewall** (S3, landed): detect UFW-nft vs iptables-legacy, input `53/udp+tcp`,
   `67/68`, route in/out per bridge; verify the legacy `waydroid-net.sh` rules are not the only
   path; no blanket disable. `doctor` reads rootd's published status and names a missing
   input/forward/mangle group.
6. **GPU prerequisites**: NVIDIA render node, `/dev/udmabuf` udev (rule installed), WDN assets;
   stock Mesa otherwise. Modes C–F need staged roots, G needs the official vendor image and
   the Venus socket.
7. **Runtime/images**: install a runtime and required images through admin; setup prints the
   exact remaining commands (S6, landed). No silent download.
8. **Doctor**: run the same checks as the preflight, show PASS/FAIL, exit non-zero on required
   failure, and name the missing host package or rule.

All steps are idempotent. On failure, roll back units/files created in this run; preserve
existing runtime/images (S4, landed). The journal is the diagnostic record and is left behind.

## Uninstall

- stop `bdroidd`/rootd, remove units/socket/policy/firewall rules created by setup, allowlist;
- remove installed binaries and config; plain uninstall removes owned units/allowlist/binaries
  and preserves `/var/lib/bdroid` data (live verified);
- `--purge` removes runtime/images/instances (live verified on the development host);
- never remove another package's rules or files;
- leave a report of what was kept.

## Packaging

- **Landed 2026-11-13:** `cargo xtask package` builds the release binaries and writes
  `dist/bdroid-<version>-<target>.tar.gz` containing `bin/{bdroid,bdroidd,bdroid-rootd}`,
  `install.sh`, `VERSION`, `TARGET`, `LICENSE`, `share/doc/install.md` and `SHA256SUMS`.
- `install.sh` verifies the checksums and the packaged binary version before any write, then
  installs `/usr/bin/{bdroid,bdroidd,bdroid-rootd}`, `/usr/lib/bdroid/manifest.toml` and
  `/usr/share/doc/bdroid/{install.md,LICENSE}`. It re-execs through `pkexec` only when the
  target is not writable; `--check` writes nothing and `--prefix DIR` stages for tests.
  Running it on an existing install reports the installed version, refuses an automatic
  `--from-release` downgrade and runs the forced privileged setup pass in the installer's
  root process after an upgrade, then an unprivileged pass as the invoking user for AUR
  packages and the runtime; a second pkexec is not attempted from the runuser session, where
  polkit has no logind session. A no-terminal upgrade prints the exact `--force` command and
  exits 1 instead of skipping the host pass silently.
- systemd units and the udev rule stay compile-time `include_str!` sources in `setup.rs`;
  setup writes them to `/etc`, so the package does not ship a second, drifting copy. There are
  no shell completions yet.
- Runtime bundles/images are separate admin-installed artifacts, not package payloads.
- Version lives in the workspace `Cargo.toml` and reaches `bdroid --version`, the artifact name
  and `VERSION`; protocol version is separate in `bdroid-proto`.

## Testing

### Layers

| Layer | What it proves | Where |
|---|---|---|
| Unit | pure logic, schema, validation, state transitions | `cargo test` |
| Fake process boundary | command construction, JSON-RPC, ADB/translator/rootd ordering | temp dirs, fake `adb`/`lxc-*`/runtime |
| Contract | installed runtime manifest, patch set, CLI JSON | `cargo xtask ci` + fixtures |
| Live host | real Waydroid/LXC/GPU, multi-instance/soak | a disposable host, outside CI |
| Product E2E | setup → runtime/image → create/start/session/ADB/translator | F gate |

### Fake fixtures

- fake runtime script records argv and writes a minimal `waydroid.cfg`; fake `lxc-info`/
  `lxc-attach` expose state/boot; fake `adb` records `-P`/args and returns `abilist`;
  fake lease; fake `systemctl` returns active/inactive or a failed activation step; local
  translator bundle.
- `bdroid-rootd --home/--runtimes-dir/--socket`, `bdroidd --home/--root-home/--lease-dir/
  --adb/--socket`, temp `BDROID_HOME`; no real `/var/lib/bdroid` writes.
- Fakes must not be presented as live proof; `status.md` records the boundary.

### Live acceptance (F)

1. `cargo xtask ci`.
2. clean host: prerequisites → `bdroid setup --check` → setup → `doctor`.
3. runtime/image install; tampered asset refusal; missing-prerequisite refusal.
4. create/start/session; boot time recorded (live passed).
5. ADB connect/install/uninstall/shell (connect/authorized shell live passed).
6. translator install/verify with ARM-only APK; remove (live libndk passed).
7. two instances: distinct `-P` ports, guest IPs, GPU/VRAM, stop-one (three concurrent live
   passed; GPU/VRAM counters from the matrix).
8. 20-cycle soak: binderfs, bridges, dnsmasq, lxc-start, mounts, iptables/nft, cgroups,
   sessions, supervisors; flat counters; independent stop (passed 2026-11-04; product-owned
   runner still open).
9. uninstall cleanup (plain and `--purge` live passed).
10. network matrix: DHCP, DNS, HTTP and HTTPS from a guest behind UFW-nft and iptables-legacy.

Evidence: timestamped directory with commands, host facts, logs, counters, renderer strings.
No claim without evidence; failures preserve logs.

### S9 open cells

Each cell needs a disposable host, not the development bench.

| Cell | Host shape | Run | Pass |
|---|---|---|---|
| no-Waydroid | no `/var/lib/waydroid` | `bdroid setup --check`, `bdroid setup`, `bdroid doctor` | preflight warns `waydroid`/`wdn` and returns ok; setup completes; `next:` lists runtime/image/create/start; no stock files are invented |
| no-NVIDIA | AMD/Intel render node, no WDN roots or Venus socket | `bdroid setup --check --runtime-family mesa`, `bdroid setup --runtime-family mesa`, create/start | preflight reports `mesa detected`; NVIDIA checks stay warnings; the Mesa runtime installs; the guest boots |
| iptables-legacy-first-install | only `iptables-legacy`, no UFW/nft frontend | `bdroid setup`, create/start, `bdroid doctor`, guest DNS/HTTP | direct backend selected with `iptables-legacy`; doctor reports the bridge; DNS, HTTP and HTTPS pass |

### Regression rules

- Every bug fixed gets a test at the lowest layer that can catch it; live bugs get a regression
  check or explicit manual evidence.
- Schema changes need `schema_version`; released-version migrations and `.bak` restore paths
  become mandatory once a released version exists (not in the pre-release line). Development
  schema 1 is
  recreated/converted, not migrated en masse.
- Rootd LOC budget is 5500 (ADR-0049 rebased ADR-0026); currently 5626 (102%). Add root
  operations to the matching module and keep every file under 500 lines.
- Rootd security changes need a review note and negative tests (bad uid, symlink, tampered
  bundle, path escape, referenced removal).
- Tests never mutate the real `/var/lib/bdroid` or user home.
