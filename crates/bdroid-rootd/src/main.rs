// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: run the narrow privileged service in the foreground.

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

use std::path::PathBuf;
use std::process::ExitCode;

use bdroid_rootd::{
    ALLOWLIST, DEFAULT_HOME, DEFAULT_SOCKET, RootdServer, load_allowlist, load_runtime,
};

fn main() -> ExitCode {
    let mut home = PathBuf::from(DEFAULT_HOME);
    let mut socket = PathBuf::from(DEFAULT_SOCKET);
    let mut config = PathBuf::from(ALLOWLIST);
    let mut runtimes_dir = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => match args.next() {
                Some(value) => home = PathBuf::from(value),
                None => return usage(),
            },
            "--socket" => match args.next() {
                Some(value) => socket = PathBuf::from(value),
                None => return usage(),
            },
            "--runtimes-dir" => match args.next() {
                Some(value) => runtimes_dir = Some(PathBuf::from(value)),
                None => return usage(),
            },
            "--config" => match args.next() {
                Some(value) => config = PathBuf::from(value),
                None => return usage(),
            },
            "-h" | "--help" => {
                println!(
                    "bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--socket PATH] [--config PATH]"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("bdroid-rootd: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let allow = match load_allowlist(&config) {
        Ok(allow) => allow,
        Err(e) => {
            eprintln!("bdroid-rootd: cannot read {}: {e}", config.display());
            return ExitCode::FAILURE;
        }
    };
    let runtime = match load_runtime(&config) {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!(
                "bdroid-rootd: cannot read runtime from {}: {e}",
                config.display()
            );
            return ExitCode::FAILURE;
        }
    };
    if allow.is_empty() {
        eprintln!(
            "bdroid-rootd: warning: {} has no allowed uids; every client will be refused",
            config.display()
        );
    }
    let mut server = RootdServer::with_runtime(home, socket, allow, runtime);
    if let Some(dir) = runtimes_dir {
        server = server.with_runtimes_dir(dir);
    }
    eprintln!(
        "bdroid-rootd {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        server.socket().display()
    );
    match server.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bdroid-rootd: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--socket PATH] [--config PATH]");
    ExitCode::from(2)
}
