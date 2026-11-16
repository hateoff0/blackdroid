// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use evdev::EventType;

fn key(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

fn axis(code: AbsoluteAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::ABSOLUTE.0, code.0, value)
}

fn ranges() -> AxisRanges {
    [
        (AbsoluteAxisCode::ABS_X, (-32768, 32767)),
        (AbsoluteAxisCode::ABS_Z, (0, 255)),
    ]
    .into_iter()
    .collect()
}

#[test]
fn detects_gamepad_button_ranges() {
    assert!(is_gamepad_key(KeyCode::BTN_SOUTH));
    assert!(is_gamepad_key(KeyCode::BTN_THUMBR));
    assert!(is_gamepad_key(KeyCode::BTN_DPAD_UP));
    assert!(!is_gamepad_key(KeyCode::BTN_LEFT));
    assert!(!is_gamepad_key(KeyCode::KEY_A));
}

#[test]
fn maps_gamepad_buttons_and_ignores_other_keys() {
    let mut hat = Hat::default();
    let mut out = Vec::new();
    translate(key(KeyCode::BTN_SOUTH, 1), &ranges(), &mut hat, &mut out);
    translate(key(KeyCode::BTN_TL2, 1), &ranges(), &mut hat, &mut out);
    translate(key(KeyCode::BTN_SOUTH, 0), &ranges(), &mut hat, &mut out);
    translate(key(KeyCode::KEY_A, 1), &ranges(), &mut hat, &mut out);
    assert_eq!(
        out,
        vec![
            GamepadEvent::Button {
                name: "South",
                pressed: true
            },
            GamepadEvent::Button {
                name: "LeftTrigger2",
                pressed: true
            },
            GamepadEvent::Button {
                name: "South",
                pressed: false
            },
        ]
    );
}

#[test]
fn normalizes_sticks_and_triggers() {
    assert!((normalize(-32768, -32768, 32767) + 1.0).abs() < 1e-9);
    assert!((normalize(32767, -32768, 32767) - 1.0).abs() < 1e-9);
    assert!(normalize(0, -32768, 32767).abs() < 0.001);
    assert!((normalize(0, 0, 255) + 1.0).abs() < 1e-9);
    assert!((normalize(255, 0, 255) - 1.0).abs() < 1e-9);
    assert_eq!(normalize(128, 10, 10), 0.0);
}

#[test]
fn maps_axes_to_scrcpy_mask_names() {
    let mut hat = Hat::default();
    let mut out = Vec::new();
    translate(
        axis(AbsoluteAxisCode::ABS_X, 16384),
        &ranges(),
        &mut hat,
        &mut out,
    );
    translate(
        axis(AbsoluteAxisCode::ABS_Z, 255),
        &ranges(),
        &mut hat,
        &mut out,
    );
    translate(
        axis(AbsoluteAxisCode::ABS_RY, 0),
        &ranges(),
        &mut hat,
        &mut out,
    );
    assert_eq!(out.len(), 3);
    let GamepadEvent::Axis {
        name: "LeftStickX",
        value: x,
    } = out[0]
    else {
        panic!("expected LeftStickX, got {:?}", out[0]);
    };
    assert!((x - 0.5).abs() < 0.001);
    assert_eq!(
        out[1],
        GamepadEvent::Axis {
            name: "LeftZ",
            value: 1.0
        }
    );
    assert_eq!(
        out[2],
        GamepadEvent::Axis {
            name: "RightStickY",
            value: 0.0
        }
    );
}

#[test]
fn hat_axes_emit_dpad_edges() {
    let mut hat = Hat::default();
    let mut out = Vec::new();
    translate(
        axis(AbsoluteAxisCode::ABS_HAT0X, -1),
        &ranges(),
        &mut hat,
        &mut out,
    );
    translate(
        axis(AbsoluteAxisCode::ABS_HAT0X, 1),
        &ranges(),
        &mut hat,
        &mut out,
    );
    translate(
        axis(AbsoluteAxisCode::ABS_HAT0Y, -1),
        &ranges(),
        &mut hat,
        &mut out,
    );
    translate(
        axis(AbsoluteAxisCode::ABS_HAT0Y, 0),
        &ranges(),
        &mut hat,
        &mut out,
    );
    assert_eq!(
        out,
        vec![
            GamepadEvent::Button {
                name: "DPadLeft",
                pressed: true
            },
            GamepadEvent::Button {
                name: "DPadLeft",
                pressed: false
            },
            GamepadEvent::Button {
                name: "DPadRight",
                pressed: true
            },
            GamepadEvent::Button {
                name: "DPadUp",
                pressed: true
            },
            GamepadEvent::Button {
                name: "DPadUp",
                pressed: false
            },
        ]
    );
}

#[test]
#[ignore = "needs /dev/uinput"]
fn virtual_gamepad_edges_reach_the_source() {
    use evdev::{AbsInfo, AttributeSet, EventType, UinputAbsSetup, uinput::VirtualDevice};

    let mut keys = AttributeSet::new();
    keys.insert(KeyCode::BTN_SOUTH);
    let stick = |code| UinputAbsSetup::new(code, AbsInfo::new(0, -32768, 32767, 0, 0, 0));
    let hat = |code| UinputAbsSetup::new(code, AbsInfo::new(0, -1, 1, 0, 0, 0));
    let mut device = match VirtualDevice::builder()
        .and_then(|builder| builder.name("bdroid-test-gamepad").with_keys(&keys))
        .and_then(|builder| builder.with_absolute_axis(&stick(AbsoluteAxisCode::ABS_X)))
        .and_then(|builder| builder.with_absolute_axis(&stick(AbsoluteAxisCode::ABS_Y)))
        .and_then(|builder| builder.with_absolute_axis(&hat(AbsoluteAxisCode::ABS_HAT0Y)))
        .and_then(|builder| builder.build())
    {
        Ok(device) => device,
        Err(error) => {
            eprintln!("skipping the virtual gamepad: {error}");
            return;
        }
    };
    let mut node = None;
    for _ in 0..20 {
        if let Ok(mut nodes) = device.enumerate_dev_nodes_blocking()
            && let Some(Ok(path)) = nodes.next()
        {
            node = Some(path);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let Some(node) = node else {
        eprintln!("skipping the virtual gamepad: no /dev/input node");
        return;
    };
    eprintln!("virtual gamepad: {}", node.display());
    let mut readable = false;
    for _ in 0..20 {
        if RawDevice::open(&node).is_ok() {
            readable = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !readable {
        eprintln!("skipping the virtual gamepad: node is not readable");
        return;
    }

    let source = GamepadSource::start();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut seen = Vec::new();
    let mut tick = 0;
    while std::time::Instant::now() < deadline {
        let on = tick % 2 == 0;
        tick += 1;
        device
            .emit(&[
                InputEvent::new(EventType::KEY.0, KeyCode::BTN_SOUTH.0, i32::from(on)),
                InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_X.0,
                    if on { 16384 } else { 0 },
                ),
                InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_HAT0Y.0,
                    if on { -1 } else { 0 },
                ),
            ])
            .expect("cannot emit gamepad events");
        std::thread::sleep(Duration::from_millis(100));
        seen.extend(source.poll());
        let south = seen.contains(&GamepadEvent::Button {
            name: "South",
            pressed: true,
        });
        let stick = seen.iter().any(|event| {
            matches!(
                event,
                GamepadEvent::Axis {
                    name: "LeftStickX",
                    value
                } if (*value - 0.5).abs() < 0.01
            )
        });
        let dpad = seen.contains(&GamepadEvent::Button {
            name: "DPadUp",
            pressed: true,
        });
        if south && stick && dpad {
            break;
        }
    }
    assert!(
        seen.contains(&GamepadEvent::Button {
            name: "South",
            pressed: true
        }),
        "no South press: {seen:?}"
    );
    assert!(
        seen.iter().any(|event| matches!(
            event,
            GamepadEvent::Axis {
                name: "LeftStickX",
                value
            } if (*value - 0.5).abs() < 0.01
        )),
        "no LeftStickX axis: {seen:?}"
    );
    assert!(
        seen.contains(&GamepadEvent::Button {
            name: "DPadUp",
            pressed: true
        }),
        "no DPadUp press: {seen:?}"
    );
}
