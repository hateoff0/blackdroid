// SPDX-License-Identifier: GPL-3.0-or-later
//! Directional cast spells: a held touch that follows the mouse or a pad.
//!
//! One cast is active at a time. `MouseCastSpell` opens the touch at its
//! `position`, swipes to a target derived from the cursor offset around
//! `center`, and keeps following the cursor while held. `PadCastSpell` does the
//! same with a direction pad or stick. `CancelCast` swipes to its position and
//! lifts. Randomization and script hooks are parsed but not executed.

use std::time::{Duration, Instant};

use bdroid_core::keymap::{
    CancelCastMapping, DirectionBinding, MouseCastReleaseMode, MouseCastSpellMapping,
    PadCastReleaseMode, PadCastSpellMapping,
};

use super::super::{CastPhase, CastRelease, CastState, Scale, State, TouchCommand, ms};
use super::{axis_value, is_pressed, slot};

/// Time from the current position to the cancel position.
const CANCEL_MOVE: Duration = Duration::from_millis(50);
/// Total cancel animation, including the small end nudge.
const CANCEL_DURATION: Duration = Duration::from_millis(100);
/// The nudge step scrcpy-mask uses to wake games that only cancel on motion.
const CANCEL_NUDGE: f64 = 5.0;

pub(crate) fn start_mouse_cast(
    index: usize,
    mapping: &MouseCastSpellMapping,
    scale: &Scale,
    state: &mut State,
    now: Instant,
) {
    abort_cast(state);
    let slot = slot(mapping.pointer_id);
    let position = scale.position(mapping.position);
    let mut cast = CastState {
        index,
        slot,
        position,
        center: scale.position(mapping.center),
        cast_pos: position,
        cursor: state.pointer,
        drag_radius: f64::from(mapping.drag_radius.max(0.0)) * scale.y,
        cast_radius: f64::from(mapping.cast_radius.max(0.0)) * scale.y,
        horizontal_scale: positive(mapping.horizontal_scale_factor),
        vertical_scale: positive(mapping.vertical_scale_factor),
        release: match mapping.release_mode {
            MouseCastReleaseMode::OnPress => CastRelease::Press,
            MouseCastReleaseMode::OnRelease => CastRelease::Release,
            MouseCastReleaseMode::OnSecondPress => CastRelease::SecondPress,
        },
        no_direction: mapping.cast_no_direction,
        mouse: true,
        blocks_pads: false,
        phase: CastPhase::Held,
        pending_cancel: None,
        pad: None,
        width: scale.width,
        height: scale.height,
    };
    let target = mouse_target(&cast);
    let duration = ms(mapping.initial_duration);
    state.emit(TouchCommand::Down { slot, position });
    if duration.is_zero() {
        move_touch(state, &mut cast, target);
        if cast.release == CastRelease::Press {
            state.emit(TouchCommand::Up { slot });
            return;
        }
        state.cast = Some(cast);
    } else {
        cast.phase = CastPhase::Initial {
            from: position,
            to: target,
            started: now,
            duration,
        };
        state.cast = Some(cast);
    }
}

pub(crate) fn start_pad_cast(
    index: usize,
    mapping: &PadCastSpellMapping,
    scale: &Scale,
    state: &mut State,
) {
    abort_cast(state);
    if mapping.block_direction_pad {
        release_pads(state);
        state.pads_dirty = false;
    }
    let slot = slot(mapping.pointer_id);
    let position = scale.position(mapping.position);
    let mut cast = CastState {
        index,
        slot,
        position,
        center: position,
        cast_pos: position,
        cursor: position,
        drag_radius: f64::from(mapping.drag_radius.max(0.0)) * scale.y,
        cast_radius: 0.0,
        horizontal_scale: 1.0,
        vertical_scale: 1.0,
        release: match mapping.release_mode {
            PadCastReleaseMode::OnRelease => CastRelease::Release,
            PadCastReleaseMode::OnSecondPress => CastRelease::SecondPress,
        },
        no_direction: false,
        mouse: false,
        blocks_pads: mapping.block_direction_pad,
        phase: CastPhase::Held,
        pending_cancel: None,
        pad: Some(mapping.pad_bind.clone()),
        width: scale.width,
        height: scale.height,
    };
    state.emit(TouchCommand::Down { slot, position });
    let target = pad_target(&cast, state);
    move_touch(state, &mut cast, target);
    state.cast = Some(cast);
}

pub(crate) fn start_cancel(
    mapping: &CancelCastMapping,
    scale: &Scale,
    state: &mut State,
    now: Instant,
) {
    let Some(mut cast) = state.cast.take() else {
        return;
    };
    // An `OnPress` cast is not held long enough to be cancelable; scrcpy-mask
    // keeps it out of the active slot entirely.
    if cast.release == CastRelease::Press {
        state.cast = Some(cast);
        return;
    }
    let to = scale.position(mapping.position);
    match cast.phase {
        CastPhase::Initial { .. } => cast.pending_cancel = Some(to),
        CastPhase::Held => {
            cast.phase = CastPhase::Cancel {
                from: cast.position,
                to,
                started: now,
                duration: CANCEL_DURATION,
            };
        }
        CastPhase::Cancel { .. } => {}
    }
    state.cast = Some(cast);
}

/// Lift the active cast immediately, at its current position.
pub(crate) fn abort_cast(state: &mut State) {
    let Some(cast) = state.cast.take() else {
        return;
    };
    state.emit(TouchCommand::Up { slot: cast.slot });
    end_cast(state, cast);
}

pub(crate) fn cast_motion(state: &mut State, delta_x: f64, delta_y: f64) {
    let Some(mut cast) = state.cast.take() else {
        return;
    };
    if !cast.mouse || cast.no_direction || matches!(cast.phase, CastPhase::Cancel { .. }) {
        state.cast = Some(cast);
        return;
    }
    cast.cursor.0 += delta_x;
    cast.cursor.1 += delta_y;
    if matches!(cast.phase, CastPhase::Held) {
        let target = mouse_target(&cast);
        move_touch(state, &mut cast, target);
    }
    state.cast = Some(cast);
}

/// Recompute a pad cast's position after an axis or button change.
pub(crate) fn update_cast(state: &mut State) {
    let Some(mut cast) = state.cast.take() else {
        return;
    };
    if matches!(cast.phase, CastPhase::Held) && cast.pad.is_some() {
        let target = pad_target(&cast, state);
        move_touch(state, &mut cast, target);
    }
    state.cast = Some(cast);
}

pub(crate) fn tick_cast(state: &mut State, now: Instant) {
    let Some(mut cast) = state.cast.take() else {
        return;
    };
    match cast.phase {
        CastPhase::Initial {
            from,
            to,
            started,
            duration,
        } => {
            let fraction = fraction(now, started, duration);
            let position = lerp(from, to, fraction);
            move_touch(state, &mut cast, position);
            if fraction >= 1.0 {
                cast.position = to;
                if let Some(cancel_to) = cast.pending_cancel.take() {
                    cast.phase = CastPhase::Cancel {
                        from: to,
                        to: cancel_to,
                        started: now,
                        duration: CANCEL_DURATION,
                    };
                } else if cast.release == CastRelease::Press {
                    state.emit(TouchCommand::Up { slot: cast.slot });
                    end_cast(state, cast);
                    return;
                } else {
                    cast.phase = CastPhase::Held;
                }
            }
        }
        CastPhase::Cancel {
            from,
            to,
            started,
            duration,
        } => {
            let elapsed = now.saturating_duration_since(started);
            let moved = elapsed.min(CANCEL_MOVE);
            let fraction = moved.as_secs_f64() / CANCEL_MOVE.as_secs_f64();
            let mut position = lerp(from, to, fraction.min(1.0));
            if elapsed > CANCEL_MOVE {
                let steps = (elapsed.saturating_sub(CANCEL_MOVE).as_millis() / 5).min(10) as f64;
                position.0 += steps * CANCEL_NUDGE;
            }
            let position = clamp(&cast, position);
            move_touch(state, &mut cast, position);
            if elapsed >= duration {
                state.emit(TouchCommand::Up { slot: cast.slot });
                end_cast(state, cast);
                return;
            }
        }
        CastPhase::Held => {
            if cast.pad.is_some() {
                let target = pad_target(&cast, state);
                move_touch(state, &mut cast, target);
            }
        }
    }
    state.cast = Some(cast);
}

fn end_cast(state: &mut State, cast: CastState) {
    if cast.blocks_pads {
        state.pads_dirty = true;
    }
}

fn move_touch(state: &mut State, cast: &mut CastState, position: (f64, f64)) {
    let position = clamp(cast, position);
    if cast.position != position {
        state.emit(TouchCommand::Motion {
            slot: cast.slot,
            position,
        });
        cast.position = position;
    }
}

fn mouse_target(cast: &CastState) -> (f64, f64) {
    if cast.no_direction {
        return cast.cast_pos;
    }
    let mut delta = (cast.cursor.0 - cast.center.0, cast.cursor.1 - cast.center.1);
    let (sx, sy, radius) = if cast.horizontal_scale >= cast.vertical_scale {
        let ratio = cast.vertical_scale / cast.horizontal_scale;
        (1.0, ratio, cast.cast_radius * ratio)
    } else {
        let ratio = cast.horizontal_scale / cast.vertical_scale;
        (ratio, 1.0, cast.cast_radius * ratio)
    };
    delta = (delta.0 * sx, delta.1 * sy);
    let length = delta.0.hypot(delta.1);
    let offset = if radius <= 0.0 || length == 0.0 {
        (0.0, 0.0)
    } else if length > radius {
        (
            delta.0 / length * cast.drag_radius,
            delta.1 / length * cast.drag_radius,
        )
    } else {
        (
            delta.0 / radius * cast.drag_radius,
            delta.1 / radius * cast.drag_radius,
        )
    };
    clamp(
        cast,
        (cast.cast_pos.0 + offset.0, cast.cast_pos.1 + offset.1),
    )
}

fn pad_target(cast: &CastState, state: &State) -> (f64, f64) {
    let Some(binding) = cast.pad.as_ref() else {
        return cast.cast_pos;
    };
    let (x, y) = match binding {
        DirectionBinding::Button(bind) => (
            f64::from(is_pressed(state, &bind.right) as i8)
                - f64::from(is_pressed(state, &bind.left) as i8),
            f64::from(is_pressed(state, &bind.down) as i8)
                - f64::from(is_pressed(state, &bind.up) as i8),
        ),
        DirectionBinding::JoyStick(bind) => {
            (axis_value(state, &bind.x), -axis_value(state, &bind.y))
        }
    };
    let length = x.hypot(y);
    let (unit_x, unit_y) = if length > 1.0 {
        (x / length, y / length)
    } else {
        (x, y)
    };
    clamp(
        cast,
        (
            cast.cast_pos.0 + unit_x * cast.drag_radius,
            cast.cast_pos.1 + unit_y * cast.drag_radius,
        ),
    )
}

fn release_pads(state: &mut State) {
    let pads = state.pads.drain().collect::<Vec<_>>();
    for (index, pad) in pads {
        state.emit(TouchCommand::Up { slot: pad.slot });
        state.active[index] = false;
    }
}

fn clamp(cast: &CastState, position: (f64, f64)) -> (f64, f64) {
    (
        position.0.clamp(0.0, cast.width - 1.0),
        position.1.clamp(0.0, cast.height - 1.0),
    )
}

fn positive(value: f32) -> f64 {
    let value = f64::from(value);
    if value > 0.0 { value } else { 1.0 }
}

fn fraction(now: Instant, started: Instant, duration: Duration) -> f64 {
    if duration.is_zero() {
        return 1.0;
    }
    (now.saturating_duration_since(started).as_secs_f64() / duration.as_secs_f64()).min(1.0)
}

fn lerp(from: (f64, f64), to: (f64, f64), fraction: f64) -> (f64, f64) {
    (
        from.0 + (to.0 - from.0) * fraction,
        from.1 + (to.1 - from.1) * fraction,
    )
}
