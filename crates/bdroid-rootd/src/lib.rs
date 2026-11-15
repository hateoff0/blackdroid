// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: the narrow privileged service. Its first closed operation is
//! `instance.prepare`: validate an instance spec and write the root-owned `instance.toml`.
//! Container start/stop and image/runtime admin operations land on the same validated surface.

//! Container start/stop and image/runtime admin operations land on the same validated surface.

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
mod firewall;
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
pub use install::{install_image, install_runtime};
pub use ipc::{FEATURES, peer_uid};
pub use server::RootdServer;
pub use setup::{
    SetupPaths, activate_rootd, invoking_uid, next_steps, setup, setup_dry_run, uninstall,
    user_daemon_steps,
};
