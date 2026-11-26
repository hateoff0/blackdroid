// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid config`: a typed registry of global settings.
//!
//! The tool deliberately does not edit arbitrary TOML/INI: every exposed key has a scope,
//! a validation rule, an apply point and a source file. Per-instance options stay on
//! `create`/`prepare`; `config instance` only shows them and the command that changes them.

mod ini;
mod instance;
mod output;

use bdroid_core::{config_path, load_runtime_manifest, load_user_config, save_user_config};
use bdroid_proto::DisplayMode;
use clap::Subcommand;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const ROOT_HOME: &str = "/var/lib/bdroid";
const ROOTD_CONFIG: &str = "/etc/bdroid/rootd.toml";

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Show every global setting (default when no subcommand is given).
    List,
    /// Show one setting and where it applies.
    Get {
        /// Registry key, for example `waydroid.io_budget`.
        key: String,
    },
    /// Change one setting. Host settings need root.
    Set {
        /// Registry key, for example `waydroid.io_budget`.
        key: String,
        /// New value; lists accept commas or spaces.
        value: String,
    },
    /// Return a setting to its default.
    Unset {
        /// Registry key, for example `waydroid.io_budget`.
        key: String,
    },
    /// Explain a setting, its scope, source and an example.
    Describe {
        /// Registry key, for example `waydroid.io_budget`.
        key: String,
    },
    /// Show an instance's effective settings without changing them.
    Instance {
        /// Instance name.
        name: String,
    },
}

struct Spec {
    key: &'static str,
    scope: &'static str,
    root: bool,
    applies: &'static str,
    default: &'static str,
    description: &'static str,
    example: &'static str,
}

const SPECS: &[Spec] = &[
    Spec {
        key: "user.runtime_default",
        scope: "user",
        root: false,
        applies: "new instances",
        default: "(unset)",
        description: "Runtime bundle used by create when --runtime is omitted.",
        example: "bdroid config set user.runtime_default nvidia-multi-1.6.3-mi48",
    },
    Spec {
        key: "user.default_mode",
        scope: "user",
        root: false,
        applies: "to new instances",
        default: "shell",
        description: "Display mode for instances created without an explicit mode: shell, \
                      direct or headless. Existing instances keep their own mode.",
        example: "bdroid config set user.default_mode direct",
    },
    Spec {
        key: "user.sidebar",
        scope: "user",
        root: false,
        applies: "when a shell window starts",
        default: "true",
        description: "Open the in-window sidebar with a shell window. Its key still toggles it.",
        example: "bdroid config set user.sidebar false",
    },
    Spec {
        key: "user.language",
        scope: "user",
        root: false,
        applies: "the launcher and every shell window",
        default: "system",
        description: "UI language: system, en or ru. System follows the host locale.",
        example: "bdroid config set user.language ru",
    },
    Spec {
        key: "user.max_running_instances",
        scope: "user",
        root: false,
        applies: "the next instance start",
        default: "0 (off)",
        description: "Maximum concurrently running instances. 0 disables the limit. \
                      Created but stopped instances do not count.",
        example: "bdroid config set user.max_running_instances 2",
    },
    Spec {
        key: "user.instance_limit_mode",
        scope: "user",
        root: false,
        applies: "the next instance start",
        default: "off",
        description: "What a start above the limit does: off, soft (warn and allow) or \
                      hard (refuse). Lowering the limit never stops a running instance.",
        example: "bdroid config set user.instance_limit_mode hard",
    },
    Spec {
        key: "user.panel_position",
        scope: "user",
        root: false,
        applies: "the next shell window",
        default: "right",
        description: "Side of the shell window the toolbar occupies: left or right.",
        example: "bdroid config set user.panel_position left",
    },
    Spec {
        key: "user.key_fullscreen",
        scope: "user",
        root: false,
        applies: "the next shell window",
        default: "F11",
        description: "Host key that toggles fullscreen in the shell window; F1..F12.",
        example: "bdroid config set user.key_fullscreen F12",
    },
    Spec {
        key: "user.key_sidebar",
        scope: "user",
        root: false,
        applies: "the next shell window",
        default: "F10",
        description: "Host key that toggles the in-window sidebar; F1..F12.",
        example: "bdroid config set user.key_sidebar F9",
    },
    Spec {
        key: "user.key_palette",
        scope: "user",
        root: false,
        applies: "the launcher immediately",
        default: "Ctrl+K",
        description: "Launcher shortcut for the command palette; a modifier plus a key.",
        example: "bdroid config set user.key_palette Ctrl+Shift+K",
    },
    Spec {
        key: "user.key_new_instance",
        scope: "user",
        root: false,
        applies: "the launcher immediately",
        default: "Ctrl+N",
        description: "Launcher shortcut for a new instance; a modifier plus a key.",
        example: "bdroid config set user.key_new_instance Alt+N",
    },
    Spec {
        key: "waydroid.io_budget",
        scope: "host",
        root: true,
        applies: "on the next instance start or stop",
        default: "0 (off)",
        description: "Host I/O budget in MiB/s. One running guest stays unlimited; two or \
                      more without their own io_limit split it equally. 0 disables the split.",
        example: "sudo bdroid config set waydroid.io_budget 100",
    },
    Spec {
        key: "host.access_uids",
        scope: "host",
        root: true,
        applies: "after restarting bdroid-rootd",
        default: "(empty)",
        description: "Local uids allowed to talk to bdroid-rootd. Keep at least one uid.",
        example: "sudo bdroid config set host.access_uids 1000,1001",
    },
];

struct Paths {
    user: PathBuf,
    root_home: PathBuf,
    host: PathBuf,
}

impl Paths {
    fn defaults() -> Self {
        Self {
            user: config_path(),
            root_home: PathBuf::from(ROOT_HOME),
            host: PathBuf::from(ROOTD_CONFIG),
        }
    }

    fn base_cfg(&self) -> PathBuf {
        self.root_home.join("waydroid.cfg")
    }

    fn runtimes(&self) -> PathBuf {
        self.root_home.join("runtimes")
    }
}

fn spec(key: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|spec| spec.key == key)
}

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .is_some_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
}

fn read_text(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display()).into()),
    }
}

fn write_private(path: &Path, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(parent)?;
    let mode = fs::metadata(path)
        .map(|meta| meta.permissions().mode())
        .unwrap_or(0o644);
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))?;
    fs::rename(&temporary, path)?;
    Ok(())
}

fn read_io_budget(paths: &Paths) -> Result<u32, Box<dyn std::error::Error>> {
    let text = read_text(&paths.base_cfg())?;
    match ini::get(&text, "waydroid", "io_budget") {
        Some(value) => value.parse().map_err(|_| {
            format!(
                "io_budget in {} is not a number: {value:?}",
                paths.base_cfg().display()
            )
            .into()
        }),
        None => Ok(0),
    }
}

fn read_uids(paths: &Paths) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let text = read_text(&paths.host)?;
    let Some(value) = ini::get(&text, "access", "uids") else {
        return Ok(Vec::new());
    };
    parse_uids(&value)
}

fn parse_bool(raw: &str) -> Result<bool, Box<dyn std::error::Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "1" => Ok(true),
        "false" | "off" | "0" => Ok(false),
        other => Err(crate::invalid(format!(
            "{other:?} is not on/off; use true or false"
        ))),
    }
}

fn parse_mode(raw: &str) -> Result<DisplayMode, Box<dyn std::error::Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "shell" => Ok(DisplayMode::Shell),
        "direct" => Ok(DisplayMode::Direct),
        "headless" => Ok(DisplayMode::Headless),
        other => Err(crate::invalid(format!(
            "{other:?} is not a display mode; use shell, direct or headless"
        ))),
    }
}

fn parse_language(raw: &str) -> Result<bdroid_core::Language, Box<dyn std::error::Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "system" => Ok(bdroid_core::Language::System),
        "en" => Ok(bdroid_core::Language::En),
        "ru" => Ok(bdroid_core::Language::Ru),
        other => Err(crate::invalid(format!(
            "{other:?} is not a language; use system, en or ru"
        ))),
    }
}

fn parse_panel_position(
    raw: &str,
) -> Result<bdroid_core::PanelPosition, Box<dyn std::error::Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "left" => Ok(bdroid_core::PanelPosition::Left),
        "right" => Ok(bdroid_core::PanelPosition::Right),
        other => Err(crate::invalid(format!(
            "{other:?} is not a panel side; use left or right"
        ))),
    }
}

fn parse_limit_mode(
    raw: &str,
) -> Result<bdroid_core::InstanceLimitMode, Box<dyn std::error::Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(bdroid_core::InstanceLimitMode::Off),
        "soft" => Ok(bdroid_core::InstanceLimitMode::Soft),
        "hard" => Ok(bdroid_core::InstanceLimitMode::Hard),
        other => Err(crate::invalid(format!(
            "{other:?} is not an instance limit mode; use off, soft or hard"
        ))),
    }
}

fn parse_uids(raw: &str) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    let mut uids = Vec::new();
    for part in inner.split([',', ' ', '\t', '\n']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let uid: u32 = part
            .parse()
            .map_err(|_| format!("{part:?} is not a uid; use numbers like 1000,1001"))?;
        uids.push(uid);
    }
    Ok(uids)
}

fn read_value(paths: &Paths, spec: &Spec) -> Result<Value, Box<dyn std::error::Error>> {
    match spec.key {
        "user.runtime_default" => Ok(match load_user_config(&paths.user)?.runtime_default {
            Some(id) => Value::String(id),
            None => Value::Null,
        }),
        "user.default_mode" => Ok(Value::String(
            load_user_config(&paths.user)?
                .default_mode
                .as_str()
                .to_owned(),
        )),
        "user.sidebar" => Ok(Value::Bool(load_user_config(&paths.user)?.sidebar)),
        "user.language" => Ok(Value::String(
            load_user_config(&paths.user)?.language.as_str().to_owned(),
        )),
        "user.panel_position" => Ok(Value::String(
            load_user_config(&paths.user)?
                .panel_position
                .as_str()
                .to_owned(),
        )),
        "user.key_fullscreen" => Ok(Value::String(load_user_config(&paths.user)?.key_fullscreen)),
        "user.key_sidebar" => Ok(Value::String(load_user_config(&paths.user)?.key_sidebar)),
        "user.key_palette" => Ok(Value::String(load_user_config(&paths.user)?.key_palette)),
        "user.key_new_instance" => Ok(Value::String(
            load_user_config(&paths.user)?.key_new_instance,
        )),
        "user.max_running_instances" => Ok(Value::from(
            load_user_config(&paths.user)?.max_running_instances,
        )),
        "user.instance_limit_mode" => Ok(Value::String(
            load_user_config(&paths.user)?
                .instance_limit_mode
                .as_str()
                .to_owned(),
        )),
        "waydroid.io_budget" => Ok(Value::from(read_io_budget(paths)?)),
        "host.access_uids" => Ok(json!(read_uids(paths)?)),
        _ => Err(crate::invalid(format!("unknown setting {}", spec.key))),
    }
}

fn set_value(paths: &Paths, spec: &Spec, raw: &str) -> Result<String, Box<dyn std::error::Error>> {
    if spec.root && !is_root() {
        return Err(crate::refused(format!(
            "{} is a host setting; run: sudo bdroid config set {} {}",
            spec.key, spec.key, raw
        )));
    }
    match spec.key {
        "user.runtime_default" => {
            let id = raw.trim();
            if id.is_empty() {
                return Err(crate::invalid("runtime_default must not be empty"));
            }
            load_runtime_manifest(&paths.runtimes(), id)
                .map_err(|e| format!("runtime {id} is not installed: {e}"))?;
            let mut config = load_user_config(&paths.user)?;
            config.runtime_default = Some(id.to_owned());
            save_user_config(&paths.user, &config)?;
            Ok(id.to_owned())
        }
        "user.default_mode" => {
            let value = parse_mode(raw)?;
            let mut config = load_user_config(&paths.user)?;
            config.default_mode = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.as_str().to_owned())
        }
        "user.sidebar" => {
            let value = parse_bool(raw)?;
            let mut config = load_user_config(&paths.user)?;
            config.sidebar = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.to_string())
        }
        "user.language" => {
            let value = parse_language(raw)?;
            let mut config = load_user_config(&paths.user)?;
            config.language = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.as_str().to_owned())
        }
        "user.panel_position" => {
            let value = parse_panel_position(raw)?;
            let mut config = load_user_config(&paths.user)?;
            config.panel_position = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.as_str().to_owned())
        }
        "user.max_running_instances" => {
            let value: u32 = raw.trim().parse().map_err(|_| {
                crate::invalid("max_running_instances is a non-negative integer; 0 disables it")
            })?;
            let mut config = load_user_config(&paths.user)?;
            config.max_running_instances = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.to_string())
        }
        "user.instance_limit_mode" => {
            let value = parse_limit_mode(raw)?;
            let mut config = load_user_config(&paths.user)?;
            config.instance_limit_mode = value;
            save_user_config(&paths.user, &config)?;
            Ok(value.as_str().to_owned())
        }
        "user.key_fullscreen" | "user.key_sidebar" => {
            let key = raw.trim().to_ascii_uppercase();
            bdroid_core::hotkey::function_keycode(&key).map_err(crate::invalid)?;
            let mut config = load_user_config(&paths.user)?;
            let other = if spec.key == "user.key_fullscreen" {
                &config.key_sidebar
            } else {
                &config.key_fullscreen
            };
            if other.eq_ignore_ascii_case(&key) {
                return Err(crate::invalid(format!(
                    "{key} is already the other shell shortcut"
                )));
            }
            if spec.key == "user.key_fullscreen" {
                config.key_fullscreen = key.clone();
            } else {
                config.key_sidebar = key.clone();
            }
            save_user_config(&paths.user, &config)?;
            Ok(key)
        }
        "user.key_palette" | "user.key_new_instance" => {
            let key =
                bdroid_core::hotkey::normalize_launcher_shortcut(raw).map_err(crate::invalid)?;
            let mut config = load_user_config(&paths.user)?;
            let other = if spec.key == "user.key_palette" {
                &config.key_new_instance
            } else {
                &config.key_palette
            };
            if other.eq_ignore_ascii_case(&key) {
                return Err(crate::invalid(format!(
                    "{key} is already the other launcher shortcut"
                )));
            }
            if spec.key == "user.key_palette" {
                config.key_palette = key.clone();
            } else {
                config.key_new_instance = key.clone();
            }
            save_user_config(&paths.user, &config)?;
            Ok(key)
        }
        "waydroid.io_budget" => {
            let value: u32 = raw.trim().parse().map_err(|_| {
                crate::invalid("io_budget is a non-negative integer in MiB/s; 0 disables it")
            })?;
            let path = paths.base_cfg();
            let text = fs::read_to_string(&path).map_err(|e| {
                format!(
                    "cannot read {}: {e}; run bdroid setup first",
                    path.display()
                )
            })?;
            write_private(
                &path,
                &ini::set(&text, "waydroid", "io_budget", &value.to_string()),
            )?;
            Ok(value.to_string())
        }
        "host.access_uids" => {
            let uids = parse_uids(raw).map_err(|error| crate::invalid(error.to_string()))?;
            if uids.is_empty() {
                return Err(crate::invalid(
                    "access_uids cannot be empty; that would lock every user out",
                ));
            }
            let text = fs::read_to_string(&paths.host).map_err(|e| {
                format!(
                    "cannot read {}: {e}; run bdroid setup first",
                    paths.host.display()
                )
            })?;
            let list = uids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            write_private(
                &paths.host,
                &ini::set(&text, "access", "uids", &format!("[{list}]")),
            )?;
            Ok(list)
        }
        _ => Err(crate::invalid(format!("unknown setting {}", spec.key))),
    }
}

fn unset_value(paths: &Paths, spec: &Spec) -> Result<String, Box<dyn std::error::Error>> {
    if spec.key == "host.access_uids" {
        return Err(crate::invalid(
            "access_uids cannot be unset; set an explicit list, for example 1000",
        ));
    }
    if spec.root && !is_root() {
        return Err(crate::refused(format!(
            "{} is a host setting; run: sudo bdroid config unset {}",
            spec.key, spec.key
        )));
    }
    match spec.key {
        "user.runtime_default" => {
            let mut config = load_user_config(&paths.user)?;
            config.runtime_default = None;
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.default_mode" => {
            let mut config = load_user_config(&paths.user)?;
            config.default_mode = DisplayMode::Shell;
            save_user_config(&paths.user, &config)?;
            Ok("shell".to_owned())
        }
        "user.sidebar" => {
            let mut config = load_user_config(&paths.user)?;
            config.sidebar = true;
            save_user_config(&paths.user, &config)?;
            Ok("true".to_owned())
        }
        "user.language" => {
            let mut config = load_user_config(&paths.user)?;
            config.language = bdroid_core::Language::System;
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.panel_position" => {
            let mut config = load_user_config(&paths.user)?;
            config.panel_position = bdroid_core::PanelPosition::Right;
            save_user_config(&paths.user, &config)?;
            Ok("right".to_owned())
        }
        "user.max_running_instances" => {
            let mut config = load_user_config(&paths.user)?;
            config.max_running_instances = 0;
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.instance_limit_mode" => {
            let mut config = load_user_config(&paths.user)?;
            config.instance_limit_mode = bdroid_core::InstanceLimitMode::Off;
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.key_fullscreen" => {
            let mut config = load_user_config(&paths.user)?;
            config.key_fullscreen = spec.default.to_owned();
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.key_sidebar" => {
            let mut config = load_user_config(&paths.user)?;
            config.key_sidebar = spec.default.to_owned();
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.key_palette" => {
            let mut config = load_user_config(&paths.user)?;
            config.key_palette = spec.default.to_owned();
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "user.key_new_instance" => {
            let mut config = load_user_config(&paths.user)?;
            config.key_new_instance = spec.default.to_owned();
            save_user_config(&paths.user, &config)?;
            Ok(spec.default.to_owned())
        }
        "waydroid.io_budget" => {
            let path = paths.base_cfg();
            let text = fs::read_to_string(&path).map_err(|e| {
                format!(
                    "cannot read {}: {e}; run bdroid setup first",
                    path.display()
                )
            })?;
            write_private(&path, &ini::unset(&text, "waydroid", "io_budget"))?;
            Ok(spec.default.to_owned())
        }
        "host.access_uids" => Err(crate::invalid(
            "access_uids cannot be unset; set an explicit list, for example 1000",
        )),
        _ => Err(crate::invalid(format!("unknown setting {}", spec.key))),
    }
}

pub(crate) fn run(
    command: Option<ConfigCommand>,
    json_output: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let paths = Paths::defaults();
    match command.unwrap_or(ConfigCommand::List) {
        ConfigCommand::List => output::list(&paths, json_output)?,
        ConfigCommand::Get { key } => {
            let spec = spec(&key).ok_or_else(|| unknown(&key))?;
            output::get(&paths, spec, json_output)?;
        }
        ConfigCommand::Describe { key } => {
            let spec = spec(&key).ok_or_else(|| unknown(&key))?;
            output::describe(&paths, spec, json_output)?;
        }
        ConfigCommand::Set { key, value } => {
            let spec = spec(&key).ok_or_else(|| unknown(&key))?;
            let applied = set_value(&paths, spec, &value)?;
            if json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "key": spec.key, "value": applied, "applies": spec.applies
                    }))?
                );
            } else {
                println!("{} = {} ({})", spec.key, applied, spec.applies);
            }
        }
        ConfigCommand::Unset { key } => {
            let spec = spec(&key).ok_or_else(|| unknown(&key))?;
            let applied = unset_value(&paths, spec)?;
            if json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "key": spec.key, "value": applied, "applies": spec.applies
                    }))?
                );
            } else {
                println!("{} unset; default {}", spec.key, spec.default);
            }
        }
        ConfigCommand::Instance { name } => instance::print(&paths.root_home, &name, json_output)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn unknown(key: &str) -> Box<dyn std::error::Error> {
    format!("unknown setting {key}; run `bdroid config` to list them").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dir: &Path) -> Paths {
        Paths {
            user: dir.join("user/config.toml"),
            root_home: dir.join("root"),
            host: dir.join("host/rootd.toml"),
        }
    }

    #[test]
    fn uids_roundtrip_and_reject_junk() {
        assert_eq!(parse_uids("[1000, 1001]").unwrap(), vec![1000, 1001]);
        assert_eq!(parse_uids("1000 1001").unwrap(), vec![1000, 1001]);
        assert!(parse_uids("1000, nope").is_err());
    }

    #[test]
    fn user_runtime_default_requires_an_installed_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let spec = spec("user.runtime_default").unwrap();
        // No runtimes dir: validation must fail, not write a broken default.
        assert!(set_value(&paths, spec, "mi47").is_err());
        std::fs::create_dir_all(paths.runtimes()).unwrap();
        // A manifest is only needed for validation; a fake id still fails.
        assert!(set_value(&paths, spec, "mi47").is_err());
        assert!(unset_value(&paths, spec).is_ok());
    }

    #[test]
    fn shell_and_launcher_shortcuts_validate_and_unset() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let fullscreen = spec("user.key_fullscreen").unwrap();
        let sidebar = spec("user.key_sidebar").unwrap();

        assert_eq!(set_value(&paths, fullscreen, "f12").unwrap(), "F12");
        assert!(set_value(&paths, sidebar, "F12").is_err());
        assert_eq!(set_value(&paths, sidebar, "F9").unwrap(), "F9");
        assert!(set_value(&paths, fullscreen, "Escape").is_err());

        let palette = spec("user.key_palette").unwrap();
        assert_eq!(
            set_value(&paths, palette, "ctrl+shift+k").unwrap(),
            "Ctrl+Shift+K"
        );
        assert!(set_value(&paths, palette, "Ctrl+N").is_err());
        assert!(set_value(&paths, palette, "K").is_err());
        assert_eq!(unset_value(&paths, palette).unwrap(), "Ctrl+K");
        assert_eq!(
            read_value(&paths, palette).unwrap(),
            Value::String("Ctrl+K".to_owned())
        );
    }

    #[test]
    fn default_mode_accepts_the_three_modes_and_unsets_to_shell() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let spec = spec("user.default_mode").unwrap();

        assert_eq!(set_value(&paths, spec, "Direct").unwrap(), "direct");
        assert_eq!(set_value(&paths, spec, "headless").unwrap(), "headless");
        assert!(set_value(&paths, spec, "window").is_err());
        assert_eq!(unset_value(&paths, spec).unwrap(), "shell");
        assert_eq!(
            read_value(&paths, spec).unwrap(),
            Value::String("shell".to_owned())
        );
    }

    #[test]
    fn panel_position_accepts_both_sides_and_unsets_to_right() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let spec = spec("user.panel_position").unwrap();

        assert_eq!(set_value(&paths, spec, "Left").unwrap(), "left");
        assert!(set_value(&paths, spec, "top").is_err());
        assert_eq!(unset_value(&paths, spec).unwrap(), "right");
        assert_eq!(
            read_value(&paths, spec).unwrap(),
            Value::String("right".to_owned())
        );
    }

    #[test]
    fn instance_limit_validates_and_unsets_to_off() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let max = spec("user.max_running_instances").unwrap();
        let mode = spec("user.instance_limit_mode").unwrap();

        assert_eq!(set_value(&paths, max, "2").unwrap(), "2");
        assert!(set_value(&paths, max, "-1").is_err());
        assert!(set_value(&paths, max, "two").is_err());
        assert_eq!(set_value(&paths, mode, "Hard").unwrap(), "hard");
        assert!(set_value(&paths, mode, "strict").is_err());
        assert_eq!(
            read_value(&paths, max).unwrap(),
            Value::from(2u32),
            "a failed mode write must keep the limit"
        );
        assert_eq!(
            read_value(&paths, mode).unwrap(),
            Value::String("hard".to_owned())
        );
        assert_eq!(unset_value(&paths, mode).unwrap(), "off");
        assert_eq!(unset_value(&paths, max).unwrap(), "0 (off)");
        assert_eq!(read_value(&paths, max).unwrap(), Value::from(0u32));
    }

    #[test]
    fn base_budget_roundtrips_and_preserves_keys() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        std::fs::create_dir_all(&paths.root_home).unwrap();
        std::fs::write(
            paths.base_cfg(),
            "[waydroid]\nimages_path = /images\n\n[properties]\nro.x = 1\n",
        )
        .unwrap();
        let spec = spec("waydroid.io_budget").unwrap();
        assert_eq!(read_io_budget(&paths).unwrap(), 0);
        // Root is required on the real host; in the test the file is writable.
        if is_root() {
            set_value(&paths, spec, "100").unwrap();
        } else {
            assert!(set_value(&paths, spec, "100").is_err());
            let text = std::fs::read_to_string(paths.base_cfg()).unwrap();
            std::fs::write(
                paths.base_cfg(),
                ini::set(&text, "waydroid", "io_budget", "100"),
            )
            .unwrap();
        }
        assert_eq!(read_io_budget(&paths).unwrap(), 100);
        if is_root() {
            unset_value(&paths, spec).unwrap();
            assert_eq!(read_io_budget(&paths).unwrap(), 0);
        }
        let text = std::fs::read_to_string(paths.base_cfg()).unwrap();
        assert!(text.contains("images_path = /images"));
        assert!(text.contains("[properties]"));
    }

    #[test]
    fn access_uids_needs_root_and_never_goes_empty() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        std::fs::create_dir_all(paths.host.parent().unwrap()).unwrap();
        std::fs::write(&paths.host, "[access]\nuids = [1000]\n").unwrap();
        assert_eq!(read_uids(&paths).unwrap(), vec![1000]);
        let spec = spec("host.access_uids").unwrap();
        let error = unset_value(&paths, spec).unwrap_err();
        assert!(error.to_string().contains("cannot be unset"));
        if is_root() {
            set_value(&paths, spec, "1000,1001").unwrap();
            assert_eq!(read_uids(&paths).unwrap(), vec![1000, 1001]);
        } else {
            assert!(set_value(&paths, spec, "1000").is_err());
        }
    }
}
