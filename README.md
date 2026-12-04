<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="blackdroid logo" width="128" height="128">

# blackdroid

**Android in containers on your Linux desktop. Many guests, one kernel, no VM.**

Stock Waydroid gives you one Android container. blackdroid keeps the container and adds the
parts a desktop product needs: many independent guests, runtime bundles you can pin and roll
back, official image sets, one ADB server per guest, a real window, keymapping and a launcher.
It runs its own patched Waydroid tree, so the distro package and `/var/lib/waydroid` stay
untouched.

**English** · [**Русский**](README.ru.md)

<sub>Documentation under <code>docs/</code> is English-only. The English README is canonical; its Russian mirror changes in the same commit.</sub>

[![CI][badge-ci]][ci]
[![Release][badge-release]][releases]
[![GPL-3.0][badge-license]](LICENSE)
[![Linux + Wayland][badge-platform]](#requirements)
[![Rust stable][badge-rust]](https://www.rust-lang.org/)

**[Install](#install)** · **[What it adds](#what-blackdroid-adds)** · **[30-second tour](#30-second-tour)** · **[Runtimes](#runtimes-and-gpu-modes)** · **[Keymapping](#keymapping)** · **[CLI](#cli-cheatsheet)** · **[FAQ](docs/faq.md)** · **[Docs](docs/index.md)**

</div>

> [!NOTE]
> **Where it stands.** Live on NVIDIA: ten guests at once, ARM-only APKs under translation,
> ADB authorized on first boot. Mesa on AMD/Intel has no hardware evidence yet, mixed GPU
> renderer roots are unimplemented, and `bdroid-rootd` still needs a security review.
> [`docs/status.md`](docs/status.md) is the only status claim.

<details>
<summary><strong>Contents</strong></summary>

- [Install](#install)
- [What blackdroid adds](#what-blackdroid-adds)
- [At a glance](#at-a-glance)
- [30-second tour](#30-second-tour)
- [Runtimes and GPU modes](#runtimes-and-gpu-modes)
- [Keymapping](#keymapping)
- [Architecture](#architecture)
- [First instance](#first-instance)
- [CLI cheatsheet](#cli-cheatsheet)
- [Requirements](#requirements)
- [Honest limits](#honest-limits)
- [FAQ](#faq)
- [Documentation](#documentation)
- [Development](#development)
- [Credits](#credits)
- [License](#license)

</details>

## Install

> [!IMPORTANT]
> The package installs the binaries. `bdroid setup` configures blackdroid's own files. LXC,
> Waydroid and the NVIDIA host stack remain prerequisites; `bdroid setup --check` names every
> missing one before anything is written.

### One command

```sh
curl -fsSL https://raw.githubusercontent.com/hateoff0/blackdroid/main/install.sh | sh -s -- --from-release
```

`--from-release` resolves the newest `v*` package release, downloads the archive, verifies its
SHA256, then runs the packaged installer. Running the same command on an existing install
updates it in place, refreshes the units through `bdroid setup --force`, and refuses an
automatic downgrade; pin a version with `--from-release v0.1.1` or add `--check` to verify
without writing. Runtime and image builds stay separate: `bdroid update check` lists newer
ones. The archive path also works by hand:

```sh
tar -xzf bdroid-0.1.1-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.1-x86_64-unknown-linux-gnu
./install.sh --check          # verify SHA256SUMS and the binary version, write nothing
./install.sh                  # /usr/bin binaries, units, manifest, icons; no Rust or Bun
./install.sh --no-desktop     # daemon and CLI only; no launcher, entries or icons
./install.sh --desktop        # re-add the launcher to a daemon-only install
```

After installing under `/usr`, the script asks `Set up the host now? [Y/n]` and runs the
privileged setup in its own root process, then `bdroid setup --yes` as the invoking user for
the AUR offer and the runtime; the password is asked once. On Arch it also installs
`binder_linux-dkms` and `waydroid-nvidia-bin` from AUR after that single question. `--no-desktop` keeps the daemon, shell,
pointer helper and CLI; the launcher and its entries/icons are skipped, and an update keeps
that choice (`--desktop` re-adds it). Uninstall removes whichever component set is installed.

### What is in the archive

Releases ship on [GitHub Releases][releases]. A package release is tagged `v<version>` and
carries one archive plus its checksums. Runtime bundles live in
[`blackdroid-runtimes`](https://github.com/hateoff0/blackdroid-runtimes) under
`runtime-<version>` tags, so the package installer never mistakes one for a package.

| Asset | Contains |
|---|---|
| `bdroid-<version>-<target>.tar.gz` | `bdroid`, `bdroidd`, `bdroid-rootd`, `bdroid-shell`, `bdroid-pointer`, `bdroid-desktop`, desktop entries, icons, `install.sh`, `LICENSE`, `share/doc/install.md`, `SHA256SUMS` |
| `SHA256SUMS` | the archive checksum, so `sha256sum -c` works on the download |

### Host setup

```sh
bdroid setup --check          # read-only: kernel binder, LXC, Wayland, GPU, disk, runtime
bdroid setup --dry-run        # print the plan, write nothing
bdroid setup                  # host files, missing packages and the runtime matching the GPU
bdroid setup --no-deps        # skip distro packages; their tools must already be present
bdroid setup --no-runtime     # host files only; install a runtime yourself
bdroid doctor                 # one remedy per failed check
```

`bdroid setup` re-execs through `pkexec`; `sudo bdroid setup` works too. Repeat setup is safe,
a failed one rolls back, and every changed file is recorded in
`/var/lib/bdroid/setup-journal.json`. The runtime step downloads the newest catalog bundle for
the detected family (`mesa` or `nvidia`), installs it through rootd and makes it the default.
`--runtime-family mesa|nvidia` overrides the detection; `--runtime <id>` picks an exact catalog
id. A catalog or network failure leaves host setup intact and prints the retry command.

### Remove

```sh
bdroid uninstall --launcher   # only bdroid-desktop and its menu entry
bdroid uninstall --keep-data  # all components; keeps runtimes, images, instances and config (default)
bdroid uninstall --purge      # also removes runtimes, images, instances, user cache, logs and config
```

## What blackdroid adds

The delta against a stock Waydroid install, in objects rather than adjectives:

| Capability | Stock Waydroid | blackdroid |
|---|---|---|
| **Instances** | one container; a second copy is manual | `create`/`start`/`stop` any number of guests. Each has its own `/data`, bridge, binder node, ADB port and cgroup caps. Ten ran at once in the live test. |
| **Runtime** | the distro package, upgraded with the distro | a hash-verified bundle: Waydroid tree + patch set + manifest. Two families (`mesa`, `nvidia`); `runtime use` and `rollback` switch one guest without touching the others. |
| **Images** | `waydroid init` with two image files | official Android 13 catalog, resumable downloads, sha256 checks, per-guest system/vendor binding, `--base-url` for an HTTPS mirror or an offline `file://` tree. |
| **ARM on x86_64** | a script and build.prop edits | `translator download/use/verify`; `auto` resolves Intel to `libhoudini` and other x86_64 to `libndk`; verified through the guest's `abilist`. The blobs are not redistributed. |
| **ADB** | one global server | one server per guest on 5555–5599, keys staged before first boot, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` with structured results. |
| **Window** | one fullscreen session | one Smithay compositor per guest, fixed Android resolution with `stretch`/`fit`/`native`, close detaches the window but keeps Android running. |
| **Display modes** | full UI or a single window | `shell` (host window), `direct` (guest draws to the inherited host display), `headless` (no window, ADB only). |
| **Display robustness** | trusts the render node written at setup and the distro compositor | every start re-resolves the render node by runtime family and writes the cfg and boot prop; the guest's subsurface path is pinned off, so a driver reload or a compositor that does not commit the parent cannot move allocations to the wrong GPU or freeze the frame. |
| **Keymapping** | not provided | scrcpy-mask JSON profiles, per-app overrides, an in-shell editor and HUD, mouse-as-touch, FPS look, gamepad and cast-spell controls. |
| **Clipboard** | the `pyclip` bridge is optional and follows the session's `WAYLAND_DISPLAY` | text crosses host↔guest in `shell` mode; the daemon ships the `pyclip` shim, passes the host display separately and `bdroid setup` installs `wl-clipboard`. |
| **APK inspection** | no; the package manager reports only after install | `bdroid apk inspect FILE` reads the binary manifest: package, version, launcher activity, native ABIs, and whether the guest needs an ARM translator or already has one. |
| **Updates** | manual; reinstall from the distro | re-run the one-line installer to upgrade the package in place (data and the installed component set are kept); `bdroid update check` compares the newest installed runtime per family and the official images in use with the catalog, then prints the exact install commands. The launcher's Settings → Updates card runs the same read-only check on demand or at startup. Nothing is installed automatically. |
| **Control** | CLI and a config file | Tauri launcher + CLI; every command speaks `--json` with `message`/`hint`/`kind`/`exit_code`; `bdroid schema` prints the command tree. |

The row count is not the point. Each row is a separate object with its own lifecycle: a guest
can change runtime while another keeps running, an image is bound per guest, an ADB server can
be restarted alone, and a closed window is not a stopped Android.

## At a glance

| | |
|---|---|
| **License** | GPL-3.0-or-later |
| **Language** | Rust 2024; Vue 3 + TypeScript for the launcher |
| **Version** | `0.1.1` — [changelog](CHANGELOG.md) |
| **Host** | Linux with kernel `binder`/`binderfs`, a Wayland session, systemd |
| **Guest** | Android 13 (Waydroid / LineageOS 20), official system/vendor channels |
| **Runtimes** | `mesa` (stock Waydroid + patch set), `nvidia` (waydroid-nvidia + patch set) |
| **GPU modes** | `mesa`, `nvidia-prolapse`, `glibc-shim`, `venus` |
| **Data** | versioned TOML/JSON under `/var/lib/bdroid` and `~/.local/share/bdroid`; no SQL |
| **Security model** | the Android guest is a privileged container, **not** a security boundary |

## 30-second tour

```text
$ bdroid setup                                    # host packages, units, GPU-matched runtime
$ bdroid create gaming                             # downloads the image the runtime needs
$ bdroid start gaming                             # container + window + ADB
$ bdroid adb install gaming app.apk
$ bdroid ls
gaming    running   shell    5555
$ bdroid stop gaming
```

Full first-run path: [First instance](#first-instance).

## Runtimes and GPU modes

A runtime is a bundle, not a system package: a Waydroid tree, a patch set, a Python entry
point and a manifest declaring its version, capabilities, GPU modes and required images.
`bdroid runtime install` adds a bundle to the host; `runtime use` and `runtime rollback`
switch one instance without touching another. A stock Waydroid install is used as the source
of `system.img`/`vendor.img` during `setup`; the runtime blackdroid executes is always its
own tree.

The default catalog is the public `blackdroid-runtimes` release. `download` is unprivileged
and verifies the archive and its inner `SHA256SUMS`; `install` is the rootd step:

```sh
bdroid runtime list --available
bdroid runtime download blackdroid-nvidia-0.1.0
bdroid runtime install blackdroid-nvidia-0.1.0
bdroid runtime default blackdroid-nvidia-0.1.0
```

`--base-url` selects an HTTPS mirror or a local `file://` catalog; `bdroid runtime install
./bundle` remains the fully offline path.

A runtime manifest names one of two families:

| Family | Base | GPU path |
|---|---|---|
| `mesa` | Waydroid + multi-instance patch set, no WDN | Mesa GL/Vulkan on AMD/Intel |
| `nvidia` | waydroid-nvidia (WDN) + multi-instance patch set | NVIDIA driver through prolapse, glibc-shim or venus |

GPU mode is per instance and resolved by `--gpu-mode auto` at create time:

| `--gpu-mode` | Host needs | Native GL | Vendor image | Notes |
|---|---|---|---|---|
| `mesa` | Mesa and `/dev/dri/renderD*` | — | official | no live AMD/Intel evidence yet |
| `nvidia-prolapse` | NVIDIA driver + WDN host assets | `--native-gl` | NVIDIA | default when an NVIDIA renderer is detected |
| `glibc-shim` | staged `/var/lib/bdroid/nvidia-glibc-shim` | `--native-gl` | official | host NVIDIA userspace |
| `venus` | `/run/waydroid-venus/venus.sock` | — | official | shared render server |

`bdroid gpu` prints which mode is ready and what each of the rest is missing. The NVIDIA modes
share one vendor image and the staged roots, so switch them host-wide with
`bdroid gpu switch nvidia-prolapse|glibc-shim|venus [--native-gl on|off]`. It stops every
guest first, updates the base config and every NVIDIA instance, and leaves the guests stopped.
Mixing prolapse with glibc-shim/venus needs per-instance vendor images and is not productized
yet. Once a guest is running, `bdroid gpu verify gaming` asks Android which renderer it
actually loaded and whether its frames reach the desktop; it exits 1 when either check fails.
`bdroid bench gaming --seconds 10` samples the foreground app's SurfaceFlinger layer and
reports frame percentiles, jank against the game's own period, stalls and capture coverage.
`bdroid trace gaming --seconds 10` runs the same measurement and correlates every stutter
with `logcat -v monotonic`: ANRs, network timeouts, ad stacks, pauses, GC and the rest.
`bdroid crash gaming` prints the newest native tombstone (signal, cause, top frame) from the
instance's data root and falls back to the guest's crash buffer for Java crashes;
`--package` filters by app, subprocesses included. `bdroid health gaming` checks the session
process, container, composer freshness, boot, IP, ADB, the guest audio stack and the network
layers; it exits 1 and names each missing signal. `--repair` re-adds only blackdroid's
missing per-bridge firewall rules (never foreign tables) and refuses when the bridge or
dnsmasq is down.

## Keymapping

The shell turns keyboard, mouse and gamepad bindings into `wl_touch`; `mouse_as_touch` turns
the whole pointer into one absolute finger. Input does not take an ADB round-trip. Profiles
are scrcpy-mask `MappingConfig` JSON, so an existing layout imports as-is; unknown mapping
types and unknown fields survive a load/save.

```json
{
  "version": "0.1.0",
  "original_size": { "width": 1280, "height": 720 },
  "mappings": [
    {
      "type": "SingleTap",
      "pointer_id": 0,
      "position": { "x": 1100, "y": 640 },
      "duration": 50,
      "bind": ["KeyE"]
    }
  ]
}
```

| Piece | What it does |
|---|---|
| **Profiles** | `~/.config/bdroid/keymaps/<instance>.json` is the default; `~/.config/bdroid/keymaps/<instance>/<package>.json` overrides it while that package is foreground, polled every 2 s through the instance's ADB. |
| **Editor auto-pause** | While Android has a text editor focused, bindings pause and the physical keyboard types into the guest; FPS look and synthesized touches resume when the editor closes. |
| **Controllers** | `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`, `Observation`, `Fps` look; `MouseCastSpell`, `PadCastSpell`, `CancelCast`; gamepad axes and `G-*` buttons; `mouse_as_touch`. |
| **Editor** | The keymap button in the sidebar opens a drag-and-drop modal: capture chords, place markers, edit default and per-app profiles, atomic save. |
| **HUD** | A click-through overlay draws only bound controls at `overlay_opacity` (default `0.5`). |
| **Limits** | 1 MiB per profile, 512 mappings, 16 384 px per axis. |
| **CLI** | `bdroid keymap path`, `show`, `validate`, `init`; add `--package <pkg>` for a per-app profile. |

### scrcpy-mask and XtMapper: what is reused, what is not

| Project | Reused | Different here |
|---|---|---|
| [scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) | `MappingConfig` JSON and controller semantics | blackdroid applies the mapping inside the guest's compositor as `wl_touch`; input is not an ADB round-trip. The editor, HUD and per-app profile poller are part of the shell. |
| [XtMapper](https://github.com/Xtr126/XtMapper) | Behaviour reference: 8-way pads, opposite-direction cancel, per-app profiles | no code or runtime dependency; profiles stay scrcpy-mask JSON. |

## Architecture

```mermaid
flowchart LR
    subgraph session["your session"]
        CLI["bdroid — CLI"]
        UI["bdroid-desktop — Tauri + Vue 3"]
        SH["bdroid-shell ×N — Smithay window"]
    end
    D["bdroidd — user daemon<br/>JSON-RPC over a Unix socket"]
    R["bdroid-rootd — root service<br/>closed operation set"]
    W["patched Waydroid → LXC<br/>Android ×N"]
    CLI --> D
    UI --> D
    D -->|spawn| SH
    SH -->|Wayland socket| W
    D -->|SO_PEERCRED| R
    R -->|spawn| W
```

- `bdroidd` is the only API: state, downloads, supervision, ADB, events. The CLI, launcher
  and shell are clients; nothing else talks to `rootd`.
- `bdroid-rootd` runs as root and performs a *closed set* of validated operations — no
  network, no arbitrary exec. Privileged installs are one-shot `pkexec bdroid-rootd admin …`.
- One guest = one Smithay compositor process. Closing its window detaches the guest; Android
  keeps running until you `stop` it.
- Files are the database: versioned TOML/JSON under `/var/lib/bdroid` and
  `~/.local/share/bdroid`, with `schema_version` and migrations. No SQL.

```text
crates/bdroid-core      domain, config, image/runtime rules, keymap format
crates/bdroid-proto     JSON-RPC types, the single source for clients
crates/bdroid-client    typed client used by the CLI and launcher
crates/bdroidd          user daemon: state, downloads, supervision, ADB
crates/bdroid-rootd     root service: the closed operation set
crates/bdroid-cli       bdroid
crates/bdroid-shell     Smithay compositor + keymap runtime
crates/bdroid-panel     egui sidebar, HUD and editor
crates/bdroid-pointer   relative-pointer helper
apps/desktop            Tauri 2 + Vue 3 launcher
```

## First instance

`bdroid start` is the normal launch: it starts the container if needed, waits for Android
to boot, starts the desktop session and connects ADB. It is safe to repeat.

```text
bdroid setup                                       # host + the GPU-matched runtime; once
bdroid create gaming --scale fit --gpu-mode auto   # downloads the image the runtime needs

bdroid start gaming                                # window + booted Android + ADB
bdroid adb shell gaming getprop sys.boot_completed   # 1
bdroid adb install gaming app.apk
bdroid translator download libhoudini
bdroid translator use gaming libhoudini
bdroid translator verify gaming
bdroid input tap gaming 640 480
bdroid logs gaming --lines 50
bdroid ls
gaming    running   shell    5555
bdroid stop gaming
```

`create` resolves the runtime's image requirement and downloads and installs a missing set
itself, so no separate `bdroid image download` step is needed. To choose a set explicitly,
pass `--image <id>` after downloading it.

One-shot helpers: `bdroid gpu` (renderer readiness), `bdroid library` (every runtime, image
and translator), `bdroid config` and `bdroid config instance gaming` (global and effective
per-guest settings), `bdroid keymap path gaming` (where the profile lives), `bdroid bugreport`
(local evidence bundle; review it before sharing).

## CLI cheatsheet

| Task | Command |
|---|---|
| Launch a guest | `bdroid start gaming` |
| List running and stopped guests | `bdroid ls` |
| Show every binding of one guest | `bdroid info gaming` |
| Install an APK | `bdroid adb install gaming app.apk` |
| Open a guest shell | `bdroid adb shell gaming` |
| Capture the screen | `bdroid adb screenshot gaming --out out.png` |
| Read logs | `bdroid logs gaming --lines 50` |
| Check renderers | `bdroid gpu` |
| Verify the guest renderer | `bdroid gpu verify gaming` |
| Measure frame timing | `bdroid bench gaming --seconds 10` |
| Diagnose stutters | `bdroid trace gaming --seconds 10` |
| Read the last crash | `bdroid crash gaming` |
| Check session health | `bdroid health gaming` |
| List runtimes, images, translators | `bdroid library` |
| Find the keymap profile | `bdroid keymap path gaming` |
| Collect evidence | `bdroid bugreport` |

## Requirements

**Required**

- Linux with a kernel that provides `binder`/`binderfs` (Arch and Debian/Ubuntu kernels do)
- a Wayland session — X11 is not a target — and systemd with a user manager
- LXC and its networking primitives, `python3`, `curl`, `unzip`, `adb`, `pkexec`, `busctl`
- an iptables frontend: UFW, or nft/iptables for direct rules
- a GPU driver exposing `/dev/dri/renderD*`
- disk space under `/var/lib/bdroid` for images and per-guest data
- stock Waydroid as the image source, or an explicit image install

**Optional — each unlocks exactly one thing**

- the NVIDIA driver + the waydroid-nvidia host stack → the NVIDIA renderer modes
- translator blobs, downloaded on request → ARM-only apps
- a StatusNotifier host plus the tray switch in Settings → a tray icon and close-to-tray;
  the switch is off by default, KDE provides a host, GNOME needs the
  AppIndicator/KStatusNotifierItem extension, and without a host the launcher stays
  window-only and close quits

`bdroid setup --check` names every missing one before anything is written, and
[`docs/install.md`](docs/install.md) has per-distro package names and a remedy index.

## Honest limits

- The Android container is a privileged LXC container. An app that escapes it is **not**
  contained — same model as upstream Waydroid. Read [`SECURITY.md`](SECURITY.md).
- Out of scope by design, not "later, maybe": Windows/macOS, QEMU or VM paths, root-for-apps
  (Magisk), IMEI/phone identity, Play Integrity and anti-cheat bypasses, X11 sessions, ARM hosts.
- `bdroid-rootd` is development-grade on purpose: 0666 socket + uid allowlist, canonical-prefix
  path checks instead of `openat2`, no private mount namespace. The `1.0` gate is a
  security review.
- The window renders the guest at its fixed Android resolution; `stretch` distorts, `fit`
  letterboxes. Android does not follow the window size.
- Mixed GPU renderer roots, Mesa on AMD/Intel and a product-owned soak runner are open.
  Current state per feature: [`docs/status.md`](docs/status.md).

## FAQ

Short answers to the questions that come before the first guest; the full list is in
[docs/faq.md](docs/faq.md).

| Question | Answer |
|---|---|
| [Is this a VM?](docs/faq.md#is-this-a-vm) | No. Android runs in an LXC container on the host kernel; there is no QEMU and no KVM guest. |
| [Why not stock Waydroid?](docs/faq.md#why-not-stock-waydroid) | Stock Waydroid is one container. blackdroid adds the per-guest lifecycle, runtime rollback, image binding, per-guest ADB, the window shell and keymapping. |
| [Which GPU is proven?](docs/faq.md#which-gpu-is-proven) | NVIDIA, with ten guests live. Mesa on AMD/Intel has no hardware evidence yet; `bdroid gpu` reports what is ready. |
| [ADB says `unauthorized`?](docs/faq.md#adb-says-unauthorized) | The key is staged before the first boot. If the guest booted earlier, stop and start it once. |
| [Does it run on X11?](docs/faq.md#does-it-run-on-x11) | No. The shell targets Wayland. |
| [Where is my data?](docs/faq.md#where-is-my-data) | `/var/lib/bdroid` and `~/.local/share/bdroid`; `bdroid uninstall` keeps it, `--purge` removes it. |

## Documentation

| | |
|---|---|
| [docs/index.md](docs/index.md) | map of every document and what is generated versus hand-written |
| [docs/faq.md](docs/faq.md) | VM, GPU, ADB, X11, data layout and firewall answers |
| [docs/status.md](docs/status.md) | what works, on which hardware, with which evidence — the only status claim |
| [docs/architecture.md](docs/architecture.md) | the target contract; changing it takes an ADR |
| [docs/adr/](docs/adr/) | decision records, short and dated |
| [docs/cli.md](docs/cli.md) | generated command reference: arguments, values, exit codes, error kinds |
| [docs/protocol.md](docs/protocol.md) | generated JSON-RPC method reference |
| [docs/data-formats.md](docs/data-formats.md) | generated schema of every on-disk file |
| [docs/install.md](docs/install.md) | clean-host prerequisites, setup, firewall, first guest |
| [docs/development.md](docs/development.md) | toolchain, `cargo xtask` tasks, budgets, dev daemon run |
| [docs/release.md](docs/release.md) | how a version gets tagged and what its artifact contains |
| [docs/roadmap.md](docs/roadmap.md) | phases, acceptance gates, release milestones |
| [CHANGELOG.md](CHANGELOG.md) | release notes, newest first |

## Development

```sh
git clone https://github.com/hateoff0/blackdroid.git && cd blackdroid
cargo xtask hooks install          # commit-msg + pre-push
cargo install cargo-deny           # CI runs license and advisory checks
cargo build -p bdroid-cli -p bdroidd -p bdroid-rootd
cargo xtask ci                     # fmt, clippy, tests, cargo-deny, budgets, generated docs
cargo xtask package                # dist/bdroid-<version>-<target>.tar.gz
```

Conventional Commits with a closed scope list, `cargo xtask ci` green on every PR, and
machine-checked per-crate LOC/dependency budgets. AI agents are welcome and have
[their own rules](AGENTS.md). Pick work from [`docs/roadmap.md`](docs/roadmap.md), read
[`docs/status.md`](docs/status.md) first, and open an ADR before you change the protocol.

## Credits

blackdroid is built on other people's work. These are the projects it reads, patches or
reimplements; file-level details and changes are in [THIRD_PARTY.md](THIRD_PARTY.md).

| Project | License | What it contributes |
|---|---|---|
| [Waydroid](https://github.com/waydroid/waydroid) | GPL-3.0 | The runtime tree and the base for the multi-instance patch set. |
| [waydroid-nvidia](https://github.com/Shiro836/waydroid-nvidia) | MIT + upstream | NVIDIA GPU modes, prolapse/venus roots and the NVIDIA vendor image. |
| [waydroid-helper](https://github.com/waydroid-helper/waydroid-helper) | GPL-3.0 | Packaging reference for `libndk` and `libhoudini`. |
| [waydroid_script](https://github.com/casualsnek/waydroid_script) | GPL-3.0 | Translator pins, prop keys and binfmt registration reference. |
| [android_hardware_waydroid](https://github.com/waydroid/android_hardware_waydroid) | Apache-2.0 / MIT | Guest HAL reference: hwcomposer and gralloc. |
| [Smithay](https://github.com/Smithay/smithay) | MIT | Compositor base; a scoped fork adds relative pointer motion and window re-attach. |
| [smithay-egui](https://github.com/Smithay/smithay-egui) | MIT | egui integration for the sidebar, HUD and keymap editor. |
| [scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) | Apache-2.0 | Keymap profile format and controller semantics. |
| [XtMapper](https://github.com/Xtr126/XtMapper) | GPL-3.0 | Behaviour reference: 8-way pads, opposite-direction cancel, per-app profiles. |
| [waydroid-nvidia-bin](https://aur.archlinux.org/packages/waydroid-nvidia-bin) (AUR) | GPL-3.0-or-later | Packaging reference for the NVIDIA host stack. |

Every Rust crate in `Cargo.lock` is checked by `cargo deny` against the allow list in
`deny.toml`; exceptions are recorded in [THIRD_PARTY.md](THIRD_PARTY.md).

## License

GPL-3.0-or-later — see [LICENSE](LICENSE). Ported code, formats and the scoped Smithay fork
are recorded in [THIRD_PARTY.md](THIRD_PARTY.md).

<div align="center">

<br/>

<sub>[Releases][releases] · [Issues](https://github.com/hateoff0/blackdroid/issues) · [Changelog](CHANGELOG.md) · [Roadmap](docs/roadmap.md) · [Back to top](#blackdroid)</sub>

<sub>GPL-3.0 © the blackdroid contributors</sub>

</div>

[ci]: https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml
[releases]: https://github.com/hateoff0/blackdroid/releases/latest
[badge-ci]: https://img.shields.io/github/actions/workflow/status/hateoff0/blackdroid/ci.yml?style=for-the-badge&logo=githubactions&logoColor=white
[badge-release]: https://img.shields.io/github/v/release/hateoff0/blackdroid?style=for-the-badge&color=6366f1&logo=github&logoColor=white
[badge-license]: https://img.shields.io/badge/GPL--3.0-a855f7?style=for-the-badge
[badge-platform]: https://img.shields.io/badge/Linux-Wayland-22c55e?style=for-the-badge&logo=linux&logoColor=white
[badge-rust]: https://img.shields.io/badge/Rust-stable-ea580c?style=for-the-badge&logo=rust&logoColor=white
