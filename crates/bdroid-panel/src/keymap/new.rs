// SPDX-License-Identifier: GPL-3.0-or-later
//! Defaults for controllers added from the palette. They are deliberately
//! boring: an unbound mapping that the user can place and bind immediately.

use bdroid_core::Language;
use bdroid_core::keymap::{
    ButtonDirectionBinding, CancelCastMapping, DirectionBinding, DirectionPadMapping, FireMapping,
    FpsInteraction, FpsMapping, FpsPointer, FpsTouchMode, InputBinding, Mapping,
    MouseCastReleaseMode, MouseCastSpellMapping, MultipleTapItem, MultipleTapMapping,
    ObservationMapping, PadCastReleaseMode, PadCastSpellMapping, Position, RepeatTapMapping,
    SwipeMapping, TapMapping,
};

use super::super::i18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingKind {
    SingleTap,
    RepeatTap,
    MultipleTap,
    Swipe,
    DirectionPad,
    MouseCastSpell,
    PadCastSpell,
    CancelCast,
    Fire,
    Fps,
    Observation,
}

impl MappingKind {
    pub const ALL: [Self; 11] = [
        Self::SingleTap,
        Self::RepeatTap,
        Self::MultipleTap,
        Self::Swipe,
        Self::DirectionPad,
        Self::MouseCastSpell,
        Self::PadCastSpell,
        Self::CancelCast,
        Self::Fire,
        Self::Fps,
        Self::Observation,
    ];

    pub fn label(self, language: Language) -> &'static str {
        i18n::t(
            language,
            match self {
                Self::SingleTap => "editor.kind.single_tap",
                Self::RepeatTap => "editor.kind.repeat_tap",
                Self::MultipleTap => "editor.kind.multiple_tap",
                Self::Swipe => "editor.kind.swipe",
                Self::DirectionPad => "editor.kind.direction_pad",
                Self::MouseCastSpell => "editor.kind.mouse_cast",
                Self::PadCastSpell => "editor.kind.pad_cast",
                Self::CancelCast => "editor.kind.cancel_cast",
                Self::Fire => "editor.kind.fire",
                Self::Fps => "editor.kind.fps",
                Self::Observation => "editor.kind.observation",
            },
        )
    }

    /// New mappings get a readable, unique id prefix.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::SingleTap => "tap",
            Self::RepeatTap => "repeat",
            Self::MultipleTap => "multi",
            Self::Swipe => "swipe",
            Self::DirectionPad => "dpad",
            Self::MouseCastSpell => "cast",
            Self::PadCastSpell => "padcast",
            Self::CancelCast => "cancel",
            Self::Fire => "fire",
            Self::Fps => "fps",
            Self::Observation => "look",
        }
    }

    /// Build a mapping with an empty binding at `position`.
    pub fn create(self, position: Position, pointer_id: u64) -> Mapping {
        match self {
            Self::SingleTap => Mapping::SingleTap(TapMapping {
                id: String::new(),
                pointer_id,
                position,
                duration: 0,
                sync: false,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::RepeatTap => Mapping::RepeatTap(RepeatTapMapping {
                id: String::new(),
                pointer_id,
                position,
                duration: 0,
                interval: 100,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::MultipleTap => Mapping::MultipleTap(MultipleTapMapping {
                id: String::new(),
                pointer_id,
                items: vec![MultipleTapItem {
                    position,
                    duration: 0,
                    wait: 0,
                    extra: serde_json::Map::new(),
                }],
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::Swipe => Mapping::Swipe(SwipeMapping {
                id: String::new(),
                pointer_id,
                positions: vec![
                    position,
                    Position {
                        x: position.x + 100,
                        y: position.y,
                    },
                ],
                duration: 200,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::DirectionPad => Mapping::DirectionPad(DirectionPadMapping {
                id: String::new(),
                pointer_id,
                position,
                initial_duration: 0,
                max_offset_x: 120.0,
                max_offset_y: 120.0,
                up_boost_key: None,
                up_boost_scale: 1.4,
                bind: DirectionBinding::Button(ButtonDirectionBinding::empty()),
                extra: serde_json::Map::new(),
            }),
            Self::MouseCastSpell => Mapping::MouseCastSpell(MouseCastSpellMapping {
                id: String::new(),
                note: String::new(),
                pointer_id,
                position,
                center: position,
                horizontal_scale_factor: 1.0,
                vertical_scale_factor: 1.0,
                drag_radius: 100.0,
                cast_radius: 200.0,
                release_mode: MouseCastReleaseMode::OnRelease,
                cast_no_direction: false,
                initial_duration: 0,
                enable_initial_swipe_randomization: false,
                bind: InputBinding::default(),
                random_offset_x: 0.0,
                random_offset_y: 0.0,
                script_hooks: None,
                extra: serde_json::Map::new(),
            }),
            Self::PadCastSpell => Mapping::PadCastSpell(PadCastSpellMapping {
                id: String::new(),
                note: String::new(),
                pointer_id,
                position,
                release_mode: PadCastReleaseMode::OnRelease,
                drag_radius: 100.0,
                block_direction_pad: false,
                pad_bind: DirectionBinding::Button(ButtonDirectionBinding::empty()),
                bind: InputBinding::default(),
                random_offset_x: 0.0,
                random_offset_y: 0.0,
                enable_randomization: false,
                script_hooks: None,
                extra: serde_json::Map::new(),
            }),
            Self::CancelCast => Mapping::CancelCast(CancelCastMapping {
                id: String::new(),
                note: String::new(),
                position,
                bind: InputBinding::default(),
                script_hooks: None,
                extra: serde_json::Map::new(),
            }),
            Self::Fire => Mapping::Fire(FireMapping {
                id: String::new(),
                pointer_id,
                position,
                preserve_fps_control: true,
                follow_fps_motion: false,
                sensitivity_x: 1.0,
                sensitivity_y: 1.0,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::Fps => Mapping::Fps(FpsMapping {
                id: String::new(),
                pointer_id,
                position,
                sensitivity_x: 1.0,
                sensitivity_y: 1.0,
                acceleration: 0.0,
                knee: 1200.0,
                max_offset_x: 0.0,
                max_offset_y: 0.0,
                touch_mode: FpsTouchMode::Single { interval: 0 },
                pointer: FpsPointer::Touch,
                interaction: None::<FpsInteraction>,
                recenter: true,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
            Self::Observation => Mapping::Observation(ObservationMapping {
                id: String::new(),
                pointer_id,
                position,
                sensitivity_x: 1.0,
                sensitivity_y: 1.0,
                max_radius: 100.0,
                bind: InputBinding::default(),
                extra: serde_json::Map::new(),
            }),
        }
    }
}
