// SPDX-License-Identifier: GPL-3.0-or-later
//! Root-owned service configuration: allowlist path, defaults, config loaders.

use bdroid_proto::RuntimeFamily;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_HOME: &str = bdroid_core::ROOT_HOME;

pub const DEFAULT_RUNTIMES: &str = "/var/lib/bdroid/runtimes";

pub const DEFAULT_IMAGES: &str = "/var/lib/bdroid/images";

pub const DEFAULT_SOCKET: &str = "/run/bdroid/rootd.sock";

pub const ALLOWLIST: &str = "/etc/bdroid/rootd.toml";

#[derive(Debug, Clone, Deserialize, Default)]
struct RootdConfig {
    #[serde(default)]
    access: Access,
    #[serde(default)]
    runtime: Option<RuntimeConfig>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct Access {
    #[serde(default)]
    uids: Vec<u32>,
}

#[derive(Debug, Clone, Deserialize)]
struct RuntimeConfig {
    #[serde(default)]
    id: Option<String>,
    python: PathBuf,
    waydroid: PathBuf,
    images: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    pub id: Option<String>,
    /// Runtime family from the bundle manifest; `None` for the legacy bootstrap runtime.
    pub family: Option<RuntimeFamily>,
    pub python: PathBuf,
    pub waydroid: PathBuf,
    pub images: PathBuf,
}

fn read_config(path: &Path) -> Result<RootdConfig, Box<dyn std::error::Error>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RootdConfig::default()),
        Err(e) => return Err(e.into()),
    };
    Ok(toml::from_str(&text)?)
}

pub fn load_allowlist(path: &Path) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    Ok(read_config(path)?.access.uids)
}

pub fn load_runtime(path: &Path) -> Result<Option<Runtime>, Box<dyn std::error::Error>> {
    Ok(read_config(path)?.runtime.map(|runtime| Runtime {
        id: runtime.id,
        family: None,
        python: runtime.python,
        waydroid: runtime.waydroid,
        images: runtime.images,
    }))
}
