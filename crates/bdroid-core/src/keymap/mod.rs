// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard/mouse to touch keymaps shared by the CLI, daemon and shell.
//!
//! The profile format is scrcpy-mask's JSON, unchanged. Bindings use Linux
//! evdev key codes; the shell converts XKB keycodes (evdev + 8) before matching.

pub mod binding;
pub mod profile;

pub use binding::{InputBinding, InputId, is_gamepad_axis, key_code, parse_input};
pub use profile::{
    ButtonDirectionBinding, CancelCastMapping, DirectionBinding, DirectionPadMapping, FireMapping,
    FpsDualStrategy, FpsInteraction, FpsMapping, FpsPointer, FpsTouchMode,
    JoyStickDirectionBinding, KEYMAP_VERSION, KeymapDiagnostic, KeymapProfile, MAX_KEYMAP_BYTES,
    MAX_MAPPINGS, Mapping, MouseCastReleaseMode, MouseCastSpellMapping, MultipleTapItem,
    MultipleTapMapping, ObservationMapping, PadCastReleaseMode, PadCastSpellMapping, Position,
    RepeatTapMapping, Size, SwipeMapping, TapMapping,
};
