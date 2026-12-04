# Install

This guide takes a supported Linux host to the first guest. It is the user-facing companion to
[`plan/setup-testing.md`](plan/setup-testing.md), which records the setup contract and the
open hardening work.

`bdroid setup` configures the product's own files, units and allowlist and installs the distro
packages for missing required host tools. Pass `--no-deps` when packages are managed elsewhere;
then distro packages, Waydroid and the NVIDIA host stack remain prerequisites.

## 1. Host prerequisites

| Need | Why | Check |
|---|---|---|
| Linux kernel with `binder`/`binderfs` | Android containers | `bdroid doctor` → `binder` |
| LXC (`lxc-info`, `lxc-start`, `lxc-attach`) | container lifecycle | `bdroid doctor` → `lxc-*` |
| Wayland session | guest windows | `bdroid doctor` → `wayland` |
| GPU driver and `/dev/dri/renderD*` | hardware rendering | `bdroid doctor` → `gpu` |
| `python3`, `curl`, `tar`, `unzip` | Waydroid runtime, runtime archives and translators | `bdroid doctor` |
| `adb` (android-tools) | host ADB server and the guest authorization key | `bdroid doctor` → `adb` |
| `wl-clipboard` (`wl-copy`, `wl-paste`) | host↔guest text clipboard in `shell` mode | `bdroid doctor` → `clipboard` |
| `busctl` (systemd) | supervisor ownership checks before start/delete | `bdroid doctor` → `busctl` |
| polkit (`pkexec`) or a root shell | privileged setup and admin operations | `command -v pkexec` |
| systemd with a user manager | units, rootd activation, user daemon | `systemctl --user status` |
| UFW or nft/iptables | per-bridge DHCP, DNS and forwarding | see §6 |
| Disk space for images and instance data | system/vendor images, userdata | `df -h /var/lib/bdroid` |

Install these with the distribution's package manager, or let `bdroid setup` do it. The exact
package names differ; the names above are the binaries `doctor` looks for.

### Distro package examples

These are starting points, not a portable package map; verify names for your release.

| Need | Arch | Debian/Ubuntu | Fedora |
|---|---|---|---|
| LXC | `lxc` | `lxc` | `lxc` |
| Python, curl, unzip | `python`, `curl`, `unzip` | `python3`, `curl`, `unzip` | `python3`, `curl`, `unzip` |
| ADB | `android-tools` | `adb` | `android-tools` |
| Clipboard | `wl-clipboard` | `wl-clipboard` | `wl-clipboard` |
| polkit / `pkexec` | `polkit` | `polkitd` (older releases: `policykit-1`) | `polkit` |
| Wayland session | a compositor, e.g. `plasma-workspace` or `gnome-shell` | the same desktop packages | the same desktop packages |
| GPU | `mesa` or the NVIDIA driver | the Mesa/NVIDIA packages for the GPU | `mesa-dri-drivers` or the NVIDIA driver |
| iptables frontend | `iptables-nft`; add `iptables-legacy` when the host needs that frontend | the distro `iptables` package; add the legacy frontend when it is split out | `iptables-nft` |
| UFW (optional) | `ufw` | `ufw` | `ufw` |

**Launcher tray (optional).** The launcher offers a tray icon that is off by default; turn it
on in Settings. It needs a StatusNotifier host: KDE provides one, GNOME needs the
AppIndicator/KStatusNotifierItem extension, and other desktops may need a similar host. No
AppIndicator library is loaded. Without a host the switch is disabled, the launcher stays
window-only, close quits and the autostart entry opens the window.

Kernel binder support is not a portable package name. Check it with `bdroid setup --check`;
when the kernel lacks `CONFIG_ANDROID_BINDER_IPC`, use a kernel or DKMS module that provides
`binder_linux`/`binderfs`. Waydroid remains a separate upstream install; on Arch, setup can
offer the two AUR host pieces below.

### Arch AUR offer

On Arch, `bdroid setup` offers to install two host pieces from AUR as the invoking user,
after naming them on the terminal:

- `binder_linux-dkms` when the running kernel has no Android binder;
- `waydroid-nvidia-bin` on NVIDIA hosts when no waydroid-nvidia root is staged yet. The
  package pulls in the NVIDIA driver as its dependency, and the prompt says so.

`yay` or `paru` is used when one is installed; otherwise the official AUR snapshot plus
`makepkg -si`. The offer is skipped when Secure Boot is enabled (dkms modules need a reboot
for MOK enrollment), when there is no terminal and `--yes` was not passed, in `--json` mode,
and with `--no-wdn`. A decline never fails setup: the exact manual command is printed. waydroid-nvidia itself comes
from [its upstream](https://github.com/Shiro836/waydroid-nvidia); the AUR package is the
maintained Arch packaging.

### Remedy index

`bdroid setup --check` and `bdroid doctor` print one remedy per failed check. Use this map when
the remedy names something your desktop or distro does not provide:

| Check | What to do |
|---|---|
| `binder` | boot a kernel with Android binder/binderfs; §1 |
| `lxc-info`, `lxc-start`, `lxc-attach` | install LXC; §1 |
| `python3`, `curl`, `unzip` | install the missing tool; §1 |
| `adb` | install `android-tools` (or the distro `adb` package); §1 |
| `wl-clipboard` | install `wl-clipboard`; host↔guest text clipboard needs `wl-copy` and `wl-paste`; §1 |
| `busctl` | install systemd; rootd uses it to check supervisor ownership; §1 |
| `wayland` | run from a Wayland session, not X11 or a bare SSH shell; §1 |
| `gpu` | install the GPU driver so `/dev/dri/renderD*` appears; §1 |
| `runtime-dir`, `systemd-user` | log in through a session with a user systemd manager; §1 |
| `root-helper` | install polkit/`pkexec`, or run setup from a root shell; §3 |
| `disk` | free space under `/var/lib/bdroid`; §1 |
| `firewall` | install an iptables frontend; rootd selects UFW or direct rules; §6 |
| `waydroid` | install stock Waydroid or an image set explicitly; §1 and §5 |
| `wdn` | run the waydroid-nvidia installer (on Arch, setup offers it from AUR); not needed for Mesa; §1 |
| `existing-install` | informational; repeat setup is safe; §3 |

NVIDIA modes additionally need the vendor driver and the waydroid-nvidia host stack (vendor
image, staged roots for C–F, Venus socket for G). Without it, use Mesa. Mixed NVIDIA modes on
one host remain a product gap.

A stock Waydroid installation is the source of the shared `system.img`/`vendor.img`; `setup`
hardlinks them into the private image sets when they are present. If Waydroid is not installed,
setup still completes; `bdroid create` downloads the image its runtime requires, or you can
install an image set explicitly.

## 2. Install the package

### One command

```sh
curl -fsSL https://raw.githubusercontent.com/hateoff0/blackdroid/main/install.sh | sh -s -- --from-release
```

`--from-release` resolves the newest `v*` package release, downloads the archive and its
release `SHA256SUMS`, verifies the archive, then runs the packaged installer. Running the same
command on an existing install upgrades it in place (see [Updating](#updating)). Runtime
bundles use separate tags, so the installer filters for `v<version>` releases. Pin a version
with `--from-release v0.1.1`; `--check` verifies without writing. The archive is cached under
`~/.cache/bdroid/install`.

### From a packaged artifact (no Rust on the target)

Download `bdroid-<version>-<target>.tar.gz` from
[GitHub Releases](https://github.com/hateoff0/blackdroid/releases). The `--from-release`
installer above does the same download, checksum and unpack for you. To build the same
artifact yourself (mirrors, offline targets, contributors):

```sh
cargo xtask package
```

It writes `dist/bdroid-<version>-<target>.tar.gz` with the same contents and checksums
([`release.md`](release.md) records what an asset contains). Copy that archive to the target
host, then:

```sh
tar -xzf bdroid-<version>-<target>.tar.gz
cd bdroid-<version>-<target>
./install.sh --check     # verify SHA256SUMS and the binary version, write nothing
./install.sh             # installs under /usr; asks for root through pkexec
./install.sh --no-desktop  # daemon and CLI only; no launcher, entries or icons
./install.sh --desktop     # re-add the launcher to a daemon-only install
```

`install.sh` installs `bdroid`, `bdroidd`, `bdroid-rootd`, `bdroid-shell`, `bdroid-pointer`
and `bdroid-desktop` under `/usr/bin`, the package manifest under `/usr/lib/bdroid`, the
launcher/shell desktop entries and hicolor icons under `/usr/share`, and the guide/license
under `/usr/share/doc/bdroid`. `--no-desktop` skips `bdroid-desktop` and its desktop entries
and icons, keeping the daemon, the shell, the pointer helper and the CLI; an earlier full
install has those files removed, and the manifest lists only what is installed. An update
without either component flag keeps the set already installed, so a daemon-only host does not
grow a launcher; `--desktop` re-adds it. It verifies the artifact checksums before any write
and does not need a Rust or Bun toolchain.

After installing under `/usr`, the script asks once,
`Set up the host now? … [Y/n]` (an update asks `Finish the update with setup? … [Y/n]`).
Answering yes runs the privileged setup in the installer's own root process, then
`bdroid setup --yes` as the invoking user (§3); the `--yes` covers the AUR offer, so the
one-line install does not stop again. Setup is not asked for the password a second time:
`pkexec` started from a `runuser` session has no logind session, so polkit would reject the
authentication. Answering no leaves the package installed and prints the command to run
later. A non-interactive install with no terminal is incomplete and exits 1 unless
`--no-setup`; `--check` and `--prefix` never run setup.

### Updating

Run the same one-line command. The installer reads the installed `bdroid --version`, reports
the old and new versions, and replaces the package files in place; `/var/lib/bdroid` data is
not touched. It refuses an automatic downgrade when `--from-release` resolves to a release
older than the installed build; pass an explicit `--from-release TAG` to downgrade on purpose.
`--check` now prints the installed version beside the artifact and still writes nothing.

Package files are not the whole update: the systemd units, the udev rule and the allowlist are
owned by setup, so the script runs a forced privileged pass after installing them. The pass
is forced on every `/usr` install, not only on a version change, so a reinstall also restores
those files and a previous setup that failed before writing them is repaired; setup is
idempotent. A second, unprivileged pass as the invoking user then offers AUR packages
and provisions the runtime. Running guests survive both service restarts
(`KillMode=process`); a running shell keeps its current binary until the next session. With
no terminal the setup step is skipped, the exact `--force` command is printed, and the
script exits 1 so automation does not treat an incomplete update as finished; run that
command before the next start.

Runtime bundles and image sets are separate, versioned artifacts. A package update leaves them
alone; run `bdroid update check` after the update to see newer builds and their install
commands. `bdroid setup` does not upgrade an installed runtime on its own.

`./install.sh --prefix DIR` stages the same tree under `DIR` for packaging tests; host setup
always uses the `/usr` layout. If the host has an older source-built install under
`/usr/local/bin` and `/usr/libexec/bdroid`, run that `bdroid uninstall` first; the package
installer owns only the `/usr` layout.

### From a source checkout (contributors)

```sh
cargo build -p bdroid-rootd -p bdroidd -p bdroid-cli -p bdroid-shell
cargo build --release --features custom-protocol \
  --manifest-path apps/desktop/src-tauri/Cargo.toml  # launcher
cargo xtask ci
```

`bdroid setup` stages the binaries it can see, so a development build installs the same way.
For a development run without installing units, use the `--home`/`--socket` flags described in
[`development.md`](development.md). The rest of this guide uses the installed path.

## 3. Run setup

Check the host before writing anything:

```sh
bdroid setup --check
bdroid setup --check --json     # same checks, machine-readable
```

`bdroid doctor --preflight` is the same read-only contract. It names a missing package,
kernel feature, Waydroid asset, disk or socket before setup touches the host. Required
failures exit non-zero; optional misses (stock Waydroid images, NVIDIA staged roots) are
listed as warnings because an image set can be installed explicitly.

Then run setup:

```sh
bdroid setup                    # host files, missing packages and the GPU-matched runtime
bdroid setup --no-deps          # skip distro packages; their tools must already be present
```

Setup runs the same required checks as `--check`, installs the missing packages with the
host's package manager (`pacman`, `apt-get` or `dnf`), then continues. It covers the tool
packages (`lxc`, `python3`, `curl`, `unzip`, `tar`, `adb`, `systemd`, `iptables`,
`wl-clipboard` and `polkit`); kernel binder, the Wayland session, the GPU driver, disk space
and optional Waydroid/NVIDIA images are still reported but not installed. A missing package
manager or a failed install stops setup before any host file is written. When the host is
already configured and nothing is missing, setup prints `setup: host is already configured; no
privileged step needed` and does not ask polkit again. On Arch the AUR offer from §1 runs
after the package pass. `install.sh` passes `--yes` after its single question; a manual
`bdroid setup` keeps its own AUR prompt, and `--no-wdn` skips it.

Setup also provisions the runtime that matches the host GPU. It uses the same policy as
`--gpu-mode auto`: an NVIDIA render node selects the `nvidia` family, every other renderer
selects `mesa`. The daemon downloads the newest catalog bundle for that family, rootd installs
it and the daemon makes it the default. Override the choice with:

```sh
bdroid setup --runtime-family mesa      # hybrid GPU or a deliberate Mesa run
bdroid setup --runtime-family nvidia
bdroid setup --runtime blackdroid-nvidia-0.1.0
bdroid setup --no-runtime               # host files only
```

`--check` reports the detected family, installed runtimes and the current default without
using the network. `--dry-run` prints the runtime plan next to the host changes. A catalog,
network or daemon failure does not undo host setup; setup prints the exact retry command and
exits successfully. An explicit `--runtime <id>` failure is an error.

On an NVIDIA host without the `waydroid-nvidia` host stack, setup still installs the runtime
and prints the missing vendor-image prerequisite. It does not silently fall back to Mesa.

To see the writes first without changing the host:

```sh
bdroid setup --dry-run
```

Each planned change is prefixed with `dry-run:`; no file and no journal is written.

The CLI re-execs the privileged rootd through `pkexec` when it is not already root, so the
documented command is always `bdroid setup`. `sudo bdroid setup` also works: rootd reads
`SUDO_UID` when `PKEXEC_UID` is absent. Setup writes:

- `/etc/bdroid/rootd.toml` with the invoking uid in `[access].uids`;
- `/var/lib/bdroid/{runtimes,images,instances}` and `/run/bdroid`;
- `/usr/bin/{bdroid,bdroidd,bdroid-rootd,bdroid-shell,bdroid-pointer,bdroid-desktop}` when
  it can see the binaries (a packaged install already put them there; setup only verifies
  their mode) and notes a missing launcher without failing;
- both systemd units and `/etc/udev/rules.d/70-bdroid-udmabuf.rules`;
- the private base cfg and the local/official image sets when stock images exist.

Every changed file is recorded in `/var/lib/bdroid/setup-journal.json` with
`schema_version = 1`, `status = "ok"` or `"failed"`, the action list and, on failure, the
error. A fatal write rolls the run back in reverse order: replaced files are restored,
created units and udev rules are removed, and the optional stock/image steps are isolated so
a cross-filesystem hardlink is reported without leaving partial files. The journal itself is
kept as the post-failure record.

It then enables/restarts `bdroid-rootd.service` and enables `bdroidd.service` for the user.
Activation is part of the result: if rootd never reports `active`, setup exits non-zero and
prints `systemctl status`/`journalctl` commands. If the user daemon cannot be reached, setup
prints the exact `systemctl --user enable --now bdroidd.service` and
`loginctl enable-linger <user>` commands. Repeat setup is safe; existing allowlist entries and
data are preserved. Runtime provisioning runs after this activation, through the user daemon.

On success, setup prints the remaining first-run commands with a `next:` prefix, for example:

```text
next: bdroid create android --runtime blackdroid-nvidia-0.1.0
next: bdroid start android
```

Installed runtime ids replace the placeholders. An existing instance prints no remaining
host-setup step: starting a guest is a user action, not part of setup. Images are not a
separate first-run step: `bdroid create` downloads and installs a missing image set itself.
On a host without a runtime, setup prints `next: bdroid setup` instead.

Current limit: rollback covers only the files setup writes; host packages, Waydroid/WDN assets
and the runtime provisioning step are never rolled back. Run `bdroid doctor`
immediately afterwards and treat a failure as a setup failure.

## 4. Verify

```sh
bdroid doctor
```

Every failed check prints one remedy. The expected first-run order is: host tools and Wayland
pass, rootd and the user daemon are active, the allowlist contains your uid, the directories
and image checks pass, and UFW is active (if used).

If `bdroid doctor` cannot connect to the user daemon:

```sh
systemctl --user enable --now bdroidd.service
```

If rootd is inactive:

```sh
systemctl status bdroid-rootd.service
```

## 5. Runtime and images

Choose a runtime bundle and, if needed, an image set before creating an instance. Setup
already installs the GPU-matched runtime; `create` downloads and installs the image its
manifest requires. Runtimes and explicit image choices come from the public catalogs:

```sh
bdroid runtime list --available
bdroid runtime download blackdroid-nvidia-0.1.0
bdroid runtime install blackdroid-nvidia-0.1.0
bdroid runtime default blackdroid-nvidia-0.1.0
bdroid runtime use <instance> <runtime>       # or bind one guest explicitly
bdroid image download --official --android-version 13 --variant gapps
bdroid image use <instance> <image>
```

`runtime download` is unprivileged and verifies the archive and its inner `SHA256SUMS` into the
user cache; `runtime install` is the rootd step. `--base-url` selects a mirror or a local
`file://` catalog, and the last fetched base is reused. A local bundle works without the
network:

```sh
bdroid runtime install ./bundle
bdroid image install ./image-bundle
```

To use a mirror or an offline OTA tree, pass `--base-url` with an `https://` mirror or a
`file://` directory laid out like the upstream OTA (`system/lineage/waydroid_<arch>/` and
`vendor/waydroid_<arch>/`):

```sh
bdroid image list --base-url file:///srv/waydroid-ota
bdroid image download --official --android-version 13 --variant gapps --base-url https://mirror.example/ota
```

An interrupted download keeps its partial files in the daemon cache and the same command
resumes it. A failed transfer does not replace an already cached image; a hash or size
mismatch discards the partial set and names the source problem. Network failures print a
remedy instead of falling back to another source.

`bdroid image list` shows the catalog and installed state. `bdroid create --image <id>` binds
an explicit set and installs it when only the cache has it.

After changing an instance's runtime, re-run `bdroid prepare <name>` with the same display and
resource options; it regenerates the instance's base prop and LXC config. `bdroid runtime use`
does not rewrite generated props for an existing instance.

## 6. First instance

```sh
bdroid create gaming --scale fit
bdroid start gaming           # boot + desktop session + ADB; safe to repeat
bdroid adb shell gaming getprop sys.boot_completed
```

Before the guest boots, rootd creates `~/.android/adbkey` with `adb keygen` when it is absent
and installs the public half into the instance data, so the first `start` produces an authorized
device. A guest that booted before the key existed stays `unauthorized` until it is stopped and
started once more.

Per-bridge firewall rules are installed by rootd after the bridge appears and removed on
stop/delete. rootd selects the backend at each start:

- **UFW host:** when UFW is active and an iptables frontend can list `ufw-before-input`, the
  DHCP/DNS/forward accepts go into `ufw-before-input` and `ufw-before-forward`.
- **No UFW, or its chains are not visible:** the same accepts go directly into `INPUT` and
  `FORWARD`, preferring `iptables-legacy` (what `waydroid-net.sh` uses) and falling back to
  `iptables`.

The set covers input `53/udp,tcp` and `67/68`, forward in/out, and the `mangle` CHECKSUM rule
for DHCP replies. `bdroid doctor` reads the status rootd publishes next to its socket and
names a missing input/forward/mangle group for every running instance. For an already-running
guest whose rules went missing, `bdroid health gaming --repair` re-adds only blackdroid's own
groups and refuses when the bridge or dnsmasq is down. If `bdroid container start` refuses
because it cannot install the rules, fix the host firewall and start again; do not disable UFW.

`waydroid-net.sh` prefers `iptables-legacy`; UFW on current Arch uses nft. That split
is why a guest can get DHCP and ping `1.1.1.1` while every page fails with
`ERR_NAME_NOT_RESOLVED`. To inspect live rules on the bridge:

```sh
sudo nft list ruleset | grep -A8 waydroid
sudo iptables-legacy -S | grep -E '53|67|68|waydroid'
sudo iptables -S INPUT FORWARD | grep waydroid
```

The product owns these rules; the harness notes are a development reference, not a second
setup path.

## 7. Uninstall

```sh
bdroid uninstall --launcher  # removes only bdroid-desktop and its menu entry
bdroid uninstall --keep-data # removes units, allowlist and all components; keeps /var/lib/bdroid and user config
bdroid uninstall --purge     # also removes runtimes, images, instances, user cache, logs and config (asks first)
```

`--launcher` is the Settings "Remove launcher" action: the daemon, CLI, shell,
runtimes, images, instances and user config stay, so the host can be driven from a
terminal or reinstalled with the launcher later. `--keep-data` is the default (plain
`bdroid uninstall`) and matches the Settings "Everything, keep data" action.

`--purge` asks for confirmation before stopping instances; add `--yes` for
non-interactive runs. The user cache is `$BDROID_HOME/cache` (normally
`~/.local/share/bdroid/cache`); instance logs are `$BDROID_HOME/logs`; the config is
`~/.config/bdroid` (keymaps included).
Plain uninstall stops the user daemon before removing its binary and reloads the removed unit.
It removes only files that exist, so it matches both the full and the `--no-desktop` install.

Plain uninstall and `--purge` are live-tested; `--launcher` is covered by the rootd fixture
test and the Settings action. Review the printed actions before confirming if the host also
uses stock Waydroid.

## Known setup gaps

The packaged install path and the prepared-host setup path are usable. This guide covers the
prerequisite and remedy path (S2), the artifact install (`install.sh`, no Rust on the target),
the activation/first-run result (S5–S6), the journal/dry-run/rollback behavior (S4), and the
download/mirror/offline path (S7). The remaining open cells — a host without stock Waydroid, a
host without NVIDIA, and an iptables-legacy first install — are tracked as S9 in
[`plan/setup-testing.md`](plan/setup-testing.md). Do not document a workaround there as a
product feature.
