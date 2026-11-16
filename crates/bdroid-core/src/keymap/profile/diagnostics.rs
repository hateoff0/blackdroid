// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-fatal profile diagnostics.

use std::collections::HashSet;
use std::fmt;

use super::{DirectionBinding, FpsPointer, FpsTouchMode, InputBinding, KeymapProfile, Mapping};
use crate::keymap::is_gamepad_axis;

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
        if self.mouse_as_touch && self.mouse_touch_slot().is_none() {
            diagnostics.push(KeymapDiagnostic {
                mapping: None,
                message: "mouse_as_touch needs a free touch slot; all 0-9 are used".to_owned(),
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
                        DirectionBinding::JoyStick { x, y } => {
                            for axis in [x, y] {
                                if !is_gamepad_axis(axis) {
                                    messages.push(format!("unknown gamepad axis `{axis}`"));
                                }
                            }
                        }
                    }
                }
                Mapping::Fire(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::MouseCastSpell(m) => {
                    check_binding(&mut active, &mut messages, &m.bind);
                    if m.cast_radius <= 0.0 {
                        messages.push("mouse cast cast_radius must be positive".to_owned());
                    }
                    if m.drag_radius < 0.0 {
                        messages.push("mouse cast drag_radius must be 0 or greater".to_owned());
                    }
                    if m.horizontal_scale_factor <= 0.0 || m.vertical_scale_factor <= 0.0 {
                        messages.push("mouse cast scale factors must be positive".to_owned());
                    }
                }
                Mapping::PadCastSpell(m) => {
                    check_binding(&mut active, &mut messages, &m.bind);
                    if m.drag_radius < 0.0 {
                        messages.push("pad cast drag_radius must be 0 or greater".to_owned());
                    }
                    match &m.pad_bind {
                        DirectionBinding::Button {
                            up,
                            down,
                            left,
                            right,
                        } => {
                            if [up, down, left, right]
                                .iter()
                                .all(|binding| binding.is_empty())
                            {
                                messages.push("pad cast has no direction bindings".to_owned());
                            }
                        }
                        DirectionBinding::JoyStick { x, y } => {
                            for axis in [x, y] {
                                if !is_gamepad_axis(axis) {
                                    messages.push(format!("unknown gamepad axis `{axis}`"));
                                }
                            }
                        }
                    }
                }
                Mapping::CancelCast(m) => check_binding(&mut active, &mut messages, &m.bind),
                Mapping::Fps(m) => {
                    check_binding(&mut active, &mut messages, &m.bind);
                    if m.max_offset_x < 0.0 || m.max_offset_y < 0.0 {
                        messages.push("fps max_offset must be 0 or greater".to_owned());
                    }
                    if m.acceleration < 0.0 {
                        messages.push("fps acceleration must be 0 or greater".to_owned());
                    }
                    if m.acceleration > 0.0 && m.knee <= 0.0 {
                        messages.push("fps knee must be positive".to_owned());
                    }
                    if m.acceleration > 0.0 && m.pointer == FpsPointer::Mouse {
                        messages.push("fps acceleration applies to touch mode only".to_owned());
                    }
                    if m.position.x <= 25 || m.position.y <= 25 {
                        messages.push(
                            "fps position should be at least 25px from the top/left edge"
                                .to_owned(),
                        );
                    }
                    if let Some(interaction) = &m.interaction {
                        let shares_touch_slot = interaction.pointer_id == m.pointer_id
                            || matches!(
                                m.touch_mode,
                                FpsTouchMode::Dual {
                                    another_pointer_id,
                                    ..
                                } if another_pointer_id == interaction.pointer_id
                            );
                        if shares_touch_slot {
                            messages.push(
                                "fps interaction pointer_id must differ from FPS touch pointer ids"
                                    .to_owned(),
                            );
                        }
                    }
                    if let FpsTouchMode::Dual {
                        another_pointer_id, ..
                    } = m.touch_mode
                        && another_pointer_id == m.pointer_id
                    {
                        messages.push(
                            "fps dual touch another_pointer_id must differ from pointer_id"
                                .to_owned(),
                        );
                    }
                }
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
