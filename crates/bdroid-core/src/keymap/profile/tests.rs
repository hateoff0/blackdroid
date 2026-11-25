// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const PROFILE: &str = r#"{
    "version": "0.0.1",
    "original_size": {"width": 2560, "height": 1440},
    "pin_order": 1,
    "mappings": [
        {"type": "SingleTap", "id": "tap", "position": {"x": 100, "y": 200},
         "pointer_id": 0, "duration": 50, "sync": false, "bind": ["KeyW"]},
        {"type": "RepeatTap", "id": "repeat", "position": {"x": 300, "y": 200},
         "pointer_id": 1, "duration": 30, "interval": 120, "bind": ["KeyE"]},
        {"type": "MultipleTap", "id": "multi", "pointer_id": 2,
         "items": [{"position": {"x": 10, "y": 20}, "duration": 30, "wait": 10},
                   {"position": {"x": 30, "y": 40}, "duration": 30, "wait": 10}],
         "bind": ["KeyQ"]},
        {"type": "Swipe", "id": "swipe", "pointer_id": 3,
         "positions": [{"x": 500, "y": 500}, {"x": 700, "y": 600}],
         "duration": 200, "enable_randomization": false, "bind": ["Space"]},
        {"type": "DirectionPad", "id": "dpad", "pointer_id": 4,
         "position": {"x": 400, "y": 400}, "initial_duration": 50,
         "max_offset_x": 120.0, "max_offset_y": 120.0,
         "bind": {"type": "Button", "up": ["KeyW"], "down": ["KeyS"],
                  "left": ["KeyA"], "right": ["KeyD"]}},
        {"type": "Fire", "id": "fire", "pointer_id": 5,
         "position": {"x": 2000, "y": 700}, "preserve_fps_control": true,
         "follow_fps_motion": true, "sensitivity_x": 1.0, "sensitivity_y": 1.0,
         "bind": ["M-Left"]},
        {"type": "Observation", "id": "look", "pointer_id": 6,
         "position": {"x": 1280, "y": 720}, "sensitivity_x": 1.0,
         "sensitivity_y": 1.0, "max_radius": 200.0, "bind": ["M-Right"]},
        {"type": "Fps", "id": "fps", "pointer_id": 7, "position": {"x": 1280, "y": 720},
         "sensitivity_x": 1.0, "sensitivity_y": 1.0,
         "max_offset_x": 200.0, "max_offset_y": 200.0,
         "touch_mode": {"type": "single", "interval": 0}, "pointer": "mouse",
         "bind": ["KeyF"]},
        {"type": "FutureThing", "id": "future", "bind": ["KeyX"]}
    ]
}"#;

#[test]
fn parses_a_scrcpy_mask_profile() {
    let profile = KeymapProfile::parse(PROFILE).unwrap();
    assert_eq!(profile.version, "0.0.1");
    assert_eq!(
        profile.original_size,
        Size {
            width: 2560,
            height: 1440
        }
    );
    assert_eq!(profile.mappings.len(), 9);
    assert_eq!(
        profile
            .mappings
            .iter()
            .map(Mapping::kind)
            .collect::<Vec<_>>(),
        [
            "SingleTap",
            "RepeatTap",
            "MultipleTap",
            "Swipe",
            "DirectionPad",
            "Fire",
            "Observation",
            "Fps",
            "FutureThing"
        ]
    );
    let Mapping::DirectionPad(dpad) = &profile.mappings[4] else {
        panic!("expected a direction pad");
    };
    let DirectionBinding::Button(bind) = &dpad.bind else {
        panic!("expected button directions");
    };
    assert_eq!(bind.up.buttons().len(), 1);
    let Mapping::SingleTap(tap) = &profile.mappings[0] else {
        panic!("expected a single tap");
    };
    assert_eq!(tap.bind.buttons().len(), 1);
    assert!(!tap.sync);

    let Mapping::Fire(fire) = &profile.mappings[5] else {
        panic!("expected a fire mapping");
    };
    assert!(fire.preserve_fps_control);
    assert!(fire.follow_fps_motion);
}

#[test]
fn fire_fps_flags_default_and_roundtrip() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "Fire", "position": {"x": 10, "y": 20}, "pointer_id": 0,
                "preserve_fps_control": false, "follow_fps_motion": true,
                "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["M-Left"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::Fire(fire) = &profile.mappings[0] else {
        panic!("expected a fire mapping");
    };
    assert!(!fire.preserve_fps_control);
    assert!(fire.follow_fps_motion);
    let text = serde_json::to_string(&profile).unwrap();
    assert!(text.contains(r#""preserve_fps_control":false"#));
    assert!(text.contains(r#""follow_fps_motion":true"#));
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);

    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "Fire", "position": {"x": 10, "y": 20}, "pointer_id": 0,
                "sensitivity_x": 1.0, "sensitivity_y": 1.0, "bind": ["M-Left"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::Fire(fire) = &profile.mappings[0] else {
        panic!("expected a fire mapping");
    };
    assert!(fire.preserve_fps_control);
    assert!(!fire.follow_fps_motion);
}

#[test]
fn single_tap_sync_defaults_off_and_roundtrips() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "SingleTap", "position": {"x": 10, "y": 20},
                "pointer_id": 0, "duration": 50, "sync": true, "bind": ["KeyW"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::SingleTap(tap) = &profile.mappings[0] else {
        panic!("expected a single tap");
    };
    assert!(tap.sync);
    let text = serde_json::to_string(&profile).unwrap();
    assert!(text.contains(r#""sync":true"#));
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);

    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "SingleTap", "position": {"x": 10, "y": 20},
                "pointer_id": 0, "duration": 50, "bind": ["KeyW"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::SingleTap(tap) = &profile.mappings[0] else {
        panic!("expected a single tap");
    };
    assert!(!tap.sync);
}

#[test]
fn detects_gamepad_profiles_and_joy_stick_axes() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [
                {"type": "SingleTap", "position": {"x": 10, "y": 20},
                 "pointer_id": 0, "duration": 50, "bind": ["G-South"]},
                {"type": "DirectionPad", "position": {"x": 640, "y": 360},
                 "pointer_id": 1, "initial_duration": 0,
                 "max_offset_x": 100.0, "max_offset_y": 100.0,
                 "bind": {"type": "JoyStick", "x": "LeftStickX", "y": "LeftStickY"}}
            ]
        }"#,
    )
    .unwrap();
    assert!(profile.uses_gamepad());
    assert!(
        !profile
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("gamepad axis"))
    );

    let keyboard = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{"type": "SingleTap", "position": {"x": 10, "y": 20},
                          "pointer_id": 0, "duration": 50, "bind": ["KeyW"]}]
        }"#,
    )
    .unwrap();
    assert!(!keyboard.uses_gamepad());

    let broken = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{"type": "DirectionPad", "position": {"x": 10, "y": 20},
                          "pointer_id": 0, "initial_duration": 0,
                          "max_offset_x": 10.0, "max_offset_y": 10.0,
                          "bind": {"type": "JoyStick", "x": "Nope", "y": "LeftStickY"}}]
        }"#,
    )
    .unwrap();
    assert!(
        broken
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unknown gamepad axis `Nope`"))
    );
}

#[test]
fn keeps_unsupported_mappings_verbatim_and_roundtrips() {
    let profile = KeymapProfile::parse(PROFILE).unwrap();
    let diagnostics = profile.diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("`FutureThing`"))
    );
    assert!(!diagnostics.iter().any(|d| d.mapping == Some(0)));

    let text = serde_json::to_string(&profile).unwrap();
    let again = KeymapProfile::parse(&text).unwrap();
    assert_eq!(profile, again);
}

#[test]
fn parses_fps_and_reports_deferred_touch_modes() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "Fps", "id": "look", "pointer_id": 0,
                "position": {"x": 640, "y": 360},
                "sensitivity_x": 1.5, "sensitivity_y": 1.2,
                "touch_mode": {"type": "dual", "another_pointer_id": 1,
                               "strategy": "overlap"},
                "interaction": {"pointer_id": 2, "open_position": {"x": 10, "y": 10}},
                "bind": ["KeyF"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::Fps(fps) = &profile.mappings[0] else {
        panic!("expected an fps mapping");
    };
    assert_eq!(fps.sensitivity_x, 1.5);
    assert!(matches!(fps.touch_mode, FpsTouchMode::Dual { .. }));
    let diagnostics = profile.diagnostics();
    let messages = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert!(!messages.iter().any(|m| m.contains("dual touch")));
    assert!(!messages.iter().any(|m| m.contains("interaction")));
}

#[test]
fn diagnostics_report_fps_interaction_pointer_conflicts_and_bounds() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [
                {"type": "Fps", "pointer_id": 0, "position": {"x": 640, "y": 360},
                 "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                 "interaction": {"pointer_id": 0,
                                 "open_position": {"x": 2000, "y": 10},
                                 "close_position": {"x": 20, "y": 20}},
                 "bind": ["KeyF"]},
                {"type": "Fps", "pointer_id": 1, "position": {"x": 640, "y": 360},
                 "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                 "touch_mode": {"type": "dual", "another_pointer_id": 2,
                                "strategy": "overlap"},
                 "interaction": {"pointer_id": 2, "open_position": {"x": 10, "y": 10}},
                 "bind": ["KeyG"]}
            ]
        }"#,
    )
    .unwrap();
    let diagnostics = profile.diagnostics();
    let messages = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("interaction pointer_id"))
            .count(),
        2
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("outside 1280x720"))
    );
}

#[test]
fn fps_defaults_are_linear_and_accept_lowercase_type() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "fps", "id": "look", "pointer_id": 0,
                "position": {"x": 640, "y": 360},
                "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                "bind": ["KeyF"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::Fps(fps) = &profile.mappings[0] else {
        panic!("expected an fps mapping");
    };
    assert_eq!(fps.acceleration, 0.0);
    assert_eq!(fps.knee, 1200.0);
    assert_eq!(fps.touch_mode, FpsTouchMode::Single { interval: 0 });

    let text = serde_json::to_string(&profile).unwrap();
    assert!(text.contains(r#""type":"Fps""#));
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);
}

#[test]
fn fps_single_touch_interval_parses_and_roundtrips() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [{
                "type": "Fps", "id": "look", "pointer_id": 0,
                "position": {"x": 640, "y": 360},
                "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                "touch_mode": {"type": "single", "interval": 120},
                "bind": ["KeyF"]
            }]
        }"#,
    )
    .unwrap();
    let Mapping::Fps(fps) = &profile.mappings[0] else {
        panic!("expected an fps mapping");
    };
    assert_eq!(fps.touch_mode, FpsTouchMode::Single { interval: 120 });
    assert!(
        !profile
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("interval"))
    );

    let text = serde_json::to_string(&profile).unwrap();
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);
}

#[test]
fn diagnostics_report_fps_acceleration_problems() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "0.0.1",
            "original_size": {"width": 1280, "height": 720},
            "mappings": [
                {"type": "Fps", "pointer_id": 0, "position": {"x": 640, "y": 360},
                 "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                 "acceleration": -0.5, "bind": ["KeyF"]},
                {"type": "Fps", "pointer_id": 1, "position": {"x": 640, "y": 360},
                 "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                 "acceleration": 1.0, "knee": 0.0, "bind": ["KeyG"]},
                {"type": "Fps", "pointer_id": 2, "position": {"x": 640, "y": 360},
                 "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                 "acceleration": 1.0, "pointer": "mouse", "bind": ["KeyH"]}
            ]
        }"#,
    )
    .unwrap();
    let messages = profile
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.to_string())
        .collect::<Vec<_>>();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("acceleration must be 0 or greater"))
    );
    assert!(messages.iter().any(|m| m.contains("knee must be positive")));
    assert!(messages.iter().any(|m| m.contains("touch mode only")));
}

#[test]
fn diagnostics_report_broken_mappings_without_refusing_them() {
    let profile = KeymapProfile::parse(
        r#"{
            "version": "",
            "original_size": {"width": 100, "height": 100},
            "mappings": [
                {"type": "SingleTap", "id": "same", "position": {"x": 200, "y": 0},
                 "pointer_id": 0, "duration": 50, "bind": ["KeyW"]},
                {"type": "RepeatTap", "id": "same", "position": {"x": 0, "y": 0},
                 "pointer_id": 1, "duration": 50, "interval": 50, "bind": []},
                {"type": "DirectionPad", "position": {"x": 0, "y": 0},
                 "pointer_id": 2, "initial_duration": 50,
                 "max_offset_x": 0.0, "max_offset_y": 0.0,
                 "bind": {"type": "Button", "up": [], "down": [], "left": [], "right": []}}
            ]
        }"#,
    )
    .unwrap();
    let messages = profile
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.to_string())
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|m| m.contains("version is empty")));
    assert!(messages.iter().any(|m| m.contains("outside 100x100")));
    assert!(messages.iter().any(|m| m.contains("duplicate mapping id")));
    assert!(messages.iter().any(|m| m.contains("binding is empty")));
    assert!(messages.iter().any(|m| m.contains("max_offset")));
    assert!(messages.iter().any(|m| m.contains("no direction bindings")));
}

#[test]
fn refuses_zero_size_and_unknown_keys() {
    let error = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 0, "height": 720}, "mappings": []}"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("original_size"));

    let error = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
            "mappings": [{"type": "SingleTap", "position": {"x": 1, "y": 1},
                          "pointer_id": 0, "duration": 50, "bind": ["KeyNope"]}]}"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("KeyNope"));
}

#[test]
fn refuses_an_oversized_profile() {
    let text = " ".repeat(MAX_KEYMAP_BYTES as usize + 1);
    let error = KeymapProfile::parse(&text).unwrap_err();
    assert!(error.to_string().contains("larger than"));
}

#[test]
fn empty_profile_is_valid_for_init() {
    let profile = KeymapProfile::empty(1280, 720);
    let text = serde_json::to_string_pretty(&profile).unwrap();
    let parsed = KeymapProfile::parse(&text).unwrap();
    assert_eq!(parsed, profile);
    assert_eq!(parsed.diagnostics().len(), 1);
    assert!(parsed.diagnostics()[0].message.contains("no mappings"));
    assert!(!text.contains("mouse_as_touch"));
}

#[test]
fn mouse_as_touch_is_opt_in_and_round_trips() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mappings": []}"#,
    )
    .unwrap();
    assert!(!profile.mouse_as_touch);
    assert_eq!(profile.mouse_touch_slot(), None);

    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mouse_as_touch": true, "mappings": []}"#,
    )
    .unwrap();
    assert!(profile.mouse_as_touch);
    assert_eq!(profile.mouse_touch_slot(), Some(0));
    let text = serde_json::to_string(&profile).unwrap();
    assert!(text.contains("\"mouse_as_touch\":true"));
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);
}

#[test]
fn mouse_as_touch_avoids_mapping_slots() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mouse_as_touch": true,
            "mappings": [
                {"type": "SingleTap", "pointer_id": 0, "position": {"x": 1, "y": 1},
                 "duration": 50, "bind": ["KeyW"]},
                {"type": "SingleTap", "pointer_id": 2, "position": {"x": 1, "y": 1},
                 "duration": 50, "bind": ["KeyE"]}
            ]}"#,
    )
    .unwrap();
    assert_eq!(profile.mouse_touch_slot(), Some(1));
}

#[test]
fn mouse_as_touch_reports_when_every_slot_is_taken() {
    let mappings = (0..10)
        .map(|pointer_id| {
            format!(
                r#"{{"type": "SingleTap", "pointer_id": {pointer_id},
                    "position": {{"x": 1, "y": 1}}, "duration": 50, "bind": ["KeyW"]}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let profile = KeymapProfile::parse(&format!(
        r#"{{"version": "0.0.1", "original_size": {{"width": 100, "height": 100}},
            "mouse_as_touch": true, "mappings": [{mappings}]}}"#
    ))
    .unwrap();
    assert_eq!(profile.mouse_touch_slot(), None);
    assert!(
        profile
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("free touch slot"))
    );
}

#[test]
fn cast_spell_mappings_parse_and_round_trip() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
            "mappings": [
                {"type": "MouseCastSpell", "id": "mouse", "note": "aim",
                 "pointer_id": 4, "position": {"x": 100, "y": 200},
                 "center": {"x": 640, "y": 360},
                 "horizontal_scale_factor": 1.0, "vertical_scale_factor": 0.5,
                 "drag_radius": 180, "cast_radius": 220,
                 "release_mode": "OnRelease", "cast_no_direction": false,
                 "initial_duration": 80, "enable_initial_swipe_randomization": false,
                 "bind": ["KeyQ"], "random_offset_x": 0, "random_offset_y": 0,
                 "script_hooks": {"before_script": "", "after_script": ""}},
                {"type": "PadCastSpell", "id": "pad", "pointer_id": 5,
                 "position": {"x": 1100, "y": 600},
                 "release_mode": "OnSecondPress", "drag_radius": 160,
                 "block_direction_pad": true,
                 "pad_bind": {"type": "JoyStick", "x": "RightStickX", "y": "RightStickY"},
                 "bind": ["KeyE"], "random_offset_x": 0, "random_offset_y": 0,
                 "enable_randomization": false},
                {"type": "CancelCast", "id": "cancel", "position": {"x": 100, "y": 100},
                 "bind": ["KeyX"]}
            ]}"#,
    )
    .unwrap();
    assert_eq!(profile.mappings.len(), 3);
    assert!(matches!(
        &profile.mappings[0],
        Mapping::MouseCastSpell(m) if m.release_mode == MouseCastReleaseMode::OnRelease
            && m.pointer_id == 4 && m.center == Position { x: 640, y: 360 }
    ));
    assert!(matches!(
        &profile.mappings[1],
        Mapping::PadCastSpell(m) if m.release_mode == PadCastReleaseMode::OnSecondPress
            && m.block_direction_pad
    ));
    assert!(matches!(&profile.mappings[2], Mapping::CancelCast(m) if m.id == "cancel"));
    assert!(profile.uses_gamepad());
    assert!(
        profile.diagnostics().is_empty(),
        "{:?}",
        profile.diagnostics()
    );

    let text = serde_json::to_string_pretty(&profile).unwrap();
    assert!(text.contains("script_hooks"));
    assert!(text.contains("\"release_mode\": \"OnSecondPress\""));
    assert_eq!(KeymapProfile::parse(&text).unwrap(), profile);
}

#[test]
fn diagnostics_report_broken_cast_spells() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mappings": [
                {"type": "MouseCastSpell", "pointer_id": 0,
                 "position": {"x": 1, "y": 1}, "center": {"x": 200, "y": 1},
                 "horizontal_scale_factor": 0.0, "vertical_scale_factor": 1.0,
                 "drag_radius": -1.0, "cast_radius": 0.0,
                 "release_mode": "OnRelease", "bind": []},
                {"type": "PadCastSpell", "pointer_id": 1,
                 "position": {"x": 1, "y": 1}, "release_mode": "OnRelease",
                 "drag_radius": -1.0,
                 "pad_bind": {"type": "JoyStick", "x": "Nope", "y": "RightStickY"},
                 "bind": []},
                {"type": "CancelCast", "position": {"x": 1, "y": 1}, "bind": []}
            ]}"#,
    )
    .unwrap();
    let messages = profile
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.to_string())
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|m| m.contains("outside 100x100")));
    assert!(messages.iter().any(|m| m.contains("cast_radius")));
    assert!(messages.iter().any(|m| m.contains("drag_radius")));
    assert!(messages.iter().any(|m| m.contains("scale factors")));
    assert!(messages.iter().any(|m| m.contains("unknown gamepad axis")));
    assert!(messages.iter().any(|m| m.contains("binding is empty")));
}

#[test]
fn mouse_as_touch_avoids_cast_slots() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mouse_as_touch": true,
            "mappings": [
                {"type": "MouseCastSpell", "pointer_id": 0,
                 "position": {"x": 1, "y": 1}, "center": {"x": 50, "y": 50},
                 "horizontal_scale_factor": 1.0, "vertical_scale_factor": 1.0,
                 "drag_radius": 10.0, "cast_radius": 20.0,
                 "release_mode": "OnRelease", "bind": ["KeyQ"]},
                {"type": "PadCastSpell", "pointer_id": 1,
                 "position": {"x": 1, "y": 1}, "release_mode": "OnRelease",
                 "drag_radius": 10.0,
                 "pad_bind": {"type": "JoyStick", "x": "LeftStickX", "y": "LeftStickY"},
                 "bind": ["KeyE"]}
            ]}"#,
    )
    .unwrap();
    assert_eq!(profile.mouse_touch_slot(), Some(2));
}

#[test]
fn unknown_fields_survive_a_load_and_save_roundtrip() {
    let text = r#"{
        "version": "0.0.1",
        "original_size": {"width": 100, "height": 100},
        "mouse_as_touch": true,
        "future_profile_field": {"keep": true},
        "mappings": [
            {"type": "SingleTap", "id": "tap", "position": {"x": 1, "y": 2},
             "pointer_id": 0, "duration": 0, "bind": ["KeyW"],
             "future_mapping_field": 7},
            {"type": "Swipe", "id": "swipe", "pointer_id": 1,
             "positions": [{"x": 1, "y": 1}], "duration": 100, "bind": [],
             "future_swipe_field": "x"},
            {"type": "DirectionPad", "pointer_id": 2, "position": {"x": 1, "y": 1},
             "initial_duration": 0, "max_offset_x": 10.0, "max_offset_y": 10.0,
             "bind": {"type": "Button", "up": [], "down": [], "left": [], "right": [],
                      "future_direction_field": 3}}
        ]
    }"#;
    let profile = KeymapProfile::parse(text).unwrap();
    let rewritten = serde_json::to_value(&profile).unwrap();
    assert_eq!(rewritten["future_profile_field"]["keep"], true);
    assert_eq!(rewritten["mappings"][0]["future_mapping_field"], 7);
    assert_eq!(rewritten["mappings"][1]["future_swipe_field"], "x");
    assert_eq!(
        rewritten["mappings"][2]["bind"]["future_direction_field"],
        3
    );
}

#[test]
fn overlay_opacity_defaults_to_half_and_validates_its_range() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mappings": []}"#,
    )
    .unwrap();
    assert_eq!(profile.overlay_opacity, 0.5);
    let text = serde_json::to_string(&profile).unwrap();
    assert!(!text.contains("overlay_opacity"), "{text}");

    let mut profile = profile;
    profile.overlay_opacity = 0.0;
    let text = serde_json::to_string(&profile).unwrap();
    assert!(text.contains("\"overlay_opacity\":0.0"), "{text}");
    profile.overlay_opacity = 1.5;
    assert!(profile.validate().is_err());
}

#[test]
fn atomic_writes_replace_a_profile_and_create_directories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keymaps/gaming.json");
    let mut profile = KeymapProfile::empty(1280, 720);
    profile.overlay_opacity = 0.25;
    profile.write_atomic(&path).unwrap();
    let loaded = KeymapProfile::load(&path).unwrap();
    assert_eq!(loaded.overlay_opacity, 0.25);
    assert!(!dir.path().join("keymaps/gaming.json.tmp").exists());
}

#[test]
fn new_mappings_take_the_first_free_touch_slot() {
    let profile = KeymapProfile::parse(
        r#"{"version": "0.0.1", "original_size": {"width": 100, "height": 100},
            "mappings": [
                {"type": "SingleTap", "id": "a", "position": {"x": 1, "y": 1},
                 "pointer_id": 0, "duration": 0, "bind": []},
                {"type": "SingleTap", "id": "b", "position": {"x": 1, "y": 1},
                 "pointer_id": 2, "duration": 0, "bind": []}
            ]}"#,
    )
    .unwrap();
    assert_eq!(profile.next_pointer_id(), 1);
}
