// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON Schema for the user-facing on-disk formats. The generated reference owns the
//! prose; this module owns the field types and keeps them next to the serde definitions.

use super::{
    CONFIG_SCHEMA_VERSION, IMAGE_SCHEMA_VERSION, ImageManifest, RUNTIME_SCHEMA_VERSION,
    RuntimeManifest, UserConfig,
};
use bdroid_proto::{INSTANCE_SCHEMA_VERSION, InstanceConfig};

/// Schemas keyed by file name. `version` is the file schema this build writes.
pub fn data_format_schemas() -> serde_json::Value {
    let instance = schemars::schema_for!(InstanceConfig);
    let config = schemars::schema_for!(UserConfig);
    let runtime = schemars::schema_for!(RuntimeManifest);
    let image = schemars::schema_for!(ImageManifest);
    serde_json::json!({
        "instance.toml": { "version": INSTANCE_SCHEMA_VERSION, "schema": instance },
        "config.toml": { "version": CONFIG_SCHEMA_VERSION, "schema": config },
        "runtime.toml": { "version": RUNTIME_SCHEMA_VERSION, "schema": runtime },
        "image.toml": { "version": IMAGE_SCHEMA_VERSION, "schema": image },
    })
}

#[cfg(test)]
mod tests {
    use super::data_format_schemas;

    #[test]
    fn every_user_facing_format_has_a_schema() {
        let schemas = data_format_schemas();
        for (name, version) in [
            ("instance.toml", 3),
            ("config.toml", 1),
            ("runtime.toml", 1),
            ("image.toml", 1),
        ] {
            assert_eq!(schemas[name]["version"], version, "{name}");
            assert!(
                schemas[name]["schema"]["properties"].is_object(),
                "{name} has no properties"
            );
        }
    }
}
