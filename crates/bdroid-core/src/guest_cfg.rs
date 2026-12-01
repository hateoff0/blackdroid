// SPDX-License-Identifier: GPL-3.0-or-later
//! Guest `waydroid.cfg` / `waydroid_base.prop` edits and the D-Bus policy text.
//! Callers own the paths and the privileged writes.

use std::fs;
use std::path::Path;

use crate::error::CoreError;

pub fn set_cfg_value(path: &Path, section: &str, key: &str, value: &str) -> Result<(), CoreError> {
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

/// One value from a section, without creating or rewriting the file.
pub fn cfg_value(path: &Path, section: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed == format!("[{section}]");
            continue;
        }
        if in_section
            && let Some(value) = trimmed
                .strip_prefix(&format!("{key} ="))
                .or_else(|| trimmed.strip_prefix(&format!("{key}=")))
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// Remove a key from one section without creating the section when it is absent.
pub fn remove_cfg_value(path: &Path, section: &str, key: &str) -> Result<(), CoreError> {
    let text = fs::read_to_string(path)?;
    let mut lines = Vec::new();
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed == format!("[{section}]");
            lines.push(line.to_owned());
            continue;
        }
        let is_key =
            trimmed.starts_with(&format!("{key} =")) || trimmed.starts_with(&format!("{key}="));
        if in_section && is_key {
            continue;
        }
        lines.push(line.to_owned());
    }
    fs::write(path, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

pub fn update_prop_file(
    path: &Path,
    add: &[(&str, String)],
    remove: &[&str],
) -> Result<(), CoreError> {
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

pub fn update_cfg_properties(
    path: &Path,
    add: &[(&str, String)],
    remove: &[String],
) -> Result<(), CoreError> {
    let text = fs::read_to_string(path)?;
    let add_keys: Vec<&str> = add.iter().map(|(key, _)| *key).collect();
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
            if remove.iter().any(|r| r == key) || add_keys.contains(&key) {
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

/// Per-instance D-Bus policy: root owns the container's bus name, everyone may talk to it.
pub fn dbus_policy(name: &str) -> String {
    format!(
        r#"<!DOCTYPE busconfig PUBLIC
 "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
    <policy user="root">
        <allow own="id.waydro.Container-{name}"/>
    </policy>
    <policy context="default">
        <allow send_destination="id.waydro.Container-{name}"/>
        <allow receive_sender="id.waydro.Container-{name}"/>
    </policy>
</busconfig>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_properties_update_in_place_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waydroid.cfg");
        fs::write(
            &path,
            "[waydroid]\nimages_path = /images\n\n[properties]\nwaydroid.active_apps = Waydroid\nother = 1\n",
        )
        .unwrap();
        update_cfg_properties(
            &path,
            &[("waydroid.active_apps", "Waydroid".to_owned())],
            &[],
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("waydroid.active_apps").count(), 1, "{text}");
        assert!(text.contains("other = 1"), "{text}");

        update_cfg_properties(&path, &[("waydroid.active_apps", "None".to_owned())], &[]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("waydroid.active_apps").count(), 1, "{text}");
        assert!(text.contains("waydroid.active_apps = None"), "{text}");
    }

    #[test]
    fn cfg_values_are_read_from_their_section_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waydroid.cfg");
        fs::write(
            &path,
            "[waydroid]\nnvidia_driver_mode = glibc-shim\n\n[properties]\nnvidia_driver_mode = keep\n",
        )
        .unwrap();
        assert_eq!(
            cfg_value(&path, "waydroid", "nvidia_driver_mode").as_deref(),
            Some("glibc-shim")
        );
        assert_eq!(cfg_value(&path, "waydroid", "missing"), None);
        assert_eq!(
            cfg_value(&path, "properties", "nvidia_driver_mode").as_deref(),
            Some("keep")
        );
    }

    #[test]
    fn cfg_values_are_removed_from_their_section_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("waydroid.cfg");
        fs::write(
            &path,
            "[waydroid]\nnvidia_driver_mode = nvidia-prolapse\nimages_path = /images\n\n[properties]\nnvidia_driver_mode = keep\n",
        )
        .unwrap();
        remove_cfg_value(&path, "waydroid", "nvidia_driver_mode").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("[waydroid]\nnvidia_driver_mode"), "{text}");
        assert!(text.contains("images_path = /images"), "{text}");
        assert!(
            text.contains("[properties]\nnvidia_driver_mode = keep"),
            "{text}"
        );
    }
}
