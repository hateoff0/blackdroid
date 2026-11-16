// SPDX-License-Identifier: GPL-3.0-or-later
//! Controller state machines: tap, repeat, multiple-tap, swipe, direction pad, fire, look.

use std::time::Instant;

use bdroid_core::keymap::{
    DirectionBinding, DirectionPadMapping, InputBinding, KeymapProfile, Mapping,
    MouseCastReleaseMode, PadCastReleaseMode, SwipeMapping,
};

use super::{Hold, PadState, RepeatState, Scale, State, TouchCommand, ms};

mod cast;
mod fps;

pub(super) use cast::{
    abort_cast, cast_motion, start_cancel, start_mouse_cast, start_pad_cast, tick_cast, update_cast,
};
pub(super) use fps::{
    apply_relative_motion, enter_fps, exit_fps, release_fps_pending, resume_fps, suspend_fps,
};

pub(super) fn update_mappings(
    profile: &KeymapProfile,
    scale: &Scale,
    state: &mut State,
    now: Instant,
) {
    for (index, mapping) in profile.mappings.iter().enumerate() {
        let was = state.active[index];
        match mapping {
            Mapping::SingleTap(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    let slot = slot(m.pointer_id);
                    let position = scale.position(m.position);
                    state.schedule(now, TouchCommand::Down { slot, position });
                    if !m.sync {
                        state.schedule(now + ms(m.duration), TouchCommand::Up { slot });
                    }
                } else if !pressed && was {
                    state.active[index] = false;
                    if m.sync {
                        state.emit(TouchCommand::Up {
                            slot: slot(m.pointer_id),
                        });
                    }
                }
            }
            Mapping::RepeatTap(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    state.repeats.insert(
                        index,
                        RepeatState {
                            slot: slot(m.pointer_id),
                            position: scale.position(m.position),
                            duration: ms(m.duration),
                            interval: ms(u64::from(m.interval)),
                            next_down: now + ms(u64::from(m.interval)),
                            down_until: None,
                        },
                    );
                } else if !pressed && was {
                    state.active[index] = false;
                    if let Some(repeat) = state.repeats.remove(&index)
                        && repeat.down_until.is_some()
                    {
                        state.emit(TouchCommand::Up { slot: repeat.slot });
                    }
                }
            }
            Mapping::MultipleTap(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    let slot = slot(m.pointer_id);
                    let mut at = now;
                    for item in &m.items {
                        at += ms(item.wait);
                        let position = scale.position(item.position);
                        state.schedule(at, TouchCommand::Down { slot, position });
                        at += ms(item.duration);
                        state.schedule(at, TouchCommand::Up { slot });
                    }
                } else if !pressed && was {
                    state.active[index] = false;
                }
            }
            Mapping::Swipe(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    schedule_swipe(state, scale, m, now);
                } else if !pressed && was {
                    state.active[index] = false;
                }
            }
            Mapping::Fire(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    if !m.preserve_fps_control {
                        suspend_fps(state);
                    }
                    let slot = slot(m.pointer_id);
                    let position = scale.position(m.position);
                    state.emit(TouchCommand::Down { slot, position });
                    state.holds.insert(
                        index,
                        Hold::Fire {
                            slot,
                            position,
                            sensitivity: (m.sensitivity_x, m.sensitivity_y),
                            move_with_look: !m.preserve_fps_control || m.follow_fps_motion,
                            preserves_fps: m.preserve_fps_control,
                        },
                    );
                } else if !pressed && was {
                    state.active[index] = false;
                    if let Some(Hold::Fire {
                        slot,
                        preserves_fps,
                        ..
                    }) = state.holds.remove(&index)
                    {
                        state.emit(TouchCommand::Up { slot });
                        if !preserves_fps && !has_suspending_fire(state) {
                            resume_fps(state);
                        }
                    }
                }
            }
            Mapping::Fps(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    if state.fps.is_some() {
                        exit_fps(state);
                        if let Some(interaction) = &m.interaction {
                            interaction_tap(
                                state,
                                interaction.pointer_id,
                                scale.position(interaction.open_position),
                            );
                        }
                    } else {
                        if let Some(interaction) = &m.interaction
                            && let Some(position) = interaction.close_position
                        {
                            interaction_tap(
                                state,
                                interaction.pointer_id,
                                scale.position(position),
                            );
                        }
                        enter_fps(m, scale, state);
                    }
                } else if !pressed && was {
                    state.active[index] = false;
                }
            }
            Mapping::Observation(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    let slot = slot(m.pointer_id);
                    let anchor = scale.position(m.position);
                    state.emit(TouchCommand::Down {
                        slot,
                        position: anchor,
                    });
                    state.holds.insert(
                        index,
                        Hold::Observation {
                            slot,
                            anchor,
                            start: state.pointer,
                            last: anchor,
                            sensitivity: (m.sensitivity_x, m.sensitivity_y),
                            max_radius: m.max_radius,
                        },
                    );
                } else if !pressed && was {
                    state.active[index] = false;
                    if let Some(Hold::Observation { slot, .. }) = state.holds.remove(&index) {
                        state.emit(TouchCommand::Up { slot });
                    }
                }
            }
            Mapping::DirectionPad(m) => update_direction_pad(index, m, scale, state, now, was),
            Mapping::MouseCastSpell(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    let same = state.cast.as_ref().is_some_and(|cast| cast.index == index);
                    if same && m.release_mode == MouseCastReleaseMode::OnSecondPress {
                        abort_cast(state);
                    } else {
                        start_mouse_cast(index, m, scale, state, now);
                    }
                } else if !pressed && was {
                    state.active[index] = false;
                    let same = state
                        .cast
                        .as_ref()
                        .is_some_and(|cast| cast.index == index && !cast.canceling());
                    if same && m.release_mode == MouseCastReleaseMode::OnRelease {
                        abort_cast(state);
                    }
                }
            }
            Mapping::PadCastSpell(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    let same = state.cast.as_ref().is_some_and(|cast| cast.index == index);
                    if same && m.release_mode == PadCastReleaseMode::OnSecondPress {
                        abort_cast(state);
                    } else {
                        start_pad_cast(index, m, scale, state);
                    }
                } else if !pressed && was {
                    state.active[index] = false;
                    let same = state
                        .cast
                        .as_ref()
                        .is_some_and(|cast| cast.index == index && !cast.canceling());
                    if same && m.release_mode == PadCastReleaseMode::OnRelease {
                        abort_cast(state);
                    }
                }
            }
            Mapping::CancelCast(m) => {
                let pressed = is_pressed(state, &m.bind);
                if pressed && !was {
                    state.active[index] = true;
                    start_cancel(m, scale, state, now);
                } else if !pressed && was {
                    state.active[index] = false;
                }
            }
            Mapping::Unsupported { .. } => {}
        }
    }
    // Pad casts read the direction bindings on every edge, not only when their
    // own trigger changes.
    update_cast(state);
}

fn has_suspending_fire(state: &State) -> bool {
    state.holds.values().any(|hold| {
        matches!(
            hold,
            Hold::Fire {
                preserves_fps: false,
                ..
            }
        )
    })
}

fn interaction_tap(state: &mut State, pointer_id: u64, position: (f64, f64)) {
    let slot = slot(pointer_id);
    state.emit(TouchCommand::Down { slot, position });
    state.emit(TouchCommand::Up { slot });
}

fn schedule_swipe(state: &mut State, scale: &Scale, mapping: &SwipeMapping, now: Instant) {
    let Some(first) = mapping.positions.first() else {
        return;
    };
    let slot = slot(mapping.pointer_id);
    let points = mapping
        .positions
        .iter()
        .map(|position| scale.position(*position))
        .collect::<Vec<_>>();
    state.schedule(
        now,
        TouchCommand::Down {
            slot,
            position: scale.position(*first),
        },
    );
    let mut elapsed = 0u64;
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let steps = (mapping.duration / 8).clamp(1, 25);
        for step in 1..=steps {
            let fraction = step as f64 / steps as f64;
            let position = (
                from.0 + (to.0 - from.0) * fraction,
                from.1 + (to.1 - from.1) * fraction,
            );
            let at = elapsed + mapping.duration * step / steps;
            state.schedule(now + ms(at), TouchCommand::Motion { slot, position });
        }
        elapsed += mapping.duration;
    }
    state.schedule(now + ms(elapsed), TouchCommand::Up { slot });
}

/// Ignore stick drift and small trigger noise before a direction pad moves.
const GAMEPAD_DEADZONE: f64 = 0.15;

fn update_direction_pad(
    index: usize,
    mapping: &DirectionPadMapping,
    scale: &Scale,
    state: &mut State,
    now: Instant,
    was: bool,
) {
    if state.cast.as_ref().is_some_and(|cast| cast.blocks_pads) {
        // A blocking pad cast lifted this pad and owns the direction input
        // until it ends; `pads_dirty` restarts it afterwards.
        if let Some(pad) = state.pads.remove(&index) {
            state.emit(TouchCommand::Up { slot: pad.slot });
        }
        state.active[index] = false;
        return;
    }
    let (x, mut y, any_pressed) = match &mapping.bind {
        DirectionBinding::Button {
            up,
            down,
            left,
            right,
        } => {
            let up_pressed = is_pressed(state, up);
            let down_pressed = is_pressed(state, down);
            let left_pressed = is_pressed(state, left);
            let right_pressed = is_pressed(state, right);
            (
                f64::from(right_pressed as i8) - f64::from(left_pressed as i8),
                f64::from(down_pressed as i8) - f64::from(up_pressed as i8),
                up_pressed || down_pressed || left_pressed || right_pressed,
            )
        }
        DirectionBinding::JoyStick { x, y } => {
            let x = axis_value(state, x);
            // Bevy/gilrs Y is up-positive; direction pads use screen
            // coordinates where up is negative.
            let y = -axis_value(state, y);
            (x, y, x != 0.0 || y != 0.0)
        }
    };
    let slot = slot(mapping.pointer_id);
    let center = scale.position(mapping.position);

    if !any_pressed {
        if let Some(pad) = state.pads.remove(&index) {
            state.emit(TouchCommand::Up { slot: pad.slot });
        }
        state.active[index] = false;
        return;
    }

    if y < 0.0
        && mapping
            .up_boost_key
            .as_ref()
            .is_some_and(|boost| is_pressed(state, boost))
    {
        y *= f64::from(mapping.up_boost_scale);
    }
    let offset = dpad_offset(x, y, mapping, scale);
    let target = (center.0 + offset.0, center.1 + offset.1);

    if !was {
        if target == center {
            // Opposite directions cancel before the pad ever moved.
            return;
        }
        state.active[index] = true;
        state.emit(TouchCommand::Down {
            slot,
            position: center,
        });
        let initial = ms(mapping.initial_duration);
        let done = initial.is_zero();
        if done {
            state.emit(TouchCommand::Motion {
                slot,
                position: target,
            });
        }
        state.pads.insert(
            index,
            PadState {
                slot,
                center,
                target,
                last: if done { target } else { center },
                initial: offset,
                started: now,
                duration: initial,
                done,
            },
        );
        return;
    }

    let mut command = None;
    if let Some(pad) = state.pads.get_mut(&index) {
        pad.target = target;
        if pad.done && pad.last != target {
            pad.last = target;
            command = Some(TouchCommand::Motion {
                slot: pad.slot,
                position: target,
            });
        }
    }
    if let Some(command) = command {
        state.emit(command);
    }
}

fn axis_value(state: &State, name: &str) -> f64 {
    let value = state.axes.get(name).copied().unwrap_or(0.0);
    if value.abs() < GAMEPAD_DEADZONE {
        0.0
    } else {
        value
    }
}

fn dpad_offset(x: f64, y: f64, mapping: &DirectionPadMapping, scale: &Scale) -> (f64, f64) {
    let max_x = f64::from(mapping.max_offset_x.max(0.0));
    let max_y = f64::from(mapping.max_offset_y.max(0.0));
    let length = x.hypot(y);
    let (unit_x, unit_y) = if length > 1.0 {
        (x / length, y / length)
    } else {
        (x, y)
    };
    scale.offset(unit_x * max_x, unit_y * max_y)
}

pub(super) fn update_repeats(state: &mut State, now: Instant) {
    let mut commands = Vec::new();
    for repeat in state.repeats.values_mut() {
        if let Some(until) = repeat.down_until
            && now >= until
        {
            repeat.down_until = None;
            repeat.next_down += repeat.interval.max(repeat.duration);
            commands.push(TouchCommand::Up { slot: repeat.slot });
        }
        if repeat.down_until.is_none() && now >= repeat.next_down {
            repeat.down_until = Some(repeat.next_down + repeat.duration);
            commands.push(TouchCommand::Down {
                slot: repeat.slot,
                position: repeat.position,
            });
        }
    }
    for command in commands {
        state.emit(command);
    }
}

pub(super) fn update_pads(state: &mut State, now: Instant) {
    let mut commands = Vec::new();
    for pad in state.pads.values_mut() {
        if pad.done {
            continue;
        }
        let elapsed = now.saturating_duration_since(pad.started).as_secs_f64();
        let total = pad.duration.as_secs_f64();
        let fraction = if total > 0.0 {
            (elapsed / total).min(1.0)
        } else {
            1.0
        };
        let position = (
            pad.center.0 + pad.initial.0 * fraction,
            pad.center.1 + pad.initial.1 * fraction,
        );
        if pad.last != position {
            pad.last = position;
            commands.push(TouchCommand::Motion {
                slot: pad.slot,
                position,
            });
        }
        if fraction >= 1.0 {
            pad.done = true;
            if pad.last != pad.target {
                pad.last = pad.target;
                commands.push(TouchCommand::Motion {
                    slot: pad.slot,
                    position: pad.target,
                });
            }
        }
    }
    for command in commands {
        state.emit(command);
    }
}

fn is_pressed(state: &State, binding: &InputBinding) -> bool {
    binding.is_pressed(|input| state.pressed.contains(input))
}

pub(super) fn slot(pointer_id: u64) -> u32 {
    u32::try_from(pointer_id).unwrap_or(u32::MAX)
}
