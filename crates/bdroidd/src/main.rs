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
    let mut root_home = None;
    let mut lease_dir = None;
    let mut adb_bin = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => home = args.next().map(PathBuf::from),
            "--socket" => socket = args.next().map(PathBuf::from),
            "--rootd-socket" => rootd_socket = args.next().map(PathBuf::from),
            "--root-home" => root_home = args.next().map(PathBuf::from),
            "--lease-dir" => lease_dir = args.next().map(PathBuf::from),
            "--adb" => adb_bin = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!(
                    "bdroidd [--home DIR] [--root-home DIR] [--socket PATH] [--rootd-socket PATH]"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("bdroidd: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let mut server = Server::with_root_home(
        home.unwrap_or_else(bdroid_core::home),
        root_home.unwrap_or_else(|| PathBuf::from(bdroidd::DEFAULT_ROOT_HOME)),
        socket.unwrap_or_else(bdroid_core::socket_path),
        rootd_socket.unwrap_or_else(|| PathBuf::from(bdroidd::DEFAULT_ROOTD_SOCKET)),
    );
    if let Some(dir) = lease_dir {
        server = server.with_lease_dir(dir);
    }
    if let Some(bin) = adb_bin {
        server = server.with_adb_bin(bin);
    }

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
