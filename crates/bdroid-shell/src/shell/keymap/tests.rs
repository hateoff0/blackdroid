// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use bdroid_core::keymap::key_code;

const ORIGINAL: &str = r#""original_size": {"width": 1280, "height": 720}"#;

fn key(name: &str) -> InputId {
    InputId::Key(key_code(name).unwrap())
}

fn mouse(name: &str) -> InputId {
    bdroid_core::keymap::parse_input(name).unwrap()
}

fn engine(mappings: &str) -> Keymap {
    let json = format!(r#"{{"version": "0.0.1", {ORIGINAL}, "mappings": [{mappings}]}}"#);
    Keymap::new(KeymapProfile::parse(&json).unwrap(), (1280, 720))
}

fn down(slot: u32, position: (f64, f64)) -> TouchCommand {
    TouchCommand::Down { slot, position }
}

fn motion(slot: u32, position: (f64, f64)) -> TouchCommand {
    TouchCommand::Motion { slot, position }
}

fn up(slot: u32) -> TouchCommand {
    TouchCommand::Up { slot }
}

#[test]
fn single_tap_holds_for_its_duration() {
    let mut keymap = engine(
        r#"{"type": "SingleTap", "position": {"x": 100, "y": 200},
            "pointer_id": 0, "duration": 50, "bind": ["KeyW"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyW"), start);
    assert_eq!(keymap.drain(), vec![down(0, (100.0, 200.0))]);
    keymap.tick(start + ms(49));
    assert!(keymap.drain().is_empty());
    keymap.tick(start + ms(50));
    assert_eq!(keymap.drain(), vec![up(0)]);
}

#[test]
fn sync_single_tap_holds_until_release() {
    let mut keymap = engine(
        r#"{"type": "SingleTap", "position": {"x": 100, "y": 200},
            "pointer_id": 0, "duration": 50, "sync": true, "bind": ["KeyW"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyW"), start);
    assert_eq!(keymap.drain(), vec![down(0, (100.0, 200.0))]);
    keymap.tick(start + ms(500));
    assert!(keymap.drain().is_empty());
    keymap.release(key("KeyW"), start + ms(600));
    assert_eq!(keymap.drain(), vec![up(0)]);
}

#[test]
fn chords_require_every_key_and_release_lifts_holds() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 10, "y": 20}, "pointer_id": 1,
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["ControlLeft", "KeyW"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("ControlLeft"), start);
    assert!(keymap.drain().is_empty());
    keymap.press(key("KeyW"), start);
    assert_eq!(keymap.drain(), vec![down(1, (10.0, 20.0))]);
    keymap.release(key("ControlLeft"), start);
    assert_eq!(keymap.drain(), vec![up(1)]);
}

#[test]
fn swipe_interpolates_then_lifts() {
    let mut keymap = engine(
        r#"{"type": "Swipe", "pointer_id": 2,
            "positions": [{"x": 0, "y": 0}, {"x": 100, "y": 0}],
            "duration": 100, "bind": ["Space"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("Space"), start);
    assert_eq!(keymap.drain(), vec![down(2, (0.0, 0.0))]);
    keymap.tick(start + ms(50));
    let halfway = keymap.drain();
    assert_eq!(halfway.last(), Some(&motion(2, (50.0, 0.0))));
    keymap.tick(start + ms(100));
    let end = keymap.drain();
    assert!(end.contains(&motion(2, (100.0, 0.0))));
    assert_eq!(end.last(), Some(&up(2)));
}

#[test]
fn direction_pad_swipes_out_cancels_to_center_and_lifts() {
    let mut keymap = engine(
        r#"{"type": "DirectionPad", "pointer_id": 3,
            "position": {"x": 400, "y": 400}, "initial_duration": 50,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "bind": {"type": "Button", "up": ["KeyW"], "down": ["KeyS"],
                     "left": ["KeyA"], "right": ["KeyD"]}}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyW"), start);
    assert_eq!(keymap.drain(), vec![down(3, (400.0, 400.0))]);
    keymap.tick(start + ms(25));
    assert_eq!(keymap.drain(), vec![motion(3, (400.0, 350.0))]);
    keymap.tick(start + ms(50));
    assert_eq!(keymap.drain(), vec![motion(3, (400.0, 300.0))]);

    keymap.press(key("KeyS"), start + ms(60));
    assert_eq!(keymap.drain(), vec![motion(3, (400.0, 400.0))]);
    keymap.release(key("KeyS"), start + ms(70));
    assert_eq!(keymap.drain(), vec![motion(3, (400.0, 300.0))]);
    keymap.release(key("KeyW"), start + ms(80));
    assert_eq!(keymap.drain(), vec![up(3)]);
}

#[test]
fn joy_stick_drives_the_pad_analogously_with_a_deadzone() {
    let mut keymap = engine(
        r#"{"type": "DirectionPad", "pointer_id": 7,
            "position": {"x": 400, "y": 400}, "initial_duration": 0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "bind": {"type": "JoyStick", "x": "LeftStickX", "y": "LeftStickY"}}"#,
    );
    let start = Instant::now();
    keymap.axis("LeftStickX", 0.1, start);
    assert!(keymap.drain().is_empty());

    keymap.axis("LeftStickX", 0.5, start);
    assert_eq!(
        keymap.drain(),
        vec![down(7, (400.0, 400.0)), motion(7, (450.0, 400.0))]
    );
    keymap.axis("LeftStickX", 0.0, start);
    assert_eq!(keymap.drain(), vec![up(7)]);

    // Source Y is up-positive; the pad's screen Y is down-positive.
    keymap.axis("LeftStickY", 1.0, start);
    assert_eq!(
        keymap.drain(),
        vec![down(7, (400.0, 400.0)), motion(7, (400.0, 300.0))]
    );
    keymap.axis("LeftStickY", -1.0, start);
    assert_eq!(keymap.drain(), vec![motion(7, (400.0, 500.0))]);
    keymap.axis("LeftStickY", 0.0, start);
    assert_eq!(keymap.drain(), vec![up(7)]);
}

#[test]
fn gamepad_buttons_trigger_and_are_intercepted() {
    let mut keymap = engine(
        r#"{"type": "SingleTap", "position": {"x": 100, "y": 200},
            "pointer_id": 0, "duration": 50, "bind": ["G-South"]}"#,
    );
    assert!(keymap.uses_gamepad());
    assert!(keymap.intercepts(&InputId::Gamepad("South".to_owned())));
    let start = Instant::now();
    keymap.press(InputId::Gamepad("South".to_owned()), start);
    assert_eq!(keymap.drain(), vec![down(0, (100.0, 200.0))]);
    keymap.tick(start + ms(50));
    assert_eq!(keymap.drain(), vec![up(0)]);
}

#[test]
fn repeat_tap_waits_for_the_interval() {
    let mut keymap = engine(
        r#"{"type": "RepeatTap", "position": {"x": 5, "y": 6}, "pointer_id": 4,
            "duration": 50, "interval": 100, "bind": ["KeyE"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyE"), start);
    assert!(keymap.drain().is_empty());
    keymap.tick(start + ms(99));
    assert!(keymap.drain().is_empty());
    keymap.tick(start + ms(100));
    assert_eq!(keymap.drain(), vec![down(4, (5.0, 6.0))]);
    keymap.tick(start + ms(150));
    assert_eq!(keymap.drain(), vec![up(4)]);
    keymap.tick(start + ms(200));
    assert_eq!(keymap.drain(), vec![down(4, (5.0, 6.0))]);
    keymap.release(key("KeyE"), start + ms(210));
    assert_eq!(keymap.drain(), vec![up(4)]);
}

#[test]
fn multiple_tap_follows_waits_and_durations() {
    let mut keymap = engine(
        r#"{"type": "MultipleTap", "pointer_id": 5,
            "items": [{"position": {"x": 10, "y": 10}, "duration": 20, "wait": 10},
                      {"position": {"x": 20, "y": 20}, "duration": 20, "wait": 30}],
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyQ"), start);
    assert!(keymap.drain().is_empty());
    keymap.tick(start + ms(10));
    assert_eq!(keymap.drain(), vec![down(5, (10.0, 10.0))]);
    keymap.tick(start + ms(30));
    assert_eq!(keymap.drain(), vec![up(5)]);
    keymap.tick(start + ms(60));
    assert_eq!(keymap.drain(), vec![down(5, (20.0, 20.0))]);
    keymap.tick(start + ms(80));
    assert_eq!(keymap.drain(), vec![up(5)]);
}

#[test]
fn observation_follows_the_pointer_with_a_radius_clamp() {
    let mut keymap = engine(
        r#"{"type": "Observation", "pointer_id": 6, "position": {"x": 600, "y": 300},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "max_radius": 100.0,
            "bind": ["M-Right"]}"#,
    );
    keymap.pointer_motion((600.0, 300.0));
    keymap.press(mouse("M-Right"), Instant::now());
    assert_eq!(keymap.drain(), vec![down(6, (600.0, 300.0))]);
    keymap.pointer_motion((650.0, 300.0));
    assert_eq!(keymap.drain(), vec![motion(6, (650.0, 300.0))]);
    keymap.pointer_motion((800.0, 300.0));
    assert_eq!(keymap.drain(), vec![motion(6, (700.0, 300.0))]);
    keymap.release(mouse("M-Right"), Instant::now());
    assert_eq!(keymap.drain(), vec![up(6)]);
}

#[test]
fn focus_loss_lifts_held_and_queued_touches() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 1, "y": 2}, "pointer_id": 7,
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["M-Left"]},
           {"type": "Swipe", "pointer_id": 8,
            "positions": [{"x": 0, "y": 0}, {"x": 10, "y": 0}],
            "duration": 500, "bind": ["Space"]}"#,
    );
    let start = Instant::now();
    keymap.press(mouse("M-Left"), start);
    keymap.press(key("Space"), start);
    keymap.drain();
    keymap.release_all();
    let mut lifted = keymap.drain();
    lifted.sort_by_key(|command| match command {
        TouchCommand::Up { slot } => *slot,
        _ => u32::MAX,
    });
    assert_eq!(lifted, vec![up(7), up(8)]);
    keymap.tick(start + ms(500));
    assert!(keymap.drain().is_empty());
}

#[test]
fn profile_positions_scale_to_the_guest_size() {
    let json = r#"{"version": "0.0.1", "original_size": {"width": 2560, "height": 1440},
        "mappings": [{"type": "SingleTap", "position": {"x": 1000, "y": 500},
                      "pointer_id": 0, "duration": 50, "bind": ["KeyW"]}]}"#;
    let mut keymap = Keymap::new(KeymapProfile::parse(json).unwrap(), (1280, 720));
    keymap.press(key("KeyW"), Instant::now());
    assert_eq!(keymap.drain(), vec![down(0, (500.0, 250.0))]);
}

#[test]
fn only_bound_inputs_are_intercepted() {
    let keymap = engine(
        r#"{"type": "SingleTap", "position": {"x": 0, "y": 0}, "pointer_id": 0,
            "duration": 50, "bind": ["KeyW"]},
           {"type": "DirectionPad", "pointer_id": 1, "position": {"x": 0, "y": 0},
            "initial_duration": 0, "max_offset_x": 10.0, "max_offset_y": 10.0,
            "up_boost_key": ["ShiftLeft"],
            "bind": {"type": "Button", "up": ["ArrowUp"], "down": ["ArrowDown"],
                     "left": ["ArrowLeft"], "right": ["ArrowRight"]}}"#,
    );
    assert!(keymap.intercepts(&key("KeyW")));
    assert!(keymap.intercepts(&key("ArrowUp")));
    assert!(keymap.intercepts(&key("ShiftLeft")));
    assert!(!keymap.intercepts(&key("KeyQ")));
    assert!(!keymap.intercepts(&mouse("M-Left")));
}

#[test]
fn fps_toggles_and_recenters_at_the_offset_edge() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);
    assert!(keymap.wants_pointer_lock());

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (650.0, 365.0))]);

    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(
        keymap.drain(),
        vec![
            motion(9, (740.0, 365.0)),
            up(9),
            down(9, (640.0, 360.0)),
            motion(9, (700.0, 360.0)),
        ]
    );

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(9)]);
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fps_interaction_taps_close_on_enter_and_open_on_exit() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "interaction": {"pointer_id": 8, "open_position": {"x": 100, "y": 100},
                            "close_position": {"x": 200, "y": 200}},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(
        keymap.drain(),
        vec![down(8, (200.0, 200.0)), up(8), down(9, (640.0, 360.0))]
    );

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(9), down(8, (100.0, 100.0)), up(8)]);
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fps_interaction_without_close_position_only_taps_on_exit() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "interaction": {"pointer_id": 8, "open_position": {"x": 100, "y": 100}},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(9), down(8, (100.0, 100.0)), up(8)]);
}

#[test]
fn fps_escape_does_not_tap_the_open_position() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "interaction": {"pointer_id": 8, "open_position": {"x": 100, "y": 100}},
            "bind": ["KeyF"]}"#,
    );
    keymap.press(key("KeyF"), Instant::now());
    keymap.drain();
    keymap.exit_fps();
    assert_eq!(keymap.drain(), vec![up(9)]);
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fps_single_interval_defers_the_recenter_down() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "single", "interval": 100},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();

    // The first crossing lifts the touch and defers the re-down.
    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (740.0, 360.0)), up(9)]);

    // Motion during the pause is accumulated, not sent to a lifted touch.
    keymap.relative_motion(10.0, 0.0, start + ms(50));
    keymap.tick(start + ms(99));
    assert!(keymap.drain().is_empty());

    // At the deadline the touch re-downs at the mapping position and applies
    // the deferred delta.
    keymap.tick(start + ms(100));
    assert_eq!(
        keymap.drain(),
        vec![down(9, (640.0, 360.0)), motion(9, (700.0, 360.0))]
    );
}

#[test]
fn fps_single_interval_exit_does_not_restore_the_touch() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "single", "interval": 100},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();
    keymap.relative_motion(150.0, 0.0, start);
    keymap.drain();

    keymap.exit_fps();
    assert!(keymap.drain().is_empty());
    assert!(!keymap.wants_pointer_lock());
    keymap.tick(start + ms(100));
    assert!(keymap.drain().is_empty());
}

#[test]
fn fps_single_interval_exit_keeps_a_shared_slot_down() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 10, "y": 20}, "pointer_id": 9,
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "single", "interval": 100},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![down(9, (10.0, 20.0))]);

    keymap.press(key("KeyF"), start);
    assert!(keymap.drain().is_empty());
    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (740.0, 360.0))]);

    keymap.exit_fps();
    assert!(keymap.drain().is_empty());
    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(9)]);
}

#[test]
fn ime_pause_lifts_touches_and_restores_fps_on_resume() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]},
           {"type": "SingleTap", "position": {"x": 100, "y": 200},
            "pointer_id": 0, "duration": 50, "bind": ["KeyW"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.press(key("KeyW"), start);
    assert_eq!(
        keymap.drain(),
        vec![down(9, (640.0, 360.0)), down(0, (100.0, 200.0))]
    );
    assert!(keymap.intercepts(&key("KeyW")));
    assert!(keymap.wants_pointer_lock());

    keymap.set_suspended(true);
    let mut lifted = keymap.drain();
    lifted.sort_by_key(|command| match command {
        TouchCommand::Up { slot } => *slot,
        _ => u32::MAX,
    });
    assert_eq!(lifted, vec![up(0), up(9)]);
    assert!(!keymap.intercepts(&key("KeyW")));
    assert!(!keymap.wants_pointer_lock());
    assert_eq!(keymap.fps_pointer(), None);

    keymap.press(key("KeyW"), start);
    assert!(keymap.drain().is_empty());

    keymap.set_suspended(false);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);
    assert!(keymap.intercepts(&key("KeyW")));
    assert!(keymap.wants_pointer_lock());
}

#[test]
fn ime_pause_stops_native_mouse_deltas() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer": "mouse", "pointer_id": 9,
            "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    keymap.press(key("KeyF"), Instant::now());
    assert!(keymap.mouse_delta(10.0, 5.0).is_some());
    keymap.set_suspended(true);
    assert_eq!(keymap.mouse_delta(10.0, 5.0), None);
    assert_eq!(keymap.fps_pointer(), None);
    keymap.set_suspended(false);
    assert!(keymap.mouse_delta(10.0, 5.0).is_some());
}

#[test]
fn focus_loss_leaves_fps_mode_and_lifts_the_look_touch() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 10, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    keymap.press(key("KeyF"), Instant::now());
    keymap.drain();
    keymap.release_all();
    assert_eq!(keymap.drain(), vec![up(10)]);
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fps_dual_overlap_hands_look_to_the_second_touch() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "dual", "another_pointer_id": 10,
                           "strategy": "overlap"},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);

    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(
        keymap.drain(),
        vec![
            motion(9, (740.0, 360.0)),
            down(10, (640.0, 360.0)),
            up(9),
            motion(10, (690.0, 360.0)),
        ]
    );

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(10)]);
}

#[test]
fn fps_dual_delay_keeps_the_old_touch_until_the_interval() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "dual", "another_pointer_id": 10,
                           "strategy": "delay", "interval": 100},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();

    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(
        keymap.drain(),
        vec![motion(9, (740.0, 360.0)), down(10, (640.0, 360.0))]
    );
    keymap.tick(start + ms(50));
    assert!(keymap.drain().is_empty());
    keymap.tick(start + ms(100));
    assert_eq!(keymap.drain(), vec![up(9), motion(10, (690.0, 360.0))]);

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(10)]);
}

#[test]
fn fps_dual_exit_lifts_a_pending_old_touch() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "touch_mode": {"type": "dual", "another_pointer_id": 10,
                           "strategy": "delay", "interval": 100},
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();
    keymap.relative_motion(150.0, 0.0, start);
    keymap.drain();

    keymap.exit_fps();
    assert_eq!(keymap.drain(), vec![up(9), up(10)]);
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fps_without_recenter_clamps_at_the_edge() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "recenter": false, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);

    keymap.relative_motion(150.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (740.0, 360.0))]);
    keymap.relative_motion(-50.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (690.0, 360.0))]);

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![up(9)]);
}

#[test]
fn fps_acceleration_is_off_by_default() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 200.0, "max_offset_y": 200.0,
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();

    keymap.relative_motion(10.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (650.0, 360.0))]);
    // 100 px in 1 ms is far past the default knee, but acceleration is off.
    keymap.relative_motion(100.0, 0.0, start + ms(1));
    assert_eq!(keymap.drain(), vec![motion(9, (750.0, 360.0))]);
}

#[test]
fn fps_acceleration_boosts_past_the_knee_and_stops_at_the_cap() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "acceleration": 1.0, "knee": 1000.0,
            "max_offset_x": 1000.0, "max_offset_y": 1000.0,
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();

    // The first frame establishes the time baseline and stays linear.
    keymap.relative_motion(10.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (650.0, 360.0))]);

    // 100 px in 10 ms = 10,000 px/s; factor 1 + 1 = 2.
    keymap.relative_motion(100.0, 0.0, start + ms(10));
    assert_eq!(keymap.drain(), vec![motion(9, (850.0, 360.0))]);

    // 200 px in 1 ms is far past the knee; the factor must stay at 2.
    keymap.relative_motion(200.0, 0.0, start + ms(11));
    assert_eq!(keymap.drain(), vec![motion(9, (1250.0, 360.0))]);
}

#[test]
fn fps_acceleration_uses_speed_not_frame_delta() {
    fn moved(delta: f64, dt: u64) -> f64 {
        let mut keymap = engine(
            r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
                "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                "acceleration": 1.0, "knee": 1000.0,
                "max_offset_x": 1000.0, "max_offset_y": 1000.0,
                "bind": ["KeyF"]}"#,
        );
        let start = Instant::now();
        keymap.press(key("KeyF"), start);
        keymap.drain();
        keymap.relative_motion(10.0, 0.0, start);
        keymap.drain();
        keymap.relative_motion(delta, 0.0, start + ms(dt));
        let TouchCommand::Motion { position, .. } = keymap.drain()[0] else {
            panic!("expected a motion");
        };
        position.0 - 650.0
    }

    // Both are 5,000 px/s, so both should get the same 2x factor.
    assert_eq!(moved(50.0, 10), 100.0);
    assert_eq!(moved(100.0, 20), 200.0);
}

#[test]
fn fps_caps_a_stalled_frame_to_one_recenter() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();

    keymap.relative_motion(60.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (700.0, 360.0))]);

    // A stalled frame would otherwise cross the 740 px edge several times.
    // The cap keeps one lift/re-down and clamps the rest at the edge.
    keymap.relative_motion(1000.0, 0.0, start + ms(1));
    assert_eq!(
        keymap.drain(),
        vec![
            motion(9, (740.0, 360.0)),
            up(9),
            down(9, (640.0, 360.0)),
            motion(9, (740.0, 360.0)),
        ]
    );

    // At the edge, an outward delta clamps instead of lifting again.
    keymap.relative_motion(50.0, 0.0, start + ms(2));
    assert_eq!(keymap.drain(), vec![motion(9, (740.0, 360.0))]);
}

#[test]
fn fps_mouse_mode_emits_no_touch_commands() {
    let mut keymap = engine(
        r#"{"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 2.0, "sensitivity_y": 2.0,
            "acceleration": 1.0, "knee": 100.0, "pointer": "mouse",
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert!(keymap.drain().is_empty());
    assert!(keymap.wants_pointer_lock());
    assert_eq!(keymap.fps_pointer(), Some(FpsPointer::Mouse));
    assert_eq!(keymap.mouse_delta(10.0, 5.0), Some((20, 10)));

    keymap.relative_motion(10.0, 5.0, start);
    assert!(keymap.drain().is_empty());

    keymap.release(key("KeyF"), start);
    keymap.press(key("KeyF"), start);
    assert!(keymap.drain().is_empty());
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn fire_preserves_fps_control_and_stays_fixed_by_default() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);
    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![down(5, (100.0, 200.0))]);

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (650.0, 365.0))]);

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
    assert!(keymap.wants_pointer_lock());
}

#[test]
fn fire_without_fps_control_lifts_and_restores_the_look_touch() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "preserve_fps_control": false, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);
    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(9), down(5, (100.0, 200.0))]);

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(5, (110.0, 205.0))]);

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5), down(9, (640.0, 360.0))]);
    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(9, (650.0, 365.0))]);
}

#[test]
fn fire_follows_fps_motion_when_opted_in() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "follow_fps_motion": true, "sensitivity_x": 2.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.press(mouse("M-Left"), start);
    keymap.drain();

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(
        keymap.drain(),
        vec![motion(5, (120.0, 205.0)), motion(9, (650.0, 365.0))]
    );

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
    assert!(keymap.wants_pointer_lock());
}

#[test]
fn only_the_last_suspending_fire_restores_fps_control() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "preserve_fps_control": false, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fire", "position": {"x": 300, "y": 200}, "pointer_id": 6,
            "preserve_fps_control": false, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["M-Right"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert_eq!(keymap.drain(), vec![down(9, (640.0, 360.0))]);
    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(9), down(5, (100.0, 200.0))]);
    keymap.press(mouse("M-Right"), start);
    assert_eq!(keymap.drain(), vec![down(6, (300.0, 200.0))]);

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(6, (310.0, 205.0))]);

    keymap.release(mouse("M-Right"), start);
    assert_eq!(keymap.drain(), vec![up(6), down(9, (640.0, 360.0))]);
}

#[test]
fn escape_while_suspended_does_not_restore_fps_on_fire_release() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "preserve_fps_control": false, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.drain();
    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(9), down(5, (100.0, 200.0))]);

    keymap.exit_fps();
    assert!(keymap.drain().is_empty());
    assert!(!keymap.wants_pointer_lock());

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
}

#[test]
fn fire_without_fps_control_suspends_mouse_fps_deltas() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "preserve_fps_control": false, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 2.0, "sensitivity_y": 2.0, "pointer": "mouse",
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    assert!(keymap.drain().is_empty());
    assert_eq!(keymap.mouse_delta(10.0, 5.0), Some((20, 10)));

    keymap.press(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![down(5, (100.0, 200.0))]);
    assert_eq!(keymap.mouse_delta(10.0, 5.0), None);

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(5, (110.0, 205.0))]);

    keymap.release(mouse("M-Left"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
    assert_eq!(keymap.mouse_delta(10.0, 5.0), Some((20, 10)));
}

#[test]
fn fire_follows_mouse_fps_motion_when_opted_in() {
    let mut keymap = engine(
        r#"{"type": "Fire", "position": {"x": 100, "y": 200}, "pointer_id": 5,
            "follow_fps_motion": true, "sensitivity_x": 2.0, "sensitivity_y": 1.0,
            "bind": ["M-Left"]},
           {"type": "Fps", "pointer_id": 9, "position": {"x": 640, "y": 360},
            "sensitivity_x": 2.0, "sensitivity_y": 2.0, "pointer": "mouse",
            "bind": ["KeyF"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyF"), start);
    keymap.press(mouse("M-Left"), start);
    keymap.drain();

    keymap.relative_motion(10.0, 5.0, start);
    assert_eq!(keymap.drain(), vec![motion(5, (120.0, 205.0))]);
    assert_eq!(keymap.mouse_delta(10.0, 5.0), Some((20, 10)));
}

fn mouse_engine(mappings: &str) -> Keymap {
    let json = format!(
        r#"{{"version": "0.0.1", {ORIGINAL}, "mouse_as_touch": true,
            "mappings": [{mappings}]}}"#
    );
    Keymap::new(KeymapProfile::parse(&json).unwrap(), (1280, 720))
}

#[test]
fn mouse_as_touch_moves_one_touch_and_left_button_presses_it() {
    let mut keymap = mouse_engine("");
    assert!(keymap.mouse_as_touch());
    assert!(!keymap.mouse_touch_down());

    keymap.pointer_motion((100.0, 200.0));
    assert!(keymap.drain().is_empty());

    keymap.mouse_down();
    assert_eq!(keymap.drain(), vec![down(0, (100.0, 200.0))]);
    assert!(keymap.mouse_touch_down());

    keymap.pointer_motion((110.0, 210.0));
    assert_eq!(keymap.drain(), vec![motion(0, (110.0, 210.0))]);

    keymap.mouse_up();
    assert_eq!(keymap.drain(), vec![up(0)]);
    assert!(!keymap.mouse_touch_down());

    keymap.mouse_up();
    assert!(keymap.drain().is_empty());
}

#[test]
fn mouse_as_touch_uses_a_slot_no_mapping_owns() {
    let mut keymap = mouse_engine(
        r#"{"type": "SingleTap", "position": {"x": 10, "y": 10},
            "pointer_id": 0, "duration": 50, "bind": ["KeyW"]}"#,
    );
    keymap.pointer_motion((5.0, 6.0));
    keymap.mouse_down();
    assert_eq!(keymap.drain(), vec![down(1, (5.0, 6.0))]);
    keymap.mouse_up();
    assert_eq!(keymap.drain(), vec![up(1)]);
}

#[test]
fn release_all_lifts_the_mouse_touch_and_resets_it() {
    let mut keymap = mouse_engine("");
    keymap.pointer_motion((10.0, 20.0));
    keymap.mouse_down();
    keymap.drain();

    keymap.release_all();
    assert_eq!(keymap.drain(), vec![up(0)]);
    assert!(!keymap.mouse_touch_down());

    keymap.mouse_down();
    assert_eq!(keymap.drain(), vec![down(0, (10.0, 20.0))]);
}

#[test]
fn mouse_as_touch_is_off_for_a_plain_profile() {
    let mut keymap = engine("");
    assert!(!keymap.mouse_as_touch());
    keymap.mouse_down();
    assert!(keymap.drain().is_empty());
}

#[test]
fn mouse_cast_follows_relative_motion_and_releases_on_key_up() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);
    assert!(keymap.cast_active());
    assert!(keymap.wants_pointer_lock());

    keymap.relative_motion(50.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(4, (150.0, 100.0))]);
    keymap.relative_motion(100.0, 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(4, (200.0, 100.0))]);

    keymap.release(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![up(4)]);
    assert!(!keymap.cast_active());
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn mouse_cast_initial_swipe_moves_to_the_aim_point() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 100,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((690.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);

    keymap.tick(start + ms(50));
    assert_eq!(keymap.drain(), vec![motion(4, (125.0, 100.0))]);
    keymap.tick(start + ms(100));
    assert_eq!(keymap.drain(), vec![motion(4, (150.0, 100.0))]);
    assert!(keymap.cast_active());

    keymap.relative_motion(50.0, 0.0, start + ms(101));
    assert_eq!(keymap.drain(), vec![motion(4, (200.0, 100.0))]);
    keymap.release(key("KeyQ"), start + ms(102));
    assert_eq!(keymap.drain(), vec![up(4)]);
}

#[test]
fn mouse_cast_on_press_releases_after_the_initial_swipe() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnPress", "initial_duration": 100,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((690.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);
    assert!(!keymap.wants_pointer_lock());

    keymap.tick(start + ms(100));
    assert_eq!(keymap.drain(), vec![motion(4, (150.0, 100.0)), up(4)]);
    assert!(!keymap.cast_active());
    keymap.release(key("KeyQ"), start + ms(101));
    assert!(keymap.drain().is_empty());
}

#[test]
fn mouse_cast_without_direction_stays_at_its_position() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "cast_no_direction": true,
            "initial_duration": 0, "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((690.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);
    assert!(!keymap.wants_pointer_lock());
    keymap.relative_motion(100.0, 0.0, start);
    assert!(keymap.drain().is_empty());
    keymap.release(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![up(4)]);
}

#[test]
fn mouse_cast_on_second_press_ignores_the_first_release() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnSecondPress", "initial_duration": 0,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);
    keymap.release(key("KeyQ"), start);
    assert!(keymap.drain().is_empty());
    assert!(keymap.cast_active());

    keymap.press(key("KeyQ"), start + ms(10));
    assert_eq!(keymap.drain(), vec![up(4)]);
    assert!(!keymap.cast_active());
    keymap.release(key("KeyQ"), start + ms(11));
    assert!(keymap.drain().is_empty());
}

#[test]
fn cancel_cast_swipes_then_nudges_before_lifting() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyQ"]},
           {"type": "CancelCast", "position": {"x": 40, "y": 40},
            "bind": ["KeyX"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);

    keymap.press(key("KeyX"), start + ms(10));
    assert!(keymap.drain().is_empty());
    assert!(!keymap.wants_pointer_lock());
    assert!(keymap.cast_active());

    keymap.tick(start + ms(35));
    assert_eq!(keymap.drain(), vec![motion(4, (70.0, 70.0))]);
    keymap.tick(start + ms(60));
    assert_eq!(keymap.drain(), vec![motion(4, (40.0, 40.0))]);
    keymap.tick(start + ms(110));
    assert_eq!(keymap.drain(), vec![motion(4, (90.0, 40.0)), up(4)]);
    assert!(!keymap.cast_active());
}

#[test]
fn abort_cast_lifts_the_active_touch_immediately() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    keymap.drain();
    keymap.abort_cast();
    assert_eq!(keymap.drain(), vec![up(4)]);
    assert!(!keymap.cast_active());
    assert!(!keymap.wants_pointer_lock());
    keymap.release(key("KeyQ"), start);
    assert!(keymap.drain().is_empty());
}

#[test]
fn pad_cast_follows_a_stick_and_releases_on_key_up() {
    let mut keymap = engine(
        r#"{"type": "PadCastSpell", "pointer_id": 5,
            "position": {"x": 200, "y": 200}, "release_mode": "OnRelease",
            "drag_radius": 100.0,
            "pad_bind": {"type": "JoyStick", "x": "LeftStickX", "y": "LeftStickY"},
            "bind": ["KeyE"]}"#,
    );
    let start = Instant::now();
    keymap.axis("LeftStickX", 0.5, start);
    keymap.press(key("KeyE"), start);
    assert_eq!(
        keymap.drain(),
        vec![down(5, (200.0, 200.0)), motion(5, (250.0, 200.0))]
    );
    assert!(!keymap.wants_pointer_lock());

    keymap.axis("LeftStickX", 0.0, start);
    assert_eq!(keymap.drain(), vec![motion(5, (200.0, 200.0))]);
    keymap.axis("LeftStickY", -1.0, start);
    assert_eq!(keymap.drain(), vec![motion(5, (200.0, 300.0))]);

    keymap.release(key("KeyE"), start);
    assert_eq!(keymap.drain(), vec![up(5)]);
    assert!(!keymap.cast_active());
}

#[test]
fn blocking_pad_cast_lifts_and_restarts_direction_pads() {
    let mut keymap = engine(
        r#"{"type": "DirectionPad", "pointer_id": 3,
            "position": {"x": 400, "y": 400}, "initial_duration": 0,
            "max_offset_x": 100.0, "max_offset_y": 100.0,
            "bind": {"type": "Button", "up": ["KeyW"], "down": ["KeyS"],
                     "left": ["KeyA"], "right": ["KeyD"]}},
           {"type": "PadCastSpell", "pointer_id": 5,
            "position": {"x": 200, "y": 200}, "release_mode": "OnRelease",
            "drag_radius": 100.0, "block_direction_pad": true,
            "pad_bind": {"type": "JoyStick", "x": "LeftStickX", "y": "LeftStickY"},
            "bind": ["KeyE"]}"#,
    );
    let start = Instant::now();
    keymap.press(key("KeyW"), start);
    assert_eq!(
        keymap.drain(),
        vec![down(3, (400.0, 400.0)), motion(3, (400.0, 300.0))]
    );

    keymap.press(key("KeyE"), start + ms(1));
    assert_eq!(keymap.drain(), vec![up(3), down(5, (200.0, 200.0))]);
    keymap.release(key("KeyW"), start + ms(2));
    assert!(keymap.drain().is_empty());
    keymap.press(key("KeyW"), start + ms(3));
    assert!(keymap.drain().is_empty());

    keymap.release(key("KeyE"), start + ms(4));
    assert_eq!(keymap.drain(), vec![up(5)]);
    keymap.tick(start + ms(5));
    assert_eq!(
        keymap.drain(),
        vec![down(3, (400.0, 400.0)), motion(3, (400.0, 300.0))]
    );
    keymap.release(key("KeyW"), start + ms(6));
    assert_eq!(keymap.drain(), vec![up(3)]);
}

#[test]
fn starting_a_cast_lifts_the_previous_one() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyQ"]},
           {"type": "MouseCastSpell", "pointer_id": 6,
            "position": {"x": 300, "y": 300}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyE"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    assert_eq!(keymap.drain(), vec![down(4, (100.0, 100.0))]);
    keymap.press(key("KeyE"), start + ms(1));
    assert_eq!(keymap.drain(), vec![up(4), down(6, (300.0, 300.0))]);
    keymap.release(key("KeyE"), start + ms(2));
    assert_eq!(keymap.drain(), vec![up(6)]);
}

#[test]
fn release_all_lifts_a_cast_and_clears_its_state() {
    let mut keymap = engine(
        r#"{"type": "MouseCastSpell", "pointer_id": 4,
            "position": {"x": 100, "y": 100}, "center": {"x": 640, "y": 360},
            "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
            "drag_radius": 100.0, "cast_radius": 100.0,
            "release_mode": "OnRelease", "initial_duration": 0,
            "bind": ["KeyQ"]}"#,
    );
    let start = Instant::now();
    keymap.pointer_motion((640.0, 360.0));
    keymap.press(key("KeyQ"), start);
    keymap.drain();
    keymap.release_all();
    assert_eq!(keymap.drain(), vec![up(4)]);
    assert!(!keymap.cast_active());
    assert!(!keymap.wants_pointer_lock());
}

#[test]
fn cast_bindings_and_pad_direction_buttons_are_intercepted() {
    let keymap = engine(
        r#"{"type": "PadCastSpell", "pointer_id": 5,
            "position": {"x": 200, "y": 200}, "release_mode": "OnRelease",
            "drag_radius": 100.0,
            "pad_bind": {"type": "Button", "up": ["KeyI"], "down": ["KeyK"],
                         "left": ["KeyJ"], "right": ["KeyL"]},
            "bind": ["KeyE"]},
           {"type": "CancelCast", "position": {"x": 40, "y": 40},
            "bind": ["KeyX"]}"#,
    );
    for name in ["KeyE", "KeyX", "KeyI", "KeyK", "KeyJ", "KeyL"] {
        assert!(keymap.intercepts(&key(name)), "{name}");
    }
}
