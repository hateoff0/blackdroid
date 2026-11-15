# 0026 – FPS camera stays on synthetic touch, not relative mouse

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006
- **Gate:** a native app or game that demonstrably consumes `AXIS_RELATIVE` from the host path, plus a
  native test app that prints changing values

## Context

Touch FPS look is bounded by the guest screen: the look touch has a finite rectangle, and
single-touch recentering adds latency and a small dead zone at the edges. A relative mouse would
remove that bound for apps that read relative axes.

Two host-side relative-pointer paths were tried on `shell1`:

1. **UHID before boot** blocked Android `init` on `/dev/input/wl_pointer_events` and produced a
   black screen.
2. **UHID hotplug after boot** enumerated as `bdroid-mouse-*`, but Waydroid gives the new device
   its own pointer controller at (0,0). Both `BUS_USB` (`IsExternal: true`) and `BUS_VIRTUAL`
   (`IsExternal: false`) showed the same result: `getevent` received `REL_X/Y`, the system
   pointer did not move, and every click opened the notification shade.
3. **Native pointer FIFO** (`/dev/input/wl_pointer_events`) moved the system pointer with
   `ABS_X/Y` and delivered clicks (`clicks=1`, no shade) and relative-looking motion on a test
   page, but no native app was shown to consume `AXIS_RELATIVE`; WebView pointer lock is not
   available, and the installed FPS games ignored both the relative mouse and a UHID gamepad.

The reference implementations confirm the constraint. scrcpy-mask's FPS controller sends
`InjectTouchEvent` with a recenter (`src/mask/mapping/cursor.rs`); its UHID backend is a virtual
**touchscreen** (`src/scrcpy/uhid_touch.rs`). XtMapper's `MouseAimHandler.kt` reads `REL_X/Y` and
calls `service.injectEvent(currentX, currentY, MOVE, pointerIdAim)` — synthetic touch inside the
guest; its virtual mouse is for the cursor, not the FPS camera.

## Decision

The shipped FPS camera path is synthetic touch: relative host deltas move an absolute touch point,
with single-touch recentering and the opt-in dual-touch strategy. `pointer: mouse` and the UHID /
native-FIFO helper are not part of the product and are not on the roadmap.

The experimental code stays on the local `fps-relative-spike` branch, unmerged and uninstalled.
It can be revisited only when a native test app proves that an app receives changing
`AXIS_RELATIVE_X/Y` and a real game uses that input for the camera.

## Consequences

- No privileged pointer helper, udev rule, guest `mknod` or extra input device ships.
- The touch limits remain: finite look rectangle, recenter at the edges, and the game's own
  touch acceleration/deadzones. Tuning those parameters is the remaining FPS work.
- The references' techniques are available for improving touch: XtMapper's non-linear scaling and
  limited-bounds reset, scrcpy-mask's dual-touch strategy.
- The experiment record prevents a third attempt from starting with the same untested assumption.

## Alternatives

- **UHID before boot** — blocks Android `init`; rejected by measurement.
- **UHID hotplug** — pointer controller stays at (0,0); rejected by measurement.
- **Native pointer FIFO** — moves the cursor and clicks, but app-level relative delivery is
  unproven and no installed game consumes it; archived as a spike, not shipped.
- **Virtual gamepad right stick** — visible to Android and WebView, but the installed games ignore
  it; deferred until a controller-supporting game is the target.
- **In-guest service** (XtMapper-style) — works because it injects touch inside Android; it is a
  second Android service and not blackdroid's host architecture. Touch injection through the
  existing Wayland path reaches the same result.
