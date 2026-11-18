# 0027 – Gamepad input through evdev

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006, ADR-0017
- **Gate:** a real controller and a touch game with visible movement; a virtual uinput
  gamepad proves the plumbing but not the feel

## Context

scrcpy-mask profiles can bind gamepad buttons (`G-South`, `G-LeftTrigger`, …) and can use a
`JoyStick` direction pad instead of four buttons. The parser already accepted these names and
kept unknown mappings, but the shell had no gamepad source: `G-*` bindings could never
trigger and `JoyStick` was reported as not delivered.

The shell owns host input for one instance and injects touches through the Wayland seat.
Gamepad input should follow the same path: read the host device, update the keymap engine,
and let the existing controllers emit `wl_touch`. There is no in-guest component.

`gilrs` was the obvious higher-level crate, but it depends on `libudev`, which would add a
system dependency to a compositor that otherwise only needs the usual Wayland/GL stack.
`evdev` talks to `/dev/input/event*` directly and needs no udev. Devices are not grabbed:
the host keeps receiving every event, and bdroid only observes.

## Decision

Use `evdev`'s raw stream in `bdroid-shell`:

- A monitor thread scans `/dev/input/event*` every two seconds while a keymap uses gamepad
  input. A device is treated as a gamepad when it reports a key in `BTN_SOUTH..=BTN_THUMBR`
  or `BTN_DPAD_*`, so mice and keyboards are not opened as controllers.
- Each device gets one reader thread with a blocking `fetch_events` loop. Readers send
  normalized edges over an `mpsc` channel; the shell drains the channel once per frame and
  feeds `Keymap::press`, `Keymap::release` or `Keymap::axis`. The render loop never blocks on
  a device read.
- Buttons map to scrcpy-mask's names: `South`, `East`, `North`, `West`, `C`, `Z`,
  `LeftTrigger`, `LeftTrigger2`, `RightTrigger`, `RightTrigger2`, `Select`, `Start`, `Mode`,
  `LeftThumb`, `RightThumb`, `DPadUp`, `DPadDown`, `DPadLeft`, `DPadRight`.
- Sticks and triggers map to `LeftStickX`, `LeftStickY`, `LeftZ`, `RightStickX`,
  `RightStickY` and `RightZ`. Values are normalized to `-1..=1` from the device's `absinfo`,
  with the middle at zero; a released trigger is `-1`, matching Bevy/gilrs.
- `ABS_HAT0X/Y` is translated into d-pad button edges, so a controller that reports a hat
  works without a separate mapping.
- `JoyStick` reads the named axes as a direction vector. A `0.15` deadzone removes drift;
  the source Y is negated because Bevy/gilrs is up-positive while touch coordinates are
  down-positive. Deflection scales the direction-pad offset, so a half-pushed stick moves
  half as far.
- Gamepad edges are ignored while the host window is unfocused, but the channel is still
  drained. Focus loss already lifts every touch through `release_all`.
- The source starts lazily: a keyboard-only profile never opens `/dev/input`. A hot reload
  that adds a gamepad binding starts it; it stays running for the process lifetime so a
  reload back to a keyboard profile cannot leak a blocked reader thread.

## Proof

- Unit tests cover button names, unknown-key filtering, stick and trigger normalization,
  axis names, hat press/release edges, the `JoyStick` deadzone, analog scaling, Y sign and
  gamepad interception.
- `cargo test -p bdroid-shell virtual_gamepad_edges_reach_the_source -- --ignored` creates
  a uinput gamepad and proves that the monitor finds it, the reader thread receives button
  and axis events, and the shell channel delivers normalized `South`, `LeftStickX` and
  `DPadUp` edges. It needs `/dev/uinput` and an input ACL, so it is ignored by default. It
  passed on 2026-11-18 with the virtual node `/dev/input/event257`.
- The remaining live gate is a real controller in a touch game with visible movement;
  `docs/status.md` keeps that claim open. No controller was connected on 2026-11-18
  (`/dev/input/js*` absent), so the gate could not run.

## Consequences

- `bdroid-shell` gains `evdev` and its transitive crates (`nix`, `bitvec`, …). There is no
  `libudev` or other system dependency, and `cargo deny` still checks the licenses.
- Multiple controllers are merged: any device in the gamepad ranges can drive the same
  bindings. The profile has no per-controller selector, matching scrcpy-mask's model.
- `G-Other-N` parses for compatibility but is never emitted, because Linux has no portable
  numbering for it. The same applies to axes `Other-N`.
- Rumble, LEDs, battery and force feedback are not exposed.
- A button held across a focus change is released by `release_all`; it does not re-press
  until the user releases and presses it again. Resyncing from the kernel key state on
  refocus is possible but not needed for the first live check.
- Device access depends on the host's `/dev/input` permissions. The shell logs a warning and
  keeps running when a node cannot be opened, so a missing controller never blocks startup.

## Alternatives

- **gilrs** — adds a `libudev` system dependency; rejected for a compositor that otherwise
  does not need udev.
- **SDL gamepad API** — pulls a much larger dependency and an event-loop model that does not
  fit the shell.
- **UHID or an in-guest injector** — the guest already receives touches through Wayland; a
  second input device would duplicate the path and, as ADR-0026 measured, Android's pointer
  controller does not follow a hotplugged device.
- **Calloop fd sources instead of threads** — would avoid the channel, but needs one
  registration per device plus removal on unplug and makes blocking `fetch_events` awkward.
  Threads keep device I/O out of the render loop with less lifecycle code; revisit if the
  reader count grows.
