// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask ci`: the same gate as GitHub Actions.

use crate::sh::{self, TaskResult};
use std::path::Path;

pub fn run(_args: &[String]) -> TaskResult {
    sh::run("sh", &["-n", "install.sh"])?;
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
    sh::run("cargo", &["deny", "check"])?;
    crate::loc::run(&[])?;
    crate::deps::run(&[])?;
    crate::docs::run(&["--check".to_owned()])?;
    crate::types::run(&["--check".to_owned()])?;
    if Path::new("apps/desktop/package.json").exists() {
        let desktop = Path::new("apps/desktop");
        sh::run_in(desktop, "bun", &["run", "typecheck"])?;
        sh::run_in(desktop, "bun", &["test"])?;
        // src-tauri is a separate workspace; the main clippy pass never sees it.
        sh::run_in(
            desktop,
            "cargo",
            &[
                "clippy",
                "--manifest-path",
                "src-tauri/Cargo.toml",
                "--",
                "-D",
                "warnings",
            ],
        )?;
        sh::run_in(
            desktop,
            "cargo",
            &["test", "--manifest-path", "src-tauri/Cargo.toml", "--lib"],
        )?;
    }
    Ok(())
}
