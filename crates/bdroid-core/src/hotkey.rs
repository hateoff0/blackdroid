// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard shortcut names shared by the shell, the CLI and the launcher.

/// Linux evdev code for a single function key name, `F1`..`F12`.
pub fn function_keycode(raw: &str) -> Result<u32, String> {
    let key = raw.trim().to_ascii_uppercase();
    let number = key
        .strip_prefix('F')
        .and_then(|digits| digits.parse::<u8>().ok());
    match number {
        Some(1) => Ok(59),
        Some(2) => Ok(60),
        Some(3) => Ok(61),
        Some(4) => Ok(62),
        Some(5) => Ok(63),
        Some(6) => Ok(64),
        Some(7) => Ok(65),
        Some(8) => Ok(66),
        Some(9) => Ok(67),
        Some(10) => Ok(68),
        Some(11) => Ok(87),
        Some(12) => Ok(88),
        _ => Err(format!("{raw:?} is not a function key; use F1..F12")),
    }
}

/// Canonical launcher shortcut such as `Ctrl+K`, or an error that explains the format.
///
/// Launcher shortcuts always carry a modifier so a bare letter cannot fire while the
/// user types.
pub fn normalize_launcher_shortcut(raw: &str) -> Result<String, String> {
    let mut parts: Vec<&str> = raw.split('+').map(str::trim).collect();
    let Some(key) = parts.pop() else {
        return Err("use a modifier and a key, e.g. Ctrl+N".to_owned());
    };
    if parts.is_empty() {
        return Err("use a modifier and a key, e.g. Ctrl+N".to_owned());
    }
    let (mut ctrl, mut alt, mut shift, mut meta) = (false, false, false, false);
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "meta" | "super" | "win" => meta = true,
            other => {
                return Err(format!(
                    "{other:?} is not a modifier; use Ctrl, Alt, Shift or Meta"
                ));
            }
        }
    }
    if !(ctrl || alt || meta) {
        return Err("use Ctrl, Alt or Meta with the key".to_owned());
    }
    let key = key.to_ascii_uppercase();
    let single = key.chars().count() == 1 && key.chars().all(|ch| ch.is_ascii_alphanumeric());
    if !single && function_keycode(&key).is_err() {
        return Err(format!("{key:?} is not a letter, digit or F1..F12"));
    }
    let mut out = String::new();
    for (enabled, name) in [
        (ctrl, "Ctrl"),
        (alt, "Alt"),
        (shift, "Shift"),
        (meta, "Meta"),
    ] {
        if enabled {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(&key);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_keys_map_to_evdev_codes() {
        assert_eq!(function_keycode("F1"), Ok(59));
        assert_eq!(function_keycode("f10"), Ok(68));
        assert_eq!(function_keycode("F11"), Ok(87));
        assert_eq!(function_keycode("F12"), Ok(88));
        assert!(function_keycode("F13").is_err());
        assert!(function_keycode("Escape").is_err());
    }

    #[test]
    fn launcher_shortcuts_are_canonical_and_need_a_modifier() {
        assert_eq!(
            normalize_launcher_shortcut("ctrl+n"),
            Ok("Ctrl+N".to_owned())
        );
        assert_eq!(
            normalize_launcher_shortcut("Shift + alt + F11"),
            Ok("Alt+Shift+F11".to_owned())
        );
        assert_eq!(
            normalize_launcher_shortcut("Ctrl+Ctrl+K"),
            Ok("Ctrl+K".to_owned())
        );
        assert!(normalize_launcher_shortcut("Shift+N").is_err());
        assert!(normalize_launcher_shortcut("Ctrl+?").is_err());
        assert!(normalize_launcher_shortcut("N").is_err());
    }
}
