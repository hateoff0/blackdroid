// SPDX-License-Identifier: GPL-3.0-or-later
//! FPS mouse-look: pointer-locked relative motion with boundary recentering.
//!
//! `Single` lifts and re-downs the same touch at the mapping position. `Dual`
//! hands the look over to a second pointer before lifting the first, avoiding
//! the Up/Down gap at the screen edge.

use std::time::{Duration, Instant};

use bdroid_core::keymap::{FpsDualStrategy, FpsMapping, FpsPointer, FpsTouchMode};

use super::super::{FpsState, Hold, PendingFpsTouch, Scale, State, TouchCommand};
use super::slot;

pub(crate) fn enter_fps(mapping: &FpsMapping, scale: &Scale, state: &mut State) {
    let center = clamp_margin(scale.position(mapping.position), scale.width, scale.height);
    let active = slot(mapping.pointer_id);
    let (other_slot, touch_mode) = match mapping.touch_mode {
        FpsTouchMode::Dual {
            another_pointer_id, ..
        } if another_pointer_id != mapping.pointer_id => {
            (Some(slot(another_pointer_id)), mapping.touch_mode)
        }
        FpsTouchMode::Dual { .. } => (None, FpsTouchMode::Single { interval: 0 }),
        single @ FpsTouchMode::Single { .. } => (None, single),
    };
    if mapping.pointer == FpsPointer::Touch {
        state.emit(TouchCommand::Down {
            slot: active,
            position: center,
        });
    }
    state.fps = Some(FpsState {
        slot: active,
        other_slot,
        primary_slot: active,
        touch_mode,
        pointer: mapping.pointer,
        pending: None,
        suspended: false,
        recenter: mapping.recenter,
        center,
        position: center,
        sensitivity: (mapping.sensitivity_x, mapping.sensitivity_y),
        acceleration: mapping.acceleration,
        knee: mapping.knee,
        last_motion: None,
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
        if fps.pointer == FpsPointer::Mouse {
            return;
        }
        // A suspending fire already lifted the look touch; an Up here would
        // release another mapping that shares the slot.
        if fps.suspended {
            return;
        }
        match fps.pending {
            Some(PendingFpsTouch::Release { old_slot, .. }) => {
                state.emit(TouchCommand::Up { slot: old_slot });
            }
            // The single-interval touch is already up; an Up here would release
            // another mapping that shares the slot.
            Some(PendingFpsTouch::Restore { .. }) => return,
            None => {}
        }
        state.emit(TouchCommand::Up { slot: fps.slot });
    }
}

pub(crate) fn apply_relative_motion(
    state: &mut State,
    scale: &Scale,
    delta_x: f64,
    delta_y: f64,
    now: Instant,
) {
    move_fire_touches(state, scale, delta_x, delta_y);
    let Some(mut fps) = state
        .fps
        .filter(|fps| fps.pointer == FpsPointer::Touch && !fps.suspended)
    else {
        return;
    };
    let delta = accelerated_delta(&mut fps, delta_x, delta_y, now);
    let delta = cap_delta(&fps, delta);
    if let Some(pending) = fps.pending {
        if now < pending.at() {
            let remaining = cap_delta(
                &fps,
                (
                    pending.remaining().0 + delta.0,
                    pending.remaining().1 + delta.1,
                ),
            );
            fps.pending = Some(pending.with_remaining(remaining));
            state.fps = Some(fps);
            return;
        }
        fps.pending = None;
        let remaining = pending.remaining();
        match pending {
            PendingFpsTouch::Release { old_slot, .. } => {
                state.emit(TouchCommand::Up { slot: old_slot });
            }
            PendingFpsTouch::Restore { slot, .. } => {
                state.emit(TouchCommand::Down {
                    slot,
                    position: fps.center,
                });
            }
        }
        apply_delta(
            state,
            &mut fps,
            (remaining.0 + delta.0, remaining.1 + delta.1),
            now,
        );
        state.fps = Some(fps);
        return;
    }
    apply_delta(state, &mut fps, delta, now);
    state.fps = Some(fps);
}

/// Move every active fire touch that opted into following the look.
fn move_fire_touches(state: &mut State, scale: &Scale, delta_x: f64, delta_y: f64) {
    let mut motions = Vec::new();
    for hold in state.holds.values_mut() {
        let Hold::Fire {
            slot,
            position,
            sensitivity,
            move_with_look,
            ..
        } = hold
        else {
            continue;
        };
        if !*move_with_look {
            continue;
        }
        let next = (
            (position.0 + delta_x * f64::from(sensitivity.0)).clamp(0.0, scale.width - 1.0),
            (position.1 + delta_y * f64::from(sensitivity.1)).clamp(0.0, scale.height - 1.0),
        );
        *position = next;
        motions.push((*slot, next));
    }
    for (slot, position) in motions {
        state.emit(TouchCommand::Motion { slot, position });
    }
}

/// Lift the look touch and ignore look motion while a fire mapping with
/// `preserve_fps_control: false` is held.
pub(crate) fn suspend_fps(state: &mut State) {
    let Some(mut fps) = state.fps.take() else {
        return;
    };
    if fps.suspended {
        state.fps = Some(fps);
        return;
    }
    fps.suspended = true;
    if fps.pointer == FpsPointer::Touch {
        match fps.pending.take() {
            Some(PendingFpsTouch::Release { old_slot, .. }) => {
                state.emit(TouchCommand::Up { slot: old_slot });
                state.emit(TouchCommand::Up { slot: fps.slot });
            }
            // The single-interval touch is already up; an Up here would release
            // another mapping that shares the slot.
            Some(PendingFpsTouch::Restore { .. }) => {}
            None => {
                state.emit(TouchCommand::Up { slot: fps.slot });
            }
        }
    }
    fps.pending = None;
    fps.last_motion = None;
    state.fps = Some(fps);
}

/// Re-down the look touch at its mapping position and resume look motion.
pub(crate) fn resume_fps(state: &mut State) {
    let Some(mut fps) = state.fps.take() else {
        return;
    };
    if !fps.suspended {
        state.fps = Some(fps);
        return;
    }
    fps.suspended = false;
    fps.pending = None;
    fps.position = fps.center;
    fps.last_motion = None;
    if fps.pointer == FpsPointer::Touch {
        if fps.slot != fps.primary_slot {
            fps.other_slot = Some(fps.slot);
            fps.slot = fps.primary_slot;
        }
        state.emit(TouchCommand::Down {
            slot: fps.slot,
            position: fps.center,
        });
    }
    state.fps = Some(fps);
}

/// Linear `delta * sensitivity`, optionally boosted past `knee`.
///
/// `dt` is clamped to 1..50 ms so a long stall cannot inflate the speed and a
/// very high report rate cannot make the curve feel different.
fn accelerated_delta(fps: &mut FpsState, delta_x: f64, delta_y: f64, now: Instant) -> (f64, f64) {
    let scaled = (
        delta_x * f64::from(fps.sensitivity.0),
        delta_y * f64::from(fps.sensitivity.1),
    );
    let acceleration = f64::from(fps.acceleration);
    if acceleration <= 0.0 || fps.knee <= 0.0 {
        fps.last_motion = Some(now);
        return scaled;
    }
    let factor = match fps.last_motion {
        Some(last) => {
            let dt = now
                .saturating_duration_since(last)
                .as_secs_f64()
                .clamp(0.001, 0.050);
            let speed = scaled.0.hypot(scaled.1) / dt;
            let knee = f64::from(fps.knee);
            1.0 + acceleration * ((speed - knee) / knee).clamp(0.0, 1.0)
        }
        // The first motion after the toggle has no speed baseline.
        None => 1.0,
    };
    fps.last_motion = Some(now);
    (scaled.0 * factor, scaled.1 * factor)
}

/// Bound one frame's delta to twice the centre-to-edge distance.
///
/// Normal flicks pass through unchanged. A stalled frame can cross the
/// rectangle at most twice, and `apply_delta` turns the second crossing into a
/// clamp instead of another lift/re-down.
fn cap_delta(fps: &FpsState, delta: (f64, f64)) -> (f64, f64) {
    let (min, max) = fps_bounds(fps);
    (
        delta
            .0
            .clamp(2.0 * (min.0 - fps.center.0), 2.0 * (max.0 - fps.center.0)),
        delta
            .1
            .clamp(2.0 * (min.1 - fps.center.1), 2.0 * (max.1 - fps.center.1)),
    )
}

pub(crate) fn release_fps_pending(state: &mut State, now: Instant) {
    let Some(mut fps) = state.fps.filter(|fps| fps.pointer == FpsPointer::Touch) else {
        return;
    };
    let Some(pending) = fps.pending else {
        return;
    };
    if now < pending.at() {
        return;
    }
    fps.pending = None;
    let remaining = pending.remaining();
    match pending {
        PendingFpsTouch::Release { old_slot, .. } => {
            state.emit(TouchCommand::Up { slot: old_slot });
        }
        PendingFpsTouch::Restore { slot, .. } => {
            state.emit(TouchCommand::Down {
                slot,
                position: fps.center,
            });
        }
    }
    apply_delta(state, &mut fps, remaining, now);
    state.fps = Some(fps);
}

fn apply_delta(state: &mut State, fps: &mut FpsState, remaining: (f64, f64), now: Instant) {
    let mut remaining = cap_delta(fps, remaining);
    let mut position = fps.position;
    let mut recentered = false;
    for _ in 0..4 {
        if remaining == (0.0, 0.0) {
            break;
        }
        let (min, max) = fps_bounds(fps);
        match first_crossing(position, remaining, min, max) {
            Some((boundary, rest)) => {
                state.emit(TouchCommand::Motion {
                    slot: fps.slot,
                    position: boundary,
                });
                if !fps.recenter {
                    // Clamp instead of Up/Down: some games read the re-down as a
                    // double-tap and fire.
                    position = boundary;
                    break;
                }
                if recentered {
                    // One lift/re-down per frame; clamp the rest at the edge.
                    position = boundary;
                    break;
                }
                if let Some(other) = fps.other_slot {
                    let old = fps.slot;
                    state.emit(TouchCommand::Down {
                        slot: other,
                        position: fps.center,
                    });
                    fps.slot = other;
                    fps.other_slot = Some(old);
                    position = fps.center;
                    match dual_strategy(fps.touch_mode) {
                        Some(FpsDualStrategy::Overlap)
                        | Some(FpsDualStrategy::Delay { interval: 0 }) => {
                            state.emit(TouchCommand::Up { slot: old });
                            remaining = rest;
                        }
                        Some(FpsDualStrategy::Delay { interval }) => {
                            fps.pending = Some(PendingFpsTouch::Release {
                                old_slot: old,
                                at: now + Duration::from_millis(interval),
                                remaining: rest,
                            });
                            remaining = (0.0, 0.0);
                        }
                        None => {
                            state.emit(TouchCommand::Up { slot: old });
                            remaining = rest;
                        }
                    }
                } else {
                    let interval = match fps.touch_mode {
                        FpsTouchMode::Single { interval } => interval,
                        FpsTouchMode::Dual { .. } => 0,
                    };
                    state.emit(TouchCommand::Up { slot: fps.slot });
                    position = fps.center;
                    if interval > 0 {
                        fps.pending = Some(PendingFpsTouch::Restore {
                            slot: fps.slot,
                            at: now + Duration::from_millis(interval),
                            remaining: rest,
                        });
                        remaining = (0.0, 0.0);
                    } else {
                        state.emit(TouchCommand::Down {
                            slot: fps.slot,
                            position,
                        });
                        remaining = rest;
                    }
                }
                recentered = true;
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
}

fn dual_strategy(mode: FpsTouchMode) -> Option<FpsDualStrategy> {
    if let FpsTouchMode::Dual { strategy, .. } = mode {
        Some(strategy)
    } else {
        None
    }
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
    if !t.is_finite() || t <= 0.0 || t >= 1.0 {
        return None;
    }
    let t = t.max(0.0);
    let boundary = (position.0 + delta.0 * t, position.1 + delta.1 * t);
    let rest = (delta.0 * (1.0 - t), delta.1 * (1.0 - t));
    Some((boundary, rest))
}
