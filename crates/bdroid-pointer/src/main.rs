// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance privileged relative-pointer broker.
//!
//! The helper binds its user-owned datagram socket before the container starts.
//! On the first report it opens the guest's native `/dev/input/wl_pointer_events`
//! FIFO and writes `ABS_X/Y` (to park the system pointer in the middle),
//! `REL_X/Y` (the relative motion apps see) and button events. A UHID device is
//! deliberately not used: Waydroid gives a new UHID mouse its own pointer
//! controller at (0,0), and relative motion does not move it.
//!
//! The helper survives a rootd restart; rootd stops it through the pid file.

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

mod broker;
mod fifo;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use nix::unistd::Uid;

use broker::Paths;
use fifo::Pointer;

#[derive(Debug, Parser)]
#[command(name = "bdroid-pointer", version, about = "Relative-pointer broker")]
struct Args {
    /// Instance name; also the pointer socket suffix.
    #[arg(long)]
    instance: String,
    /// Owner of the input socket.
    #[arg(long)]
    uid: u32,
    /// Unix datagram socket the shell writes reports to.
    #[arg(long)]
    socket: PathBuf,
    /// Instance LXC config, used to reach the running container.
    #[arg(long)]
    lxc_config: PathBuf,
    /// Remove the socket and pid instead of starting the broker.
    #[arg(long)]
    cleanup: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bdroid-pointer: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args = Args::parse();
    let name = bdroid_core::InstanceName::new(&args.instance)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    if !Uid::effective().is_root() {
        bail!("bdroid-pointer must run as root");
    }
    let paths = Paths::new(name.as_str().to_owned(), args.lxc_config, args.socket);
    if args.cleanup {
        broker::remove(&paths);
        return Ok(());
    }

    let socket = broker::bind(&paths, args.uid).inspect_err(|_| broker::remove(&paths))?;

    let mut pointer: Option<Pointer> = None;
    let mut buffer = [0u8; 64];
    loop {
        let size = socket
            .recv(&mut buffer)
            .context("cannot receive an input report")?;
        if size < 5 {
            continue;
        }
        let dx = i16::from_le_bytes([buffer[0], buffer[1]]);
        let dy = i16::from_le_bytes([buffer[2], buffer[3]]);
        let buttons = buffer[4];

        if pointer.is_none() {
            let (width, height) = broker::display_size(&paths);
            match broker::pointer_fifo(&paths).and_then(|path| Pointer::open(&path, width, height))
            {
                Ok(opened) => {
                    println!("ready pointer {width}x{height}");
                    pointer = Some(opened);
                }
                Err(error) => {
                    eprintln!("bdroid-pointer: {error:#}");
                    continue;
                }
            }
        }
        if let Some(pointer) = pointer.as_mut()
            && let Err(error) = pointer.report(dx, dy, buttons)
        {
            eprintln!("bdroid-pointer: {error:#}");
            break;
        }
    }
    broker::remove(&paths);
    Ok(())
}
