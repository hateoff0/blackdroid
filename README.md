<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="blackdroid logo" width="128" height="128">

# blackdroid

**Android in containers on your Linux desktop — multi-instance, no VM, no bloatware.**

A Waydroid superset: pinned runtime bundles, an official image catalog, ARM translation,
first-class ADB, a BlueStacks-style window and a control panel. Your kernel, so 3D is fast.

**English** · [**Русский**](README.ru.md)

<sub>Documentation under <code>docs/</code> is English-only. The English README is canonical; its Russian mirror changes in the same commit.</sub>

[![ci](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml/badge.svg)](https://github.com/hateoff0/blackdroid/actions/workflows/ci.yml)
[![release](https://img.shields.io/badge/release-v0.1.0-blue)](https://github.com/hateoff0/blackdroid/releases)
[![license](https://img.shields.io/badge/license-GPL--3.0--or--later-green)](LICENSE)
[![platform](https://img.shields.io/badge/platform-Linux%20·%20Wayland-fcc01e)](#requirements)
[![rust](https://img.shields.io/badge/language-Rust%20·%20Vue%203-000000)](https://www.rust-lang.org)

[Install](#install) · [Try it](#first-instance) · [Docs](docs/index.md) · [Status](docs/status.md) · [Roadmap](docs/roadmap.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

</div>

> **Where it stands.** The daemon, root service, CLI, window shell and packaged launcher all
> run on real hardware — ten guests concurrently, ARM-only APKs under translation, ADB
> authorized on first boot. Mesa on AMD/Intel has no hardware evidence yet, mixed GPU renderer
> roots are unimplemented, and the root service still needs a security review. The exact
> live-vs-fixture boundary is [`docs/status.md`](docs/status.md); the
> [release milestones](docs/roadmap.md) say what a tag may claim.

## What you get

| | |
|---|---|
| **🗂️ Many instances, one host** | Separate `/data`, network, binder node, ADB port and resource caps per guest. Ten ran side by side; the limit is your RAM and VRAM, not a design ceiling. |
| **⚡ Real speed** | Android in a privileged LXC container on your own kernel. No QEMU, no translation layer for x86 apps, no VM tax on 3D. |
| **📦 Version control for the runtime** | Waydroid arrives as a hash-verified *runtime bundle* in a private prefix — never a system package. Switch a single instance between bundles and roll back. |
| **💿 Images, not guesswork** | The official Android 13 OTA channels, resumable downloads, sha256 verification, per-instance system/vendor binding, and a mirror or offline tree via `--base-url`. |
| **📱 ARM-only apps on x86_64** | `libndk` and `libhoudini` fetched on request, applied per instance, verified through the guest's `abilist`. Not redistributed. |
| **🔌 ADB as a first-class citizen** | One ADB server per guest on its own port, keys staged automatically, `install`/`shell`/`pull`/`push`/`screenshot`/`ui-dump` with structured exit codes instead of lost stderr. |
| **🎮 A window you can actually use** | Fixed guest resolution with `stretch`/`fit`/`native` scaling, fullscreen hotkey, an icon strip beside Android, keymap profiles that turn your keyboard and mouse into touch, per-app profiles, gamepad support, FPS mouse-look, a drag-and-drop keymap editor, and an input-transparent controller HUD over the game. |
| **🎛️ A control panel** | `bdroid-desktop`: Tauri 2 + Vue 3 instances/runtime/images/doctor/settings, live push updates, English and Russian. |
| **🤖 An agent-readable CLI** | `bdroid schema` prints the whole command tree and every error kind as JSON; every command speaks `--json` with `message`/`hint`/`kind`/`exit_code`. |

## Install

Releases ship on [GitHub Releases](https://github.com/hateoff0/blackdroid/releases) as
`bdroid-<version>-<target>.tar.gz` plus `SHA256SUMS`; the first one is `0.1.0`. Until it is
uploaded, build the identical artifact with [`cargo xtask package`](docs/development.md).

The archive installs binaries and desktop entries. It does **not** install LXC, Waydroid or the
NVIDIA host stack — those are prerequisites, and `bdroid setup` only configures blackdroid's own
files. Read [`docs/install.md`](docs/install.md) before the first `setup` on a new machine.

### 1 · Put the package on the host

```sh
tar -xzf bdroid-0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd bdroid-0.1.0-x86_64-unknown-linux-gnu
./install.sh --check          # verify SHA256SUMS and the binary version, write nothing
./install.sh                  # /usr/bin binaries, units, manifest, icons; needs no Rust or Bun
```

### 2 · Configure the host

```sh
bdroid setup --check          # read-only preflight: kernel binder, LXC, Wayland, GPU, disk
bdroid setup                  # allowlist, /var/lib/bdroid, systemd units, udev rule
bdroid doctor                 # one remedy per failed check
```

`bdroid setup` re-execs through `pkexec`; `sudo bdroid setup` works too. Repeat setup is safe,
a failed one rolls back, and `bdroid setup --dry-run` prints the plan without writing.

### 3 · Remove it

```sh
bdroid uninstall              # units, allowlist, binaries and desktop entries; keeps /var/lib/bdroid
bdroid uninstall --purge      # also removes the data, asking first
```

## First instance

`bdroid start` is the normal launch: it starts the container if needed, waits for Android to boot,
starts the desktop session and connects ADB. It is safe to repeat.

```text
bdroid runtime install ./runtime-bundle            # pinned Waydroid + our patch set
bdroid image download --official --android-version 13 --variant gapps
bdroid image install official-a13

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

One-shot helpers: `bdroid gpu` (which renderer is ready and what each one needs),
`bdroid library` (every runtime, image and translator in one table), `bdroid config`
(global settings, plus `config instance gaming` for one guest's effective values),
`bdroid keymap path gaming` (where the touch profile lives), `bdroid bugreport` (local
evidence bundle, review before sharing).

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

- `bdroidd` is the only API: state, downloads, supervision, ADB, events. The CLI, the launcher
  and the shell are all clients of it; nothing else talks to `rootd`.
- `bdroid-rootd` is root and does a *closed set* of validated operations — no network, no
  arbitrary exec. Privileged installs are one-shot `pkexec bdroid-rootd admin …` calls.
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
- stock Waydroid installed (it is where the shared `system.img`/`vendor.img` come from) or an
  explicit image install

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
  path checks instead of `openat2`, no private mount namespace. The `0.1.0` gate for it is a
  security review.
- The window renders the guest at its fixed Android resolution; `stretch` distorts, `fit`
  letterboxes. Android does not follow the window size.
- Mixed GPU renderer roots on one host, Mesa on AMD/Intel and a product-owned soak runner are
  open. Current state per feature: [`docs/status.md`](docs/status.md).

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

## License

GPL-3.0-or-later — see [LICENSE](LICENSE). Ported code, formats and the scoped Smithay fork are
recorded in [THIRD_PARTY.md](THIRD_PARTY.md).

Thanks to [Waydroid](https://github.com/waydroid/waydroid) and its multi-instance forks,
[Smithay](https://github.com/Smithay/smithay), [waydroid-nvidia](https://github.com/Shiro836/waydroid-nvidia),
[scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask) and the Rust ecosystem.
