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
  socket authorization (uid allowlist), path traversal / symlink / TOCTOU in file ops
  (it uses `openat2(RESOLVE_NO_SYMLINKS|RESOLVE_BENEATH)`), allowlist bypass, argument
  injection into validated specs, size-limit bypasses, anything reaching `/var/lib/bdroid`
  beyond the caller's ownership.
- **Admin operations** (image/runtime install, setup/uninstall) require an interactive
  `pkexec` confirmation and sha256 verification against the signed release catalog.
  Bypassing that confirmation flow is in scope.
- **Downloaded bytes** (OTA images, runtime bundles, translator blobs) are in scope:
  HTTPS + sha256 pinning + size limits; a supply-chain break of a pinned source is
  in scope (report the pin + source).
- **Webview** (launcher/sidebar/overlay): no remote content, strict CSP, exactly two Tauri
  commands, no fs/shell plugins. Any XSS → host access path is in scope.
- **Daemon socket** (`$XDG_RUNTIME_DIR/bdroid/bdroidd.sock`, 0600, same user): cross-user
  access is in scope; "same-user process can control my instances" is not (the user already
  owns the instances).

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
