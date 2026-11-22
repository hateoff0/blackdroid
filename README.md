<div align="center">

# ⬛ blackdroid

**Android on Linux, the way you'd build it yourself.**

A Waydroid superset: multi-instance, runtime bundles, image catalog, ARM translators, ADB,
and a BlueStacks-style window — no bloatware, no VM, real kernel speed.

<sub>Rust · Tauri · egui · Smithay · Wayland · Waydroid</sub>

![release](https://img.shields.io/badge/release-0.1.0--dev-informational)
![license](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)
![linux](https://img.shields.io/badge/platform-Linux-fcc01e)
![rust](https://img.shields.io/badge/language-Rust-000000)
![wayland](https://img.shields.io/badge/display-Wayland-c95d3b)

[Docs](docs/index.md) · [Architecture](docs/architecture.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Roadmap](docs/roadmap.md)

> Native speed is not a benchmark trick — it is a container sharing your kernel.

</div>

> **Status: P1 core runs live.** `bdroidd`, `bdroid-rootd` and `bdroid` cover doctor,
> lifecycle, per-instance ADB (authorized, static IP), ARM translators, runtime
> install/use/rollback, official image catalog/download, per-instance images, setup and
> uninstall. Ten instances ran concurrently on hardware. The shell and the packaged Tauri
> launcher are live; egui in-shell panels and mixed renderer roots are still planned; C/D
> (source NVK) stay harness-only. The exact map is [`docs/status.md`](docs/status.md);
> the plan is [`docs/roadmap.md`](docs/roadmap.md); code budgets are in
> [`docs/development.md`](docs/development.md).

## 🧭 At a Glance

| Layer | Technology | What you get |
|---|---|---|
| Core | `bdroidd` + `bdroid-rootd` (Rust, JSON-RPC over a Unix socket) | one API for CLI, launcher, shell; a narrow root service that only runs validated operations |
| Runtime | pinned Waydroid **bundles** in an isolated prefix + our patch-set | several instances in parallel, version management, no system `waydroid` |
| GPU | Mesa (native GL/Vulkan) on AMD/Intel; NVIDIA stack through a wrapped upstream setup | 3D acceleration on AMD/Intel and NVIDIA, per-driver compat matrix |
| Window | `bdroid-shell` (Smithay compositor) | fixed Android resolution + selectable `stretch`/`fit`/`native` scaling, F11, hotkeys, built-in keymapper, egui sidebar/overlay |
| UI | Tauri 2 + Vue 3 launcher; egui in-shell sidebar/overlay | BlueStacks-style control panel in en/ru |
| Apps | ADB first-class, ARM translators (Houdini/NDK) | `bdroid adb install gaming app.apk`, ARM-only apps on x86_64 |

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

Working today:

```text
bdroid setup                  # pkexec: allowlist, dirs, systemd units
bdroid doctor                 # host, rootd, daemon, allowlist, dirs, units
bdroid schema                 # machine-readable command tree for agents
bdroid image list
bdroid image download --android-version 13 --variant gapps
bdroid create gaming --scale fit
bdroid image use gaming <image>
bdroid runtime install <bundle>
bdroid runtime use gaming <runtime>
bdroid up gaming              # boot + desktop session + ADB; the normal launch
bdroid adb shell gaming getprop sys.boot_completed
bdroid adb install gaming app.apk
bdroid translator install gaming --translator libndk
bdroid translator verify gaming
bdroid runtime list
bdroid config                 # global settings: runtime default, io_budget, allowlist
sudo bdroid config set waydroid.io_budget 100
bdroid config instance gaming  # effective per-instance values (read-only)
bdroid ls
gaming    running   shell    5555
bdroid logs gaming --lines 20  # local tail of the session log
bdroid bugreport --out /tmp/bdroid-report  # local evidence; review before sharing
bdroid stop gaming
```

`bdroid up <name>` is the normal launch: it starts the container if needed, waits for Android,
starts the desktop session and connects the per-instance ADB. It is safe to repeat. `bdroid start`
is the low-level container-only step; `bdroid session` opens or restarts the window. Neither one
boots Android or connects ADB on its own.

Planned: `bdroid create --quick` presets, mixed renderer roots and egui in-shell panels.

## 🚀 Quick Start

The packaged path is `cargo xtask package` on a build host, then `./install.sh` from the
unpacked artifact on the target. The installer verifies `SHA256SUMS`, installs
`/usr/bin/{bdroid,bdroidd,bdroid-rootd,bdroid-shell,bdroid-pointer,bdroid-desktop}`,
`/usr/lib/bdroid/manifest.toml`, the desktop entries/icons under `/usr/share` and the
install doc/license under `/usr/share/doc/bdroid`, and needs no Rust or Bun toolchain. Host setup stays a separate, explicit step:
`bdroid setup --check`, then `bdroid setup` (the CLI re-execs through `pkexec`;
`sudo bdroid setup` also works). Setup seeds
the images/vendor, writes the units/allowlist/udev, enables and starts the rootd, and
best-effort enables the user daemon (if the user manager is not running it prints the exact
`systemctl --user enable --now bdroidd` command). Install the host packages and the
Waydroid/waydroid-nvidia deployment first — [`docs/install.md`](docs/install.md) walks that
path. `bdroid doctor` checks host, rootd, daemon, images and the per-bridge rule status.
`bdroid uninstall [--purge] [--yes]` stops running instances, disables both services, removes
the owned units/allowlist/binaries/manifest/docs/udev and preserves `/var/lib/bdroid`;
`--purge` also removes the data and asks for confirmation unless `--yes` is set. The per-bridge firewall accepts (DHCP/DNS/forward) are installed by rootd after
the bridge appears; it uses UFW's before-chains when they are active and visible, otherwise
direct `INPUT`/`FORWARD` with `iptables-legacy` preferred.

Developer flow:

1 · **Clone** the repository and `cd blackdroid`.
2 · **Toolchain**: `rustup` reads `rust-toolchain.toml`; `cargo install cargo-deny`.
3 · **Build the first daemon/CLI slice**:

```sh
cargo build -p bdroid-rootd -p bdroidd -p bdroid-cli
# first-run: writes /etc/bdroid/rootd.toml, /var/lib/bdroid, systemd units
./target/debug/bdroid setup   # pkexec when not root; sudo also works
# then: systemctl --user enable --now bdroidd
# for a throwaway dev run instead use --home/--socket/--config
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
./target/debug/bdroid image list                 # official catalog + installed state
./target/debug/bdroid image list --installed     # offline/rootd view
# official system+vendor, verified and installed through pkexec:
#   bdroid image download --android-version 13 --variant gapps
# local/private bundle or a plain base URL:
#   bdroid image install ./image-bundle
#   bdroid image install --url https://host/images/official-a13
#   bdroid image use gaming <image> [--vendor <id>]
#   bdroid image remove <id>
# admin runtime install/remove goes through pkexec:
#   BDROID_ROOTD=./target/debug/bdroid-rootd bdroid runtime install ./bundle
#   bdroid runtime remove <id>
#   bdroid runtime use gaming <id>     # instance must be stopped
#   bdroid runtime rollback gaming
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

- **Multi-instance** (S1): a parameterized Waydroid patch-set runs several containers side by side — separate `/data`, network, binder nodes. NVIDIA vendor rendering is live; the product lifecycle, runtime install and per-instance bindings exist. Mixed renderer roots remain open.
- **Runtime bundles** (D1): the exact Waydroid tag + patches, hash-verified, installed under a private prefix; switch and roll back versions. **Implemented; live-tested with the carried bundle.**
- **Image catalog** (D3): official A13 system/vendor channels, resumable downloads, sha256 verification. **Implemented; older-build selection is open.**
- **ARM translators** (D7/WS pins): per-instance Houdini/NDK, default off, downloaded on request or local bundle, applied by rootd, `abilist` verified through ADB. **libndk and libhoudini live.**
- **GPU modes** (D18): `mesa` on AMD/Intel; NVIDIA via a wrapped upstream setup — `nvidia-prolapse`, `glibc-shim` and `venus` are live, each with its own GLES where it has one (`--native-gl`); `--gpu-mode auto` resolves from the host renderer. C/D (source NVK) stay harness-only. **`bdroid gpu` reports the assets each renderer needs.**
- **Window & keymaps** (D4/D6): compositor-drawn window, `stretch`/`fit`/`native` scaling, F11, keymap profiles — **shell v0, keymaps and the packaged Tauri launcher live; egui in-shell panels planned (ADR-0005).**

### Delivery order

1. Runtime + patch manager and container lifecycle. **Done; runtime install/use/rollback live.**
2. Per-instance ADB. **Done; live hardware passed.**
3. ARM translators. **libndk and libhoudini live.**
4. Image catalog and setup; then the desktop UI. **Images/setup, the shell and the packaged launcher are live; egui in-shell panels and the clean-host bootstrap remain open.**

The shell and desktop do not block ADB or translator work. Mixed renderer roots on one farm
are gated on per-instance vendor image sets, not on the multi-instance patch (ADR-0020).

## 🖥️ Host Requirements

**Required**

- Linux, kernel with `binder`/`binderfs` (Arch and Debian/Ubuntu kernels ship it)
- Wayland session (KDE, GNOME, Hyprland)
- LXC + networking primitives (distro packages; `bdroid setup` configures the product and
  `doctor` checks the host)

**Optional — each one unlocks exactly one feature**

- NVIDIA driver + the waydroid-nvidia stack → NVIDIA GPU mode
- ARM translator blobs (downloaded on request, not redistributed) → ARM-only apps

## 🚫 Honest limits

- The Android container is privileged LXC: a compromised app escaping it is **not** protected against (same as upstream Waydroid).
- No Windows/macOS, no QEMU/VM path, no root-for-apps (Magisk), no IMEI/phone number, no anti-cheat/Play Integrity bypass — these are out of scope by design, not "later, maybe".
- Needs Wayland; X11 sessions and ARM hosts are not targets.
- Multi-instance and NVIDIA behaviour depend on the pre-integration experiment outcomes S1/S2/S3 — fallbacks are recorded in the ADRs.
- Ten live NVIDIA guests (q1..q10) on the `mi41` runtime run through the product; q1/q10 render `ANGLE (NVIDIA … NVK)` and ADB shell works. Per-instance `create`/`prepare` take `--memory-limit`, `--memory-high`, `--cpu-limit`, `--pids-limit`, `--io-limit`, `--width`, `--height`, `--density`, `--refresh`, `--gpu-mode auto|mesa|nvidia-prolapse|glibc-shim|venus` and `--native-gl`. Many instances can share one mode (all q1..q10 are nvidia-prolapse); nvidia-prolapse with and without native GL can coexist on the same root; `glibc-shim` uses the glibc-shim root and `venus` the official vendor plus the Venus socket, so they need those host assets staged by the upstream setup. Live: `glibc-shim` (ANGLE and native GL) and `venus` instances booted and rendered through each path. Mixed renderer roots remain open (#6). rootd writes the cfg then runs `waydroid upgrade -o` (offline, container stopped) so the base prop and LXC config are regenerated; the first boot already has the caps, display and GPU mode. `bdroid gpu` reports the renderers each host asset enables. Live: 2 GiB / 2 / 4096 showed `memory.max=2147483648`, `cpu.max=200000 100000`, `pids.max=4096`.
- `data_size` works end-to-end: rootd creates and mounts the ext4 image, stages the ADB key inside (the runtime refuses a fresh image over a non-empty data dir), and the guest boots. Raising `--data-size` grows the file and filesystem in place; lowering it only warns, and a mount left by a crash is cleared on the next start. Live: boot=1, `/data` is the 1.9 GiB loop image, ANGLE NVIDIA/NVK, ADB key inside; 64→128 MiB grew `/data` from 54 to 117 MiB with the data intact. The guest starts on `bdroid session`; `bdroid start` alone only starts the container service (a missing session was what made earlier data-image tests look dead). The prepare runs `upgrade -o` after the keys and image, so the first boot has the caps/display/GPU mode.
- Restarting `bdroid-rootd` keeps running guests: the unit uses `KillMode=process`, so supervisors and containers survive; only the rootd process restarts and re-adopts state. Live: all 10 q's stayed running across a restart.
- Rootd currently uses a 0666 socket plus a uid allowlist; the target is a group-owned 0660 socket and `openat2`-confined file operations. This needs security review before install.
- Runtime install/use/rollback and image install exist. `bdroid setup` seeds the private base cfg from the stock deployment, links the host-gated `vendor.img`/`system.img`, repairs the `local-a13` vendor to the stock inode, and installs the runtime's required `official-a13` system set; `bdroid doctor` checks `image-base`, `image-set` and `image-official`. Live: `image use` on img1 and on img2/img3 concurrently boots with ANGLE/NVK. Per-instance GPU mode is `--gpu-mode auto|mesa|nvidia-prolapse|glibc-shim|venus` with `--native-gl` where the renderer has its own GLES; `bdroid gpu` lists each mode's host assets. Mixed renderer roots remain open in #6.

## 📚 Documentation

[docs/index.md](docs/index.md) — map of everything. Current state: [docs/status.md](docs/status.md). Plan: [docs/roadmap.md](docs/roadmap.md). Decisions: [docs/adr/](docs/adr/). Install: [docs/install.md](docs/install.md). Dev setup: [docs/development.md](docs/development.md).

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) (yes, AI agents have rules here). Conventional Commits, `cargo xtask ci` green, budgets respected.

## ⚖️ License

GPL-3.0-or-later. Ported code and formats: [`THIRD_PARTY.md`](THIRD_PARTY.md).
