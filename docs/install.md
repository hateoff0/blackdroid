# Install

This guide takes a supported Linux host to the first guest. It is the user-facing companion to
[`plan/setup-testing.md`](plan/setup-testing.md), which records the setup contract and the
open hardening work.

`bdroid setup` configures the product's own files, units and allowlist. It does **not** install
distro packages, Waydroid, or the NVIDIA host stack. Those are prerequisites.

## 1. Host prerequisites

| Need | Why | Check |
|---|---|---|
| Linux kernel with `binder`/`binderfs` | Android containers | `bdroid doctor` → `binder` |
| LXC (`lxc-info`, `lxc-start`, `lxc-attach`) | container lifecycle | `bdroid doctor` → `lxc-*` |
| Wayland session | guest windows | `bdroid doctor` → `wayland` |
| GPU driver and `/dev/dri/renderD*` | hardware rendering | `bdroid doctor` → `gpu` |
| `python3`, `curl`, `unzip` | Waydroid runtime and translators | `bdroid doctor` |
| polkit (`pkexec`) or a root shell | privileged setup and admin operations | `command -v pkexec` |
| systemd with a user manager | units, rootd activation, user daemon | `systemctl --user status` |
| UFW or nft/iptables | per-bridge DHCP, DNS and forwarding | see §6 |
| Disk space for images and instance data | system/vendor images, userdata | `df -h /var/lib/bdroid` |

Install these with the distribution's package manager. The exact package names differ; the
names above are the binaries `doctor` looks for.

NVIDIA modes additionally need the vendor driver and the waydroid-nvidia host stack (vendor
image, staged roots for C–F, Venus socket for G). Without it, use Mesa. Mixed NVIDIA modes on
one host remain a product gap.

A stock Waydroid installation is the source of the shared `system.img`/`vendor.img`; `setup`
hardlinks them into the private image sets when they are present. If Waydroid is not installed,
setup still completes and `doctor` reports the missing image base — install an image set
explicitly instead.

## 2. Build and check

```sh
cargo build -p bdroid-rootd -p bdroidd -p bdroid-cli
cargo xtask ci
```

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
bdroid setup
```

The CLI re-execs the privileged rootd through `pkexec`; `sudo bdroid setup` also works and
passes the invoking uid through `SUDO_UID`. Setup writes:

- `/etc/bdroid/rootd.toml` with the invoking uid in `[access].uids`;
- `/var/lib/bdroid/{runtimes,images,instances}` and `/run/bdroid`;
- `/usr/libexec/bdroid/{bdroid-rootd,bdroidd}` and the CLI when it can see it;
- both systemd units and `/etc/udev/rules.d/70-bdroid-udmabuf.rules`;
- the private base cfg and the local/official image sets when stock images exist.

It then enables/restarts `bdroid-rootd.service` and enables `bdroidd.service` for the user.
Repeat setup is safe; existing allowlist entries and data are preserved.

Current limit: setup itself still writes after the preflight, and a failed activation is a
warning rather than a non-zero result. Run `bdroid doctor` immediately afterwards and treat a
failure as a setup failure.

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

Choose a runtime bundle and an image set before creating an instance:

```sh
bdroid runtime install <bundle>
bdroid runtime use <instance-or-default> <runtime>
bdroid image download --android-version 13 --variant gapps
bdroid image use <instance> <image>
```

A local bundle works without the network:

```sh
bdroid runtime install ./bundle
bdroid image install ./image-bundle
```

`bdroid image list` shows the catalog and installed state. The runtime's required image set must
be installed before `image use` is accepted.

After changing an instance's runtime, re-run `bdroid prepare <name>` with the same display and
resource options; it regenerates the instance's base prop and LXC config. `bdroid runtime use`
does not rewrite generated props for an existing instance.

## 6. First instance

```sh
bdroid create gaming --scale fit
bdroid start gaming
bdroid session gaming          # waits for sys.boot_completed=1
bdroid adb start gaming
bdroid adb connect gaming
bdroid adb shell gaming getprop sys.boot_completed
```

Per-bridge firewall rules are installed by rootd when the container starts and removed on
stop/delete. If the guest gets a DHCP lease and can ping `1.1.1.1` but every page fails with
`ERR_NAME_NOT_RESOLVED`, the DNS input rules are missing. If names resolve but the web does not
load, the forward rules are missing.

`waydroid-net.sh` prefers `iptables-legacy`; UFW on current Arch uses nft. `setup`
currently only warns when the legacy `ufw-before-input` chain is absent, and `doctor` only
checks that UFW is active. Until the firewall-backend work in
[`plan/setup-testing.md`](plan/setup-testing.md) lands, verify the live rules on the bridge:

```sh
sudo nft list ruleset | grep -A8 waydroid
sudo iptables-legacy -S | grep -E '53|67|68|waydroid'
```

The product must persist these rules; the harness notes are a development reference, not a
second setup path.

## 7. Uninstall

```sh
bdroid uninstall          # removes owned units, allowlist, binaries; keeps /var/lib/bdroid
bdroid uninstall --purge  # also removes runtimes, images and instances
```

Plain uninstall is live-tested; `--purge` is not. Review the printed actions before confirming
if the host also uses stock Waydroid.

## Known setup gaps

The setup path is usable on a prepared host, but it is not yet a clean-machine installer. The
open items — persistent firewall backends, rollback, exact next-command output, `install.sh`,
and a clean-host test matrix — are tracked as S2–S9 in
[`plan/setup-testing.md`](plan/setup-testing.md). Do not document a workaround there as a
product feature.
