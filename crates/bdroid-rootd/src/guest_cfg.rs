// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest `waydroid.cfg` / `waydroid_base.prop` edits.

use std::fs;
use std::path::Path;

pub(crate) fn set_cfg_value(
    path: &Path,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    let mut lines: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut done = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_section && !done {
                lines.push(format!("{key} = {value}"));
                done = true;
            }
            in_section = trimmed == format!("[{section}]");
        }
        if in_section && !done && trimmed.starts_with(&format!("{key} =")) {
            lines.push(format!("{key} = {value}"));
            done = true;
            continue;
        }
        if in_section && !done && trimmed.starts_with(&format!("{key}=")) {
            lines.push(format!("{key} = {value}"));
            done = true;
            continue;
        }
        lines.push(line.to_owned());
    }
    if in_section && !done {
        lines.push(format!("{key} = {value}"));
    } else if !done {
        lines.push(format!("[{section}]"));
        lines.push(format!("{key} = {value}"));
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

pub(crate) fn update_prop_file(
    path: &Path,
    add: &[(&str, String)],
    remove: &[&str],
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| {
            let key = line.split('=').next().unwrap_or("").trim();
            !remove.contains(&key)
        })
        .map(str::to_owned)
        .collect();
    for (key, value) in add {
        lines.retain(|line| line.split('=').next().unwrap_or("").trim() != *key);
        lines.push(format!("{key}={value}"));
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

pub(crate) fn update_cfg_properties(
    path: &Path,
    add: &[(&str, String)],
    remove: &[String],
) -> Result<(), bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    let mut lines = Vec::new();
    let mut in_properties = false;
    let mut inserted = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_properties && !inserted {
                for (key, value) in add {
                    lines.push(format!("{key} = {value}"));
                }
                inserted = true;
            }
            in_properties = trimmed == "[properties]";
        }
        if in_properties {
            let key = trimmed.split('=').next().unwrap_or("").trim();
            if remove.iter().any(|r| r == key) {
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    if in_properties && !inserted {
        for (key, value) in add {
            lines.push(format!("{key} = {value}"));
        }
    } else if !in_properties && !add.is_empty() {
        lines.push("[properties]".to_owned());
        for (key, value) in add {
            lines.push(format!("{key} = {value}"));
        }
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}
