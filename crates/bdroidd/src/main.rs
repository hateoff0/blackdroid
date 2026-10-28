// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroidd`: run the user daemon in the foreground.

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

use bdroidd::Server;

fn main() -> ExitCode {
    let mut home = None;
    let mut socket = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => home = args.next().map(PathBuf::from),
            "--socket" => socket = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("bdroidd [--home DIR] [--socket PATH]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("bdroidd: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let server = match (home, socket) {
        (Some(home), Some(socket)) => Server::new(home, socket),
        (Some(home), None) => Server::new(home, bdroid_core::socket_path()),
        (None, Some(socket)) => Server::new(bdroid_core::home(), socket),
        (None, None) => Server::from_env(),
    };
    eprintln!(
        "bdroidd {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        server.socket().display()
    );
    match server.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bdroidd: {e}");
            ExitCode::FAILURE
        }
    }
}
