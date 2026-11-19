// SPDX-License-Identifier: GPL-3.0-or-later
//! Dev tasks: `cargo xtask help`.

// "Never crash" (plan 00 §3): no panics in task code; tests opt out.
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

mod ci;
mod commit_lint;
mod crates;
mod deps;
mod docs;
mod hooks;
mod integ;
mod loc;
mod package;
mod sh;
mod types;

use std::error::Error;
use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let task = argv.first().map_or("help", String::as_str);
    let rest: &[String] = argv.get(1..).map_or(&[], |s| s);
    let result: Result<(), Box<dyn Error>> = match task {
        "ci" => ci::run(rest),
        "loc" => loc::run(rest),
        "deps" => deps::run(rest),
        "docs" => docs::run(rest),
        "commit-lint" => commit_lint::run(rest),
        "hooks" => hooks::run(rest),
        "integ" => integ::run(rest),
        "package" => package::run(rest),
        "types" => types::run(rest),
        "help" | "--help" | "-h" => {
            usage();
            Ok(())
        }
        other => {
            usage();
            Err(format!("unknown task `{other}`").into())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() {
    println!(
        "cargo xtask <task>\n\
         \n  ci           fmt --check, clippy -D warnings, test, cargo-deny, loc, deps\n\
         \x20 loc          LOC table vs per-crate budgets (plan 08 §4)\n\
         \x20 deps         transitive dependency counts vs budgets\n\
         \x20 docs         write docs/cli.md from `bdroid schema`; --check verifies it\n\
         \x20 commit-lint  --commit-msg <path> | --range <a..b> | --title <text>\n\
         \x20 integ        leak gate: --baseline <file> --current <file> [--tolerance N]\n\
         \x20 package      release build + dist/bdroid-<version>-<target>.tar.gz\n\
         \x20 types        write the TypeScript RPC bindings; --check verifies them\n\
         \x20 hooks        install | uninstall (core.hooksPath=.githooks)\n"
    );
}
