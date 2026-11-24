// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask hooks install|uninstall` — points git at `.githooks/`.
//! A repo-local `core.hooksPath` overrides the global one, so the personal-data
//! check runs through `.githooks/pre-push`, not the developer's global hook.

use crate::sh::{self, TaskResult};

pub fn run(args: &[String]) -> TaskResult {
    match args.first().map_or("install", String::as_str) {
        "install" => sh::run("git", &["config", "core.hooksPath", ".githooks"]),
        "uninstall" => sh::run("git", &["config", "--unset", "core.hooksPath"]),
        other => Err(format!("hooks: unknown subcommand `{other}` (install|uninstall)").into()),
    }
}
