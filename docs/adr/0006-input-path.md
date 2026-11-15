# 0006 – Input path: host seat in bdroid-shell to guest `wl_touch`

- **Status:** accepted
- **Date:** 2026-11-15
- **Decisions:** D6
- **Gate:** S5 — keymap injection into a real Android app

## Context

The guest is a Wayland client of `bdroid-shell`. Keyboard and pointer input can reach it in
four ways:

1. **Scrcpy-style control messages over ADB** (what scrcpy-mask does). Requires an ADB
   connection, adds an encoder/transport to the input path and mixes two control planes
   (Wayland for video, ADB for touch).
2. **UHID virtual touchscreen inside the guest.** Needs root or an in-guest service and a
   device node; the guest would see a second input device next to the real one.
3. **An in-Android remapper such as XtMapper.** Runs inside Android, needs its own service
   and profile format, and cannot see host window state (fullscreen, scaling, focus).
4. **The compositor's own seat.** The shell already owns a `wl_seat` with keyboard, pointer
   and touch and already forwards host input. Bound inputs can be turned into synthetic
   `wl_touch` events in the same process.

The shell must also keep host controls working: F11 is a host window action, and focus loss
must not leave a finger down in the guest.

## Decision

`bdroid-shell` owns the input path. Normal keyboard/pointer events go through the Smithay
seat as before. Inputs that appear in the instance keymap are captured by the shell, fed to a
pure controller engine, and emitted as `wl_touch` down/motion/up events in guest coordinates.
F11 is reserved for host fullscreen and is swallowed on press and release. Focus loss clears
pending timers and lifts every synthesized touch. No ADB input channel, UHID device or
guest-side service is added.

## Consequences

- One input plane: the guest sees ordinary Wayland touch from the compositor that already
  presents its frames. No extra port, socket or guest permission.
- Keymap latency is one host frame at most; taps/swipes/repeats are scheduled by the shell's
  frame tick.
- Bound keys and buttons no longer reach the guest as keyboard/pointer input. This is the
  intended behaviour for a keymapper, but a profile must not bind keys needed for text entry.
- The shell must know the fixed guest size; scaling happens before injection, so host resize,
  `fit` bars and `native` centring never change guest coordinates.
- Smithay 0.7's winit backend drops relative pointer motion. A scoped fork forwards it
  (ADR-0025), so `Fps` can lock the pointer and use relative deltas; `Observation` still uses
  absolute motion. If the fork cannot be carried, `Fps` falls back to `Observation`.
- Gamepad input has no seat path in v1, so `G-*` bindings parse but cannot trigger.

## Alternatives

- **ADB control messages** — rejected: a second control plane and a transport dependency for
  input that the compositor can inject directly.
- **UHID in the guest** — rejected: root/in-guest service, second input device, no host
  window state.
- **Guest-side XtMapper** — rejected: wrong side of the boundary, its profile cannot express
  host window actions, and it would duplicate the compositor's seat.
