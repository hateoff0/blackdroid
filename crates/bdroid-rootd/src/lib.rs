// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: the narrow privileged service. It serves a closed set of validated
//! operations over its socket — `instance.prepare`, container start/stop/status, guest network,
//! translator apply, ADB key staging — and the same surface as one-shot `admin` commands for
//! runtime/image install and setup/uninstall. No network, no arbitrary exec.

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

mod admin;
mod config;
mod data_image;
mod deps;
mod firewall;
mod gpu;
mod images;
mod install;
mod instance;
mod ipc;
mod lifecycle;
mod network;
mod pointer;
mod runtime;
mod server;
mod setup;
mod shortcuts;
mod stale;
#[cfg(test)]
pub(crate) mod test_support;
mod translator;

pub use admin::{remove_image, remove_runtime};
pub use config::{
    ALLOWLIST, DEFAULT_HOME, DEFAULT_IMAGES, DEFAULT_RUNTIMES, DEFAULT_SOCKET, Runtime,
    load_allowlist, load_runtime,
};
pub use deps::install_dependencies;
pub use gpu::{SwitchError, switch as switch_gpu};
pub use install::{install_image, install_runtime};
pub use ipc::{FEATURES, peer_uid};
pub use server::RootdServer;
pub use setup::{
    SetupPaths, activate_rootd, invoking_uid, next_steps, setup, setup_dry_run, uninstall,
    uninstall_launcher, user_daemon_steps,
};
