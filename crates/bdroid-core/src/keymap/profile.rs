// SPDX-License-Identifier: GPL-3.0-or-later
//! scrcpy-mask mapping profiles.
//!
//! A profile is the JSON document scrcpy-mask writes: `version`, `original_size`
//! and `mappings[]` tagged by `type`. The on-disk format is unchanged, so an
//! existing scrcpy-mask profile can be dropped into `~/.config/bdroid/keymaps/`.
//! `version` is scrcpy-mask's free-form app version, not a schema number; the
//! shape is validated structurally instead.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use super::binding::InputBinding;
use crate::error::CoreError;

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
    pub bind: InputBinding,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleTapMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub items: Vec<MultipleTapItem>,
    pub bind: InputBinding,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleTapItem {
    pub position: Position,
    pub duration: u64,
    pub wait: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwipeMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub positions: Vec<Position>,
    pub duration: u64,
    pub bind: InputBinding,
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
}

fn default_up_boost_scale() -> f32 {
    1.4
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum DirectionBinding {
    Button {
        up: InputBinding,
        down: InputBinding,
        left: InputBinding,
        right: InputBinding,
    },
    /// Parsed for compatibility; the shell has no gamepad input path yet.
    JoyStick { x: String, y: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FireMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    pub bind: InputBinding,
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
}

/// One entry of `mappings[]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Mapping {
    SingleTap(TapMapping),
    RepeatTap(RepeatTapMapping),
    MultipleTap(MultipleTapMapping),
    Swipe(SwipeMapping),
    DirectionPad(DirectionPadMapping),
    Fire(FireMapping),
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
            Self::Fire(_) => "Fire",
            Self::Observation(_) => "Observation",
            Self::Unsupported { kind, .. } => kind,
        }
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            Self::SingleTap(m) => Some(&m.id),
            Self::RepeatTap(m) => Some(&m.id),
            Self::MultipleTap(m) => Some(&m.id),
            Self::Swipe(m) => Some(&m.id),
            Self::DirectionPad(m) => Some(&m.id),
            Self::Fire(m) => Some(&m.id),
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
            Self::Fire(m) => vec![m.position],
            Self::Observation(m) => vec![m.position],
            Self::Unsupported { .. } => Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum MappingWire {
    SingleTap(TapMapping),
    RepeatTap(RepeatTapMapping),
    MultipleTap(MultipleTapMapping),
    Swipe(SwipeMapping),
    DirectionPad(DirectionPadMapping),
    Fire(FireMapping),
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
    Fire(&'a FireMapping),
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
        if !matches!(
            kind,
            "SingleTap"
                | "RepeatTap"
                | "MultipleTap"
                | "Swipe"
                | "DirectionPad"
                | "Fire"
                | "Observation"
        ) {
            return Ok(Self::Unsupported {
                kind: kind.to_owned(),
                raw: value,
            });
        }
        let wire: MappingWire = serde_json::from_value(value).map_err(de::Error::custom)?;
        Ok(match wire {
            MappingWire::SingleTap(m) => Self::SingleTap(m),
            MappingWire::RepeatTap(m) => Self::RepeatTap(m),
            MappingWire::MultipleTap(m) => Self::MultipleTap(m),
            MappingWire::Swipe(m) => Self::Swipe(m),
            MappingWire::DirectionPad(m) => Self::DirectionPad(m),
            MappingWire::Fire(m) => Self::Fire(m),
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
            Self::Fire(m) => MappingRef::Fire(m).serialize(serializer),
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
    pub mappings: Vec<Mapping>,
}

/// A non-fatal problem found by `KeymapProfile::diagnostics`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeymapDiagnostic {
    pub mapping: Option<usize>,
    pub message: String,
}

impl fmt::Display for KeymapDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.mapping {
            Some(index) => write!(formatter, "mapping {index}: {}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

impl KeymapProfile {
    /// An empty profile in scrcpy-mask's shape, for `bdroid keymap init`.
    pub fn empty(width: u32, height: u32) -> Self {
        Self {
            version: KEYMAP_VERSION.to_owned(),
            original_size: Size { width, height },
            pin_order: None,
            mappings: Vec::new(),
        }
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
        profile.check()?;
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

    fn check(&self) -> Result<(), CoreError> {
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
        Ok(())
    }

    /// Problems that do not prevent loading: deferred mapping types, duplicate
    /// ids, off-screen positions and bindings that can never trigger.
    pub fn diagnostics(&self) -> Vec<KeymapDiagnostic> {
        let mut diagnostics = Vec::new();
        if self.version.trim().is_empty() {
            diagnostics.push(KeymapDiagnostic {
                mapping: None,
                message: "version is empty".to_owned(),
            });
        }
        if self.mappings.is_empty() {
            diagnostics.push(KeymapDiagnostic {
                mapping: None,
                message: "profile has no mappings".to_owned(),
            });
        }

        let mut ids = HashSet::new();
        let mut active = 0usize;
        for (index, mapping) in self.mappings.iter().enumerate() {
            let mut messages = Vec::new();
            if let Some(id) = mapping.id().filter(|id| !id.trim().is_empty())
                && !ids.insert(id.to_owned())
            {
                messages.push(format!("duplicate mapping id `{id}`"));
            }
            if let Mapping::Unsupported { kind, .. } = mapping {
                messages.push(format!(
                    "mapping type `{kind}` is not implemented and will be ignored"
                ));
            }
            for position in mapping.positions() {
                if position.x < 0
                    || position.y < 0
                    || position.x >= self.original_size.width as i32
                    || position.y >= self.original_size.height as i32
                {
                    messages.push(format!(
                        "position ({}, {}) is outside {}x{}",
                        position.x, position.y, self.original_size.width, self.original_size.height
                    ));
                }
            }
            match mapping {
                Mapping::SingleTap(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::RepeatTap(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::MultipleTap(m) => {
                    check_binding(&mut active, &mut messages, &m.bind);
                    if m.items.is_empty() {
                        messages.push("multiple tap has no items".to_owned());
                    }
                }
                Mapping::Swipe(m) => {
                    check_binding(&mut active, &mut messages, &m.bind);
                    if m.positions.is_empty() {
                        messages.push("swipe has no positions".to_owned());
                    }
                }
                Mapping::DirectionPad(m) => {
                    if m.max_offset_x <= 0.0 || m.max_offset_y <= 0.0 {
                        messages.push("direction pad max_offset must be positive".to_owned());
                    }
                    match &m.bind {
                        DirectionBinding::Button {
                            up,
                            down,
                            left,
                            right,
                        } => {
                            let directions = [up, down, left, right];
                            if directions.iter().all(|binding| binding.is_empty()) {
                                messages.push("direction pad has no direction bindings".to_owned());
                            }
                            active += directions
                                .iter()
                                .filter(|binding| !binding.is_empty())
                                .count();
                        }
                        DirectionBinding::JoyStick { x, y } => messages.push(format!(
                            "gamepad axes `{x}`/`{y}` are not delivered by the shell"
                        )),
                    }
                }
                Mapping::Fire(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::Observation(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::Unsupported { .. } => {}
            }
            diagnostics.extend(messages.into_iter().map(|message| KeymapDiagnostic {
                mapping: Some(index),
                message,
            }));
        }

        if active == 0 && !self.mappings.is_empty() {
            diagnostics.push(KeymapDiagnostic {
                mapping: None,
                message: "no mapping has a key or mouse binding".to_owned(),
            });
        }
        diagnostics
    }
}

fn check_binding(active: &mut usize, messages: &mut Vec<String>, binding: &InputBinding) {
    if binding.is_empty() {
        messages.push("binding is empty; the mapping will never trigger".to_owned());
    } else {
        *active += 1;
    }
}

#[cfg(test)]
mod tests;
