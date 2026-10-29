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

mod error;
mod image;
mod instance;
mod paths;
mod runtime;
#[cfg(test)]
pub(crate) mod test_support;

pub use error::CoreError;
pub use image::{
    IMAGE_SCHEMA_VERSION, ImageManifest, ImageManifestResult, list_image_manifests,
    load_image_manifest,
};
pub use instance::{
    INSTANCE_FILE, InstanceName, InstanceRecord, MAX_NAME_LEN, SCHEMA_VERSION, default_config,
    list_instances, load_instance,
};
pub use paths::{
    ensure_private_dir, home, instance_dir, instance_file, instances_dir, runtime_dir, socket_path,
};
pub use runtime::{
    RUNTIME_SCHEMA_VERSION, RuntimeManifest, RuntimeManifestResult, RuntimePatchSet, RuntimeWdn,
    list_runtime_manifests, load_runtime_manifest, validate_runtime_manifest,
};
