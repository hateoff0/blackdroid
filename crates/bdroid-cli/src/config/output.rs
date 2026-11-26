// SPDX-License-Identifier: GPL-3.0-or-later
//! Table, detail and JSON rendering for `bdroid config`.

use serde_json::{Value, json};
use std::path::PathBuf;

use super::{Paths, SPECS, Spec, read_value};

fn format_value(value: &Value) -> String {
    match value {
        Value::Null => "(unset)".to_owned(),
        Value::String(text) => text.clone(),
        Value::Number(number) if number.as_u64() == Some(0) => "0 (off)".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) if items.is_empty() => "(empty)".to_owned(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_u64()
                    .map_or_else(|| item.to_string(), |n| n.to_string())
            })
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

fn default_value(spec: &Spec) -> Value {
    let user = bdroid_core::UserConfig::default();
    match spec.key {
        "user.default_mode" => Value::String(user.default_mode.as_str().to_owned()),
        "user.sidebar" => Value::Bool(user.sidebar),
        "user.panel_position" => Value::String(user.panel_position.as_str().to_owned()),
        "user.key_fullscreen" => Value::String(user.key_fullscreen),
        "user.key_sidebar" => Value::String(user.key_sidebar),
        "user.key_palette" => Value::String(user.key_palette),
        "user.key_new_instance" => Value::String(user.key_new_instance),
        "user.language" => Value::String(user.language.as_str().to_owned()),
        "user.max_running_instances" => Value::from(user.max_running_instances),
        "user.instance_limit_mode" => Value::String(user.instance_limit_mode.as_str().to_owned()),
        "waydroid.io_budget" => Value::from(0),
        "host.access_uids" => json!([]),
        _ => Value::Null,
    }
}

fn source(paths: &Paths, spec: &Spec) -> PathBuf {
    match spec.key {
        "user.runtime_default"
        | "user.default_mode"
        | "user.sidebar"
        | "user.panel_position"
        | "user.key_fullscreen"
        | "user.key_sidebar"
        | "user.key_palette"
        | "user.key_new_instance"
        | "user.language"
        | "user.max_running_instances"
        | "user.instance_limit_mode" => paths.user.clone(),
        "waydroid.io_budget" => paths.base_cfg(),
        "host.access_uids" => paths.host.clone(),
        _ => paths.base_cfg(),
    }
}

fn apply_note(spec: &Spec) -> &'static str {
    spec.applies
}

pub(crate) fn list(paths: &Paths, json_output: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut rows = Vec::new();
    for spec in SPECS {
        let value = read_value(paths, spec)?;
        rows.push((spec, value));
    }
    if json_output {
        let items: Vec<Value> = rows
            .iter()
            .map(|(spec, value)| {
                json!({
                    "key": spec.key,
                    "value": value,
                    "default": default_value(spec),
                    "scope": spec.scope,
                    "root": spec.root,
                    "applies": spec.applies,
                    "source": source(paths, spec).display().to_string(),
                    "description": spec.description,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }
    let value_width = rows
        .iter()
        .map(|(_, value)| format_value(value).len())
        .max()
        .unwrap_or(14)
        .max(14);
    println!(
        "{:<28} {:<value_width$} {:<12} {:<6} APPLIES",
        "KEY", "VALUE", "DEFAULT", "SCOPE"
    );
    for (spec, value) in &rows {
        println!(
            "{:<28} {:<value_width$} {:<12} {:<6} {}",
            spec.key,
            format_value(value),
            spec.default,
            spec.scope,
            spec.applies
        );
    }
    println!("\nsources");
    for spec in SPECS {
        println!("  {:<28} {}", spec.key, source(paths, spec).display());
    }
    println!("\nhost settings need root: sudo bdroid config set <key> <value>");
    println!("per-instance options: bdroid config instance <name>  (read-only)");
    Ok(())
}

pub(crate) fn get(
    paths: &Paths,
    spec: &Spec,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let value = read_value(paths, spec)?;
    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "key": spec.key,
                "value": value,
                "default": default_value(spec),
                "scope": spec.scope,
                "root": spec.root,
                "applies": spec.applies,
                "source": source(paths, spec).display().to_string(),
                "description": spec.description,
            }))?
        );
        return Ok(());
    }
    println!("{} = {}", spec.key, format_value(&value));
    println!(
        "  scope    {} ({})",
        spec.scope,
        if spec.root { "requires root" } else { "user" }
    );
    println!("  default  {}", spec.default);
    println!("  applies  {}", apply_note(spec));
    println!("  source   {}", source(paths, spec).display());
    Ok(())
}

pub(crate) fn describe(
    paths: &Paths,
    spec: &Spec,
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json_output {
        return get(paths, spec, true);
    }
    println!("{}", spec.key);
    println!("  {}", spec.description.replace("  ", " "));
    println!(
        "  scope    {} ({})",
        spec.scope,
        if spec.root { "requires root" } else { "user" }
    );
    println!("  default  {}", spec.default);
    println!("  current  {}", format_value(&read_value(paths, spec)?));
    println!("  applies  {}", spec.applies);
    println!("  source   {}", source(paths, spec).display());
    println!("  example  {}", spec.example);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_have_a_human_form() {
        assert_eq!(format_value(&Value::Null), "(unset)");
        assert_eq!(format_value(&json!(0)), "0 (off)");
        assert_eq!(format_value(&json!(100)), "100");
        assert_eq!(format_value(&json!([1000, 1001])), "1000, 1001");
        assert_eq!(format_value(&json!([])), "(empty)");
    }

    #[test]
    fn user_keys_report_the_user_config_and_typed_defaults() {
        let paths = Paths {
            user: PathBuf::from("/home/user/config.toml"),
            root_home: PathBuf::from("/var/lib/bdroid"),
            host: PathBuf::from("/etc/bdroid/rootd.toml"),
        };
        let spec = SPECS
            .iter()
            .find(|spec| spec.key == "user.key_sidebar")
            .unwrap();
        assert_eq!(source(&paths, spec), paths.user);
        assert_eq!(default_value(spec), json!("F10"));

        let shell = SPECS
            .iter()
            .find(|spec| spec.key == "user.default_mode")
            .unwrap();
        assert_eq!(default_value(shell), json!("shell"));

        let language = SPECS
            .iter()
            .find(|spec| spec.key == "user.language")
            .unwrap();
        assert_eq!(source(&paths, language), paths.user);
        assert_eq!(default_value(language), json!("system"));

        let max = SPECS
            .iter()
            .find(|spec| spec.key == "user.max_running_instances")
            .unwrap();
        assert_eq!(source(&paths, max), paths.user);
        assert_eq!(default_value(max), json!(0));

        let mode = SPECS
            .iter()
            .find(|spec| spec.key == "user.instance_limit_mode")
            .unwrap();
        assert_eq!(source(&paths, mode), paths.user);
        assert_eq!(default_value(mode), json!("off"));
    }
}
