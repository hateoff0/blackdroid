// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroidd`: the unprivileged user daemon. It owns the instance directory registry
//! and serves the JSON-RPC socket; privileged lifecycle operations belong to `bdroid-rootd`.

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

mod adb;
mod cache;
mod download;
mod foreground;
mod images;
mod instance;
mod ipc;
mod limit;
mod ops;
mod runtime;
mod runtime_catalog;
mod server;
mod shell;
#[cfg(test)]
pub(crate) mod test_support;
mod translator;

pub use server::{DEFAULT_ROOT_HOME, DEFAULT_ROOTD_SOCKET, FEATURES, Server};
