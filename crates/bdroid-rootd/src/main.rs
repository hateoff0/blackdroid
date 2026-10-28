// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: run the narrow privileged service, or one admin operation.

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
    ALLOWLIST, DEFAULT_HOME, DEFAULT_IMAGES, DEFAULT_RUNTIMES, DEFAULT_SOCKET, RootdServer,
    install_image, install_runtime, load_allowlist, load_runtime, remove_image, remove_runtime,
};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().is_some_and(|arg| arg == "admin") {
        return admin(&argv[1..]);
    }
    service(argv)
}

fn service(argv: Vec<String>) -> ExitCode {
    let mut home = PathBuf::from(DEFAULT_HOME);
    let mut runtimes = PathBuf::from(DEFAULT_RUNTIMES);
    let mut images = PathBuf::from(DEFAULT_IMAGES);
    let mut socket = PathBuf::from(DEFAULT_SOCKET);
    let mut config = PathBuf::from(ALLOWLIST);
    let mut args = argv.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => match args.next() {
                Some(value) => home = PathBuf::from(value),
                None => return usage(),
            },
            "--runtimes-dir" => match args.next() {
                Some(value) => runtimes = PathBuf::from(value),
                None => return usage(),
            },
            "--images-dir" => match args.next() {
                Some(value) => images = PathBuf::from(value),
                None => return usage(),
            },
            "--socket" => match args.next() {
                Some(value) => socket = PathBuf::from(value),
                None => return usage(),
            },
            "--config" => match args.next() {
                Some(value) => config = PathBuf::from(value),
                None => return usage(),
            },
            "-h" | "--help" => {
                println!(
                    "bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--images-dir DIR] [--socket PATH] [--config PATH]\n\
                     bdroid-rootd admin runtime.install <bundle>\n\
                     bdroid-rootd admin runtime.remove <id>"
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
    let server = RootdServer::with_runtime(home, socket, allow, runtime)
        .with_runtimes_dir(runtimes)
        .with_images_dir(images);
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

fn admin(argv: &[String]) -> ExitCode {
    if !nix::unistd::geteuid().is_root() {
        eprintln!("bdroid-rootd: admin operations require root (pkexec or sudo)");
        return ExitCode::from(3);
    }
    let Some(command) = argv.first() else {
        return admin_usage();
    };
    let mut home = PathBuf::from(DEFAULT_HOME);
    let mut runtimes = PathBuf::from(DEFAULT_RUNTIMES);
    let mut images = PathBuf::from(DEFAULT_IMAGES);
    let mut argument: Option<PathBuf> = None;
    let mut args = argv.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => match args.next() {
                Some(value) => home = PathBuf::from(value),
                None => return admin_usage(),
            },
            "--runtimes-dir" => match args.next() {
                Some(value) => runtimes = PathBuf::from(value),
                None => return admin_usage(),
            },
            "--images-dir" => match args.next() {
                Some(value) => images = PathBuf::from(value),
                None => return admin_usage(),
            },
            value => {
                if argument.is_some() {
                    return admin_usage();
                }
                argument = Some(PathBuf::from(value));
            }
        }
    }
    let Some(argument) = argument else {
        return admin_usage();
    };
    let result = match command.as_str() {
        "runtime.install" => install_runtime(&argument, &runtimes),
        "image.install" => install_image(&argument, &images),
        "image.remove" => {
            let Some(id) = argument.file_name().and_then(|name| name.to_str()) else {
                return admin_usage();
            };
            remove_image(id, &images, &home)
        }
        "runtime.remove" => {
            let Some(id) = argument.file_name().and_then(|name| name.to_str()) else {
                return admin_usage();
            };
            remove_runtime(id, &runtimes, &home)
        }
        _ => return admin_usage(),
    };
    match result {
        Ok(()) => {
            println!("{command}: ok");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bdroid-rootd: {command}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn admin_usage() -> ExitCode {
    eprintln!(
        "bdroid-rootd admin runtime.install <bundle> [--runtimes-dir DIR] [--home DIR]\n\
         bdroid-rootd admin runtime.remove <id> [--runtimes-dir DIR] [--home DIR]\n\
         bdroid-rootd admin image.install <bundle> [--images-dir DIR] [--home DIR]\n\
         bdroid-rootd admin image.remove <id> [--images-dir DIR] [--home DIR]"
    );
    ExitCode::from(2)
}

fn usage() -> ExitCode {
    eprintln!("bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--socket PATH] [--config PATH]");
    ExitCode::from(2)
}
