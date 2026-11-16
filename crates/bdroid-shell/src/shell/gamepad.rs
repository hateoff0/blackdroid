// SPDX-License-Identifier: GPL-3.0-or-later
//! Host gamepads through evdev.
//!
//! A monitor thread rescans `/dev/input` every two seconds and gives every
//! gamepad-like device a reader thread. Readers normalize buttons and axes into
//! scrcpy-mask's `G-*` names and send edges to the shell, which drains them once
//! per frame. Devices are never grabbed, so the host still sees every event.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use evdev::{AbsoluteAxisCode, EventSummary, InputEvent, KeyCode, raw_stream::RawDevice};

/// Where Linux exposes evdev nodes.
const INPUT_DIR: &str = "/dev/input";
/// A hotplugged controller should work without restarting the shell.
const RESCAN: Duration = Duration::from_secs(2);
/// The monitor sleeps in slices so a dropped source stops promptly.
const STOP_SLICE: Duration = Duration::from_millis(100);

/// One normalized gamepad edge. Names match scrcpy-mask's `G-*` spelling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GamepadEvent {
    Button { name: &'static str, pressed: bool },
    Axis { name: &'static str, value: f64 },
}

/// Gamepads discovered by the background monitor.
pub struct GamepadSource {
    events: Receiver<GamepadEvent>,
    stop: Arc<AtomicBool>,
}

impl GamepadSource {
    pub fn start() -> Self {
        let (events, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        if let Err(error) = thread::Builder::new()
            .name("bdroid-gamepad".to_owned())
            .spawn(move || monitor(events, thread_stop))
        {
            tracing::warn!(%error, "cannot start the gamepad monitor");
        }
        Self {
            events: receiver,
            stop,
        }
    }

    /// Drain edges without blocking.
    pub fn poll(&self) -> impl Iterator<Item = GamepadEvent> + '_ {
        self.events.try_iter()
    }
}

impl Drop for GamepadSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

type AxisRanges = HashMap<AbsoluteAxisCode, (i32, i32)>;

fn monitor(events: Sender<GamepadEvent>, stop: Arc<AtomicBool>) {
    let (closed_tx, closed_rx) = mpsc::channel();
    let mut open = HashSet::new();
    while !stop.load(Ordering::Relaxed) {
        let closed: HashSet<PathBuf> = closed_rx.try_iter().collect();
        open.retain(|path| !closed.contains(path));
        scan(&events, &closed_tx, &mut open);
        for _ in 0..RESCAN.as_millis() / STOP_SLICE.as_millis() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(STOP_SLICE);
        }
    }
}

fn scan(events: &Sender<GamepadEvent>, closed: &Sender<PathBuf>, open: &mut HashSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(INPUT_DIR) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_event = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("event"));
        if !is_event || open.contains(&path) {
            continue;
        }
        let Ok(device) = RawDevice::open(&path) else {
            continue;
        };
        if !is_gamepad(&device) {
            continue;
        }
        let ranges = axis_ranges(&device);
        let events = events.clone();
        let closed = closed.clone();
        open.insert(path.clone());
        let spawn_path = path.clone();
        let spawned = thread::Builder::new()
            .name("bdroid-gamepad-device".to_owned())
            .spawn(move || read_device(device, ranges, events, closed, path));
        if let Err(error) = spawned {
            tracing::warn!(%error, path = %spawn_path.display(), "cannot read gamepad");
            open.remove(&spawn_path);
        } else {
            tracing::info!(path = %spawn_path.display(), "gamepad connected");
        }
    }
}

/// True for the button range a Linux gamepad reports. Mice and keyboards use
/// other ranges, so this does not pick them up.
fn is_gamepad(device: &RawDevice) -> bool {
    device
        .supported_keys()
        .is_some_and(|keys| keys.iter().any(is_gamepad_key))
}

fn is_gamepad_key(key: KeyCode) -> bool {
    (0x130..=0x13e).contains(&key.0) || (0x220..=0x223).contains(&key.0)
}

fn axis_ranges(device: &RawDevice) -> AxisRanges {
    match device.get_absinfo() {
        Ok(info) => info
            .map(|(axis, info)| (axis, (info.minimum(), info.maximum())))
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "cannot read gamepad axis ranges");
            AxisRanges::new()
        }
    }
}

fn read_device(
    mut device: RawDevice,
    ranges: AxisRanges,
    events: Sender<GamepadEvent>,
    closed: Sender<PathBuf>,
    path: PathBuf,
) {
    let mut hat = Hat::default();
    let mut out = Vec::new();
    loop {
        let batch = match device.fetch_events() {
            Ok(batch) => batch,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                tracing::info!(%error, path = %path.display(), "gamepad disconnected");
                break;
            }
        };
        for event in batch {
            out.clear();
            translate(event, &ranges, &mut hat, &mut out);
            for edge in &out {
                if events.send(*edge).is_err() {
                    let _ = closed.send(path);
                    return;
                }
            }
        }
    }
    let _ = closed.send(path);
}

fn translate(event: InputEvent, ranges: &AxisRanges, hat: &mut Hat, out: &mut Vec<GamepadEvent>) {
    match event.destructure() {
        EventSummary::Key(_, code, value) => {
            if let Some(name) = button_name(code) {
                out.push(GamepadEvent::Button {
                    name,
                    pressed: value != 0,
                });
            }
        }
        EventSummary::AbsoluteAxis(_, code, value) => {
            if let Some(name) = axis_name(code) {
                let (minimum, maximum) = ranges.get(&code).copied().unwrap_or_default();
                out.push(GamepadEvent::Axis {
                    name,
                    value: normalize(value, minimum, maximum),
                });
            } else {
                hat.update(code, value, out);
            }
        }
        _ => {}
    }
}

fn button_name(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::BTN_SOUTH => "South",
        KeyCode::BTN_EAST => "East",
        KeyCode::BTN_NORTH => "North",
        KeyCode::BTN_WEST => "West",
        KeyCode::BTN_C => "C",
        KeyCode::BTN_Z => "Z",
        KeyCode::BTN_TL => "LeftTrigger",
        KeyCode::BTN_TL2 => "LeftTrigger2",
        KeyCode::BTN_TR => "RightTrigger",
        KeyCode::BTN_TR2 => "RightTrigger2",
        KeyCode::BTN_SELECT => "Select",
        KeyCode::BTN_START => "Start",
        KeyCode::BTN_MODE => "Mode",
        KeyCode::BTN_THUMBL => "LeftThumb",
        KeyCode::BTN_THUMBR => "RightThumb",
        KeyCode::BTN_DPAD_UP => "DPadUp",
        KeyCode::BTN_DPAD_DOWN => "DPadDown",
        KeyCode::BTN_DPAD_LEFT => "DPadLeft",
        KeyCode::BTN_DPAD_RIGHT => "DPadRight",
        _ => return None,
    })
}

fn axis_name(code: AbsoluteAxisCode) -> Option<&'static str> {
    Some(match code {
        AbsoluteAxisCode::ABS_X => "LeftStickX",
        AbsoluteAxisCode::ABS_Y => "LeftStickY",
        AbsoluteAxisCode::ABS_Z => "LeftZ",
        AbsoluteAxisCode::ABS_RX => "RightStickX",
        AbsoluteAxisCode::ABS_RY => "RightStickY",
        AbsoluteAxisCode::ABS_RZ => "RightZ",
        _ => return None,
    })
}

/// Map a raw axis value to `-1..=1`, with the middle of the range at zero.
/// Triggers use the same scale, so a released trigger is `-1`, as in Bevy.
fn normalize(value: i32, minimum: i32, maximum: i32) -> f64 {
    if maximum <= minimum {
        return 0.0;
    }
    let value = f64::from(value.clamp(minimum, maximum));
    let center = (f64::from(minimum) + f64::from(maximum)) / 2.0;
    let half = (f64::from(maximum) - f64::from(minimum)) / 2.0;
    ((value - center) / half).clamp(-1.0, 1.0)
}

/// The hat axes carry the d-pad on most controllers. A single event changes one
/// axis, so the state remembers the other one and emits press/release edges.
#[derive(Default)]
struct Hat {
    x: i32,
    y: i32,
}

impl Hat {
    fn update(&mut self, axis: AbsoluteAxisCode, value: i32, out: &mut Vec<GamepadEvent>) {
        let (state, negative, positive) = match axis {
            AbsoluteAxisCode::ABS_HAT0X => (&mut self.x, "DPadLeft", "DPadRight"),
            AbsoluteAxisCode::ABS_HAT0Y => (&mut self.y, "DPadUp", "DPadDown"),
            _ => return,
        };
        let next = value.signum();
        if *state == next {
            return;
        }
        let edges = [
            (*state < 0).then_some((negative, false)),
            (*state > 0).then_some((positive, false)),
            (next < 0).then_some((negative, true)),
            (next > 0).then_some((positive, true)),
        ];
        for (name, pressed) in edges.into_iter().flatten() {
            out.push(GamepadEvent::Button { name, pressed });
        }
        *state = next;
    }
}

#[cfg(test)]
mod tests;
