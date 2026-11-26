<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="blackdroid logo" width="128" height="128">

# blackdroid

**Android in containers on your Linux desktop. Many guests, one kernel, no VM.**

Waydroid runs Android in an LXC container on the host kernel. blackdroid keeps that model
and builds the product around it: multi-instance lifecycle, hash-verified runtime bundles,
official image management, one ADB server per guest, ARM translation, a Smithay window and
a Tauri launcher. It runs its own patched Waydroid tree, so the distro package and
`/var/lib/waydroid` stay untouched.

**English** · [**Русский**](README.ru.md)

<sub>Documentation under <code>docs/</code> is English-only. The English README is canonical; its Russian mirror changes in the same commit.</sub>

[![ci](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml/badge.svg)](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml)
[![release](https://img.shields.io/badge/release-v0.1.0-blue)](https://github.com/hateoff0/blackdroid/releases)
[![license](https://img.shields.io/badge/license-GPL--3.0--or--later-green)](LICENSE)
[![platform](https://img.shields.io/badge/platform-Linux%20·%20Wayland-fcc01e)](#requirements)
[![rust](https://img.shields.io/badge/language-Rust%20·%20Vue%203-000000)](https://www.rust-lang.org)

[Install](#install) · [Runtimes](#runtimes-stock-waydroid-and-waydroid-nvidia) · [Keymapping](#keymapping) · [Docs](docs/index.md) · [Status](docs/status.md) · [Roadmap](docs/roadmap.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

</div>

> **Where it stands.** Live on NVIDIA: ten guests at once, ARM-only APKs under translation,
> ADB authorized on first boot. Mesa on AMD/Intel has no hardware evidence yet, mixed GPU
> renderer roots are unimplemented, and `bdroid-rootd` still needs a security review.
> [`docs/status.md`](docs/status.md) is the only status claim.

## What you get

| | |
|---|---|
| **Many guests, one kernel** | Each instance gets its own `/data`, bridge, binder node, ADB port and cgroup caps. Ten ran at once on the test host. |
| **Two runtime families** | `mesa`: stock Waydroid for AMD/Intel. `nvidia`: waydroid-nvidia. Each is a hash-verified tree plus patch set in a private prefix; `runtime use`/`rollback` switch one instance. |
| **Official images** | Android 13 OTA channels, resumable downloads, sha256 checks, per-instance system/vendor binding, and a mirror or offline tree via `--base-url`. |
| **ARM on x86_64** | `libndk` and `libhoudini` fetched on request, applied per instance, verified through the guest's `abilist`. Not redistributed. |
| **ADB per guest** | Own server and port (5555–5599), keys staged on first boot, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` with structured results. |
| **A real window** | One Smithay compositor per guest; fixed Android resolution with `stretch`/`fit`/`native`; closing the window detaches the guest instead of killing it. |
| **Keymapping** | scrcpy-mask JSON profiles, per-app overrides, an in-shell editor and HUD, mouse-as-touch, FPS look, gamepad and cast-spell controls. |
| **Launcher and CLI** | Tauri 2 + Vue 3 panel; `bdroid schema` prints the command tree, and every command speaks `--json` with `message`/`hint`/`kind`/`exit_code`. |

## Runtimes: stock Waydroid and waydroid-nvidia

A runtime is a bundle, not a system package: a Waydroid tree, a patch set, a Python entry
point and a manifest declaring its version, capabilities, GPU modes and required images.
`bdroid runtime install` adds a bundle to the host; `runtime use` and `runtime rollback`
switch one instance without touching another. A stock Waydroid install is used as the source
of `system.img`/`vendor.img` during `setup`; the runtime blackdroid executes is always its
own tree.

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

`bdroid gpu` prints which mode is ready and what each of the rest is missing. Mixing
prolapse with glibc-shim/venus needs per-instance vendor images and is not productized yet.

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
| **Controllers** | `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`, `Observation`, `Fps` look; `MouseCastSpell`, `PadCastSpell`, `CancelCast`; gamepad axes and `G-*` buttons; `mouse_as_touch`. |
| **Editor** | The keymap button in the sidebar opens a drag-and-drop modal: capture chords, place markers, edit default and per-app profiles, atomic save. |
| **HUD** | A click-through overlay draws only bound controls at `overlay_opacity` (default `0.5`). |
| **CLI** | `bdroid keymap path`, `show`, `validate`, `init`; add `--package <pkg>` for a per-app profile. |

## Install

Releases ship on [GitHub Releases](https://github.com/hateoff0/blackdroid/releases) as
`bdroid-<version>-<target>.tar.gz` plus `SHA256SUMS`; the first one is `0.1.0`. Until it is
uploaded, build the same artifact with [`cargo xtask package`](docs/development.md).

The archive installs binaries and desktop entries. It does **not** install LXC, Waydroid or
the NVIDIA host stack; those are prerequisites, and `bdroid setup` configures only
blackdroid's own files. Read [`docs/install.md`](docs/install.md) before the first `setup`.

### 1 · Package

```sh
tar -xzf bdroid-0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.0-x86_64-unknown-linux-gnu
./install.sh --check          # verify SHA256SUMS and the binary version, write nothing
./install.sh                  # /usr/bin binaries, units, manifest, icons; no Rust or Bun
```

### 2 · Host

```sh
bdroid setup --check          # read-only: kernel binder, LXC, Wayland, GPU, disk
bdroid setup                  # allowlist, /var/lib/bdroid, systemd units, udev rule
bdroid doctor                 # one remedy per failed check
```

`bdroid setup` re-execs through `pkexec`; `sudo bdroid setup` works too. Repeat setup is
safe, a failed one rolls back, and `bdroid setup --dry-run` prints the plan without writing.

### 3 · Remove

```sh
bdroid uninstall              # units, allowlist, binaries and desktop entries; keeps /var/lib/bdroid
bdroid uninstall --purge      # also removes the data, asking first
```

## First instance

`bdroid start` is the normal launch: it starts the container if needed, waits for Android
to boot, starts the desktop session and connects ADB. It is safe to repeat.

```text
bdroid runtime install ./runtime-bundle            # pinned Waydroid + our patch set
bdroid image list --installed                      # official-a13 when setup found stock images

bdroid create gaming --scale fit --gpu-mode auto   # --translator auto resolves by CPU
bdroid image use gaming official-a13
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

No stock Waydroid on the host? Run
`bdroid image download --official --android-version 13 --variant gapps`, then install and
use the id it prints in place of `official-a13`.

One-shot helpers: `bdroid gpu` (renderer readiness), `bdroid library` (every runtime, image
and translator), `bdroid config` and `bdroid config instance gaming` (global and effective
per-guest settings), `bdroid keymap path gaming` (where the profile lives), `bdroid bugreport`
(local evidence bundle; review it before sharing).

## How it is built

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

### At a glance

| | |
|---|---|
| License | GPL-3.0-or-later |
| Language | Rust (edition 2024), Vue 3 + TypeScript for the launcher |
| Version | `0.1.0`, [changelog](CHANGELOG.md) |
| Host | Linux with kernel `binder`/`binderfs`, Wayland session, systemd |
| Guest | Android 13 (Waydroid / LineageOS 20), official system/vendor channels |
| Security model | the Android guest is a privileged container and **not** a security boundary |

## Requirements

**Required**

- Linux with a kernel that provides `binder`/`binderfs` (Arch and Debian/Ubuntu kernels do)
- a Wayland session — X11 is not a target — and systemd with a user manager
- LXC and its networking primitives, `python3`, `curl`, `unzip`, `adb`, `pkexec`
- a GPU driver exposing `/dev/dri/renderD*`
- stock Waydroid as the image source, or an explicit image install

**Optional — each unlocks exactly one thing**

- the NVIDIA driver + the waydroid-nvidia host stack → the NVIDIA renderer modes
- translator blobs, downloaded on request → ARM-only apps

`bdroid setup --check` names every missing one before anything is written, and
[`docs/install.md`](docs/install.md) has per-distro package names and a remedy index.

## Honest limits

- The Android container is a privileged LXC container. An app that escapes it is **not**
  contained — same model as upstream Waydroid. Read [`SECURITY.md`](SECURITY.md).
- Out of scope by design, not "later, maybe": Windows/macOS, QEMU or VM paths, root-for-apps
  (Magisk), IMEI/phone identity, Play Integrity and anti-cheat bypasses, X11 sessions, ARM hosts.
- `bdroid-rootd` is development-grade on purpose: 0666 socket + uid allowlist, canonical-prefix
  path checks instead of `openat2`, no private mount namespace. The `0.1.0` gate is a
  security review.
- The window renders the guest at its fixed Android resolution; `stretch` distorts, `fit`
  letterboxes. Android does not follow the window size.
- Mixed GPU renderer roots, Mesa on AMD/Intel and a product-owned soak runner are open.
  Current state per feature: [`docs/status.md`](docs/status.md).

## Documentation

| | |
|---|---|
| [docs/index.md](docs/index.md) | map of every document and what is generated versus hand-written |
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
| [craft-launcher](https://github.com/storytold/craft-launcher) | Apache-2.0 / MIT | AUR packaging read as a desktop-launcher reference. |
| [Lucide](https://lucide.dev) | ISC | Icon path data for the in-window strip. |

Every Rust crate in `Cargo.lock` is checked by `cargo deny` against the allow list in
`deny.toml`; exceptions are recorded in [THIRD_PARTY.md](THIRD_PARTY.md).

## License

GPL-3.0-or-later — see [LICENSE](LICENSE). Ported code, formats and the scoped Smithay fork
are recorded in [THIRD_PARTY.md](THIRD_PARTY.md).
