<div align="center">

# ⬛ blackdroid

**Android on Linux, the way you'd build it yourself.**

A Waydroid superset: multi-instance, runtime bundles, image catalog, ARM translators, ADB,
and a BlueStacks-style window — no bloatware, no VM, real kernel speed.

<sub>Rust · Tauri · Smithay · Wayland · Waydroid</sub>

![release](https://img.shields.io/badge/release-0.0.0--dev-informational)
![license](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)
![linux](https://img.shields.io/badge/platform-Linux-fcc01e)
![rust](https://img.shields.io/badge/language-Rust-000000)
![wayland](https://img.shields.io/badge/display-Wayland-c95d3b)

[Docs](docs/index.md) · [Architecture](docs/architecture.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Roadmap](#capabilities)

> Native speed is not a benchmark trick — it is a container sharing your kernel.

</div>

> **Status: P1 first slice.** `bdroidd`, `bdroid-rootd` and `bdroid` exist: doctor, daemon
> status, create/list, container start/stop, a session that waits for Android boot, live
> instance state, per-instance ADB connect/install/uninstall/shell, on-demand ARM translator
> install/remove/verify, and read-only runtime-bundle listing. Runtime install/select and
> setup are next. First CLI release target: `0.1` (P1 core).

## 🧭 At a Glance

| Layer | Technology | What you get |
|---|---|---|
| Core | `bdroidd` + `bdroid-rootd` (Rust, JSON-RPC over a Unix socket) | one API for CLI, launcher, shell; a narrow root service that only runs validated operations |
| Runtime | pinned Waydroid **bundles** in an isolated prefix + our patch-set | several instances in parallel, version management, no system `waydroid` |
| GPU | Mesa (native GL/Vulkan) on AMD/Intel; NVIDIA stack through a wrapped upstream setup | 3D acceleration on AMD/Intel and NVIDIA, per-driver compat matrix |
| Window | `bdroid-shell` (Smithay compositor) | fixed Android resolution + selectable `stretch`/`fit`/`native` scaling, F11, hotkeys, built-in keymapper |
| UI | Tauri 2 + Vue 3 (launcher, sidebar, overlay) | BlueStacks-style control panel in en/ru |
| Apps | ADB first-class, ARM translators (Houdini/NDK) | `bdroid adb install app.apk`, ARM-only apps on x86_64 |

## 📌 Project Facts

| | |
|---|---|
| License | GPL-3.0-or-later |
| Language | Rust (edition 2024), Vue 3 / TypeScript for the UI |
| Display server | Wayland (X11 is not a target) |
| Android | official Android 13 images (LineageOS 20), system/vendor channels |
| Host | Linux with kernel `binder` support; AMD/Intel and NVIDIA GPUs |
| Security model | Android guest is **not** a security boundary (privileged LXC, as upstream Waydroid) |

## ⏱️ 30-Second Tour

Planned CLI (ships in `0.1`); commands are not implemented yet.

```text
bdroid doctor                 # verify the host: binder, KVM-free, GPU, drivers
bdroid image install official/a13/gapps
bdroid create gaming --quick  # wizard-free defaults from a preset
bdroid start gaming           # container up, Android boots, window opens
bdroid adb install game.apk   # ADB is first-class, per instance
bdroid ls
gaming    running   a13/gapps   mesa    1080x1920
```

## 🚀 Quick Start

Nothing to install yet — this section lands with `0.1` (`install.sh`, `bdroid setup`).
Today the developer flow is:

1 · **Clone** the repository and `cd blackdroid`.
2 · **Toolchain**: `rustup` reads `rust-toolchain.toml`; `cargo install cargo-deny`.
3 · **Build the first daemon/CLI slice**:

```sh
cargo build -p bdroid-rootd -p bdroidd -p bdroid-cli
# rootd needs an allowlist and a runtime bundle; for a dev run use --home/--socket/--config
./target/debug/bdroid-rootd --config /tmp/rootd.toml &
./target/debug/bdroidd &
./target/debug/bdroid doctor
./target/debug/bdroid create gaming --scale fit
./target/debug/bdroid start gaming
./target/debug/bdroid session gaming
./target/debug/bdroid adb start gaming
./target/debug/bdroid adb connect gaming
./target/debug/bdroid adb install gaming app.apk
./target/debug/bdroid adb shell gaming getprop sys.boot_completed
./target/debug/bdroid translator install gaming --translator libndk
./target/debug/bdroid translator verify gaming
./target/debug/bdroid translator remove gaming
./target/debug/bdroid runtime list
./target/debug/bdroid ls
./target/debug/bdroid stop gaming
```

`bdroid-rootd` reads the uid allowlist and the runtime from its config:

```toml
[access]
uids = [1000]

[runtime]
python = "/usr/bin/python3"
waydroid = "/var/lib/bdroid/runtimes/current/waydroid.py"
images = "/var/lib/bdroid/images"
```

4 · **Verify**: `cargo test --workspace` and the xtask gates are green.

## 🧩 Capabilities

- **Multi-instance** (S1): a parameterized Waydroid patch-set runs several containers side by side — separate `/data`, network, binder nodes.
- **Runtime bundles** (D1): the exact Waydroid tag + patches, hash-verified, installed under a private prefix; switch and roll back versions.
- **Image catalog** (D3): official A13 system/vendor channels, resumable downloads, sha256 verification.
- **ARM translators** (D7/WS pins): auto-install Houdini/NDK per instance; `abilist` verified afterwards.
- **GPU modes** (D18): Mesa (native GL/Vulkan) on AMD/Intel; NVIDIA via a wrapped upstream setup —
  `nvidia/prolapse` (open driver inside the guest) or `nvidia/venus` (renderer on the host);
  driver-change detection (`gpu refresh`).
- **Window & keymaps** (D4/D6): compositor-drawn window, `stretch`/`fit`/`native` scaling (free aspect or letterbox), F11, keymap profiles (`tap`, `dpad`, `aim`, `fire`) injecting `wl_touch`.

### Delivery order

1. Runtime + patch manager and container lifecycle: `stock-multi` for AMD/Intel,
   `nvidia-multi` for NVIDIA, with capability manifests and image requirements; rootd
   start/stop plus the user session.
2. Per-instance ADB: port, keys, install/shell through `bdroidd`.
3. ARM translators: pinned blobs downloaded on request, applied by `rootd`, `abilist`
   verified.
4. `bdroid-shell` and the desktop UI.

The shell and desktop do not block ADB or translator work. Mixed A/B + C–G on one farm is
gated on per-instance vendor image sets, not on the multi-instance patch (ADR-0020).

## 🖥️ Host Requirements

**Required**

- Linux, kernel with `binder`/`binderfs` (Arch and Debian/Ubuntu kernels ship it)
- Wayland session (KDE, GNOME, Hyprland)
- LXC + networking primitives (managed by `bdroid setup`, root via `pkexec`)

**Optional — each one unlocks exactly one feature**

- NVIDIA driver + the waydroid-nvidia stack → NVIDIA GPU mode
- ARM translator blobs (downloaded on request, not redistributed) → ARM-only apps

## 🚫 Honest limits

- The Android container is privileged LXC: a compromised app escaping it is **not** protected against (same as upstream Waydroid).
- No Windows/macOS, no QEMU/VM path, no root-for-apps (Magisk), no IMEI/phone number, no anti-cheat/Play Integrity bypass — these are out of scope by design, not "later, maybe".
- Needs Wayland; X11 sessions and ARM hosts are not targets.
- Multi-instance and NVIDIA behaviour depend on the pre-integration experiment outcomes S1/S2/S3 — fallbacks are recorded in the ADRs.

## 📚 Documentation

[docs/index.md](docs/index.md) — map of everything. Decisions: [docs/adr/](docs/adr/). Dev setup: [docs/development.md](docs/development.md).

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) (yes, AI agents have rules here). Conventional Commits, `cargo xtask ci` green, budgets respected.

## ⚖️ License

GPL-3.0-or-later. Derivatives and attributions: `NOTICE`/`THIRD_PARTY.md` (added with P6).
