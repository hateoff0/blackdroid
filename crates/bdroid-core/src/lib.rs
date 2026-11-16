// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure blackdroid core: paths, instance names and the on-disk instance registry.
//! No network, no process spawning and no privileged operations.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::dbg_macro
    )
)]

mod config;
mod deployment;
mod error;
mod firewall;
mod guest_cfg;
mod image;
mod instance;
pub mod keymap;
mod paths;
mod runtime;
#[cfg(test)]
pub(crate) mod test_support;

pub use config::{
    CONFIG_SCHEMA_VERSION, UserConfig, config_path, keymap_dir, keymap_package_path, keymap_path,
    load_user_config, save_user_config, valid_package,
};
pub use deployment::{
    DeploymentChange, STOCK_ROOT, ensure_base_deployment, ensure_base_deployment_from,
    plan_base_deployment_from,
};
pub use error::CoreError;
pub use firewall::{
    Backend, BridgeStatus, FIREWALL_STATUS_SCHEMA_VERSION, FORWARD_CHAIN, FirewallStatus,
    INPUT_CHAIN, Plan, PlanError, firewall_plan, forward_rules, input_rules, load_firewall_status,
    mangle_rule, save_firewall_status,
};
pub use guest_cfg::{dbus_policy, set_cfg_value, update_cfg_properties, update_prop_file};
pub use image::{
    IMAGE_SCHEMA_VERSION, ImageManifest, ImageManifestResult, list_image_manifests,
    load_image_manifest,
};
pub use instance::{
    INSTANCE_FILE, InstanceName, InstanceRecord, MAX_NAME_LEN, SCHEMA_VERSION, default_config,
    instance_bridge, list_instances, load_instance,
};
pub use paths::{
    NVIDIA_GLIBC_SHIM, NVIDIA_GUEST, VENUS_SOCKET, ensure_disk_space, ensure_private_dir,
    firewall_status_path, free_space, home, instance_dir, instance_file, instances_dir,
    pointer_socket_path, runtime_dir, runtime_instance_dir, socket_path,
};
pub use runtime::{
    RUNTIME_SCHEMA_VERSION, RuntimeManifest, RuntimeManifestResult, RuntimePatchSet, RuntimeWdn,
    ensure_not_last_runtime, legacy_runtime_id, list_runtime_manifests, load_runtime_manifest,
    preflight_runtime, validate_runtime_manifest,
};
