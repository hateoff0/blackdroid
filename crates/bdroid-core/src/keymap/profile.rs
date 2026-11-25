// SPDX-License-Identifier: GPL-3.0-or-later
//! scrcpy-mask mapping profiles.
//!
//! A profile is the JSON document scrcpy-mask writes: `version`, `original_size`
//! and `mappings[]` tagged by `type`. The on-disk format is unchanged, so an
//! existing scrcpy-mask profile can be dropped into `~/.config/bdroid/keymaps/`.
//! `version` is scrcpy-mask's free-form app version, not a schema number; the
//! shape is validated structurally instead.

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use super::binding::InputBinding;
use crate::error::CoreError;

mod diagnostics;
mod fps;
pub use diagnostics::KeymapDiagnostic;
pub use fps::{FpsDualStrategy, FpsInteraction, FpsMapping, FpsPointer, FpsTouchMode};

/// scrcpy-mask's default profile version, used by `bdroid keymap init`.
pub const KEYMAP_VERSION: &str = "0.0.1";

/// Refuse a profile larger than this before parsing it.
pub const MAX_KEYMAP_BYTES: u64 = 1024 * 1024;

/// Upper bound on mappings in one profile.
pub const MAX_MAPPINGS: usize = 512;

/// Upper bound on `original_size` dimensions.
pub const MAX_DIMENSION: u32 = 16384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TapMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub duration: u64,
    /// scrcpy-mask's hold mode: Down on press, Up on release. `duration` is
    /// ignored when set.
    #[serde(default)]
    pub sync: bool,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepeatTapMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub duration: u64,
    pub interval: u32,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleTapMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub items: Vec<MultipleTapItem>,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleTapItem {
    pub position: Position,
    pub duration: u64,
    pub wait: u64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwipeMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub positions: Vec<Position>,
    pub duration: u64,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectionPadMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub initial_duration: u64,
    pub max_offset_x: f32,
    pub max_offset_y: f32,
    #[serde(default)]
    pub up_boost_key: Option<InputBinding>,
    #[serde(default = "default_up_boost_scale")]
    pub up_boost_scale: f32,
    pub bind: DirectionBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_up_boost_scale() -> f32 {
    1.4
}

fn default_true() -> bool {
    true
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum DirectionBinding {
    Button(ButtonDirectionBinding),
    /// Parsed for compatibility; the shell has no gamepad input path yet.
    JoyStick(JoyStickDirectionBinding),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonDirectionBinding {
    pub up: InputBinding,
    pub down: InputBinding,
    pub left: InputBinding,
    pub right: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl ButtonDirectionBinding {
    pub fn empty() -> Self {
        Self {
            up: InputBinding::default(),
            down: InputBinding::default(),
            left: InputBinding::default(),
            right: InputBinding::default(),
            extra: serde_json::Map::new(),
        }
    }

    pub fn buttons(&self) -> [&InputBinding; 4] {
        [&self.up, &self.down, &self.left, &self.right]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JoyStickDirectionBinding {
    pub x: String,
    pub y: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FireMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    /// Keep the FPS look touch alive while firing. `false` lifts it for the
    /// duration of the fire and restores it afterwards.
    #[serde(default = "default_true")]
    pub preserve_fps_control: bool,
    /// Move the fire touch with the FPS look delta. `false` keeps it fixed.
    #[serde(default)]
    pub follow_fps_motion: bool,
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    #[serde(default)]
    pub max_radius: f32,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How a mouse cast ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseCastReleaseMode {
    /// Release after the initial swipe completes.
    OnPress,
    /// Release when the binding is released.
    OnRelease,
    /// Release on a second press of the same binding.
    OnSecondPress,
}

/// Directional ability aimed with the mouse. The binding is held while aiming;
/// `position` is the touch that opens the ability, `center` is the screen point
/// the cursor offset is measured from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MouseCastSpellMapping {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub note: String,
    pub pointer_id: u64,
    pub position: Position,
    pub center: Position,
    #[serde(default = "default_scale_factor")]
    pub horizontal_scale_factor: f32,
    #[serde(default = "default_scale_factor")]
    pub vertical_scale_factor: f32,
    pub drag_radius: f32,
    pub cast_radius: f32,
    pub release_mode: MouseCastReleaseMode,
    #[serde(default)]
    pub cast_no_direction: bool,
    #[serde(default)]
    pub initial_duration: u64,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub enable_initial_swipe_randomization: bool,
    pub bind: InputBinding,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub random_offset_x: f32,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub random_offset_y: f32,
    /// Parsed and preserved; script hooks are not executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_hooks: Option<serde_json::Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// How a pad cast ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadCastReleaseMode {
    /// Release when the binding is released.
    OnRelease,
    /// Release on a second press of the same binding.
    OnSecondPress,
}

/// Directional ability aimed with a direction pad or a stick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PadCastSpellMapping {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub note: String,
    pub pointer_id: u64,
    pub position: Position,
    pub release_mode: PadCastReleaseMode,
    pub drag_radius: f32,
    /// Lift active direction pads when the cast starts and keep them off until
    /// it ends.
    #[serde(default)]
    pub block_direction_pad: bool,
    pub pad_bind: DirectionBinding,
    pub bind: InputBinding,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub random_offset_x: f32,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub random_offset_y: f32,
    /// Parsed for compatibility; randomization is not implemented.
    #[serde(default)]
    pub enable_randomization: bool,
    /// Parsed and preserved; script hooks are not executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_hooks: Option<serde_json::Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Cancel an active cast with a short swipe to `position`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CancelCastMapping {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub note: String,
    pub position: Position,
    pub bind: InputBinding,
    /// Parsed and preserved; script hooks are not executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_hooks: Option<serde_json::Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_scale_factor() -> f32 {
    1.0
}

fn direction_uses_gamepad(binding: &DirectionBinding) -> bool {
    match binding {
        DirectionBinding::Button(bind) => {
            bind.buttons().iter().any(|binding| binding.has_gamepad())
        }
        DirectionBinding::JoyStick(_) => true,
    }
}

/// One entry of `mappings[]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Mapping {
    SingleTap(TapMapping),
    RepeatTap(RepeatTapMapping),
    MultipleTap(MultipleTapMapping),
    Swipe(SwipeMapping),
    DirectionPad(DirectionPadMapping),
    MouseCastSpell(MouseCastSpellMapping),
    PadCastSpell(PadCastSpellMapping),
    CancelCast(CancelCastMapping),
    Fire(FireMapping),
    Fps(FpsMapping),
    Observation(ObservationMapping),
    /// A scrcpy-mask mapping type this shell does not implement (yet). Kept
    /// verbatim so `keymap show` and a rewrite do not lose it.
    Unsupported {
        kind: String,
        raw: serde_json::Value,
    },
}

impl Mapping {
    pub fn kind(&self) -> &str {
        match self {
            Self::SingleTap(_) => "SingleTap",
            Self::RepeatTap(_) => "RepeatTap",
            Self::MultipleTap(_) => "MultipleTap",
            Self::Swipe(_) => "Swipe",
            Self::DirectionPad(_) => "DirectionPad",
            Self::MouseCastSpell(_) => "MouseCastSpell",
            Self::PadCastSpell(_) => "PadCastSpell",
            Self::CancelCast(_) => "CancelCast",
            Self::Fire(_) => "Fire",
            Self::Fps(_) => "Fps",
            Self::Observation(_) => "Observation",
            Self::Unsupported { kind, .. } => kind,
        }
    }

    /// Touch slots this mapping owns; used to keep mouse-as-touch off them.
    fn pointer_ids(&self) -> Vec<u64> {
        match self {
            Self::SingleTap(m) => vec![m.pointer_id],
            Self::RepeatTap(m) => vec![m.pointer_id],
            Self::MultipleTap(m) => vec![m.pointer_id],
            Self::Swipe(m) => vec![m.pointer_id],
            Self::DirectionPad(m) => vec![m.pointer_id],
            Self::MouseCastSpell(m) => vec![m.pointer_id],
            Self::PadCastSpell(m) => vec![m.pointer_id],
            Self::Fire(m) => vec![m.pointer_id],
            Self::Observation(m) => vec![m.pointer_id],
            Self::Fps(m) => {
                let mut ids = vec![m.pointer_id];
                if let FpsTouchMode::Dual {
                    another_pointer_id, ..
                } = m.touch_mode
                {
                    ids.push(another_pointer_id);
                }
                if let Some(interaction) = &m.interaction {
                    ids.push(interaction.pointer_id);
                }
                ids
            }
            Self::CancelCast(_) | Self::Unsupported { .. } => Vec::new(),
        }
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            Self::SingleTap(m) => Some(&m.id),
            Self::RepeatTap(m) => Some(&m.id),
            Self::MultipleTap(m) => Some(&m.id),
            Self::Swipe(m) => Some(&m.id),
            Self::DirectionPad(m) => Some(&m.id),
            Self::MouseCastSpell(m) => Some(&m.id),
            Self::PadCastSpell(m) => Some(&m.id),
            Self::CancelCast(m) => Some(&m.id),
            Self::Fire(m) => Some(&m.id),
            Self::Fps(m) => Some(&m.id),
            Self::Observation(m) => Some(&m.id),
            Self::Unsupported { raw, .. } => raw.get("id").and_then(|id| id.as_str()),
        }
    }

    /// Touch positions a mapping uses, for bounds diagnostics.
    pub fn positions(&self) -> Vec<Position> {
        match self {
            Self::SingleTap(m) => vec![m.position],
            Self::RepeatTap(m) => vec![m.position],
            Self::MultipleTap(m) => m.items.iter().map(|item| item.position).collect(),
            Self::Swipe(m) => m.positions.clone(),
            Self::DirectionPad(m) => vec![m.position],
            Self::MouseCastSpell(m) => vec![m.position, m.center],
            Self::PadCastSpell(m) => vec![m.position],
            Self::CancelCast(m) => vec![m.position],
            Self::Fire(m) => vec![m.position],
            Self::Fps(m) => {
                let mut positions = vec![m.position];
                if let Some(interaction) = &m.interaction {
                    positions.push(interaction.open_position);
                    if let Some(close) = interaction.close_position {
                        positions.push(close);
                    }
                }
                positions
            }
            Self::Observation(m) => vec![m.position],
            Self::Unsupported { .. } => Vec::new(),
        }
    }
}

const MAPPING_TYPES: [&str; 11] = [
    "SingleTap",
    "RepeatTap",
    "MultipleTap",
    "Swipe",
    "DirectionPad",
    "MouseCastSpell",
    "PadCastSpell",
    "CancelCast",
    "Fire",
    "Fps",
    "Observation",
];

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum MappingWire {
    SingleTap(TapMapping),
    RepeatTap(RepeatTapMapping),
    MultipleTap(MultipleTapMapping),
    Swipe(SwipeMapping),
    DirectionPad(DirectionPadMapping),
    MouseCastSpell(MouseCastSpellMapping),
    PadCastSpell(PadCastSpellMapping),
    CancelCast(CancelCastMapping),
    Fire(FireMapping),
    Fps(FpsMapping),
    Observation(ObservationMapping),
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum MappingRef<'a> {
    SingleTap(&'a TapMapping),
    RepeatTap(&'a RepeatTapMapping),
    MultipleTap(&'a MultipleTapMapping),
    Swipe(&'a SwipeMapping),
    DirectionPad(&'a DirectionPadMapping),
    MouseCastSpell(&'a MouseCastSpellMapping),
    PadCastSpell(&'a PadCastSpellMapping),
    CancelCast(&'a CancelCastMapping),
    Fire(&'a FireMapping),
    Fps(&'a FpsMapping),
    Observation(&'a ObservationMapping),
}

impl<'de> Deserialize<'de> for Mapping {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let kind = value
            .get("type")
            .and_then(|kind| kind.as_str())
            .ok_or_else(|| de::Error::custom("mapping is missing a string `type`"))?;
        let Some(canonical) = MAPPING_TYPES
            .iter()
            .copied()
            .find(|known| known.eq_ignore_ascii_case(kind))
        else {
            return Ok(Self::Unsupported {
                kind: kind.to_owned(),
                raw: value,
            });
        };
        let mut value = value;
        value["type"] = serde_json::Value::String(canonical.to_owned());
        let wire: MappingWire = serde_json::from_value(value).map_err(de::Error::custom)?;
        Ok(match wire {
            MappingWire::SingleTap(m) => Self::SingleTap(m),
            MappingWire::RepeatTap(m) => Self::RepeatTap(m),
            MappingWire::MultipleTap(m) => Self::MultipleTap(m),
            MappingWire::Swipe(m) => Self::Swipe(m),
            MappingWire::DirectionPad(m) => Self::DirectionPad(m),
            MappingWire::MouseCastSpell(m) => Self::MouseCastSpell(m),
            MappingWire::PadCastSpell(m) => Self::PadCastSpell(m),
            MappingWire::CancelCast(m) => Self::CancelCast(m),
            MappingWire::Fire(m) => Self::Fire(m),
            MappingWire::Fps(m) => Self::Fps(m),
            MappingWire::Observation(m) => Self::Observation(m),
        })
    }
}

impl Serialize for Mapping {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::SingleTap(m) => MappingRef::SingleTap(m).serialize(serializer),
            Self::RepeatTap(m) => MappingRef::RepeatTap(m).serialize(serializer),
            Self::MultipleTap(m) => MappingRef::MultipleTap(m).serialize(serializer),
            Self::Swipe(m) => MappingRef::Swipe(m).serialize(serializer),
            Self::DirectionPad(m) => MappingRef::DirectionPad(m).serialize(serializer),
            Self::MouseCastSpell(m) => MappingRef::MouseCastSpell(m).serialize(serializer),
            Self::PadCastSpell(m) => MappingRef::PadCastSpell(m).serialize(serializer),
            Self::CancelCast(m) => MappingRef::CancelCast(m).serialize(serializer),
            Self::Fire(m) => MappingRef::Fire(m).serialize(serializer),
            Self::Fps(m) => MappingRef::Fps(m).serialize(serializer),
            Self::Observation(m) => MappingRef::Observation(m).serialize(serializer),
            Self::Unsupported { raw, .. } => raw.serialize(serializer),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeymapProfile {
    pub version: String,
    pub original_size: Size,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_order: Option<i64>,
    /// bdroid extension: the host mouse acts as one absolute touch. Off by
    /// default so existing scrcpy-mask profiles keep forwarding pointer events.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mouse_as_touch: bool,
    /// bdroid extension: HUD marker opacity, `0.0..=1.0`. `0` hides the HUD.
    #[serde(
        default = "default_overlay_opacity",
        skip_serializing_if = "is_default_overlay_opacity"
    )]
    pub overlay_opacity: f32,
    pub mappings: Vec<Mapping>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_overlay_opacity() -> f32 {
    0.5
}

fn is_default_overlay_opacity(value: &f32) -> bool {
    *value == default_overlay_opacity()
}

impl KeymapProfile {
    /// True when any FPS mapping asks for the native relative pointer.
    pub fn uses_mouse_fps(&self) -> bool {
        self.mappings
            .iter()
            .any(|mapping| matches!(mapping, Mapping::Fps(fps) if fps.pointer == FpsPointer::Mouse))
    }

    /// True when the profile needs a gamepad source: any `G-*` binding or a
    /// `JoyStick` direction pad.
    pub fn uses_gamepad(&self) -> bool {
        self.mappings.iter().any(|mapping| match mapping {
            Mapping::SingleTap(m) => m.bind.has_gamepad(),
            Mapping::RepeatTap(m) => m.bind.has_gamepad(),
            Mapping::MultipleTap(m) => m.bind.has_gamepad(),
            Mapping::Swipe(m) => m.bind.has_gamepad(),
            Mapping::MouseCastSpell(m) => m.bind.has_gamepad(),
            Mapping::PadCastSpell(m) => m.bind.has_gamepad() || direction_uses_gamepad(&m.pad_bind),
            Mapping::CancelCast(m) => m.bind.has_gamepad(),
            Mapping::Fire(m) => m.bind.has_gamepad(),
            Mapping::Fps(m) => m.bind.has_gamepad(),
            Mapping::Observation(m) => m.bind.has_gamepad(),
            Mapping::DirectionPad(m) => direction_uses_gamepad(&m.bind),
            Mapping::Unsupported { .. } => false,
        })
    }

    /// Touch slot reserved for mouse-as-touch: the first free slot in `0..=9`.
    /// `None` when the mode is off or every standard slot is used by a mapping.
    pub fn mouse_touch_slot(&self) -> Option<u32> {
        if !self.mouse_as_touch {
            return None;
        }
        let mut used = [false; 10];
        for mapping in &self.mappings {
            for id in mapping.pointer_ids() {
                if let Ok(slot) = usize::try_from(id)
                    && slot < used.len()
                {
                    used[slot] = true;
                }
            }
        }
        used.iter().position(|used| !used).map(|slot| slot as u32)
    }

    /// An empty profile in scrcpy-mask's shape, for `bdroid keymap init`.
    pub fn empty(width: u32, height: u32) -> Self {
        Self {
            version: KEYMAP_VERSION.to_owned(),
            original_size: Size { width, height },
            pin_order: None,
            mouse_as_touch: false,
            overlay_opacity: default_overlay_opacity(),
            mappings: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }

    /// First touch slot in `0..=9` that no mapping uses. New mappings take it
    /// so two controllers never fight over one `wl_touch` slot.
    pub fn next_pointer_id(&self) -> u64 {
        let mut used = [false; 10];
        for mapping in &self.mappings {
            for id in mapping.pointer_ids() {
                if let Ok(slot) = usize::try_from(id)
                    && slot < used.len()
                {
                    used[slot] = true;
                }
            }
        }
        used.iter()
            .position(|used| !used)
            .map_or(10, |slot| slot as u64)
    }

    /// Write the profile atomically: the old file is replaced only after the
    /// complete new document is on disk.
    pub fn write_atomic(&self, path: &Path) -> Result<(), CoreError> {
        self.validate()?;
        let mut text =
            serde_json::to_string_pretty(self).map_err(|e| CoreError::Keymap(e.to_string()))?;
        text.push('\n');
        if text.len() as u64 > MAX_KEYMAP_BYTES {
            return Err(CoreError::Keymap(format!(
                "profile is larger than {MAX_KEYMAP_BYTES} bytes"
            )));
        }
        if let Some(parent) = path.parent() {
            crate::paths::ensure_private_dir(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)?;
        Ok(())
    }

    /// Parse and structurally check a profile. Unknown mapping types are kept
    /// as `Unsupported`; a malformed supported mapping is an error.
    pub fn parse(text: &str) -> Result<Self, CoreError> {
        if text.len() as u64 > MAX_KEYMAP_BYTES {
            return Err(CoreError::Keymap(format!(
                "profile is larger than {MAX_KEYMAP_BYTES} bytes"
            )));
        }
        let profile: Self =
            serde_json::from_str(text).map_err(|e| CoreError::Keymap(e.to_string()))?;
        profile.validate()?;
        Ok(profile)
    }

    /// Read at most `MAX_KEYMAP_BYTES + 1` bytes so an oversized file is refused
    /// before it is fully parsed.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let file = fs::File::open(path)?;
        let mut text = String::new();
        file.take(MAX_KEYMAP_BYTES + 1).read_to_string(&mut text)?;
        Self::parse(&text)
    }

    /// Structural checks shared by loading and saving.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.original_size.width == 0 || self.original_size.height == 0 {
            return Err(CoreError::Keymap(
                "original_size must be non-zero".to_owned(),
            ));
        }
        if self.original_size.width > MAX_DIMENSION || self.original_size.height > MAX_DIMENSION {
            return Err(CoreError::Keymap(format!(
                "original_size must be at most {MAX_DIMENSION}x{MAX_DIMENSION}"
            )));
        }
        if self.mappings.len() > MAX_MAPPINGS {
            return Err(CoreError::Keymap(format!(
                "profile has {} mappings, at most {MAX_MAPPINGS} are supported",
                self.mappings.len()
            )));
        }
        if !self.overlay_opacity.is_finite() || !(0.0..=1.0).contains(&self.overlay_opacity) {
            return Err(CoreError::Keymap(
                "overlay_opacity must be between 0 and 1".to_owned(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
