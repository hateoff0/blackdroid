# Keymaps: keyboard and mouse as guest touches

Status: implemented in `bdroid-core`, `bdroid-shell` and `bdroid-cli`; S5 passed live on
2026-11-15 (a bound key opened Android's notification shade), and FPS mouse-look passed live
the same day (relative motion scrolled Android Settings). Gamepad buttons and `JoyStick` are
implemented through evdev and unit-tested; a real controller is the live gate (ADR-0027).
Per-app profiles are implemented and unit-tested; a live package switch is the gate
(ADR-0028). Mouse-as-touch is implemented and unit-tested; a live touch-only app is the gate
(ADR-0029). Cast spells (`MouseCastSpell`, `PadCastSpell`, `CancelCast`) are implemented,
unit-tested and passed the live directional-ability check on 2026-11-23 (ADR-0030).
Evidence is tracked in
[`../status.md`](../status.md). Decisions: ADR-0004 (shell), ADR-0006 (input path), ADR-0017
(profile format), ADR-0025 (relative pointer patch), ADR-0028 (per-app profiles), ADR-0029
(mouse-as-touch), ADR-0030 (cast spells).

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

- `~/.config/bdroid/keymaps/<instance>.json`, the fallback profile for the instance.
- `~/.config/bdroid/keymaps/<instance>/<package>.json`, an optional profile for one Android
  app. It overrides the fallback only while that package is in the foreground; a package
  without a file uses the fallback.
- The daemon resolves the profiles next to the user config and passes
  `bdroid-shell --keymap <fallback> --profiles <dir> --foreground <marker>`. The fallback
  argument is present only when the file exists; the profile directory and marker are always
  passed, so a per-app directory created after the session starts is picked up without a
  restart. A missing fallback file means the instance starts without a keymap.
- The daemon parses the fallback before spawning the shell, so a broken fallback fails
  `session start` with a `Precondition` error instead of a dead window. A broken per-app
  profile does not block startup; selecting it logs a warning and keeps the current profile.
- `display.mode=direct` never starts the shell and `display.mode=headless` starts it without
  host input, so keymaps apply to `shell` mode only.

## Per-app selection

The shell has no ADB connection, so the daemon polls the guest while the shell and ADB are
running: `dumpsys activity activities` every 2 s, then `dumpsys window` if no resumed
activity line matches. The parser prefers `topResumedActivity=` over `mResumedActivity:`,
`mFocusedApp=` and `mCurrentFocus=`, because a notification shade can hold focus while the
game is still resumed. The package is validated as a Java package name and written atomically
to `$XDG_RUNTIME_DIR/bdroid-shells/<instance>.foreground`; an empty or missing file means
"use the fallback". Two consecutive ADB errors clear the marker so one transient failure does
not drop a game profile. The monitor starts with the shell plus ADB and stops with either.

The shell polls the marker and the profile directory every 500 ms. A foreground change, a new
profile file or a profile edit reloads once; a parse error keeps the old profile. If the
selected profile disappears and no fallback exists, the keymap unloads and lifts every touch.
A profile with `pointer: "mouse"` connects to the existing relative-pointer socket lazily; the
daemon scans the per-app directory when the container starts, so a profile present at that
point has the helper already running. A mouse profile created later needs an instance restart
for the helper.

## Reload

The shell polls the selected profile's mtime and size every 500 ms and swaps the keymap when
either changes, so FPS and controller tuning does not need a restart. A parse error, or a
profile that asks for `pointer: "mouse"` while the shell has no `--pointer-socket`, logs a
warning and keeps the old profile; a half-written file cannot break input. A successful
reload lifts every touch from the old profile, clears accumulated motion and leaves FPS mode,
so the next FPS toggle starts from the new mapping.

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
  hand-written files. Gamepad buttons and `JoyStick` axes are read from the host's evdev
  devices; see [Gamepad](#gamepad).
- `recenter` is an optional bdroid extension on `Fps` (default `true`). With `false` the look
  touch clamps at a bound instead of lifting and re-downing; use it for games that read the
  re-down as a double tap. scrcpy-mask ignores unknown fields.
- `pointer` is an optional bdroid extension on `Fps` (default `"touch"`). `"mouse"` sends
  relative deltas to the guest's native pointer FIFO for apps that request pointer capture;
  it requires the per-instance `bdroid-pointer` helper. See ADR-0026.
- `mouse_as_touch` is an optional top-level bdroid extension (default `false`). `true` turns
  the host mouse into one absolute touch instead of forwarding a pointer; see
  [Mouse as touch](#mouse-as-touch) and ADR-0029.
- `sync` on `SingleTap` is scrcpy-mask's hold mode: `true` sends Down on press and Up on
  release, and `duration` is ignored. The default `false` keeps the timed tap.
- `preserve_fps_control` (default `true`) and `follow_fps_motion` (default `false`) on `Fire`
  are scrcpy-mask fields. The defaults keep the current behavior: the look touch survives and
  the fire touch stays fixed.
- `acceleration` and `knee` are optional bdroid extensions on `Fps` for the touch path.
  `acceleration` (default `0`, off) is the maximum extra factor past `knee`; `knee`
  (default `1200` guest px/s) is where the boost starts. `pointer: mouse` stays linear.
  The curve is per mapping, so a profile can mix raw and accelerated look.
- Names map to Linux evdev codes in `bdroid-core`; the shell receives XKB keycodes (evdev +
  8) and subtracts the offset.
- Limits enforced at the door: 1 MiB, 512 mappings, `original_size` 1..=16384 per axis.

Supported `type`s in v1:

| Type | Behaviour |
|---|---|
| `SingleTap` | Down at `position`, Up after `duration` ms; the release does not shorten it. With `sync: true`, Down on press and Up on release, and `duration` is ignored. |
| `RepeatTap` | While held, a `duration`-long tap every `interval` ms; the first tap fires after one interval. Releasing lifts a tap that is still down. |
| `MultipleTap` | One sequence of down/up items; each item waits `wait`, holds `duration`. |
| `Swipe` | Down at the first point, linear interpolation through `positions` over `duration` per segment, then Up. |
| `DirectionPad` | Holds a touch at `position`; the initial swipe to the direction offset takes `initial_duration`; eight directions via two axes; opposite directions cancel back to the centre without lifting; Up only when all four keys are released. `bind` is either four buttons or `JoyStick` with two gamepad axes; stick deflection scales the offset. `up_boost_key` scales upward movement by `up_boost_scale`. |
| `MouseCastSpell` | Holds a touch at `position` while the binding is held (or until the initial swipe for `OnPress`). The cursor offset from `center`, scaled by `horizontal_scale_factor`/`vertical_scale_factor`, maps to a swipe of up to `drag_radius` inside `cast_radius`; `initial_duration` is the opening swipe. `release_mode` is `OnPress`, `OnRelease` or `OnSecondPress`; `cast_no_direction` keeps the touch at `position`. The pointer is captured for `OnRelease`/`OnSecondPress` unless FPS look owns it. |
| `PadCastSpell` | Holds a touch at `position` and moves it by up to `drag_radius` from `pad_bind` (four buttons or `JoyStick`). `release_mode` is `OnRelease` or `OnSecondPress`; `block_direction_pad` lifts direction pads when the cast starts and keeps them off until it ends. |
| `CancelCast` | While a cast is active, swipes to `position` in 50 ms, nudges `+5 px` ten times over the next 50 ms, then lifts. Does nothing without an active cast. |
| `Fire` | Holds a touch at `position` while the binding is held. `preserve_fps_control` (default `true`) keeps the FPS look touch; `false` lifts it while firing and restores it afterwards. `follow_fps_motion` (default `false`) moves the fire touch with the look delta, scaled by `sensitivity_x/y`. |
| `Observation` | Holds a touch at `position` and moves it with the host pointer, scaled by `sensitivity_x/y`, clamped to `max_radius` when non-zero. |
| `Fps` | Toggle: locks and hides the host pointer. `pointer: touch` (default) holds a touch at `position` and turns relative `delta_x/y * sensitivity` into touch motion inside `max_offset`, optionally boosted by `acceleration`/`knee`; `pointer: mouse` sends the deltas to the guest's native pointer FIFO for apps that request pointer capture and stays linear. `touch_mode` is `single` (lift/re-center the same slot; `interval` delays the re-down) or `dual` (hand look to `another_pointer_id` before lifting, with `overlap` or `delay`). `interaction` taps `close_position` on toggle-on and `open_position` on toggle-off, using its own `pointer_id`. One frame is capped to one recenter. Escape, focus loss or the toggle lifts the touch(es) and releases the pointer. |

Deferred and kept verbatim as `Unsupported` (the rest of the profile still works):
`RawInput`, `Script`.
`Fps` open/close `interaction` taps are implemented: toggle-on taps `close_position` when
set, toggle-off taps `open_position`. Escape and focus loss never tap. Dual-touch mode is
implemented and opt-in per mapping. `DirectionBinding::JoyStick` reads gamepad axes and
moves the same direction pad; see [Gamepad](#gamepad). Randomization and script hooks are
ignored by v1 and are not rewritten.

## Input path

1. Winit delivers a key or pointer button to the shell.
2. F11 is reserved: it toggles host fullscreen and never reaches the guest.
3. If the input is in any mapping's binding set, the shell updates the keymap engine and does
   not forward it to the guest keyboard/pointer. Chord members are captured too.
4. While FPS look or a captured cast holds the pointer, unbound mouse buttons and scroll are
   swallowed by the shell: sending them to Android switches the guest from touch look to
   mouse input and stalls the camera. Map fire/ADS with `Fire` or `SingleTap` if the game has
   a touch button.
5. Otherwise the event follows the normal seat path.
6. The engine emits `Down`/`Motion`/`Up` commands in guest coordinates; the shell applies
   them to `wl_touch` with a serial and the frame timestamp.
7. Timed controllers are advanced once per frame by `Keymap::tick`; immediate edges are
   flushed at the end of the input event.
8. Gamepads bypass winit: reader threads send normalized edges over a channel, and the shell
   feeds them to the same engine once per frame. Edges are dropped while the host window is
   unfocused.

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
mapping position, and continues with the remaining delta. A per-frame delta cap and a
one-recenter limit keep a stalled frame from lifting the touch several times; the remaining
delta is clamped at the edge. This keeps camera rotation continuous at screen edges without
turning a lag spike into a burst of taps.

`touch_mode: single` is the compatible default: on a bound it sends Move, Up, Down at the
mapping position and continues. `interval` delays the Down after the Up; deltas that arrive
during the pause are accumulated and applied once the touch is down again. `interval: 0`
keeps the immediate re-down. `touch_mode: dual` uses a second `another_pointer_id`: it
puts the second touch down at the mapping position before lifting the first, then continues
on it. `overlap` lifts the old touch immediately; `delay` keeps it for `interval` ms and
defers the remaining delta. Dual is opt-in: some games treat a second finger as fire/aim, and
the live check froze the camera on the handoff, so `single` stays the default.

`interaction` is an optional tap pair on the FPS toggle. Toggle-on taps `close_position`
when it is set, then starts the look touch; toggle-off lifts the look touch, then taps
`open_position`. The taps use `interaction.pointer_id`, which must differ from the FPS touch
slots. Escape and focus loss lift the look touch but never tap, so leaving the window cannot
press an unrelated control.

`Fire` keeps the look touch by default. With `preserve_fps_control: false` it lifts the look
touch (including a pending dual or interval touch) while the fire binding is held and ignores
look motion, so the fire touch can take over the drag. Releasing the last such fire restores
the look touch at its mapping position. If several suspending fires overlap, only the last
release restores it. Escape and focus loss still lift everything; a later fire release does
not resurrect an FPS mode that is already gone. `follow_fps_motion: true` moves the fire touch
by `delta * sensitivity` while the look continues, for games that track the aim point during
fire. Both flags work with `pointer: touch` and `pointer: mouse`; the fire touch is clamped to
the guest surface.

### Touch tuning

`acceleration` is opt-in per `Fps` mapping and only affects `pointer: touch`:

```text
speed  = hypot(dx * sensitivity_x, dy * sensitivity_y) / dt
factor = 1 + acceleration * clamp((speed - knee) / knee, 0, 1)
delta  = (dx * sensitivity_x, dy * sensitivity_y) * factor
```

`dt` is the frame interval clamped to 1..50 ms, so the same gesture feels the same at
different guest refresh rates. The default `acceleration: 0` keeps the old linear path.
`knee` is in guest pixels per second; a lower value starts the boost earlier. The factor is
capped at `1 + acceleration`, so the curve cannot run away. Tune in small steps; `0.5`/`800`
is a reasonable first try for a touch-only game.

Other touch knobs, in the order they usually matter:

- `sensitivity_x/y` — base speed. Negative Y inverts the axis.
- `max_offset_x/y` — smaller working rectangle means a shorter recenter jump but more
  frequent recenters; `0` uses the whole screen minus the 25 px margin.
- `recenter: false` — clamp at the edge instead of lifting and re-downing; use it when a
  game reads the re-down as a double tap.
- `touch_mode: dual` — avoids the Up/Down gap at the edge, but some games treat the second
  pointer as a control; `single` remains the default.

The cap is invisible at normal frame deltas. It applies to `pointer: touch` only.

### Relative pointer (`pointer: mouse`)

`pointer: mouse` is opt-in per `Fps` mapping. `bdroid-rootd` starts one `bdroid-pointer`
helper per instance when the keymap asks for it; the shell connects to
`/run/bdroid/pointer/<instance>.sock`. On the first report the helper opens the guest's
`/proc/<init>/root/dev/input/wl_pointer_events` FIFO and writes `ABS_X/Y` at the guest
centre, `REL_X/Y` for the frame delta, and `EV_KEY` button changes. The app must call
`requestPointerCapture()` and read `AXIS_RELATIVE_X/Y`; Android reports those events with
`SOURCE_MOUSE_RELATIVE`. Touch-only games are unaffected and keep `pointer: touch`.

The native test app proved exact delivery (`200/0 → 0/200 → -200/0 → 0/-200`,
`source=0x20004`) and a physical host mouse produced the same motion and clicks. A real
pointer-capture game passed the live check on 2026-11-23. The helper is a privileged FIFO
writer;
its five-byte datagram protocol and socket ownership need a security review.

Winit events are read through a calloop source, so a click or relative delta does not wait
for the render pass. Relative deltas are accumulated and applied as one touch motion per
frame (the guest's display rate); this keeps latency at one frame without the jitter of a
burst of sub-frame touch events. The vertical touch range is only the screen height, so a
fast vertical flick reaches the margin and recenters more often than horizontal motion; dual
touch removes the Up/Down gap, and `pointer: mouse` (ADR-0026) removes the bound entirely
for apps that request pointer capture.

## Gamepad

A profile that contains a `G-*` binding or a `JoyStick` direction pad starts the gamepad
source. The shell scans `/dev/input/event*` every two seconds, opens devices that report
gamepad buttons, and never grabs them: the host keeps receiving every event. Hotplug works
without a restart, and multiple controllers drive the same bindings. A keyboard-only profile
never opens `/dev/input`; a hot reload that adds a gamepad binding starts the source
(ADR-0027).

Buttons use scrcpy-mask's names: `South`, `East`, `North`, `West`, `C`, `Z`,
`LeftTrigger`, `LeftTrigger2`, `RightTrigger`, `RightTrigger2`, `Select`, `Start`, `Mode`,
`LeftThumb`, `RightThumb`, `DPadUp`, `DPadDown`, `DPadLeft`, `DPadRight`. Bind them as
`G-South`, `G-DPadUp`, and so on. A hat axis (`ABS_HAT0X/Y`) is translated into d-pad
edges, so controllers that report a hat work without a special mapping.

`JoyStick` takes two axis names: `LeftStickX/Y`, `LeftZ`, `RightStickX/Y` or `RightZ`.
Sticks and triggers are normalized to `-1..=1` from the device's `absinfo`, with the middle
at zero; a released trigger is `-1`. A `0.15` deadzone removes drift, deflection scales the
direction-pad offset, and the source Y is negated because the device is up-positive while
touch coordinates are down-positive. `G-Other-N` and `Other-N` parse for compatibility but
are not emitted: Linux has no portable numbering for them.

Gamepad edges are ignored while the host window is unfocused. Focus loss already lifts every
touch, so a controller cannot leave a finger down in the background.

## Mouse as touch

`"mouse_as_touch": true` is a top-level bdroid extension (ADR-0029). It turns the host mouse
into one absolute finger: the cursor position is the touch position, the left button sends
`Down`/`Up`, and dragging sends touch motion. The guest receives no pointer motion, buttons or
scroll while the mode is active, so Android does not show a mouse cursor next to the touch.
Other buttons and the wheel do nothing.

The engine reserves the first free touch slot in `0..=9` that no mapping uses; a profile that
already owns every slot gets a `validate` warning and the mode stays off. Motion before the
first press emits nothing. Escape lifts an active drag; when no drag is active, Escape reaches
the guest normally. Focus loss, a reload and an unload lift the touch through `release_all`.
FPS look wins while it is active; mouse-as-touch handles the mouse otherwise. The host cursor
stays visible as the indicator, and leaving the guest rectangle stops motion but keeps the
touch down until release, Escape or focus loss.

## CLI

| Command | Effect |
|---|---|
| `bdroid keymap path <name> [--package P]` | Print the fallback path, or `keymaps/<name>/<P>.json`. |
| `bdroid keymap show <name> [--package P]` | Print the normalized profile as JSON. |
| `bdroid keymap validate <name> [--package P]` | Parse the profile, print warnings for deferred/broken mappings; non-zero only on parse errors. |
| `bdroid keymap init <name> [--package P] [--width N] [--height N] [--force]` | Write an empty profile atomically if none exists. |

`--json` is honoured by `path`, `validate` and `init`. Instance names are validated with
`InstanceName` and packages with `valid_package`, so neither can escape the keymap directory.

## Checks

- `crates/bdroid-core/src/keymap/binding.rs`: key names, chords, mouse/gamepad names, evdev
  codes.
- `crates/bdroid-core/src/keymap/profile.rs`: a realistic scrcpy-mask profile with all v1
  types plus deferred ones, round-trip, case-insensitive type names, `SingleTap.sync`, Fire
  FPS flags and defaults, FPS defaults and single interval, interaction conflicts and bounds,
  diagnostics, zero size, unknown key, size limit, mouse-as-touch opt-in/round-trip, slot
  choice around existing mappings and the all-slots-taken diagnostic.
- `crates/bdroid-shell/src/shell/keymap/tests.rs`: tap duration and sync hold, chords, swipe
  interpolation, direction-pad initial swipe/cancel/lift, repeat timing, multiple taps,
  observation clamp, FPS toggle/recenter, single interval, interaction taps, dual handoff,
  fire/FPS suspension and follow motion, acceleration/cap math, mouse mode emits no touch,
  mouse-as-touch press/drag/release, slot avoidance, `release_all` reset, plain profile,
  focus loss, scaling, interception set.
- `crates/bdroid-shell/src/shell/reload.rs`: foreground selection and fallback, invalid and
  missing marker, a new profile file without a foreground change, unload without a fallback,
  mtime/size polling, one reload per change, 500 ms throttle.
- `crates/bdroid-shell/src/shell/gamepad.rs`: gamepad button ranges, button and axis names,
  stick/trigger normalization, hat press/release edges, unknown-key filtering.
- `cargo test -p bdroid-shell virtual_gamepad_edges_reach_the_source -- --ignored`: a uinput
  gamepad drives the real monitor and reader path; needs `/dev/uinput` and an input ACL.
- `crates/bdroid-shell/src/shell/keymap/tests.rs`: `G-South` interception, `JoyStick`
  deadzone, analog offset scaling and Y sign.
- `crates/bdroid-shell/src/shell/pointer.rs`: five-byte datagram, button mask, release.
- `crates/bdroid-pointer`: kernel `input_event` layout, button transitions, display size.
- `crates/bdroidd/src/shell/tests.rs`: an existing profile reaches the shell; a broken one is
  rejected before the spawn; per-app profiles and the foreground marker reach the shell; a
  per-app directory without a fallback still starts; a broken per-app profile does not block.
- `crates/bdroidd/src/foreground.rs`: resumed/focused activity parsing, resumed-over-focused,
  null/malformed focus, system packages.
- `crates/bdroid-core/src/config.rs`: package-name validation and the profile path.

## Compared with scrcpy-mask and XtMapper

| | blackdroid | scrcpy-mask | XtMapper |
|---|---|---|---|
| Where it runs | host, inside the per-instance compositor | host client that streams the phone | inside Android |
| Input path | host seat → `wl_touch`; no ADB control plane | scrcpy control messages over ADB | in-guest service via Shizuku/ADB |
| Video path | none (guest output is rendered locally) | encode/decode plus USB/Wi-Fi transport | none |
| Profile | scrcpy-mask JSON; fallback per instance plus optional per-app files | scrcpy-mask JSON, one per device | line format, per package |
| Controllers | 11 (taps, swipe, dpad, cast spells, fire, observation, FPS) | full set incl. raw input, scripts | dpads, keys, swipes, shift keys, mouse |
| Extras | fixed-output scaling, multi-instance, per-app profiles, mouse-as-touch, focus/lock lifecycle | streaming, macros, HTTP/WS API, randomization | autonomy, per-app profiles, trackpad |

blackdroid wins where the guest already runs on the host: there is no video transport and no
ADB input channel, keymaps are per instance and scale with the fixed guest output, and the
same process owns focus, F11, pointer lock and touch release. The profile vocabulary is
scrcpy-mask's, so existing layouts import directly.

scrcpy-mask remains the deeper mapper: raw input, script hooks, cast randomization and the
HTTP/WebSocket API are not ported. XtMapper remains the
better fit for a phone or an Android-x86 box without a host process; its in-guest model is
not blackdroid's architecture.

Latency and precision: blackdroid reads host input through a calloop source and applies one
touch motion per guest frame, so a click or look delta does not wait for encode/decode,
network or ADB. Relative deltas are raw (unaccelerated) from the compositor. The remaining
precision limits are the touch path itself: a finite screen rectangle for look, one
lift/re-down per stalled frame, and games whose own touch controls add acceleration or
deadzones. `acceleration`/`knee` tune the synthetic touch; `pointer: mouse` (ADR-0026)
removes the touch rectangle for apps that request pointer capture.

## Next input work

One item per commit, each with parser tests, controller tests where behaviour changes, and a
doc update. Touch stays the default; every new field keeps the current behaviour as its
default so existing profiles do not change.

| Order | Item | Source | Acceptance | Status |
|---|---|---|---|---|
| 1 | `SingleTap.sync` | scrcpy-mask `tap.rs` | `true` = Down on press, Up on release, `duration` ignored; `false` keeps the timed tap. | done |
| 2 | `Fps.touch_mode.single.interval` | scrcpy-mask cursor | Re-down after a recenter waits `interval` ms; `0` keeps today's immediate re-down. | done |
| 3 | `Fps.interaction` | scrcpy-mask `fire.rs` | Toggle-on taps `close_position` when set, toggle-off taps `open_position`; Escape and focus loss do not tap. Reject pointer-id collisions in diagnostics. | done |
| 4 | `Fire.preserve_fps_control` / `follow_fps_motion` | scrcpy-mask `fire.rs` | Defaults `true`/`false` match today. `preserve_fps_control: false` lifts the look touch while firing and restores it after; `follow_fps_motion: true` moves the fire touch with the look delta. | done |
| 5 | Keymap hot reload | bdroid | Poll the profile mtime, parse and swap on success, keep the old profile and log a warning on failure. No restart to tune FPS. | done |
| 6 | Gamepad input | scrcpy-mask `G-*`, `JoyStick` | A gamepad source feeds `InputId::Gamepad`; `JoyStick` reads axes, not four buttons. Only if gamepads are in scope. | done |
| 7 | Per-app profiles | XtMapper `Profiles.java` | Foreground package selects `<instance>/<package>.json`, with an instance-level fallback when ADB is unavailable. | done |
| 8 | Mouse-as-touch | XtMapper `TouchPointer.java` | Opt-in mode: host motion drives one absolute touch, left button is Down/Up, pointer events are not forwarded, exit and focus loss lift the touch. | done |
| 9 | Cast spells + `CancelCast` | scrcpy-mask `cast_spell.rs` | One subsystem: shared active-cast state, pointer capture outside FPS, release modes, initial swipe, drag/cast radius, cancel animation. Needs a real directional-ability game. | done |
| 10 | `RawInput` / `Script` | scrcpy-mask | Only on explicit request. Unbound keys already use the normal seat path; common automation is covered by `MultipleTap` and `Swipe`. | planned |

Not planned: randomization/jitter/arc strategies, the HTTP/WebSocket API and web UI, the
XtMapper guest-side injector, and XtMapper's line format. They either make input
non-deterministic or belong on the other side of the host/guest boundary (ADR-0006,
ADR-0017).

## Open

- `Fps` depends on the scoped Smithay fork (ADR-0025). Drop the patch when a Smithay release
  forwards `DeviceEvent::MouseMotion`; until then the fork must stay readable to builders.
- Gamepad input is implemented and unit-tested (ADR-0027); a real controller in a touch game
  with visible movement is still the live acceptance check. A virtual uinput gamepad can
  prove the plumbing before that.
- Cast spells are implemented and unit-tested (ADR-0030); a real directional ability with a
  visible aim and cancel passed the live check on 2026-11-23.
- Cast randomization, script hooks and the HTTP/WebSocket API are scrcpy-mask features not
  ported.
- S5 used SystemUI's notification shade; a real game with visible touch feedback remains the
  recommended acceptance check for controller tuning, including the `acceleration` curve.
