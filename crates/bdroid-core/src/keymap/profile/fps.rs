// SPDX-License-Identifier: GPL-3.0-or-later
//! FPS mouse-look mapping: a toggle plus relative pointer sensitivity.

use serde::{Deserialize, Serialize};

use super::super::binding::InputBinding;
use super::{Position, default_true};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FpsMapping {
    #[serde(default)]
    pub id: String,
    pub pointer_id: u64,
    pub position: Position,
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    /// bdroid extension: extra look speed past `knee`, as a factor of the
    /// linear delta. `0` keeps the touch path linear.
    #[serde(default)]
    pub acceleration: f32,
    /// bdroid extension: guest px/s where `acceleration` starts.
    #[serde(default = "default_knee")]
    pub knee: f32,
    #[serde(default)]
    pub max_offset_x: f32,
    #[serde(default)]
    pub max_offset_y: f32,
    #[serde(default)]
    pub touch_mode: FpsTouchMode,
    #[serde(default)]
    pub pointer: FpsPointer,
    #[serde(default)]
    pub interaction: Option<FpsInteraction>,
    /// bdroid extension: lift/re-center at a bound. `false` clamps the touch
    /// instead, which avoids games that treat the re-down as a double-tap.
    #[serde(default = "default_true")]
    pub recenter: bool,
    pub bind: InputBinding,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_knee() -> f32 {
    1200.0
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FpsPointer {
    #[default]
    Touch,
    Mouse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FpsTouchMode {
    Single {
        #[serde(default)]
        interval: u64,
    },
    Dual {
        another_pointer_id: u64,
        #[serde(flatten)]
        strategy: FpsDualStrategy,
    },
}

impl Default for FpsTouchMode {
    fn default() -> Self {
        Self::Single { interval: 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case")]
pub enum FpsDualStrategy {
    Delay {
        #[serde(default)]
        interval: u64,
    },
    Overlap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpsInteraction {
    pub pointer_id: u64,
    pub open_position: Position,
    #[serde(default)]
    pub close_position: Option<Position>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}
