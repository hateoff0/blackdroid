// SPDX-License-Identifier: GPL-3.0-or-later
//! scrcpy-mask controllers translated into `wl_touch` events.
//!
//! The engine is pure: it consumes key/button edges and pointer positions and
//! produces [`TouchCommand`]s in guest coordinates. The shell applies them to
//! the seat. Timed controllers (taps, swipes, repeats, direction-pad swipes)
//! are driven by [`Keymap::tick`], which the main loop calls once per frame.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use bdroid_core::keymap::{
    DirectionBinding, FpsPointer, FpsTouchMode, InputBinding, InputId, KeymapProfile, Mapping,
    Position,
};

mod controllers;

use controllers::{
    abort_cast as abort_active_cast, apply_relative_motion, cast_motion, exit_fps,
    release_fps_pending, resume_fps, suspend_fps, tick_cast, update_mappings, update_pads,
    update_repeats,
};

/// One synthesized touch event, in guest logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchCommand {
    Down { slot: u32, position: (f64, f64) },
    Motion { slot: u32, position: (f64, f64) },
    Up { slot: u32 },
}

pub struct Keymap {
    profile: KeymapProfile,
    scale: Scale,
    bound: HashSet<InputId>,
    /// Android has an editor focused: bindings pause and the keyboard reaches it.
    suspended: bool,
    state: State,
}

impl Keymap {
    pub fn new(profile: KeymapProfile, guest_size: (i32, i32)) -> Self {
        let mut bound = HashSet::new();
        for mapping in &profile.mappings {
            match mapping {
                Mapping::SingleTap(m) => extend(&mut bound, &m.bind),
                Mapping::RepeatTap(m) => extend(&mut bound, &m.bind),
                Mapping::MultipleTap(m) => extend(&mut bound, &m.bind),
                Mapping::Swipe(m) => extend(&mut bound, &m.bind),
                Mapping::Fire(m) => extend(&mut bound, &m.bind),
                Mapping::Fps(m) => extend(&mut bound, &m.bind),
                Mapping::Observation(m) => extend(&mut bound, &m.bind),
                Mapping::DirectionPad(m) => {
                    if let DirectionBinding::Button(bind) = &m.bind {
                        for binding in bind.buttons() {
                            extend(&mut bound, binding);
                        }
                    }
                    if let Some(boost) = &m.up_boost_key {
                        extend(&mut bound, boost);
                    }
                }
                Mapping::MouseCastSpell(m) => extend(&mut bound, &m.bind),
                Mapping::PadCastSpell(m) => {
                    extend(&mut bound, &m.bind);
                    if let DirectionBinding::Button(bind) = &m.pad_bind {
                        for binding in bind.buttons() {
                            extend(&mut bound, binding);
                        }
                    }
                }
                Mapping::CancelCast(m) => extend(&mut bound, &m.bind),
                Mapping::Unsupported { .. } => {}
            }
        }
        let active = vec![false; profile.mappings.len()];
        let mouse = profile.mouse_touch_slot().map(|slot| MouseTouchState {
            slot,
            position: (0.0, 0.0),
            down: false,
        });
        Self {
            scale: Scale::new(&profile, guest_size),
            profile,
            bound,
            suspended: false,
            state: State {
                pressed: HashSet::new(),
                active,
                pads: HashMap::new(),
                repeats: HashMap::new(),
                holds: HashMap::new(),
                queue: Vec::new(),
                down: HashMap::new(),
                pointer: (0.0, 0.0),
                axes: HashMap::new(),
                fps: None,
                mouse,
                cast: None,
                pads_dirty: false,
                seq: 0,
                out: Vec::new(),
            },
        }
    }

    pub fn profile(&self) -> &KeymapProfile {
        &self.profile
    }

    /// True when the input belongs to any mapping, so the shell must not forward
    /// it to the guest keyboard or pointer.
    pub fn intercepts(&self, input: &InputId) -> bool {
        !self.suspended && self.bound.contains(input)
    }

    pub fn press(&mut self, input: InputId, now: Instant) {
        if self.suspended || !self.state.pressed.insert(input) {
            return;
        }
        update_mappings(&self.profile, &self.scale, &mut self.state, now);
        self.state.flush(now);
    }

    pub fn release(&mut self, input: InputId, now: Instant) {
        if self.suspended || !self.state.pressed.remove(&input) {
            return;
        }
        update_mappings(&self.profile, &self.scale, &mut self.state, now);
        self.state.flush(now);
    }

    /// Feed a normalized gamepad axis (`-1..=1`). Only `JoyStick` direction
    /// pads read axes; button bindings keep using `press`/`release`.
    pub fn axis(&mut self, name: &str, value: f64, now: Instant) {
        if self.suspended {
            return;
        }
        let value = value.clamp(-1.0, 1.0);
        if self.state.axes.get(name).copied() == Some(value) {
            return;
        }
        self.state.axes.insert(name.to_owned(), value);
        update_mappings(&self.profile, &self.scale, &mut self.state, now);
        self.state.flush(now);
    }

    /// Feed the current pointer position; active `Observation` mappings follow it.
    pub fn pointer_motion(&mut self, position: (f64, f64)) {
        self.state.pointer = position;
        if let Some(mouse) = self.state.mouse.as_mut() {
            mouse.position = position;
        }
        if self.suspended {
            return;
        }
        let mouse_motion = self
            .state
            .mouse
            .and_then(|mouse| mouse.down.then_some(mouse.slot));
        if let Some(slot) = mouse_motion {
            self.state.emit(TouchCommand::Motion { slot, position });
        }
        let mut motions = Vec::new();
        for hold in self.state.holds.values_mut() {
            if let Hold::Observation {
                slot,
                anchor,
                start,
                last,
                sensitivity,
                max_radius,
            } = hold
            {
                let mut delta = (
                    (position.0 - start.0) * f64::from(sensitivity.0),
                    (position.1 - start.1) * f64::from(sensitivity.1),
                );
                let radius = f64::from(*max_radius);
                let length = delta.0.hypot(delta.1);
                if radius > 0.0 && length > radius {
                    delta = (delta.0 / length * radius, delta.1 / length * radius);
                }
                let next = (anchor.0 + delta.0, anchor.1 + delta.1);
                if *last != next {
                    *last = next;
                    motions.push((*slot, next));
                }
            }
        }
        for (slot, position) in motions {
            self.state.emit(TouchCommand::Motion { slot, position });
        }
    }

    /// True when the profile turns the host mouse into one absolute touch.
    pub fn mouse_as_touch(&self) -> bool {
        !self.suspended && self.state.mouse.is_some()
    }

    /// True while the mouse touch is held down.
    pub fn mouse_touch_down(&self) -> bool {
        !self.suspended && self.state.mouse.is_some_and(|mouse| mouse.down)
    }

    /// Press the left button: down at the last host position.
    pub fn mouse_down(&mut self) {
        if self.suspended {
            return;
        }
        let Some(mouse) = self.state.mouse.as_mut() else {
            return;
        };
        if mouse.down {
            return;
        }
        mouse.down = true;
        let slot = mouse.slot;
        let position = mouse.position;
        self.state.emit(TouchCommand::Down { slot, position });
    }

    /// Release the left button, or lift the touch on Escape and focus loss.
    pub fn mouse_up(&mut self) {
        let Some(mouse) = self.state.mouse.as_mut() else {
            return;
        };
        if !mouse.down {
            return;
        }
        mouse.down = false;
        let slot = mouse.slot;
        self.state.emit(TouchCommand::Up { slot });
    }

    /// True while an FPS mapping or a captured cast owns the host pointer.
    pub fn wants_pointer_lock(&self) -> bool {
        !self.suspended
            && (self.state.fps.is_some()
                || self
                    .state
                    .cast
                    .as_ref()
                    .is_some_and(CastState::captures_pointer))
    }

    /// True while a directional cast is held, including its cancel animation.
    pub fn cast_active(&self) -> bool {
        self.state.cast.is_some()
    }

    /// Drop the active cast without waiting for its release mode.
    pub fn abort_cast(&mut self) {
        abort_active_cast(&mut self.state);
    }

    pub fn fps_pointer(&self) -> Option<FpsPointer> {
        if self.suspended {
            return None;
        }
        self.state.fps.map(|fps| fps.pointer)
    }

    /// True when the loaded profile wants the native relative pointer for any FPS mapping.
    pub fn has_mouse_fps(&self) -> bool {
        self.profile.uses_mouse_fps()
    }

    /// True when the profile has a `G-*` binding or a `JoyStick` direction pad.
    pub fn uses_gamepad(&self) -> bool {
        self.profile.uses_gamepad()
    }

    /// Scaled relative delta for the native pointer; `None` when touch mode owns the look.
    pub fn mouse_delta(&self, delta_x: f64, delta_y: f64) -> Option<(i16, i16)> {
        if self.suspended {
            return None;
        }
        let fps = self
            .state
            .fps
            .filter(|fps| fps.pointer == FpsPointer::Mouse && !fps.suspended)?;
        let dx = delta_x * f64::from(fps.sensitivity.0);
        let dy = delta_y * f64::from(fps.sensitivity.1);
        Some((
            dx.clamp(-32768.0, 32767.0) as i16,
            dy.clamp(-32768.0, 32767.0) as i16,
        ))
    }

    /// Leave FPS mode without waiting for the toggle binding.
    pub fn exit_fps(&mut self) {
        exit_fps(&mut self.state);
    }

    /// Feed relative pointer motion while the cursor is locked.
    pub fn relative_motion(&mut self, delta_x: f64, delta_y: f64, now: Instant) {
        if self.suspended {
            return;
        }
        // The host cursor is hidden while captured, so keep a virtual cursor for
        // a cast that starts in the middle of FPS look.
        if self.wants_pointer_lock() {
            self.state.pointer.0 += delta_x;
            self.state.pointer.1 += delta_y;
        }
        apply_relative_motion(&mut self.state, &self.scale, delta_x, delta_y, now);
        cast_motion(&mut self.state, delta_x, delta_y);
    }

    /// Advance timed controllers and return everything that is due.
    pub fn tick(&mut self, now: Instant) {
        if self.suspended {
            return;
        }
        release_fps_pending(&mut self.state, now);
        update_repeats(&mut self.state, now);
        update_pads(&mut self.state, now);
        tick_cast(&mut self.state, now);
        if self.state.pads_dirty {
            // A blocking pad cast ended; restart any direction pad whose
            // buttons are still held without waiting for a new input edge.
            self.state.pads_dirty = false;
            update_mappings(&self.profile, &self.scale, &mut self.state, now);
        }
        self.state.flush(now);
    }

    /// Focus loss or shutdown: drop pending work and lift every touch.
    pub fn release_all(&mut self) {
        self.state.fps = None;
        self.release_controls();
    }

    /// Pause bindings while an Android editor owns the physical keyboard.
    /// FPS state is kept suspended so closing the editor restores the look touch.
    pub fn set_suspended(&mut self, suspended: bool) {
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        if suspended {
            suspend_fps(&mut self.state);
            self.release_controls();
        } else {
            resume_fps(&mut self.state);
        }
    }

    fn release_controls(&mut self) {
        self.state.queue.clear();
        let slots = self.state.down.keys().copied().collect::<Vec<_>>();
        for slot in slots {
            self.state.out.push(TouchCommand::Up { slot });
        }
        self.state.down.clear();
        self.state.pressed.clear();
        self.state.active.fill(false);
        self.state.pads.clear();
        self.state.repeats.clear();
        self.state.holds.clear();
        self.state.axes.clear();
        self.state.cast = None;
        self.state.pads_dirty = false;
        if let Some(mouse) = self.state.mouse.as_mut() {
            mouse.down = false;
        }
    }

    pub fn drain(&mut self) -> Vec<TouchCommand> {
        std::mem::take(&mut self.state.out)
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn extend(bound: &mut HashSet<InputId>, binding: &InputBinding) {
    bound.extend(binding.buttons().iter().cloned());
}

#[derive(Clone, Copy)]
struct Scale {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Scale {
    fn new(profile: &KeymapProfile, guest_size: (i32, i32)) -> Self {
        let width = f64::from(guest_size.0.max(1));
        let height = f64::from(guest_size.1.max(1));
        Self {
            x: width / f64::from(profile.original_size.width),
            y: height / f64::from(profile.original_size.height),
            width,
            height,
        }
    }

    fn position(&self, position: Position) -> (f64, f64) {
        (
            (f64::from(position.x) * self.x).clamp(0.0, self.width - 1.0),
            (f64::from(position.y) * self.y).clamp(0.0, self.height - 1.0),
        )
    }

    fn offset(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.x, y * self.y)
    }
}

struct State {
    pressed: HashSet<InputId>,
    active: Vec<bool>,
    pads: HashMap<usize, PadState>,
    repeats: HashMap<usize, RepeatState>,
    holds: HashMap<usize, Hold>,
    queue: Vec<Scheduled>,
    down: HashMap<u32, usize>,
    pointer: (f64, f64),
    axes: HashMap<String, f64>,
    fps: Option<FpsState>,
    mouse: Option<MouseTouchState>,
    cast: Option<CastState>,
    /// A blocking pad cast ended; direction pads must be re-evaluated even
    /// without a new input event.
    pads_dirty: bool,
    seq: u64,
    out: Vec<TouchCommand>,
}

#[derive(Clone, Copy)]
struct MouseTouchState {
    slot: u32,
    position: (f64, f64),
    down: bool,
}

/// One active directional cast. Only one cast exists at a time.
struct CastState {
    index: usize,
    slot: u32,
    position: (f64, f64),
    center: (f64, f64),
    cast_pos: (f64, f64),
    /// Virtual pointer position while the host cursor is captured.
    cursor: (f64, f64),
    drag_radius: f64,
    cast_radius: f64,
    horizontal_scale: f64,
    vertical_scale: f64,
    release: CastRelease,
    no_direction: bool,
    mouse: bool,
    blocks_pads: bool,
    phase: CastPhase,
    /// A cancel request arrived during the initial swipe.
    pending_cancel: Option<(f64, f64)>,
    pad: Option<DirectionBinding>,
    width: f64,
    height: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CastRelease {
    Press,
    Release,
    SecondPress,
}

#[derive(Clone, Copy)]
enum CastPhase {
    Initial {
        from: (f64, f64),
        to: (f64, f64),
        started: Instant,
        duration: Duration,
    },
    Held,
    Cancel {
        from: (f64, f64),
        to: (f64, f64),
        started: Instant,
        duration: Duration,
    },
}

impl CastState {
    /// The host pointer must stay locked while the cast follows relative motion.
    /// Cancelling releases the cursor before the cancel animation finishes.
    fn captures_pointer(&self) -> bool {
        self.mouse
            && !self.no_direction
            && self.release != CastRelease::Press
            && self.pending_cancel.is_none()
            && !self.canceling()
    }

    fn canceling(&self) -> bool {
        matches!(self.phase, CastPhase::Cancel { .. })
    }
}

impl State {
    fn emit(&mut self, command: TouchCommand) {
        match command {
            TouchCommand::Down { slot, position } => {
                let count = self.down.entry(slot).or_insert(0);
                if *count == 0 {
                    self.out.push(TouchCommand::Down { slot, position });
                }
                *count += 1;
            }
            TouchCommand::Up { slot } => {
                let Some(count) = self.down.get_mut(&slot) else {
                    return;
                };
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.down.remove(&slot);
                    self.out.push(TouchCommand::Up { slot });
                }
            }
            TouchCommand::Motion { slot, position } => {
                if self.down.contains_key(&slot) {
                    self.out.push(TouchCommand::Motion { slot, position });
                }
            }
        }
    }

    fn schedule(&mut self, due: Instant, command: TouchCommand) {
        self.seq += 1;
        self.queue.push(Scheduled {
            due,
            seq: self.seq,
            command,
        });
    }

    fn flush(&mut self, now: Instant) {
        let mut due = Vec::new();
        let mut rest = Vec::new();
        for item in self.queue.drain(..) {
            if item.due <= now {
                due.push(item);
            } else {
                rest.push(item);
            }
        }
        due.sort_by_key(|item| (item.due, item.seq));
        self.queue = rest;
        for item in due {
            self.emit(item.command);
        }
    }
}

struct Scheduled {
    due: Instant,
    seq: u64,
    command: TouchCommand,
}

struct RepeatState {
    slot: u32,
    position: (f64, f64),
    duration: Duration,
    interval: Duration,
    next_down: Instant,
    down_until: Option<Instant>,
}

#[derive(Clone, Copy)]
struct PadState {
    slot: u32,
    center: (f64, f64),
    target: (f64, f64),
    last: (f64, f64),
    initial: (f64, f64),
    started: Instant,
    duration: Duration,
    done: bool,
}

#[derive(Clone, Copy)]
struct FpsState {
    slot: u32,
    other_slot: Option<u32>,
    primary_slot: u32,
    touch_mode: FpsTouchMode,
    pointer: FpsPointer,
    pending: Option<PendingFpsTouch>,
    /// A fire mapping with `preserve_fps_control: false` lifted the look touch
    /// and asked for motion to be ignored until it is released.
    suspended: bool,
    recenter: bool,
    center: (f64, f64),
    position: (f64, f64),
    sensitivity: (f32, f32),
    acceleration: f32,
    knee: f32,
    last_motion: Option<Instant>,
    max_offset: (f64, f64),
    width: f64,
    height: f64,
}

#[derive(Clone, Copy)]
enum PendingFpsTouch {
    /// Dual delay: the old slot stays down until `at`, then lifts.
    Release {
        old_slot: u32,
        at: Instant,
        remaining: (f64, f64),
    },
    /// Single interval: the look touch stays up until `at`, then re-downs at
    /// the mapping position and applies the deferred delta.
    Restore {
        slot: u32,
        at: Instant,
        remaining: (f64, f64),
    },
}

impl PendingFpsTouch {
    fn at(self) -> Instant {
        match self {
            Self::Release { at, .. } | Self::Restore { at, .. } => at,
        }
    }

    fn remaining(self) -> (f64, f64) {
        match self {
            Self::Release { remaining, .. } | Self::Restore { remaining, .. } => remaining,
        }
    }

    fn with_remaining(self, remaining: (f64, f64)) -> Self {
        match self {
            Self::Release { old_slot, at, .. } => Self::Release {
                old_slot,
                at,
                remaining,
            },
            Self::Restore { slot, at, .. } => Self::Restore {
                slot,
                at,
                remaining,
            },
        }
    }
}

enum Hold {
    Fire {
        slot: u32,
        position: (f64, f64),
        sensitivity: (f32, f32),
        move_with_look: bool,
        preserves_fps: bool,
    },
    Observation {
        slot: u32,
        anchor: (f64, f64),
        start: (f64, f64),
        last: (f64, f64),
        sensitivity: (f32, f32),
        max_radius: f32,
    },
}

#[cfg(test)]
mod tests;
