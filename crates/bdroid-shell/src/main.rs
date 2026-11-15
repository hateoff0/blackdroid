// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-shell`: one Smithay compositor per instance. It is the Wayland server for
//! the Waydroid client session and the host window that draws the fixed Android output.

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
mod render;
mod scaling;
mod shell;

use anyhow::Context;
use clap::Parser;
use std::process::ExitCode;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "bdroid_shell=info,smithay=warn".into()),
        )
        .compact()
        .init();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("bdroid-shell: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let args = config::Args::parse();
    shell::run(args).context("shell failed")
}
