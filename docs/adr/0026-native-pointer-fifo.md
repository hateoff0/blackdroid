# 0026 – Relative FPS look through the native Waydroid pointer FIFO

- **Status:** accepted (opt-in `pointer: mouse`; touch stays the default)
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006, ADR-0025
- **Gate:** a real game that requests pointer capture and reads `AXIS_RELATIVE_X/Y`; the
  native test app and the `Fps` keymap path already proved app-level delivery

## Context

Touch FPS look is bounded by the guest screen: the look touch has a finite rectangle, and
single-touch recentering adds latency and a small dead zone at the edges. A relative mouse
removes that bound for apps that read relative axes.

Three host-side relative-pointer paths were tried on `shell1`:

1. **UHID before boot** blocked Android `init` on `/dev/input/wl_pointer_events` and produced a
   black screen.
2. **UHID hotplug after boot** enumerated as `bdroid-mouse-*`, but Waydroid gives the new
   device its own pointer controller at (0,0). Both `BUS_USB` (`IsExternal: true`) and
   `BUS_VIRTUAL` (`IsExternal: false`) behaved the same: `getevent` received `REL_X/Y`, the
   system pointer did not move, and every click opened the notification shade.
3. **Native pointer FIFO** (`/dev/input/wl_pointer_events`) moved the system pointer with
   `ABS_X/Y` and delivered clicks (`clicks=1`, no shade). The earlier spike stopped there:
   no native app was shown to consume `AXIS_RELATIVE`.

Android documents `AXIS_RELATIVE_X/Y` for pointer-capture events. An app calls
`View.requestPointerCapture()` and reads the axes in `onCapturedPointer`; Android reports
those events with `SOURCE_MOUSE_RELATIVE`. That is the API a mouse-look game uses, but many
Android games are touch-only and never request capture. A native test app now proves the
missing link: it requests capture, draws the deltas, and logs every event.

## Decision

Keep synthetic touch as the default FPS camera path. Add an opt-in `pointer: mouse` field to
the `Fps` keymap mapping for apps that request pointer capture.

`bdroid-rootd` starts one `bdroid-pointer` helper per mouse-profile instance before the
container, so the user-owned datagram socket exists when the shell starts. On the first
report the helper opens the guest's
`/proc/<container-init>/root/dev/input/wl_pointer_events` FIFO and writes:

- `ABS_X/Y` at the guest display centre, so the system pointer stays in the app;
- `REL_X/Y` with the frame delta, which captured apps consume;
- `EV_KEY` button changes for left, right and middle, with `SYN_REPORT`.

`bdroid-shell` sends fixed `dx/dy/buttons` datagrams only while an `Fps` mapping with
`pointer: mouse` owns the pointer. Touch and keymap taps stay on the Wayland path. There is no
UHID device, udev ignore rule, LXC mount hook or guest `mknod`.

## Proof

- A native test app requested pointer capture and received the exact square
  `200/0 → 0/200 → -200/0 → 0/-200`, with `source=0x20004`
  (`SOURCE_MOUSE_RELATIVE`) and the total returning to zero.
- The same square through the helper socket produced identical values.
- A physical host mouse produced relative motion and a left click through the shell's
  `PointerClient`; the shell log did not take the normal pointer-button fallback.
- Live on 2026-11-18: an `Fps` mapping with `pointer: "mouse"` toggled the pointer lock,
  forwarded relative deltas (`source=0x20004`, `total -87.0 -35.0`) and three left clicks
  to the native test app, and released the pointer on the second toggle.
- Stopping and restarting the instance removed and recreated the helper pid/socket; the
  square still arrived after boot.

A real game that requests pointer capture has not been tested. The feature is opt-in and does
not replace touch, so the absence of such a game is a validation gap, not a regression risk.

## Consequences

- Touch-only games keep `pointer: touch`; they are unaffected by the helper and the extra
  socket.
- The feature helps only apps that request pointer capture. It is not a universal FPS fix and
  does not make a touch-only game read relative input.
- The helper is a privileged FIFO writer. Its five-byte datagram protocol, socket ownership
  (mode `0600`, chowned to the user), pid file and stale-process check need a security review
  before broad use.
- `bdroid-rootd` grows by the helper lifecycle and its LOC budget rises to 5k;
  `bdroid-pointer` is a separate crate with its own 1.2k budget.
- The helper survives a rootd restart, like the container and shell; systemd preserves
  `/run/bdroid` across restarts so the pid and socket stay with it. Rootd stops the helper
  through the pid file on `container.stop` and removes a stale socket when the pid is not the
  helper.
- The pointer parks at the display centre. Apps that read absolute pointer position see it
  there, not where the host cursor was before the lock.
- A mouse-profile keymap without the helper socket fails the shell at startup instead of
  silently falling back to touch. This is deliberate: the profile asked for relative input.
- The crate and binary are `bdroid-pointer`; the per-instance socket lives under
  `/run/bdroid/pointer`. The package, install manifest and LOC/dependency budget include it.

## Alternatives

- **UHID before boot** — blocks Android `init`; rejected by measurement.
- **UHID hotplug** — pointer controller stays at (0,0); rejected by measurement.
- **Touch-only FPS** — remains the default and the fallback for touch-only games; kept, not
  replaced.
- **Virtual gamepad right stick** — visible to Android and useful in controller-supporting
  games, but it is not a mouse; deferred as a separate experiment.
- **In-guest service** (XtMapper-style) — works because it injects touch inside Android; it is
  a second Android service and not blackdroid's host architecture. The FIFO reaches the same
  input stack without an in-guest daemon.
