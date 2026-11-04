# Setup, packaging and testing plan

## Setup (E)

`bdroid setup` is the only first-run path. It is a visible admin operation, not a silent
daemon action. Implemented and live-tested: allowlist merge, data dirs, systemd units,
installed binary staging (`/usr/libexec/bdroid`), rootd activation; plain uninstall is live.
Pending: firewall/GPU writes, packaged binaries/`install.sh`, `--purge` live. The udmabuf udev rule (`70-bdroid-udmabuf.rules`, carried from waydroid-nvidia)
is installed by setup and removed by uninstall. `doctor` already runs the read-only preflight (binderfs
registration, LXC/python/curl/unzip, Wayland socket, GPU render node and driver, daemon/rootd,
allowlist, dirs).

### Steps

1. **Preflight**: distro/kernel, binder/binderfs, LXC, Wayland, GPU/render node, disk, existing
   install; no writes on failure.
2. **Allowlist**: write `/etc/bdroid/rootd.toml` with `[access] uids = [<invoking uid>]`;
   preserve existing entries; explicit `--user` override. Live setup/doctor/allowlist passed.
3. **Root files**: `/var/lib/bdroid/{runtimes,images,instances}`, `/run/bdroid`, systemd units,
   installed rootd/daemon binaries; ownership/modes.
4. **Units**: `bdroid-rootd.service` (system), `bdroidd.service` (user), optional
   `wd-venus.service` when NVIDIA; enable/start; `KillMode=control-group`. The user unit is
   enabled for all sessions with a `default.target.wants` symlink under `/etc/systemd/user`.
5. **Network/firewall**: UFW/nft input 53/udp+tcp, 67/68, route in/out per bridge; verify
   `waydroid-net.sh` legacy rules are not the only path. Host backend detection; no blanket
   disable.
6. **GPU prerequisites**: NVIDIA render node, `/dev/udmabuf` udev (rule installed), WDN assets;
   stock Mesa otherwise.
7. **Runtime/images**: install a runtime and required images through admin; or print exact
   next commands. No silent download.
8. **Doctor**: run the same checks, show PASS/FAIL, exit non-zero on required failure.

All steps are idempotent. On failure, roll back units/files created in this run; preserve
existing runtime/images.

### Uninstall

- stop `bdroidd`/rootd, remove units/socket/policy/firewall rules created by setup, allowlist;
- remove installed binaries and config; plain uninstall removes owned units/allowlist/binaries
  and preserves `/var/lib/bdroid` data (live verified);
- `--purge` removes runtime/images/instances; not live-tested;
- never remove another package's rules or files;
- leave a report of what was kept.

### Packaging

- `install.sh`/package layout: `/usr/bin/bdroid`, `/usr/bin/bdroidd`, `/usr/bin/bdroid-rootd`,
  `/usr/lib/bdroid` assets, units, udev, completions, docs.
- Runtime bundles/images are separate admin-installed artifacts, not package payloads.
- Version in one place; protocol version in `bdroid-proto`.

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
  fake lease; local translator bundle.
- `bdroid-rootd --home/--runtimes-dir/--socket`, `bdroidd --home/--root-home/--lease-dir/
  --adb/--socket`, temp `BDROID_HOME`; no real `/var/lib/bdroid` writes.
- Fakes must not be presented as live proof; `status.md` records the boundary.

### Live acceptance (F)

1. `cargo xtask ci`.
2. clean host setup → doctor.
3. runtime/image install; tampered asset refusal.
4. create/start/session; boot time recorded (live passed).
5. ADB connect/install/uninstall/shell (connect/authorized shell live passed).
6. translator install/verify with ARM-only APK; remove (live libndk passed).
7. two instances: distinct `-P` ports, guest IPs, GPU/VRAM, stop-one (two concurrent live
   passed; GPU counters open).
8. 20-cycle soak: binderfs, bridges, dnsmasq, lxc-start, mounts, iptables/nft, cgroups,
   sessions, supervisors; flat counters; independent stop (open).
9. uninstall cleanup (plain live passed; `--purge` open).

Evidence: timestamped directory with commands, host facts, logs, counters, renderer strings.
No claim without evidence; failures preserve logs.

### Regression rules

- Every bug fixed gets a test at the lowest layer that can catch it; live bugs get a regression
  check or explicit manual evidence.
- Schema changes need `schema_version`; released-version migrations and `.bak` restore paths
  become mandatory once a released version exists (not at 0.0.0). Development schema 1 is
  recreated/converted, not migrated en masse.
- Rootd LOC budget is 2500 (134% currently); add root operations to the matching module.
- Rootd security changes need a review note and negative tests (bad uid, symlink, tampered
  bundle, path escape, referenced removal).
- Tests never mutate the real `/var/lib/bdroid` or user home.
