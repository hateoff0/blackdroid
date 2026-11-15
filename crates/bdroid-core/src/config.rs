// SPDX-License-Identifier: GPL-3.0-or-later
//! User configuration: `~/.config/bdroid/config.toml`. The daemon owns it; rootd never
//! reads it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::CoreError;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UserConfig {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_default: Option<String>,
}

pub fn config_path() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_CONFIG") {
        return PathBuf::from(value);
    }
    config_base().join("bdroid/config.toml")
}

fn config_base() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Per-instance keymaps: `~/.config/bdroid/keymaps/<instance>.json`. The
/// `BDROID_CONFIG` override applies to `config.toml` only.
pub fn keymap_dir() -> PathBuf {
    config_base().join("bdroid/keymaps")
}

pub fn keymap_path(instance: &str) -> PathBuf {
    keymap_dir().join(format!("{instance}.json"))
}

/// A missing file is the empty configuration, not an error.
pub fn load_user_config(path: &Path) -> Result<UserConfig, CoreError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(UserConfig {
                schema_version: CONFIG_SCHEMA_VERSION,
                runtime_default: None,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let config: UserConfig = toml::from_str(&text).map_err(|e| CoreError::Toml(e.to_string()))?;
    if config.schema_version != CONFIG_SCHEMA_VERSION {
        return Err(CoreError::Config(format!(
            "user config schema_version {} is not {CONFIG_SCHEMA_VERSION}",
            config.schema_version
        )));
    }
    Ok(config)
}

pub fn save_user_config(path: &Path, config: &UserConfig) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        crate::paths::ensure_private_dir(parent)?;
    }
    let text = toml::to_string(config).map_err(|e| CoreError::Toml(e.to_string()))?;
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_is_empty_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bdroid/config.toml");
        assert_eq!(
            load_user_config(&path).unwrap(),
            UserConfig {
                schema_version: CONFIG_SCHEMA_VERSION,
                runtime_default: None,
            }
        );
        let config = UserConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            runtime_default: Some("nvidia-multi".to_owned()),
        };
        save_user_config(&path, &config).unwrap();
        assert_eq!(load_user_config(&path).unwrap(), config);
    }

    #[test]
    fn refuses_an_unknown_config_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "schema_version = 99\n").unwrap();
        let error = load_user_config(&path).unwrap_err();
        assert!(error.to_string().contains("schema_version 99"));
    }
}
