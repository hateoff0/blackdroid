// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask gen-ts`: TypeScript bindings are generated from `bdroid-proto`
//! (ts-rs) into `apps/desktop/src/shared/proto/`; no hand-written copies (plan 01 §4.7).

use crate::sh::{self, TaskResult};
use std::path::Path;

pub fn run(args: &[String]) -> TaskResult {
    let check = args.iter().any(|a| a == "--check");
    if !Path::new("crates/bdroid-proto").is_dir() {
        println!("gen-ts: bdroid-proto not created yet; nothing to generate");
        return Ok(());
    }
    // The proto crate exposes an ignored export test (ts-rs convention).
    sh::run(
        "cargo",
        &[
            "test",
            "-p",
            "bdroid-proto",
            "--features",
            "ts",
            "--",
            "--ignored",
        ],
    )?;
    if check {
        let dirty = sh::capture(
            "git",
            &[
                "status",
                "--porcelain",
                "--",
                "apps/desktop/src/shared/proto",
            ],
        )?;
        if !dirty.trim().is_empty() {
            return Err(
                "gen-ts: checked-in TS is stale; run `cargo xtask gen-ts` and commit".into(),
            );
        }
    }
    Ok(())
}
