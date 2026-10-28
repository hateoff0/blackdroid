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
    let mut rootd_socket = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => home = args.next().map(PathBuf::from),
            "--socket" => socket = args.next().map(PathBuf::from),
            "--rootd-socket" => rootd_socket = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("bdroidd [--home DIR] [--socket PATH] [--rootd-socket PATH]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("bdroidd: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let server = match (home, socket, rootd_socket) {
        (Some(home), Some(socket), Some(rootd_socket)) => Server::new(home, socket, rootd_socket),
        (Some(home), Some(socket), None) => {
            Server::new(home, socket, PathBuf::from(bdroidd::DEFAULT_ROOTD_SOCKET))
        }
        (Some(home), None, Some(rootd_socket)) => {
            Server::new(home, bdroid_core::socket_path(), rootd_socket)
        }
        (Some(home), None, None) => Server::new(
            home,
            bdroid_core::socket_path(),
            PathBuf::from(bdroidd::DEFAULT_ROOTD_SOCKET),
        ),
        (None, Some(socket), Some(rootd_socket)) => {
            Server::new(bdroid_core::home(), socket, rootd_socket)
        }
        (None, Some(socket), None) => Server::new(
            bdroid_core::home(),
            socket,
            PathBuf::from(bdroidd::DEFAULT_ROOTD_SOCKET),
        ),
        (None, None, Some(rootd_socket)) => Server::new(
            bdroid_core::home(),
            bdroid_core::socket_path(),
            rootd_socket,
        ),
        (None, None, None) => Server::from_env(),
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
