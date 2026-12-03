# FAQ

Short answers to the questions that come before the first guest. The install guide has the
full prerequisite and remedy path: [install.md](install.md).

## Is this a VM?

No. Android runs in an LXC container on the host kernel, the same model as Waydroid. There is
no QEMU, no KVM guest and no second kernel. blackdroid adds the multi-instance layer around
that container, not a hypervisor.

## Why not stock Waydroid?

Stock Waydroid runs one container with one session. blackdroid adds objects that stock Waydroid
does not have:

- independent guests, each with its own `/data`, bridge, binder node, ADB port and cgroup caps;
- runtime bundles with per-guest `runtime use` and `runtime rollback`;
- an image catalog with per-guest system/vendor binding;
- one ADB server per guest and structured `adb install/shell/pull/push/screenshot/ui-dump`;
- one Smithay compositor per guest, with detach-on-close and `stretch`/`fit`/`native`;
- scrcpy-mask keymaps with per-app profiles, an in-shell editor and a HUD;
- a Tauri launcher and `--json` on every command.

The comparison table in the [README](../README.md#what-blackdroid-adds) is the short version.

## How do I install a runtime?

The default catalog is the public `blackdroid-runtimes` release:

```sh
bdroid runtime list --available
bdroid runtime download blackdroid-nvidia-0.1.0
bdroid runtime install blackdroid-nvidia-0.1.0
bdroid runtime default blackdroid-nvidia-0.1.0
```

`download` is unprivileged and verifies the archive plus the inner `SHA256SUMS`; `install` is
the rootd step. `--base-url` points at a mirror or a local `file://` catalog; a local bundle
still installs with `bdroid runtime install ./bundle`.

## Which GPU is proven?

NVIDIA: ten guests at once, ARM-only APKs under translation, ADB authorized on first boot.
Mesa on AMD/Intel is implemented but has no live hardware evidence yet. `bdroid gpu` prints
which mode is ready and what each of the rest is missing. Mixed NVIDIA renderer roots on one
host are not productized.

## Does blackdroid install the NVIDIA driver for me?

No. The driver stays a distro decision: on Arch, `bdroid setup` offers
`waydroid-nvidia-bin` from AUR and that package pulls in the driver — but only after you
confirm on the terminal, never under Secure Boot, never silently. On other distros the
prompt does not appear at all: install the driver and waydroid-nvidia from your vendor or
upstream. Mesa hosts need none of this.

## ADB says `unauthorized`

rootd stages `~/.android/adbkey` into the instance data before the first boot. A guest that
booted before the key existed stays unauthorized; stop and start it once. If it still fails,
run `bdroid adb connect <name>` and read `bdroid logs <name> --lines 50`.

## Does it run on X11?

No. The shell targets Wayland. `bdroid setup --check` and `bdroid doctor` fail the `wayland`
check on an X11 session. Waydroid itself can use X11 in some setups, but the blackdroid window
shell does not.

## Where is my data?

- `/var/lib/bdroid/runtimes` — installed runtime bundles.
- `/var/lib/bdroid/images` — image sets.
- `/var/lib/bdroid/instances` — per-guest data and configuration.
- `~/.local/share/bdroid` — user daemon state.
- `~/.config/bdroid/keymaps` — keymap profiles.

`bdroid uninstall` keeps `/var/lib/bdroid`; `bdroid uninstall --purge` removes runtimes, images
and instances, plus the user cache (`~/.local/share/bdroid/cache`), instance logs and
`~/.config/bdroid`, after confirmation. `--yes` skips the prompt.

## Why is `venus.sock` missing?

The `venus` GPU mode expects `/run/waydroid-venus/venus.sock`, created by the waydroid-nvidia
host stack. Without it, `bdroid gpu` reports `venus` missing and another mode
(`nvidia-prolapse` or `glibc-shim`) must be used. Do not create the socket by hand.

## How do I update a runtime or an image?

```sh
bdroid runtime download <new-runtime-id>
bdroid runtime install <new-runtime-id>
bdroid runtime use gaming <new-runtime-id>
bdroid prepare gaming
```

`runtime use` changes the binding; `prepare` regenerates the instance's base prop and LXC
config with the same display and resource options. A local bundle works the same way with
`bdroid runtime install ./new-bundle`. For an image, download it, then bind it:

```sh
bdroid image download --official --android-version 13 --variant gapps
bdroid image use gaming <image-id>
```

## Does blackdroid redistribute Android or translator blobs?

No. Images come from the official OTA channels; `libndk` and `libhoudini` are downloaded on
request and applied to the guest. The repository ships code, not Google or Intel binaries.
File-level details are in [THIRD_PARTY.md](../THIRD_PARTY.md).

## DHCP works but DNS fails

That is usually the iptables frontend split: `waydroid-net.sh` prefers `iptables-legacy`, while
UFW on current Arch uses nft. rootd installs the per-bridge DHCP/DNS/forward rules through
UFW or direct nft/iptables, and `bdroid doctor` names a missing input/forward/mangle group for
every running instance. `bdroid health NAME` checks the same published groups together with
the instance bridge, dnsmasq and lease, so the output names the broken layer;
`bdroid health NAME --repair` re-adds only blackdroid's missing groups and refuses when the
bridge or dnsmasq is down. A foreign nft
table that redirects port 53 is not visible without root: when all of the above is green, run
`sudo nft list ruleset` and look for another table matching `waydroid-*`. See
[install.md §6](install.md#6-first-instance) for the live-rule commands.

## How do I remove blackdroid?

```sh
bdroid uninstall --launcher  # only bdroid-desktop and its menu entry; keeps daemon, CLI and data
bdroid uninstall --keep-data # units, allowlist, binaries and desktop entries; keeps /var/lib/bdroid and config
bdroid uninstall --purge     # also removes runtimes, images, instances, user cache, logs and config; asks first
```

`--purge --yes` is the non-interactive form. Review the printed actions before confirming if
the host also uses stock Waydroid.
