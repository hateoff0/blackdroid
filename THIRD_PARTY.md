# Third-party code and formats

blackdroid is GPL-3.0-or-later. This file records code and formats taken from other
projects, their licenses, and what changed.

## scrcpy-mask

- Upstream: <https://github.com/AkiChASE/scrcpy-mask>
- License: Apache-2.0
- Reference commit: `f490d8bb86ea305b9a3f6762ed050c98d7e4627a` (2026-09-21)
- Files consulted: `src/mask/mapping/{config,binding,tap,swipe,direction_pad,fire,observation}.rs`,
  `src/mask/mapping/utils.rs`.
- What we took:
  - the `MappingConfig` JSON profile shape (`version`, `original_size`, `mappings[]` tagged
    by `type`, absolute positions, `pointer_id`, binding arrays);
  - the `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire` and
    `Observation` controllers and their timing/geometry semantics;
  - the scrcpy-mask key, mouse-button and gamepad input names and their evdev mapping.
- What changed: the controllers are reimplemented in safe Rust on top of a frame-tick
  scheduler and emit `wl_touch` events through Smithay instead of scrcpy control messages
  over ADB. Randomization, script hooks, `sync`, the FPS/mouse-look path, cast-spell
  controllers and the HTTP/WebSocket API are not ported. Mapping types outside the v1 set
  are preserved as `Unsupported` and ignored by the engine.
- Where: `crates/bdroid-core/src/keymap/`, `crates/bdroid-shell/src/shell/keymap.rs`.

## XtMapper

- Upstream: <https://github.com/Xtr126/XtMapper>
- License: GPL-3.0
- Reference commit: `419a4d2`
- Used as a behavioural reference only: eight-direction direction pads, "opposite
  directions cancel to the centre without lifting", and the idea of per-application
  profiles. No Kotlin/C++ source is copied; the profile format is not reused.

## Smithay

- Upstream: <https://github.com/Smithay/smithay>
- License: MIT
- Scoped fork: <https://github.com/hateoff0/smithay>, branch `v0.7-relative`, based on tag
  `v0.7.0`, pinned rev `44318411f1239abdc9198275470d6bc6629e55ea` (`[patch.crates-io]`).
- Changes, both ours and small:
  - forward `winit::event::DeviceEvent::MouseMotion` as
    `WinitEvent::PointerMotionRelative` (ADR-0025, the relative-pointer path);
  - `WinitEventLoop::create_window`/`release_window` and `winit::init_from_window`, so one live
    event loop can destroy a toplevel and build another one later (ADR-0046).
- This is our patch, not upstream code; drop each entry once a Smithay release contains it.
  The pinned rev is public, so CI fetches it over HTTPS without a key.

## Lucide icons

- Path: `crates/bdroid-panel/src/icons.rs`
- Purpose: stroked icon outlines in the in-window sidebar strip, so the panel matches the launcher's icon set
- Upstream: https://lucide.dev (`@lucide/vue`)
- License: ISC

Change: the path data of the icons the strip uses is copied from the package's icon nodes and
scaled from the 24x24 viewbox by a subset of the SVG commands those icons use (`M`, `L`, `H`,
`V`, `C`, `Z`). No dependency on the package at runtime; an icon is added by hand when the
strip needs it.

## Rust dependencies

Crate licenses are checked by `cargo deny` (`deny.toml`) in `cargo xtask ci`. The scoped
`RUSTSEC-2026-0196` ignore for `cgmath` is documented in ADR-0004; it is a non-optional
Smithay 0.7.0 dependency.
