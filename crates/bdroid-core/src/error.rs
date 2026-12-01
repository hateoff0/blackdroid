// SPDX-License-Identifier: GPL-3.0-or-later
//! `CoreError` and its `Display`/`Error`/`From<io::Error>` implementations.

use std::fmt;
use std::io;

#[derive(Debug)]
pub enum CoreError {
    Io(io::Error),
    Toml(String),
    Json(String),
    Config(String),
    Setup(String),
    Keymap(String),
    NotFound(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Toml(e) => write!(f, "invalid instance.toml: {e}"),
            Self::Json(e) => write!(f, "invalid JSON: {e}"),
            Self::Config(e) => write!(f, "invalid instance: {e}"),
            Self::Setup(e) => f.write_str(e),
            Self::Keymap(e) => write!(f, "invalid keymap: {e}"),
            Self::NotFound(e) => write!(f, "not found: {e}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<io::Error> for CoreError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value.to_string())
    }
}
