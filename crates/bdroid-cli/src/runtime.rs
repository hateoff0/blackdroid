// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime list, download, install, use and rollback commands.

use bdroid_client::Client;
use bdroid_core::runtime_cache_dir;
use bdroid_proto::{
    RuntimeCatalog, RuntimeCatalogEntry, RuntimeCatalogParams, RuntimeFamily, RuntimeInfo,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::admin::{AdminOutput, admin_operation};
use crate::emit;
use crate::progress::Progress;

pub(crate) fn print_binding(result: &bdroid_proto::RuntimeBindingResult) {
    match &result.previous_runtime_id {
        Some(previous) => println!(
            "{} runtime {} (previous {previous})",
            result.id, result.runtime_id
        ),
        None => println!("{} runtime {}", result.id, result.runtime_id),
    }
}

pub(crate) fn use_runtime(
    socket: &Path,
    name: &str,
    runtime: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.use_runtime(name, runtime)?;
    emit(json, &result, || print_binding(&result))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn rollback_runtime(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.rollback_runtime(name)?;
    emit(json, &result, || print_binding(&result))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn ensure_not_default(
    id: &str,
    config: &bdroid_core::UserConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    if config.runtime_default.as_deref() == Some(id) {
        return Err(crate::refused(format!(
            "runtime {id} is the user default; choose another with `bdroid runtime default <id>` first"
        )));
    }
    Ok(())
}

pub(crate) fn set_runtime_default(
    socket: &Path,
    runtime: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.set_runtime_default(runtime)?;
    emit(json, &result, || {
        println!("default runtime {}", result.runtime_id)
    })?;
    Ok(ExitCode::SUCCESS)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RuntimeListOptions {
    pub(crate) refresh: bool,
    pub(crate) available: bool,
    pub(crate) installed: bool,
    pub(crate) base_url: Option<String>,
}

#[derive(Debug, Default)]
struct RuntimeRow {
    family: Option<RuntimeFamily>,
    version: String,
    features: BTreeMap<String, u32>,
    tree: String,
    modes: Vec<String>,
    size: u64,
    installed: bool,
    cached: bool,
    available: bool,
    default: bool,
    instances: usize,
    broken: Option<String>,
}

impl RuntimeRow {
    fn absorb_local(&mut self, runtime: &RuntimeInfo) {
        self.family = Some(runtime.family);
        self.version = runtime.waydroid_version.clone();
        self.features = runtime.features.clone();
        self.tree = runtime.tree.clone();
        self.modes = runtime.modes.clone();
        self.size = runtime.size;
        self.installed |= runtime.installed;
        self.cached |= runtime.cached;
        self.default = runtime.default;
        self.instances = runtime.instances;
        self.broken = runtime.broken.clone();
    }

    fn absorb_catalog(&mut self, entry: &RuntimeCatalogEntry) {
        if self.family.is_none() {
            self.family = Some(entry.family);
        }
        if self.version.is_empty() {
            self.version = entry.waydroid_version.clone();
        }
        if self.features.is_empty() {
            self.features = entry.features.clone();
        }
        if self.tree.is_empty() {
            self.tree = entry.tree.clone();
        }
        if self.modes.is_empty() {
            self.modes = entry.modes.clone();
        }
        if self.size == 0 {
            self.size = entry.size;
        }
        self.cached |= entry.cached;
        self.available = true;
    }

    fn state(&self) -> String {
        if let Some(broken) = &self.broken {
            return format!("broken: {broken}");
        }
        let mut parts = Vec::new();
        if self.installed {
            parts.push("installed".to_owned());
        } else if self.cached {
            parts.push("cached".to_owned());
        } else if self.available {
            parts.push("available".to_owned());
        } else {
            parts.push("local".to_owned());
        }
        if self.default {
            parts.push("default".to_owned());
        }
        if self.instances > 0 {
            parts.push(format!("used by {}", self.instances));
        }
        parts.join(", ")
    }
}

pub(crate) fn family_name(family: Option<RuntimeFamily>) -> &'static str {
    match family {
        Some(RuntimeFamily::Mesa) => "mesa",
        Some(RuntimeFamily::Nvidia) => "nvidia",
        None => "-",
    }
}

pub(crate) fn list_runtimes(
    socket: &Path,
    options: RuntimeListOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let local = client.list_runtimes()?;
    let mut rows: BTreeMap<String, RuntimeRow> = BTreeMap::new();
    for runtime in &local.runtimes {
        rows.entry(runtime.id.clone())
            .or_default()
            .absorb_local(runtime);
    }
    let mut catalog_error = None;
    let mut catalog: Option<RuntimeCatalog> = None;
    if !options.installed {
        match client.list_runtime_catalog(RuntimeCatalogParams {
            base: options.base_url,
            refresh: options.refresh,
        }) {
            Ok(list) => {
                for entry in &list.runtimes {
                    rows.entry(entry.id.clone())
                        .or_default()
                        .absorb_catalog(entry);
                }
                catalog = Some(list);
            }
            Err(error) => catalog_error = Some(error.to_string()),
        }
    }
    rows.retain(|_, row| {
        (!options.available || row.available) && (!options.installed || row.installed)
    });

    if json {
        let runtimes: Vec<serde_json::Value> = rows
            .iter()
            .map(|(id, row)| {
                serde_json::json!({
                    "id": id,
                    "family": family_name(row.family),
                    "waydroid_version": row.version,
                    "features": row.features,
                    "tree": row.tree,
                    "modes": row.modes,
                    "size": row.size,
                    "installed": row.installed,
                    "cached": row.cached,
                    "available": row.available,
                    "default": row.default,
                    "instances": row.instances,
                    "broken": row.broken,
                    "state": row.state(),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "runtimes": runtimes,
                "catalog": catalog.as_ref().map(|catalog| serde_json::json!({
                    "source": catalog.source,
                    "from_cache": catalog.from_cache,
                })),
                "catalog_error": catalog_error,
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }

    match (&catalog, &catalog_error) {
        (Some(catalog), _) => println!(
            "source: {} ({})",
            catalog.source,
            if catalog.from_cache {
                "cached catalog"
            } else {
                "refreshed"
            }
        ),
        (None, Some(error)) if !options.installed => {
            println!("source: catalog unavailable ({error}); showing local runtimes")
        }
        _ => {}
    }
    println!(
        "{:<34} {:<7} {:<8} {:<8} {:<9} STATE",
        "ID", "FAMILY", "VERSION", "FEATURES", "SIZE"
    );
    let mut downloadable = false;
    for (id, row) in &rows {
        downloadable |= row.available && !row.cached && !row.installed;
        println!(
            "{:<34} {:<7} {:<8} {:<8} {:<9} {}",
            id,
            family_name(row.family),
            row.version,
            row.features.len(),
            crate::cache::human_size(row.size),
            row.state()
        );
    }
    println!(
        "cache: {}",
        runtime_cache_dir(&bdroid_core::home()).display()
    );
    if downloadable {
        println!("next: bdroid runtime download <id>");
    }
    if rows.values().any(|row| row.cached && !row.installed) {
        println!("next: bdroid runtime install <id> (installs a cached runtime)");
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn runtime_patches(
    socket: &Path,
    id: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let patches = client.runtime_patches(id)?;
    emit(json, &patches, || {
        println!(
            "{} ({}, {})",
            patches.id,
            family_name(Some(patches.family)),
            if patches.installed {
                "installed"
            } else {
                "cached"
            }
        );
        println!("{:<9} {}", "set", patches.set);
        println!("{:<9} {}", "base", patches.base);
        println!("{:<9} {}", "tree", patches.tree);
        println!("{:<9} {}", "waydroid", patches.waydroid_version);
        if let Some(wdn) = &patches.wdn {
            println!("{:<9} {wdn}", "wdn");
        }
        println!("{:<9} {}", "features", patches.features.len());
        for (feature, version) in &patches.features {
            println!("  {feature} {version}");
        }
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn download_runtime(
    socket: &Path,
    id: &str,
    base_url: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let mut progress = Progress::new(!json);
    let result = client.download_runtime_with_progress(id, base_url, |phase, done, total| {
        progress.update(phase, done, total);
    })?;
    progress.finish();
    emit(json, &result, || {
        println!("{} cached at {}", result.id, result.bundle);
        println!("next: bdroid runtime install {}", result.id);
    })?;
    Ok(ExitCode::SUCCESS)
}

/// A cached id becomes the verified cache directory; an existing path is installed as-is.
pub(crate) fn install_runtime(
    target: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let path = PathBuf::from(target);
    let bundle = if path.is_dir() {
        path
    } else {
        if target.is_empty()
            || target.starts_with('.')
            || target.contains('/')
            || target.contains('\\')
        {
            return Err(crate::invalid(format!(
                "{target:?} is not a bundle directory or a cached runtime id"
            )));
        }
        let cached = runtime_cache_dir(&bdroid_core::home()).join(target);
        if !cached.join("runtime.toml").is_file() {
            return Err(crate::refused(format!(
                "runtime {target} is not downloaded; run `bdroid runtime download {target}` first"
            )));
        }
        cached
    };
    admin_operation(
        "runtime.install",
        &bundle.display().to_string(),
        AdminOutput::from_json(json),
    )
}

#[cfg(test)]
mod tests {
    use super::ensure_not_default;
    use bdroid_core::{CONFIG_SCHEMA_VERSION, UserConfig};
    use bdroid_proto::DisplayMode;

    fn config(runtime_default: Option<&str>) -> UserConfig {
        UserConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            runtime_default: runtime_default.map(str::to_owned),
            default_mode: DisplayMode::Shell,
            sidebar: true,
            panel_position: bdroid_core::PanelPosition::Right,
            key_fullscreen: "F11".to_owned(),
            key_sidebar: "F10".to_owned(),
            key_palette: "Ctrl+K".to_owned(),
            key_new_instance: "Ctrl+N".to_owned(),
            language: bdroid_core::Language::System,
            max_running_instances: 0,
            instance_limit_mode: bdroid_core::InstanceLimitMode::Off,
        }
    }

    #[test]
    fn the_user_default_runtime_is_not_removed() {
        let error = ensure_not_default("a", &config(Some("a"))).unwrap_err();
        assert!(error.to_string().contains("user default"));
        ensure_not_default("b", &config(Some("a"))).unwrap();
        ensure_not_default("a", &config(None)).unwrap();
    }
}
