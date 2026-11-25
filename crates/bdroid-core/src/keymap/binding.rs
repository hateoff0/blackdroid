// SPDX-License-Identifier: GPL-3.0-or-later
//! scrcpy-mask key names and bindings.
//!
//! The profile stores a binding as an array of strings. A one-element array is a
//! single key; several elements are a chord and all of them must be held. Names
//! follow Bevy's `KeyCode`/`MouseButton` spelling (`KeyW`, `Digit0`, `M-Left`),
//! which is what scrcpy-mask writes. The parser also accepts `KeyW+ShiftLeft`
//! inside one string for hand-written profiles.

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// One physical input in a binding.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InputId {
    /// Linux evdev key code (`KEY_A` = 30, not the XKB code).
    Key(u32),
    /// Linux evdev mouse button code (`BTN_LEFT` = 0x110).
    Mouse(u32),
    /// Mouse wheel direction; parsed and preserved, the shell has no scroll controller.
    ScrollUp,
    ScrollDown,
    /// Gamepad button; delivered by the shell's evdev gamepad source.
    Gamepad(String),
}

impl InputId {
    /// Human-readable name used in diagnostics and normalized output.
    pub fn name(&self) -> String {
        match self {
            Self::Key(code) => key_name(*code).unwrap_or_else(|| format!("Key-{code}")),
            Self::Mouse(code) => mouse_name(*code).unwrap_or_else(|| format!("M-Other-{code}")),
            Self::ScrollUp => "ScrollUp".to_owned(),
            Self::ScrollDown => "ScrollDown".to_owned(),
            Self::Gamepad(name) => format!("G-{name}"),
        }
    }
}

/// A scrcpy-mask `ButtonBinding`: an unordered chord.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InputBinding {
    buttons: Vec<InputId>,
}

impl InputBinding {
    pub fn parse(names: &[String]) -> Result<Self, String> {
        let mut buttons = Vec::new();
        for raw in names {
            for name in raw.split('+') {
                let name = name.trim();
                if name.is_empty() {
                    continue;
                }
                buttons.push(parse_input(name)?);
            }
        }
        Ok(Self { buttons })
    }

    /// Build a binding from captured inputs, dropping duplicates but keeping
    /// the order the user pressed them in.
    pub fn from_buttons(buttons: Vec<InputId>) -> Self {
        let mut unique = Vec::with_capacity(buttons.len());
        for button in buttons {
            if !unique.contains(&button) {
                unique.push(button);
            }
        }
        Self { buttons: unique }
    }

    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty()
    }

    pub fn buttons(&self) -> &[InputId] {
        &self.buttons
    }

    /// True when every input in this binding is currently pressed. An empty
    /// binding is never active; scrcpy-mask uses empty bindings for placeholders.
    pub fn is_pressed(&self, pressed: impl Fn(&InputId) -> bool) -> bool {
        !self.buttons.is_empty() && self.buttons.iter().all(pressed)
    }

    pub fn has_keyboard(&self) -> bool {
        self.buttons
            .iter()
            .any(|button| matches!(button, InputId::Key(_)))
    }

    pub fn has_gamepad(&self) -> bool {
        self.buttons
            .iter()
            .any(|button| matches!(button, InputId::Gamepad(_)))
    }
}

impl Serialize for InputBinding {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_seq(self.buttons.iter().map(InputId::name))
    }
}

impl<'de> Deserialize<'de> for InputBinding {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BindingVisitor;

        impl<'de> Visitor<'de> for BindingVisitor {
            type Value = InputBinding;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an array of scrcpy-mask key names")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: de::SeqAccess<'de>,
            {
                let mut names = Vec::new();
                while let Some(name) = seq.next_element::<String>()? {
                    names.push(name);
                }
                InputBinding::parse(&names).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_seq(BindingVisitor)
    }
}

/// Parse one name. Unknown names are an error, not a silent no-op: a typo in a
/// profile should be visible before the guest starts.
pub fn parse_input(name: &str) -> Result<InputId, String> {
    if let Some(rest) = name.strip_prefix("M-") {
        return mouse_code(rest)
            .map(InputId::Mouse)
            .ok_or_else(|| format!("unknown mouse button `{name}`"));
    }
    if let Some(rest) = name.strip_prefix("G-") {
        return Ok(InputId::Gamepad(rest.to_owned()));
    }
    if name == "ScrollUp" {
        return Ok(InputId::ScrollUp);
    }
    if name == "ScrollDown" {
        return Ok(InputId::ScrollDown);
    }
    if let Some(code) = key_code(name) {
        return Ok(InputId::Key(code));
    }
    Err(format!("unknown key `{name}`"))
}

/// True for a scrcpy-mask gamepad axis name. `Other-N` follows Bevy's
/// `GamepadAxis::Other(u8)` spelling.
pub fn is_gamepad_axis(name: &str) -> bool {
    matches!(
        name,
        "LeftStickX" | "LeftStickY" | "LeftZ" | "RightStickX" | "RightStickY" | "RightZ"
    ) || name
        .strip_prefix("Other-")
        .is_some_and(|code| code.parse::<u8>().is_ok())
}

fn mouse_code(name: &str) -> Option<u32> {
    match name {
        "Left" => Some(0x110),
        "Right" => Some(0x111),
        "Middle" => Some(0x112),
        "Back" => Some(0x116),
        "Forward" => Some(0x115),
        other => other
            .strip_prefix("Other-")
            .and_then(|code| code.parse().ok()),
    }
}

fn mouse_name(code: u32) -> Option<String> {
    match code {
        0x110 => Some("M-Left".to_owned()),
        0x111 => Some("M-Right".to_owned()),
        0x112 => Some("M-Middle".to_owned()),
        0x116 => Some("M-Back".to_owned()),
        0x115 => Some("M-Forward".to_owned()),
        other => Some(format!("M-Other-{other}")),
    }
}

/// Linux evdev key codes for the names scrcpy-mask writes.
///
/// Values are from `linux/input-event-codes.h`; the shell receives XKB keycodes
/// (evdev + 8) and subtracts the offset before matching.
pub fn key_code(name: &str) -> Option<u32> {
    let code = match name {
        "Escape" => 1,
        "Digit1" => 2,
        "Digit2" => 3,
        "Digit3" => 4,
        "Digit4" => 5,
        "Digit5" => 6,
        "Digit6" => 7,
        "Digit7" => 8,
        "Digit8" => 9,
        "Digit9" => 10,
        "Digit0" => 11,
        "Minus" => 12,
        "Equal" => 13,
        "Backspace" => 14,
        "Tab" => 15,
        "KeyQ" => 16,
        "KeyW" => 17,
        "KeyE" => 18,
        "KeyR" => 19,
        "KeyT" => 20,
        "KeyY" => 21,
        "KeyU" => 22,
        "KeyI" => 23,
        "KeyO" => 24,
        "KeyP" => 25,
        "BracketLeft" => 26,
        "BracketRight" => 27,
        "Enter" => 28,
        "ControlLeft" => 29,
        "KeyA" => 30,
        "KeyS" => 31,
        "KeyD" => 32,
        "KeyF" => 33,
        "KeyG" => 34,
        "KeyH" => 35,
        "KeyJ" => 36,
        "KeyK" => 37,
        "KeyL" => 38,
        "Semicolon" => 39,
        "Quote" => 40,
        "Backquote" => 41,
        "ShiftLeft" => 42,
        "Backslash" => 43,
        "KeyZ" => 44,
        "KeyX" => 45,
        "KeyC" => 46,
        "KeyV" => 47,
        "KeyB" => 48,
        "KeyN" => 49,
        "KeyM" => 50,
        "Comma" => 51,
        "Period" => 52,
        "Slash" => 53,
        "ShiftRight" => 54,
        "NumpadMultiply" => 55,
        "AltLeft" => 56,
        "Space" => 57,
        "CapsLock" => 58,
        "F1" => 59,
        "F2" => 60,
        "F3" => 61,
        "F4" => 62,
        "F5" => 63,
        "F6" => 64,
        "F7" => 65,
        "F8" => 66,
        "F9" => 67,
        "F10" => 68,
        "NumLock" => 69,
        "ScrollLock" => 70,
        "Numpad7" => 71,
        "Numpad8" => 72,
        "Numpad9" => 73,
        "NumpadSubtract" => 74,
        "Numpad4" => 75,
        "Numpad5" => 76,
        "Numpad6" => 77,
        "NumpadAdd" => 78,
        "Numpad1" => 79,
        "Numpad2" => 80,
        "Numpad3" => 81,
        "Numpad0" => 82,
        "NumpadDecimal" => 83,
        "IntlBackslash" => 86,
        "F11" => 87,
        "F12" => 88,
        "IntlRo" => 89,
        "NumpadEnter" => 96,
        "ControlRight" => 97,
        "NumpadDivide" => 98,
        "PrintScreen" => 99,
        "AltRight" => 100,
        "Home" => 102,
        "ArrowUp" => 103,
        "PageUp" => 104,
        "ArrowLeft" => 105,
        "ArrowRight" => 106,
        "End" => 107,
        "ArrowDown" => 108,
        "PageDown" => 109,
        "Insert" => 110,
        "Delete" => 111,
        "NumpadEqual" => 117,
        "Pause" => 119,
        "NumpadComma" => 121,
        "IntlYen" => 124,
        "SuperLeft" | "MetaLeft" => 125,
        "SuperRight" | "MetaRight" => 126,
        "ContextMenu" => 127,
        "F13" => 183,
        "F14" => 184,
        "F15" => 185,
        "F16" => 186,
        "F17" => 187,
        "F18" => 188,
        "F19" => 189,
        "F20" => 190,
        "F21" => 191,
        "F22" => 192,
        "F23" => 193,
        "F24" => 194,
        _ => return None,
    };
    Some(code)
}

fn key_name(code: u32) -> Option<String> {
    let name = match code {
        1 => "Escape",
        2 => "Digit1",
        3 => "Digit2",
        4 => "Digit3",
        5 => "Digit4",
        6 => "Digit5",
        7 => "Digit6",
        8 => "Digit7",
        9 => "Digit8",
        10 => "Digit9",
        11 => "Digit0",
        12 => "Minus",
        13 => "Equal",
        14 => "Backspace",
        15 => "Tab",
        16 => "KeyQ",
        17 => "KeyW",
        18 => "KeyE",
        19 => "KeyR",
        20 => "KeyT",
        21 => "KeyY",
        22 => "KeyU",
        23 => "KeyI",
        24 => "KeyO",
        25 => "KeyP",
        26 => "BracketLeft",
        27 => "BracketRight",
        28 => "Enter",
        29 => "ControlLeft",
        30 => "KeyA",
        31 => "KeyS",
        32 => "KeyD",
        33 => "KeyF",
        34 => "KeyG",
        35 => "KeyH",
        36 => "KeyJ",
        37 => "KeyK",
        38 => "KeyL",
        39 => "Semicolon",
        40 => "Quote",
        41 => "Backquote",
        42 => "ShiftLeft",
        43 => "Backslash",
        44 => "KeyZ",
        45 => "KeyX",
        46 => "KeyC",
        47 => "KeyV",
        48 => "KeyB",
        49 => "KeyN",
        50 => "KeyM",
        51 => "Comma",
        52 => "Period",
        53 => "Slash",
        54 => "ShiftRight",
        55 => "NumpadMultiply",
        56 => "AltLeft",
        57 => "Space",
        58 => "CapsLock",
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        69 => "NumLock",
        70 => "ScrollLock",
        71 => "Numpad7",
        72 => "Numpad8",
        73 => "Numpad9",
        74 => "NumpadSubtract",
        75 => "Numpad4",
        76 => "Numpad5",
        77 => "Numpad6",
        78 => "NumpadAdd",
        79 => "Numpad1",
        80 => "Numpad2",
        81 => "Numpad3",
        82 => "Numpad0",
        83 => "NumpadDecimal",
        86 => "IntlBackslash",
        87 => "F11",
        88 => "F12",
        89 => "IntlRo",
        96 => "NumpadEnter",
        97 => "ControlRight",
        98 => "NumpadDivide",
        99 => "PrintScreen",
        100 => "AltRight",
        102 => "Home",
        103 => "ArrowUp",
        104 => "PageUp",
        105 => "ArrowLeft",
        106 => "ArrowRight",
        107 => "End",
        108 => "ArrowDown",
        109 => "PageDown",
        110 => "Insert",
        111 => "Delete",
        117 => "NumpadEqual",
        119 => "Pause",
        121 => "NumpadComma",
        124 => "IntlYen",
        125 => "SuperLeft",
        126 => "SuperRight",
        127 => "ContextMenu",
        183 => "F13",
        184 => "F14",
        185 => "F15",
        186 => "F16",
        187 => "F17",
        188 => "F18",
        189 => "F19",
        190 => "F20",
        191 => "F21",
        192 => "F22",
        193 => "F23",
        194 => "F24",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_keys_and_chords() {
        let binding = InputBinding::parse(&["ControlLeft+KeyW".to_owned()]).unwrap();
        assert_eq!(binding.buttons(), &[InputId::Key(29), InputId::Key(17)]);
        assert!(binding.is_pressed(|input| matches!(input, InputId::Key(29 | 17))));
        assert!(!binding.is_pressed(|input| matches!(input, InputId::Key(29))));
    }

    #[test]
    fn parses_mouse_and_gamepad_names() {
        assert_eq!(parse_input("M-Left").unwrap(), InputId::Mouse(0x110));
        assert_eq!(
            parse_input("G-South").unwrap(),
            InputId::Gamepad("South".to_owned())
        );
        assert!(parse_input("KeyNope").is_err());

        let gamepad = InputBinding::parse(&["G-South".to_owned()]).unwrap();
        assert!(gamepad.has_gamepad());
        let keyboard = InputBinding::parse(&["KeyW".to_owned()]).unwrap();
        assert!(!keyboard.has_gamepad());
    }

    #[test]
    fn accepts_known_gamepad_axes() {
        assert!(is_gamepad_axis("LeftStickX"));
        assert!(is_gamepad_axis("RightZ"));
        assert!(is_gamepad_axis("Other-3"));
        assert!(!is_gamepad_axis("LeftStick"));
        assert!(!is_gamepad_axis("Other-300"));
    }

    #[test]
    fn empty_binding_is_never_pressed() {
        let binding = InputBinding::default();
        assert!(binding.is_empty());
        assert!(!binding.is_pressed(|_| true));
    }

    #[test]
    fn captured_buttons_keep_order_and_drop_duplicates() {
        let binding =
            InputBinding::from_buttons(vec![InputId::Key(29), InputId::Key(17), InputId::Key(29)]);
        assert_eq!(binding.buttons(), &[InputId::Key(29), InputId::Key(17)]);
    }
}
