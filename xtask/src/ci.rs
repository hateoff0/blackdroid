// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask ci` (plan 08 §3).

use crate::sh::{self, TaskResult};
use std::path::Path;

pub fn run(_args: &[String]) -> TaskResult {
    sh::run("cargo", &["fmt", "--check"])?;
    sh::run(
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    sh::run("cargo", &["test", "--workspace"])?;
    if sh::has("cargo-deny", &["--version"]) {
        sh::run("cargo", &["deny", "check"])?;
    } else {
        eprintln!(
            "note: cargo-deny not installed; license/advisory check skipped (CI enforces it: `cargo install cargo-deny`)"
        );
    }
    crate::gen_ts::run(&["--check".to_owned()])?;
    crate::loc::run(&[])?;
    crate::deps::run(&[])?;
    crate::doclint::run(&[])?;
    if Path::new("apps/desktop/package.json").exists() {
        let desktop = Path::new("apps/desktop");
        sh::run_in(desktop, "bun", &["run", "typecheck"])?;
        sh::run_in(desktop, "bun", &["test"])?;
    }
    Ok(())
}
