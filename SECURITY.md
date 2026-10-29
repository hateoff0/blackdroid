# Security Policy

## Reporting

Report vulnerabilities privately via GitHub "Report a vulnerability"
(repository → Security → Report a vulnerability). Include: component, host config
(distro/kernel/GPU class — generic, not your machine identity), reproduction steps, impact.
We aim to respond within 5 business days. No bounties; credit on request.

## Trust boundaries

blackdroid runs Android in a privileged LXC container sharing the host kernel (as upstream
Waydroid does). Consequences, stated honestly:

- **The Android guest is NOT a security boundary.** A malicious app that escapes the container
  targets the host directly. Do not report container→root escapes inside the Android guest as
  "blackdroid vulnerabilities" — the README states the model up front.
- **`bdroid-rootd` IS a boundary** (root daemon, `SO_PEERCRED`-authorized). In scope:
  socket authorization (uid allowlist), path traversal / symlink / TOCTOU in file ops,
  allowlist bypass, argument injection into validated specs, size-limit bypasses, anything
  reaching `/var/lib/bdroid` beyond the caller's ownership.

  **Current development shape:** the socket is mode 0666 with a uid allowlist; file operations
  use canonical-prefix checks, not `openat2`. The target is a group-owned 0660 socket,
  `openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)` and the setup flow. Do not treat the current
  rootd as a hardened boundary; see `docs/status.md`.
- **Admin operations** (image/runtime install, setup/uninstall) are planned to require an
  interactive `pkexec` confirmation and hash verification; the admin flow is not implemented
  yet (C2/E). Bypassing it is in scope once it exists.
- **Downloaded bytes** (OTA images, runtime bundles, translator blobs) are in scope.
  Translator download currently uses MD5 pins from the upstream prebuilt catalog and
  `curl`/`unzip`; runtime/image downloads are not implemented. A supply-chain break of a
  pinned source is in scope; report the pin + source.
- **Webview** (launcher/sidebar/overlay): no remote content, strict CSP, exactly two Tauri
  commands, no fs/shell plugins. Any XSS → host access path is in scope.
- **Daemon socket** (`$XDG_RUNTIME_DIR/bdroid/bdroidd.sock`, 0600, same user): cross-user
  access is in scope; "same-user process can control my instances" is not (the user already
  owns the instances).
- **Fake-fixture gaps:** the daemon/rootd/CLI acceptance runs used fake `adb`, `lxc-*`, runtime
  and lease files. Report issues in the real integration paths; `docs/status.md` marks what is
  live versus fake.

## Not vulnerabilities

- Features documented as out of scope: no root-for-apps, no IMEI, no attestation/anti-cheat bypass.
- Weaknesses inherited from running a privileged container by design (see first section).
- Issues in third-party guests/images we do not ship.

## Supported versions

| Version | Supported |
|---|---|
| latest stable (`1.x`) | ✅ |
| previous minor | ⚠️ best effort |
| pre-1.0 (`0.x`) | best effort, `main` only |

## Current live rootd tradeoff

The systemd rootd unit currently runs without `ProtectSystem`, `ProtectHome` or `PrivateTmp`.
Those sandboxes put rootd in a private mount namespace, which hid Waydroid's binderfs and LXC
mounts from the user session. This is a deliberate temporary regression for live validation;
the target fix is an explicit host-namespace mount helper rather than running the whole daemon
unsandboxed.
