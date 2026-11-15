// SPDX-License-Identifier: GPL-3.0-or-later
//! FPS mouse-look: pointer-locked relative motion with boundary recentering.

use bdroid_core::keymap::FpsMapping;

use super::super::{FpsState, Scale, State, TouchCommand};
use super::slot;

pub(crate) fn enter_fps(mapping: &FpsMapping, scale: &Scale, state: &mut State) {
    let center = clamp_margin(scale.position(mapping.position), scale.width, scale.height);
    let slot = slot(mapping.pointer_id);
    state.emit(TouchCommand::Down {
        slot,
        position: center,
    });
    state.fps = Some(FpsState {
        slot,
        center,
        position: center,
        sensitivity: (mapping.sensitivity_x, mapping.sensitivity_y),
        max_offset: scale.offset(
            f64::from(mapping.max_offset_x.max(0.0)),
            f64::from(mapping.max_offset_y.max(0.0)),
        ),
        width: scale.width,
        height: scale.height,
    });
}

pub(crate) fn exit_fps(state: &mut State) {
    if let Some(fps) = state.fps.take() {
        state.emit(TouchCommand::Up { slot: fps.slot });
    }
}

pub(crate) fn apply_relative_motion(state: &mut State, delta_x: f64, delta_y: f64) {
    let Some(mut fps) = state.fps else {
        return;
    };
    let mut remaining = (
        delta_x * f64::from(fps.sensitivity.0),
        delta_y * f64::from(fps.sensitivity.1),
    );
    let mut position = fps.position;
    for _ in 0..4 {
        if remaining == (0.0, 0.0) {
            break;
        }
        let (min, max) = fps_bounds(&fps);
        match first_crossing(position, remaining, min, max) {
            Some((boundary, rest)) => {
                state.emit(TouchCommand::Motion {
                    slot: fps.slot,
                    position: boundary,
                });
                state.emit(TouchCommand::Up { slot: fps.slot });
                position = fps.center;
                state.emit(TouchCommand::Down {
                    slot: fps.slot,
                    position,
                });
                remaining = rest;
            }
            None => {
                position = (
                    (position.0 + remaining.0).clamp(min.0, max.0),
                    (position.1 + remaining.1).clamp(min.1, max.1),
                );
                state.emit(TouchCommand::Motion {
                    slot: fps.slot,
                    position,
                });
                remaining = (0.0, 0.0);
            }
        }
    }
    fps.position = position;
    state.fps = Some(fps);
}

fn clamp_margin(position: (f64, f64), width: f64, height: f64) -> (f64, f64) {
    let margin: f64 = 25.0;
    let min_x = margin.min(width / 2.0);
    let min_y = margin.min(height / 2.0);
    (
        position.0.clamp(min_x, (width - margin).max(min_x)),
        position.1.clamp(min_y, (height - margin).max(min_y)),
    )
}

fn fps_bounds(fps: &FpsState) -> ((f64, f64), (f64, f64)) {
    let margin: f64 = 25.0;
    let physical_min = (margin.min(fps.width / 2.0), margin.min(fps.height / 2.0));
    let physical_max = (
        (fps.width - margin).max(physical_min.0),
        (fps.height - margin).max(physical_min.1),
    );
    let min = (
        if fps.max_offset.0 > 0.0 {
            (fps.center.0 - fps.max_offset.0).max(physical_min.0)
        } else {
            physical_min.0
        },
        if fps.max_offset.1 > 0.0 {
            (fps.center.1 - fps.max_offset.1).max(physical_min.1)
        } else {
            physical_min.1
        },
    );
    let max = (
        if fps.max_offset.0 > 0.0 {
            (fps.center.0 + fps.max_offset.0).min(physical_max.0)
        } else {
            physical_max.0
        },
        if fps.max_offset.1 > 0.0 {
            (fps.center.1 + fps.max_offset.1).min(physical_max.1)
        } else {
            physical_max.1
        },
    );
    (min, max)
}

fn first_crossing(
    position: (f64, f64),
    delta: (f64, f64),
    min: (f64, f64),
    max: (f64, f64),
) -> Option<((f64, f64), (f64, f64))> {
    let mut t = f64::INFINITY;
    if delta.0 > 0.0 {
        t = t.min((max.0 - position.0) / delta.0);
    } else if delta.0 < 0.0 {
        t = t.min((min.0 - position.0) / delta.0);
    }
    if delta.1 > 0.0 {
        t = t.min((max.1 - position.1) / delta.1);
    } else if delta.1 < 0.0 {
        t = t.min((min.1 - position.1) / delta.1);
    }
    if !t.is_finite() || t >= 1.0 {
        return None;
    }
    let t = t.max(0.0);
    let boundary = (position.0 + delta.0 * t, position.1 + delta.1 * t);
    let rest = (delta.0 * (1.0 - t), delta.1 * (1.0 - t));
    Some((boundary, rest))
}
