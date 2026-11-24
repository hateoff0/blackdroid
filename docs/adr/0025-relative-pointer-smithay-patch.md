# 0025 – Relative pointer motion through a scoped Smithay patch

- **Status:** accepted
- **Date:** 2026-11-15
- **Decisions:** D6 (input path), ADR-0006
- **Gate:** a Smithay release that forwards `DeviceEvent::MouseMotion`; live FPS check already passed

## Context

The `Fps` keymap controller is a toggle: it locks and hides the host pointer, then
turns relative mouse motion into a synthetic touch drag. That is the input path used
by FPS games for camera control, and it is a large part of the audience.

The shell gets its host window from Smithay 0.7.0's winit backend. Winit delivers
`DeviceEvent::MouseMotion` while the pointer is locked (it uses
`zwp_relative_pointer_v1` on Wayland), and `set_cursor_grab(CursorGrabMode::Locked)`
works through the same backend. Smithay 0.7.0's `WinitEventLoopApp` does not implement
`ApplicationHandler::device_event`, so it silently drops those deltas. The cursor could
be locked, but the shell never saw the motion; this was the FPS blocker.

A spike patched the backend in place and ran the real `bdroid-shell` against the host compositor:
the pointer locked, relative deltas arrived, and a `Fps` profile dragged Android's
Settings list. The patch is 23 added lines in one file and needs no `unsafe`.

## Decision

Carry the patch in a scoped fork, `hateoff0/smithay` (branch `v0.7-relative`), forked from the
Smithay `v0.7.0` tag. The single commit adds
`WinitEvent::PointerMotionRelative { delta_x, delta_y }` and forwards
`DeviceEvent::MouseMotion` from `device_event`. The workspace pins it with
`[patch.crates-io]` at rev `44318411f1239abdc9198275470d6bc6629e55ea` (the same branch also
carries the ADR-0046 reattach patch), downloads it
through the system git (`net.git-fetch-with-cli = true`), and allows exactly that
source in `deny.toml`.

`bdroid-shell` locks the pointer with `set_cursor_grab(Locked)` when an `Fps` mapping
toggles on, hides the cursor, applies `delta * sensitivity`, and recenters the touch
at the mapping position when it reaches a bound. Escape, focus loss or the toggle
release the pointer and lift the touch.

## Consequences

- FPS mouse-look works without reading `/dev/input` and without an in-guest service.
- Builds need read access to the fork. It is public and the pinned rev is reachable over
  HTTPS, so CI needs no deploy key.
- `crates.io` no longer fully describes the dependency graph: `Cargo.lock` pins a git
  source, and `cargo deny` has one allowlisted git source.
- The fork is maintenance debt: rebase or drop it when a Smithay release contains the
  same forwarding. The upstream PR is the exit path.
- If the fork cannot be made available, vendor the patched crate or drop `Fps` back to
  the absolute `Observation` fallback. Raw evdev is not an acceptable fallback.

## Alternatives

- **Vendor the whole patched crate** — no git source, but tens of thousands of lines
  and manual updates; rejected unless the fork cannot be published.
- **Read evdev directly** — needs input-device access (keylogger-level), bypasses
  compositor acceleration and breaks on hotplug; rejected.
- **Wait for upstream** — correct long-term, but blocks the feature; the fork is the
  timeboxed bridge.
- **Absolute `Observation` only** — no camera control at screen edges; kept as the
  fallback, not the answer.
