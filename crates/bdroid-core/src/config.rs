// SPDX-License-Identifier: GPL-3.0-or-later
//! User configuration: `~/.config/bdroid/config.toml`. The daemon owns it; rootd never
//! reads it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::CoreError;
use bdroid_proto::DisplayMode;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Side of the host window the shell toolbar occupies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PanelPosition {
    Left,
    #[default]
    Right,
}

impl PanelPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// UI language shared by the launcher and every shell window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    En,
    Ru,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::En => "en",
            Self::Ru => "ru",
        }
    }

    /// `system` follows `LC_ALL`/`LC_MESSAGES`/`LANG`; everything else is explicit.
    pub fn resolved(self) -> Self {
        match self {
            Self::System => locale_language(
                std::env::var("LC_ALL")
                    .ok()
                    .filter(|value| !value.is_empty())
                    .or_else(|| std::env::var("LC_MESSAGES").ok())
                    .or_else(|| std::env::var("LANG").ok())
                    .as_deref()
                    .unwrap_or(""),
            ),
            explicit => explicit,
        }
    }
}

/// What a start does when it would exceed `max_running_instances`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum InstanceLimitMode {
    /// No check.
    #[default]
    Off,
    /// Allow the start and return a warning.
    Soft,
    /// Refuse the start.
    Hard,
}

impl InstanceLimitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Soft => "soft",
            Self::Hard => "hard",
        }
    }
}

/// The shell only draws en or ru; an unknown or missing locale is English.
fn locale_language(locale: &str) -> Language {
    if locale.to_ascii_lowercase().starts_with("ru") {
        Language::Ru
    } else {
        Language::En
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UserConfig {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_default: Option<String>,
    /// Display mode for instances created without an explicit mode. Existing
    /// instances keep the mode stored in their own file.
    #[serde(default)]
    pub default_mode: DisplayMode,
    /// Open the in-window sidebar when a shell window starts. The sidebar key still
    /// toggles it.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub sidebar: bool,
    /// Side of the host window the sidebar occupies.
    #[serde(default)]
    pub panel_position: PanelPosition,
    /// Host key that toggles fullscreen in the shell window; one of F1..F12.
    #[serde(default = "default_fullscreen")]
    pub key_fullscreen: String,
    /// Host key that toggles the sidebar; one of F1..F12.
    #[serde(default = "default_sidebar_key")]
    pub key_sidebar: String,
    /// Launcher shortcut for the command palette, e.g. `Ctrl+K`.
    #[serde(default = "default_palette")]
    pub key_palette: String,
    /// Launcher shortcut for a new instance, e.g. `Ctrl+N`.
    #[serde(default = "default_new_instance")]
    pub key_new_instance: String,
    /// UI language for the launcher and every shell window.
    #[serde(default)]
    pub language: Language,
    /// Maximum concurrently running instances; 0 disables the limit. Created but
    /// stopped instances do not count.
    #[serde(default)]
    pub max_running_instances: u32,
    /// Enforce `max_running_instances` as a warning or a refusal.
    #[serde(default)]
    pub instance_limit_mode: InstanceLimitMode,
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn default_fullscreen() -> String {
    "F11".to_owned()
}

fn default_sidebar_key() -> String {
    "F10".to_owned()
}

fn default_palette() -> String {
    "Ctrl+K".to_owned()
}

fn default_new_instance() -> String {
    "Ctrl+N".to_owned()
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

/// Per-app profiles: `~/.config/bdroid/keymaps/<instance>/<package>.json`.
fn keymap_profiles_dir(instance: &str) -> PathBuf {
    keymap_dir().join(instance)
}

/// Path of a per-app profile, or `None` when `package` is not a safe file name.
pub fn keymap_package_path(instance: &str, package: &str) -> Option<PathBuf> {
    valid_package(package).then(|| keymap_profiles_dir(instance).join(format!("{package}.json")))
}

/// Android package names are dot-separated Java identifiers. The same check keeps
/// the name safe as one file name: no separators, no `..`, no empty segments.
pub fn valid_package(package: &str) -> bool {
    if package.is_empty() || package.len() > 250 {
        return false;
    }
    package.split('.').all(|segment| {
        !segment.is_empty()
            && segment.len() <= 63
            && segment
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && segment
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    })
}

/// A missing file is the empty configuration, not an error.
impl Default for UserConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            runtime_default: None,
            default_mode: DisplayMode::Shell,
            sidebar: true,
            panel_position: PanelPosition::Right,
            key_fullscreen: default_fullscreen(),
            key_sidebar: default_sidebar_key(),
            key_palette: default_palette(),
            key_new_instance: default_new_instance(),
            language: Language::System,
            max_running_instances: 0,
            instance_limit_mode: InstanceLimitMode::Off,
        }
    }
}

pub fn load_user_config(path: &Path) -> Result<UserConfig, CoreError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(UserConfig::default());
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
                default_mode: DisplayMode::Shell,
                sidebar: true,
                panel_position: PanelPosition::Right,
                key_fullscreen: "F11".to_owned(),
                key_sidebar: "F10".to_owned(),
                key_palette: "Ctrl+K".to_owned(),
                key_new_instance: "Ctrl+N".to_owned(),
                language: Language::System,
                max_running_instances: 0,
                instance_limit_mode: InstanceLimitMode::Off,
            }
        );
        let config = UserConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            runtime_default: Some("nvidia-multi".to_owned()),
            default_mode: DisplayMode::Direct,
            sidebar: false,
            panel_position: PanelPosition::Left,
            key_fullscreen: "F12".to_owned(),
            key_sidebar: "F9".to_owned(),
            key_palette: "Ctrl+Shift+K".to_owned(),
            key_new_instance: "Alt+N".to_owned(),
            language: Language::Ru,
            max_running_instances: 2,
            instance_limit_mode: InstanceLimitMode::Hard,
        };
        save_user_config(&path, &config).unwrap();
        assert_eq!(load_user_config(&path).unwrap(), config);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("default_mode = \"direct\""), "{text}");
        assert!(text.contains("sidebar = false"), "{text}");
    }

    #[test]
    fn system_language_follows_the_locale_and_never_leaks_system() {
        assert_eq!(locale_language("ru_RU.UTF-8"), Language::Ru);
        assert_eq!(locale_language("RU_ru"), Language::Ru);
        assert_eq!(locale_language("en_US.UTF-8"), Language::En);
        assert_eq!(locale_language(""), Language::En);
        assert_eq!(Language::Ru.resolved(), Language::Ru);
        assert_eq!(Language::En.resolved(), Language::En);
    }

    #[test]
    fn refuses_an_unknown_config_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "schema_version = 99\n").unwrap();
        let error = load_user_config(&path).unwrap_err();
        assert!(error.to_string().contains("schema_version 99"));
    }

    #[test]
    fn package_names_are_safe_profile_file_names() {
        for good in [
            "com.example.game",
            "com.example.game_2",
            "android",
            "_private.app",
        ] {
            assert!(valid_package(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "com..game",
            ".com.game",
            "com.game.",
            "com/example",
            "../escape",
            "com example",
            "2com.example",
            "com.example:remote",
        ] {
            assert!(!valid_package(bad), "{bad}");
        }
        assert!(keymap_package_path("gaming", "../escape").is_none());
        let path = keymap_package_path("gaming", "com.example.game").unwrap();
        assert!(path.ends_with("keymaps/gaming/com.example.game.json"));
    }
}
