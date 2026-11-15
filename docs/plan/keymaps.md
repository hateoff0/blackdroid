# Keymaps: keyboard and mouse as guest touches

Status: implemented in `bdroid-core`, `bdroid-shell` and `bdroid-cli`; S5 passed live on
2026-11-15 (a bound key opened Android's notification shade), and FPS mouse-look passed live
the same day (relative motion scrolled Android Settings). Evidence is tracked in
[`../status.md`](../status.md). Decisions: ADR-0004 (shell), ADR-0006 (input path),
ADR-0017 (profile format), ADR-0025 (relative pointer patch).

## Goal

A user sitting at the host runs an Android game in the instance window and plays it with a
keyboard and mouse. The shell turns bound host inputs into `wl_touch` events for the guest;
the guest sees ordinary multi-touch, not a special input device. Nothing runs inside the
guest and no ADB input path is involved.

The controllers and the on-disk profile come from
[scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask), not from a new schema. XtMapper is a
guest-side Android remapper; its profile is line-based and tied to an in-Android service, so
it is only a behavioural reference for direction pads.

## Profile location

- `~/.config/bdroid/keymaps/<instance>.json`, one file per instance.
- The daemon resolves the profile next to the user config and passes it as
  `bdroid-shell --keymap <path>` when the file exists. A missing file means "no keymap".
- The daemon parses the profile before spawning the shell, so a broken profile fails
  `session start` with a `Precondition` error instead of a dead window.
- `display.mode=direct` never starts the shell, so keymaps apply to `shell` mode only.

## Format

The file is scrcpy-mask's `MappingConfig` JSON, unchanged:

```json
{
  "version": "0.0.1",
  "original_size": { "width": 2560, "height": 1440 },
  "pin_order": null,
  "mappings": [
    {
      "type": "SingleTap",
      "id": "jump",
      "position": { "x": 2200, "y": 1200 },
      "pointer_id": 0,
      "duration": 50,
      "bind": ["Space"]
    }
  ]
}
```

- `version` is scrcpy-mask's free-form app version, not a schema number. The parser accepts
  any non-empty string; the shape is checked structurally.
- Positions are absolute pixels in `original_size` and are scaled to the fixed guest output.
- `bind` is an array of scrcpy-mask input names (`KeyW`, `ControlLeft`, `M-Left`, `ScrollUp`,
  `G-South`). Several elements are a chord: every input must be held. An empty array is a
  placeholder and never triggers. `KeyW+ShiftLeft` inside one element is accepted for
  hand-written files.
- `recenter` is an optional bdroid extension on `Fps` (default `true`). With `false` the look
  touch clamps at a bound instead of lifting and re-downing; use it for games that read the
  re-down as a double tap. scrcpy-mask ignores unknown fields.
- Names map to Linux evdev codes in `bdroid-core`; the shell receives XKB keycodes (evdev +
  8) and subtracts the offset.
- Limits enforced at the door: 1 MiB, 512 mappings, `original_size` 1..=16384 per axis.

Supported `type`s in v1:

| Type | Behaviour |
|---|---|
| `SingleTap` | Down at `position`, Up after `duration` ms. The release does not shorten it (scrcpy-mask's non-`sync` behaviour). |
| `RepeatTap` | While held, a `duration`-long tap every `interval` ms; the first tap fires after one interval. Releasing lifts a tap that is still down. |
| `MultipleTap` | One sequence of down/up items; each item waits `wait`, holds `duration`. |
| `Swipe` | Down at the first point, linear interpolation through `positions` over `duration` per segment, then Up. |
| `DirectionPad` | Holds a touch at `position`; the initial swipe to the direction offset takes `initial_duration`; eight directions via two axes; opposite directions cancel back to the centre without lifting; Up only when all four keys are released. `up_boost_key` scales upward movement by `up_boost_scale`. |
| `Fire` | Holds a touch at `position` while the binding is held. |
| `Observation` | Holds a touch at `position` and moves it with the host pointer, scaled by `sensitivity_x/y`, clamped to `max_radius` when non-zero. |
| `Fps` | Toggle: locks and hides the host pointer, holds a touch at `position`, and turns relative `delta_x/y * sensitivity` into touch motion inside `max_offset`. `touch_mode` is `single` (lift/re-center the same slot) or `dual` (hand look to `another_pointer_id` before lifting, with `overlap` or `delay`). Escape, focus loss or the toggle lifts the touch(es) and releases the pointer. |

Deferred and kept verbatim as `Unsupported` (the rest of the profile still works):
`MouseCastSpell`, `PadCastSpell`, `CancelCast`, `RawInput`, `Script`.
`Fps` dual-touch mode and open/close `interaction` taps parse but are reported; the engine
uses single-touch recentering. `DirectionBinding::JoyStick` parses but is reported because
the shell has no gamepad input path. Randomization, script hooks and `sync` are ignored by v1
and are not rewritten.

## Input path

1. Winit delivers a key or pointer button to the shell.
2. F11 is reserved: it toggles host fullscreen and never reaches the guest.
3. If the input is in any mapping's binding set, the shell updates the keymap engine and does
   not forward it to the guest keyboard/pointer. Chord members are captured too.
4. While FPS mode holds the pointer, unbound mouse buttons and scroll are swallowed by the
   shell: sending them to Android switches the guest from touch look to mouse input and
   stalls the camera. Map fire/ADS with `Fire` or `SingleTap` if the game has a touch button.
5. Otherwise the event follows the normal seat path.
5. The engine emits `Down`/`Motion`/`Up` commands in guest coordinates; the shell applies
   them to `wl_touch` with a serial and the frame timestamp.
6. Timed controllers are advanced once per frame by `Keymap::tick`; immediate edges are
   flushed at the end of the input event.

Focus loss calls `release_all`: pending timers are dropped, pressed state is cleared, and
every touch that is still down receives an `Up`. The guest cannot see a stuck finger.

Touch slots are the profile's `pointer_id` (clamped to `u32`). A slot is reference-counted
so a broken profile that reuses a `pointer_id` cannot send two consecutive `Down`s without an
intervening `Up`.

Scaling uses the fixed guest output, not the host window: `stretch`, `fit` and `native` all
inject into the same 1280×720 (or instance-configured) guest surface. `fit` letterbox bars
are host-only and cannot produce off-screen touches.

## FPS mouse-look

Winit delivers `DeviceEvent::MouseMotion` while the pointer is locked, but Smithay 0.7.0's
winit backend dropped it. The workspace pins a scoped fork that forwards the delta as
`WinitEvent::PointerMotionRelative` (ADR-0025). On an `Fps` toggle the shell calls
`set_cursor_grab(Locked)`, hides the cursor and starts the look touch; Escape, focus loss or
the same binding toggles it off, lifts the touch and restores the cursor.

The touch moves by `delta * sensitivity` within the physical margin (25 px) or the mapping's
`max_offset` when non-zero. Crossing a bound sends `Move` to the edge, `Up`, `Down` at the
mapping position, and continues with the remaining delta (up to four recenters per event).
This keeps camera rotation continuous at screen edges.

`touch_mode: single` is the compatible default: on a bound it sends Move, Up, Down at the
mapping position and continues. `touch_mode: dual` uses a second `another_pointer_id`: it
puts the second touch down at the mapping position before lifting the first, then continues
on it. `overlap` lifts the old touch immediately; `delay` keeps it for `interval` ms and
defers the remaining delta. Dual is opt-in: some games treat a second finger as fire/aim, and
the live check froze the camera on the handoff, so `single` stays the default.

Winit events are read through a calloop source, so a click or relative delta does not wait
for the render pass. Relative deltas are accumulated and applied as one touch motion per
frame (the guest's display rate); this keeps latency at one frame without the jitter of a
burst of sub-frame touch events. The vertical touch range is only the screen height, so a
fast vertical flick reaches the margin and recenters more often than horizontal motion; dual
touch removes the Up/Down gap, and a UHID relative mouse would remove the bound entirely.

## CLI

| Command | Effect |
|---|---|
| `bdroid keymap path <name>` | Print `~/.config/bdroid/keymaps/<name>.json`. |
| `bdroid keymap show <name>` | Print the normalized profile as JSON. |
| `bdroid keymap validate <name>` | Parse the profile, print warnings for deferred/broken mappings; non-zero only on parse errors. |
| `bdroid keymap init <name> [--width N] [--height N] [--force]` | Write an empty profile atomically if none exists. |

`--json` is honoured by `path`, `validate` and `init`. Instance names are validated with
`InstanceName`, so a name cannot escape the keymap directory.

## Checks

- `crates/bdroid-core/src/keymap/binding.rs`: key names, chords, mouse/gamepad names, evdev
  codes.
- `crates/bdroid-core/src/keymap/profile.rs`: a realistic scrcpy-mask profile with all v1
  types plus deferred ones, round-trip, diagnostics, zero size, unknown key, size limit.
- `crates/bdroid-shell/src/shell/keymap/tests.rs`: tap duration, chords, swipe interpolation,
  direction-pad initial swipe/cancel/lift, repeat timing, multiple taps, observation clamp,
  FPS toggle/recenter, focus loss, scaling, interception set.
- `crates/bdroidd/src/shell/tests.rs`: an existing profile reaches the shell; a broken one is
  rejected before the spawn.

## Compared with scrcpy-mask and XtMapper

| | blackdroid | scrcpy-mask | XtMapper |
|---|---|---|---|
| Where it runs | host, inside the per-instance compositor | host client that streams the phone | inside Android |
| Input path | host seat → `wl_touch`; no ADB control plane | scrcpy control messages over ADB | in-guest service via Shizuku/ADB |
| Video path | none (guest output is rendered locally) | encode/decode plus USB/Wi-Fi transport | none |
| Profile | scrcpy-mask JSON, one per instance | scrcpy-mask JSON, one per device | line format, per package |
| Controllers | 8 (taps, swipe, dpad, fire, observation, FPS) | full set incl. cast-spell, raw input, scripts | dpads, keys, swipes, shift keys, mouse |
| Extras | fixed-output scaling, multi-instance, focus/lock lifecycle | streaming, macros, HTTP/WS API, randomization | autonomy, per-app profiles, trackpad |

blackdroid wins where the guest already runs on the host: there is no video transport and no
ADB input channel, keymaps are per instance and scale with the fixed guest output, and the
same process owns focus, F11, pointer lock and touch release. The profile vocabulary is
scrcpy-mask's, so existing layouts import directly.

scrcpy-mask remains the deeper mapper: cast-spell controllers, raw input, script hooks,
randomization, dual-touch FPS and the HTTP/WebSocket API are not ported. XtMapper remains the
better fit for a phone or an Android-x86 box without a host process; its in-guest model is
not blackdroid's architecture.

Latency and precision: blackdroid reads host input through a calloop source and applies one
touch motion per guest frame, so a click or look delta does not wait for encode/decode,
network or ADB. Relative deltas are raw (unaccelerated) from the compositor. The remaining
precision limits are the touch path itself: a finite screen rectangle for look, single-touch
recentering at the edges, and games whose own touch controls add acceleration or deadzones.
scrcpy-mask's dual-touch/raw-input modes are more capable for FPS until blackdroid grows a
UHID relative-mouse path.

## Next input work (before the desktop UI)

1. **UHID relative mouse (product).** The spike passed: a host-created virtual mouse is
   visible to Android at container boot (`bdroid-relative-mouse`, `REL_X/Y` in `getevent`)
   and is ignored by the host compositor through `LIBINPUT_IGNORE_DEVICE=1`. Productize it:
   rootd creates one UHID device per instance before `lxc-start`, a mount hook puts the event
   node into the container's `/dev/input`, setup installs the udev ignore rule, and the shell
   sends relative deltas/buttons through a rootd broker (or an fd) in a `pointer: mouse`
   mode. Needs an ADR (device ownership, broker interface, `unsafe`/crate policy) and a
   security review. This is the only path to true FPS camera precision; dual-touch remains
   the fallback for touch-only games.

## Open

- `Fps` depends on the scoped Smithay fork (ADR-0025). Drop the patch when a Smithay release
  forwards `DeviceEvent::MouseMotion`; until then the fork must stay readable to builders.
- FPS open/close interaction taps are parsed but not implemented. Single and dual touch modes
  are implemented; dual is opt-in per profile.
- Gamepad bindings (`G-*`) parse but the shell has no gamepad seat/device path.
- Randomization, script hooks and the HTTP/WebSocket API are scrcpy-mask features not ported.
- S5 used SystemUI's notification shade; a real game with visible touch feedback remains the
  recommended acceptance check for controller tuning.
