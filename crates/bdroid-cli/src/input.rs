// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest input: tap, swipe, text and key events through `adb shell input`.
//!
//! The wrappers keep the guest shell out of the caller's hands: coordinates and key
//! codes are validated, and text is single-quoted for the remote shell. They still use
//! the existing `adb.shell` RPC, so the daemon surface does not grow.

use bdroid_client::Client;
use clap::Subcommand;
use std::path::Path;
use std::process::ExitCode;

use crate::emit;

#[derive(Debug, Subcommand)]
pub(crate) enum InputAction {
    /// Tap at guest screen coordinates.
    Tap { name: String, x: u32, y: u32 },
    /// Swipe between two guest screen points.
    Swipe {
        name: String,
        x1: u32,
        y1: u32,
        x2: u32,
        y2: u32,
        /// Gesture duration in milliseconds (1–60000).
        #[arg(long, default_value_t = 300)]
        duration: u64,
    },
    /// Type printable text at the current focus.
    Text {
        name: String,
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// Send a key event by `KEYCODE_*` name or numeric code.
    Key {
        name: String,
        #[arg(allow_hyphen_values = true)]
        key: String,
    },
}

/// Quote one word for the guest shell. `adb shell` joins its argv with spaces, so the
/// quoting has to survive that join rather than rely on the host process argv.
fn shell_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

/// `input keyevent` accepts `KEYCODE_HOME` or a number. Accept `home` too and reject
/// anything that could carry shell syntax.
fn key_code(key: &str) -> Result<String, Box<dyn std::error::Error>> {
    let key = key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(crate::invalid(format!(
            "invalid key {key:?}; use KEYCODE_HOME or a numeric key code"
        )));
    }
    if key.chars().all(|ch| ch.is_ascii_digit()) {
        return Ok(key.to_owned());
    }
    let upper = key.to_ascii_uppercase();
    if upper.starts_with("KEYCODE_") {
        Ok(upper)
    } else {
        Ok(format!("KEYCODE_{upper}"))
    }
}

fn text_arg(text: &str) -> Result<String, Box<dyn std::error::Error>> {
    if text.is_empty() {
        return Err(crate::invalid("input text needs non-empty text"));
    }
    if text.chars().any(char::is_control) {
        return Err(crate::invalid(
            "input text rejects control characters; use `bdroid input key ENTER` or `TAB`",
        ));
    }
    Ok(shell_quote(text))
}

/// `(instance, argv for adb.shell)` for one action. Validation happens before the
/// daemon is contacted, so a malformed call changes nothing.
fn argv(action: InputAction) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    match action {
        InputAction::Tap { name, x, y } => Ok((
            name,
            vec![
                "input".to_owned(),
                "tap".to_owned(),
                x.to_string(),
                y.to_string(),
            ],
        )),
        InputAction::Swipe {
            name,
            x1,
            y1,
            x2,
            y2,
            duration,
        } => {
            if !(1..=60_000).contains(&duration) {
                return Err(crate::invalid(
                    "swipe duration must be between 1 and 60000 ms",
                ));
            }
            Ok((
                name,
                vec![
                    "input".to_owned(),
                    "swipe".to_owned(),
                    x1.to_string(),
                    y1.to_string(),
                    x2.to_string(),
                    y2.to_string(),
                    duration.to_string(),
                ],
            ))
        }
        InputAction::Text { name, text } => Ok((
            name,
            vec!["input".to_owned(), "text".to_owned(), text_arg(&text)?],
        )),
        InputAction::Key { name, key } => Ok((
            name,
            vec!["input".to_owned(), "keyevent".to_owned(), key_code(&key)?],
        )),
    }
}

fn print_output(result: &bdroid_proto::AdbOutput) {
    if !result.output.is_empty() {
        print!("{}", result.output);
        if !result.output.ends_with('\n') {
            println!();
        }
    }
    if !result.stderr.is_empty() {
        eprint!("{}", result.stderr);
        if !result.stderr.ends_with('\n') {
            eprintln!();
        }
    }
    if result.timed_out {
        eprintln!("bdroid: input timed out");
    } else if result.exit_code != 0 {
        eprintln!("bdroid: input failed (exit {})", result.exit_code);
    }
}

pub(crate) fn run(
    socket: &Path,
    action: InputAction,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let (name, args) = argv(action)?;
    let mut client = Client::connect(socket)?;
    // The daemon enforces 60 s; leave it room to report before the client gives up.
    client.set_read_timeout(Some(std::time::Duration::from_secs(90)))?;
    let result = client.adb_shell_with_timeout(&name, args, 60)?;
    emit(json, &result, || print_output(&result))?;
    if result.timed_out || result.exit_code != 0 {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{InputAction, argv, key_code, shell_quote};

    #[test]
    fn text_is_quoted_for_the_guest_shell() {
        assert_eq!(shell_quote("hello world"), "'hello world'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("a;b&&c"), "'a;b&&c'");
    }

    #[test]
    fn key_names_normalize_and_reject_shell_syntax() {
        assert_eq!(key_code("home").unwrap(), "KEYCODE_HOME");
        assert_eq!(key_code("KEYCODE_BACK").unwrap(), "KEYCODE_BACK");
        assert_eq!(key_code("3").unwrap(), "3");
        assert!(key_code("HOME; id").is_err());
        assert!(key_code("").is_err());
    }

    #[test]
    fn actions_build_the_expected_shell_argv() {
        let (name, args) = argv(InputAction::Tap {
            name: "gaming".to_owned(),
            x: 10,
            y: 20,
        })
        .unwrap();
        assert_eq!(name, "gaming");
        assert_eq!(args, ["input", "tap", "10", "20"]);

        let (_, args) = argv(InputAction::Swipe {
            name: "gaming".to_owned(),
            x1: 1,
            y1: 2,
            x2: 3,
            y2: 4,
            duration: 500,
        })
        .unwrap();
        assert_eq!(args, ["input", "swipe", "1", "2", "3", "4", "500"]);

        let (_, args) = argv(InputAction::Text {
            name: "gaming".to_owned(),
            text: "a b".to_owned(),
        })
        .unwrap();
        assert_eq!(args, ["input", "text", "'a b'"]);

        let (_, args) = argv(InputAction::Key {
            name: "gaming".to_owned(),
            key: "enter".to_owned(),
        })
        .unwrap();
        assert_eq!(args, ["input", "keyevent", "KEYCODE_ENTER"]);
    }

    #[test]
    fn malformed_actions_are_refused_before_connecting() {
        assert!(
            argv(InputAction::Text {
                name: "gaming".to_owned(),
                text: "line\nbreak".to_owned(),
            })
            .is_err()
        );
        assert!(
            argv(InputAction::Swipe {
                name: "gaming".to_owned(),
                x1: 0,
                y1: 0,
                x2: 1,
                y2: 1,
                duration: 0,
            })
            .is_err()
        );
    }
}
