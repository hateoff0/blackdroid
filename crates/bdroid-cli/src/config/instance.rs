// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only view of an instance's effective settings.

use bdroid_core::load_instance;
use bdroid_proto::InstanceConfig;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn rows(config: &InstanceConfig) -> Vec<(&'static str, String)> {
    let text = |value: &Option<u32>| value.map_or_else(|| "-".to_owned(), |n| n.to_string());
    let runtime = config.runtime_id.as_deref().unwrap_or("(rootd bootstrap)");
    let gpu = config
        .waydroid
        .gpu_mode
        .map(|mode| mode.as_str().to_owned())
        .unwrap_or_else(|| "-".to_owned());
    let native_gl = match config.waydroid.gpu_mode {
        Some(mode) if mode.supports_native_gl() => {
            if config.waydroid.native_gl == Some(true) {
                "on"
            } else {
                "off"
            }
        }
        Some(_) => "not available",
        None => "-",
    };
    let size = match (config.waydroid.width, config.waydroid.height) {
        (Some(w), Some(h)) => format!("{w}x{h}"),
        (Some(w), None) => format!("{w}x auto"),
        (None, Some(h)) => format!("auto x{h}"),
        (None, None) => "auto".to_owned(),
    };
    vec![
        ("runtime", runtime.to_owned()),
        (
            "display",
            format!(
                "{} / {}",
                serde_json::to_value(config.display.mode)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_else(|| format!("{:?}", config.display.mode).to_lowercase()),
                serde_json::to_value(config.display.scale)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_else(|| format!("{:?}", config.display.scale).to_lowercase()),
            ),
        ),
        ("gpu_mode", gpu),
        ("native_gl", native_gl.to_owned()),
        (
            "adb",
            if config.adb.enabled {
                "enabled".to_owned()
            } else {
                "disabled".to_owned()
            },
        ),
        ("memory_limit", text(&config.waydroid.memory_limit_mib)),
        ("memory_high", text(&config.waydroid.memory_high_mib)),
        ("cpu_limit", text(&config.waydroid.cpu_limit)),
        ("pids_limit", text(&config.waydroid.pids_limit)),
        ("io_limit", text(&config.waydroid.io_limit_mib)),
        ("display_size", size),
        (
            "lcd_density",
            config
                .waydroid
                .lcd_density
                .map_or_else(|| "auto".to_owned(), |n| n.to_string()),
        ),
        (
            "refresh",
            config
                .waydroid
                .refresh_hz
                .map_or_else(|| "auto".to_owned(), |n| format!("{n} Hz")),
        ),
        (
            "data_size",
            config
                .waydroid
                .data_size_mib
                .map_or_else(|| "plain directory".to_owned(), |n| format!("{n} MiB")),
        ),
        (
            "user_data",
            config
                .waydroid
                .user_data
                .clone()
                .unwrap_or_else(|| "default".to_owned()),
        ),
    ]
}

pub(crate) fn print(
    root_home: &Path,
    name: &str,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let record = load_instance(root_home, name).map_err(|e| {
        format!(
            "cannot read {}: {e}; run as root if this is a permission error",
            root_home
                .join("instances")
                .join(name)
                .join("instance.toml")
                .display()
        )
    })?;
    let rows = rows(&record.config);
    if json_output {
        let map: serde_json::Map<String, Value> = rows
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Value::String(value.clone())))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"instance": name, "settings": map}))?
        );
        return Ok(());
    }
    println!("instance {name}");
    for (key, value) in rows {
        println!("  {:<14} {}", key, value);
    }
    println!("\nchange with: bdroid prepare {name} --memory-limit 4096 --io-limit 100 --no-adb …");
    println!("the change is typed and applies on the next start; ADB and limits are per instance");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bdroid_core::InstanceName;

    #[test]
    fn lists_the_effective_values() {
        let config = bdroid_core::default_config(&InstanceName::new("gaming").unwrap());
        let values = rows(&config);
        let keys: Vec<_> = values.iter().map(|(key, _)| *key).collect();
        for key in [
            "runtime",
            "display",
            "gpu_mode",
            "native_gl",
            "adb",
            "io_limit",
            "lcd_density",
            "refresh",
            "data_size",
        ] {
            assert!(keys.contains(&key), "{key}");
        }
        let adb = values.iter().find(|(key, _)| *key == "adb").unwrap();
        assert_eq!(adb.1, "enabled");
        let refresh = values.iter().find(|(key, _)| *key == "refresh").unwrap();
        assert_eq!(refresh.1, "auto");
    }

    #[test]
    fn gpu_rows_name_the_renderer_and_its_gl_front() {
        let mut config = bdroid_core::default_config(&InstanceName::new("gaming").unwrap());
        config.waydroid.gpu_mode = Some(bdroid_proto::GpuMode::NvidiaProlapse);
        config.waydroid.native_gl = Some(true);
        let values = rows(&config);
        let gpu = values.iter().find(|(key, _)| *key == "gpu_mode").unwrap();
        assert_eq!(gpu.1, "nvidia-prolapse");
        let native = values.iter().find(|(key, _)| *key == "native_gl").unwrap();
        assert_eq!(native.1, "on");

        config.waydroid.gpu_mode = Some(bdroid_proto::GpuMode::Venus);
        let values = rows(&config);
        let native = values.iter().find(|(key, _)| *key == "native_gl").unwrap();
        assert_eq!(native.1, "not available");
    }
}
