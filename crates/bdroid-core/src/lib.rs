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

pub mod bench;
mod config;
pub mod crash;
mod deployment;
mod error;
mod firewall;
pub mod gpu;
mod guest_cfg;
pub mod health;
pub mod hotkey;
mod image;
mod instance;
pub mod keymap;
mod logs;
mod next;
mod paths;
mod runtime;
#[cfg(feature = "schema")]
mod schema;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trace;

pub use config::{
    CONFIG_SCHEMA_VERSION, InstanceLimitMode, Language, PanelPosition, UserConfig, config_path,
    keymap_dir, keymap_package_path, keymap_path, load_user_config, save_user_config,
    valid_package,
};
pub use deployment::{
    DeploymentChange, STOCK_ROOT, ensure_base_deployment, ensure_base_deployment_from,
    plan_base_deployment_from, vendor_image,
};
pub use error::CoreError;
pub use firewall::{
    Backend, BridgeStatus, FIREWALL_STATUS_SCHEMA_VERSION, FORWARD_CHAIN, FirewallStatus,
    INPUT_CHAIN, Plan, PlanError, firewall_plan, forward_rules, input_rules, load_firewall_status,
    mangle_rule, save_firewall_status,
};
pub use guest_cfg::{
    cfg_value, dbus_policy, remove_cfg_value, set_cfg_value, update_cfg_properties,
    update_prop_file,
};
pub use image::{
    IMAGE_SCHEMA_VERSION, ImageManifest, ImageManifestResult, android_major, image_satisfies,
    list_image_manifests, load_image_manifest,
};
pub use instance::{
    INSTANCE_FILE, InstanceName, InstanceRecord, MAX_NAME_LEN, SCHEMA_VERSION, default_config,
    instance_bridge, list_instances, load_instance,
};
pub use logs::{TAIL_BYTES, instance_log, rootd_log, tail, tail_with_offset};
pub use next::next_steps;
pub use paths::{
    HOST_DRI, HOST_DRM, NATIVE_GL_FRONT, NVIDIA_GLIBC_SHIM, NVIDIA_GUEST, NVIDIA_SETUP,
    NVIDIA_VENDOR_STATE, NVIDIA_VERSION, ROOT_HOME, VENUS_SERVICE, VENUS_SOCKET, cache_dir,
    ensure_disk_space, ensure_private_dir, firewall_status_path, free_space, home, image_cache_dir,
    images_dir, instance_dir, instance_file, instances_dir, partial_dir, pointer_socket_path,
    runtime_cache_dir, runtime_dir, runtime_instance_dir, runtimes_dir, socket_path,
    translator_cache_dir, user_home, valid_artifact_id, waydroid_data_dir, waydroid_lease_file,
    waydroid_tombstones_dir,
};
pub use runtime::{
    RUNTIME_SCHEMA_VERSION, RuntimeManifest, RuntimeManifestResult, RuntimePatchSet, RuntimeWdn,
    ensure_not_last_runtime, legacy_runtime_id, list_runtime_manifests, load_runtime_manifest,
    preflight_runtime, validate_runtime_manifest,
};
#[cfg(feature = "schema")]
pub use schema::data_format_schemas;
