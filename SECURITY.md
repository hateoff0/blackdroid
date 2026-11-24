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
  use canonical-prefix checks, not `openat2`. Rootd has no private mount namespace (live
  Waydroid mount tradeoff). The target is a group-owned 0660 socket,
  `openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)`, an explicit mount helper, and setup flow
  hardening. Do not treat the current rootd as a hardened boundary; see `docs/status.md`.
- **Admin operations** (runtime/image install/remove, setup/uninstall) are implemented as
  one-shot root commands through `pkexec bdroid-rootd admin …`. Runtime bundles and local/URL
  image installs perform hash/size checks and atomic staging. Bypassing pkexec, path
  confinement, hash verification, referenced-removal refusal, setup ownership and uninstall
  data preservation are in scope.
- **Static IP + ADB key staging**: rootd allocates an IP and stages the invoking user's
  `~/.android/adbkey.pub` into per-instance Waydroid data. A malicious peer authorized by the
  uid allowlist can control its own instances; cross-user access is out of scope only because
  the socket is uid-allowlisted.
- **Downloaded bytes** (OTA images, runtime bundles, translator blobs) are in scope.
  Translator download currently uses MD5 pins from the upstream prebuilt catalog and
  `curl`/`unzip`; OTA images download via `curl`, zip assembly and SHA256 checks. Runtime
  bundles install from a local admin path with `SHA256SUMS`; no socket path is accepted.
  A supply-chain break of a pinned source is in scope; report the pin + source.
- **Webview** (launcher only): no remote content, strict CSP, exactly two Tauri commands,
  no fs/shell plugins. Any XSS → host access path is in scope.
- **In-shell panels** (egui): no web engine and no remote content; they run in
  `bdroid-shell` and consume host input. A panel bug that leaks input to the guest or
  crashes the shell is in scope.
- **Daemon socket** (`$XDG_RUNTIME_DIR/bdroid/bdroidd.sock`, 0600, same user): cross-user
  access is in scope; "same-user process can control my instances" is not (the user already
  owns the instances).
- **Live boundary:** live host evidence covers setup, lifecycle, runtime/image use, static IP,
  authorized ADB shell, libndk, multi-instance and uninstall. Tamper/path/refusal tests and
  soak remain fixtures/open. Report issues in the real integration paths; `docs/status.md`
  marks what is live versus fake.

## Not vulnerabilities

- Features documented as out of scope: no root-for-apps, no IMEI, no attestation/anti-cheat bypass.
- Weaknesses inherited from running a privileged container by design (see first section).
- Issues in third-party guests/images we do not ship.

## Supported versions

Releases start at `0.1.0` on GitHub. Until the first one is published, `main` is the only build
to report against. There is no backport line: pre-1.0 fixes land on `main` and ship forward in
the next release.

| Version | Supported |
|---|---|
| latest published release (`0.x`) | ✅ |
| `main` | ✅ for triage; fixes ship forward, never back |
| older releases | ❌ not supported |

Include `bdroid --version` and, for a packaged install, `/usr/lib/bdroid/manifest.toml` in the
report.

## Current live rootd tradeoff

The systemd rootd unit currently runs without `ProtectSystem`, `ProtectHome` or `PrivateTmp`.
Those sandboxes put rootd in a private mount namespace, which hid Waydroid's binderfs and LXC
mounts from the user session. This is a deliberate temporary regression for live validation;
the target fix is an explicit host-namespace mount helper rather than running the whole daemon
unsandboxed.
